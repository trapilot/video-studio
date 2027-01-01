use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, OwnedSemaphorePermit, RwLock, Semaphore};
use thiserror::Error;
use serde::{Deserialize, Serialize};
use strum_macros::{Display, EnumString};


#[derive(Debug, Clone, Display, EnumString, Serialize, Deserialize, Eq, PartialEq, Hash)]
#[strum(serialize_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Gemini,
    CFWorker,
    ElevenLabs,
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderConfig {
    pub daily_limit: Option<u32>,
    pub retry_after: u64,
}

pub struct ScriptRequest {
    pub system: String,
    pub prompt: String,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub json_mode: bool,
}

pub struct ImageRequest {
    pub prompt: String,
    /// Fixed seed so the same prompt gives the same image on every key/account.
    pub seed: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub num_steps: Option<u32>,
    pub guidance: Option<f32>,
}

pub struct AudioRequest {
    pub text: String,
    pub voice_id: Option<String>,
    pub language: Option<String>,
    pub speed: Option<f32>,
    pub stability: Option<f32>,
    pub similarity_boost: Option<f32>,
    pub format: Option<AudioFormat>,
}

pub enum AudioFormat {
    Mp3,
    /// 16-bit mono WAV at the given sample rate.
    Wav { sample_rate: u32 },
    Ogg,
}

pub enum ProviderRequest {
    Script(ScriptRequest),
    Image(ImageRequest),
    Audio(AudioRequest),
}

pub enum ProviderResponse {
    Text(String),
    Bytes(Vec<u8>),
}

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("[{provider}] Provider http error {status} --> {body}")]
    Http { provider: String, status: u16, body: String },

    #[error("[{provider}] Provider request exceeded {retry_after} --> {body}")]
    RequestExceeded { provider: String, retry_after: u64, body: String },

    #[error("[{provider}] Provider invalid api keys --> {body}")]
    RequestUnauthorized { provider: String, body: String },

    /// The request is fine but this key's account can't serve it (e.g. an
    /// ElevenLabs voice that exists only on another account). Try another key.
    #[error("[{provider}] Key cannot serve this request --> {body}")]
    KeyRejected { provider: String, body: String },

    /// The service is temporarily overloaded or down (5xx, "UNAVAILABLE").
    /// Not tied to a key: every key gets the same answer, so retry later instead.
    #[error("[{provider}] Provider temporarily unavailable --> {body}")]
    Unavailable { provider: String, body: String },

    #[error("[{0}] Provider all keys exhausted")]
    AllKeysExhausted(String),

    #[error("[{provider}] Provider response error {error}")]
    InvalidResponse { provider: String, error: String },

    #[error("Provider response not match")]
    UnexpectedResponse,

    #[error("[{0}] Provider does not support")]
    NotSupported(String),

    #[error("[{client}] Provider client invalid api keys")]
    ClientUnauthorized { client: String },

    #[error("[{client}] Provider client response error {error}")]
    ClientResponse { client: String, error: String },
}

/// `acquire` waits at most this long for a blocked key; longer = give up.
const MAX_ACQUIRE_WAIT_SECS: u64 = 60;

/// In-call retries for `Unavailable` before the error goes back to the agent
/// (whose job is then retried with the queue's longer backoff).
const TRANSIENT_RETRIES: u32 = 3;

/// 2 s, 4 s, 8 s (milliseconds in tests).
fn transient_backoff(attempt: u32) -> std::time::Duration {
    let base_ms: u64 = if cfg!(test) { 5 } else { 2_000 };
    std::time::Duration::from_millis(base_ms << attempt.min(5))
}

/// How long a key that can't serve a request (`KeyRejected`) is skipped.
const KEY_REJECTED_BLOCK_SECS: u64 = 3600;

#[derive(Debug, Clone)]
pub struct ApiCredential {
    pub api_key: String,
    pub account_id: Option<String>,
}

/// Credentials for `prefix`, in this order: `{P}_KEY` (+ `{P}_ACCOUNT`), then
/// `{P}_KEY_<n>` (+ `{P}_ACCOUNT_<n>`) by ascending number. Gaps are allowed.
pub fn credentials_from_vars(
    prefix: &str,
    vars: &HashMap<String, String>,
    requires_account: bool,
) -> Vec<ApiCredential> {
    let plain = format!("{}_KEY", prefix);
    let numbered = format!("{}_KEY_", prefix);

    // (number, variable name): the unsuffixed key sorts first.
    let mut names: Vec<(Option<u32>, &str)> = vars
        .keys()
        .filter_map(|name| {
            if *name == plain {
                return Some((None, name.as_str()));
            }
            let digits = name.strip_prefix(&numbered)?;
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some((Some(digits.parse::<u32>().ok()?), name.as_str()))
        })
        .collect();
    names.sort();

    let mut out: Vec<ApiCredential> = Vec::new();
    for (number, key_name) in names {
        let api_key = vars[key_name].trim().to_string();
        if api_key.is_empty() {
            println!("⚠️  [{}] {} is empty, skipped", prefix, key_name);
            continue;
        }

        let account_name = match number {
            None => format!("{}_ACCOUNT", prefix),
            Some(n) => format!("{}_ACCOUNT_{}", prefix, n),
        };
        let account_id = vars
            .get(&account_name)
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty());

        if requires_account && account_id.is_none() {
            eprintln!("🔴 [{}] {} is set but {} is missing or empty, key skipped", prefix, key_name, account_name);
            continue;
        }

        if out.iter().any(|c| c.api_key == api_key && c.account_id == account_id) {
            println!("⚠️  [{}] {} repeats an earlier key, skipped", prefix, key_name);
            continue;
        }

        out.push(ApiCredential { api_key, account_id });
    }
    out
}

#[derive(Debug)]
pub struct ApiKeyState {
    pub credential: ApiCredential,

    pub daily_used: u32,
    pub daily_limit: Option<u32>,

    pub blocked_until: u64,
    pub last_reset_day: u64,
}

#[derive(Debug)]
pub struct CircuitBreaker {
    pub failure_count: u32,
    pub last_failure_time: u64,
    pub is_open: bool,
}

/// Keys of one provider plus the circuit breaker, guarded by one mutex.
#[derive(Debug)]
struct KeyRing {
    next_index: usize,
    keys: Vec<ApiKeyState>,
    circuit: CircuitBreaker,
}

impl KeyRing {
    /// The one key-selection loop: round-robin from `next_index`, daily reset,
    /// `blocked_until`, `daily_limit`. Indices in `skip` were already tried.
    /// Counts the use of the chosen key.
    fn pick(&mut self, now: u64, skip: &[usize]) -> Option<usize> {
        let total = self.keys.len();
        if total == 0 {
            return None;
        }
        let today = now / 86400;
        let start = self.next_index % total;

        for step in 0..total {
            let idx = (start + step) % total;
            if skip.contains(&idx) {
                continue;
            }

            let key = &mut self.keys[idx];
            if key.last_reset_day != today {
                key.daily_used = 0;
                key.last_reset_day = today;
                key.blocked_until = 0;
            }
            if key.blocked_until > now {
                continue;
            }
            if key.daily_limit.is_some_and(|limit| key.daily_used >= limit) {
                continue;
            }

            key.daily_used += 1;
            self.next_index = (idx + 1) % total;
            return Some(idx);
        }
        None
    }

    fn block(&mut self, index: usize, until: u64) {
        if let Some(key) = self.keys.get_mut(index) {
            key.blocked_until = until;
        }
    }
}

struct ProviderRuntime {
    client: Arc<dyn ProviderClient>,
    /// The `concurrency` given to `register_with_keys`.
    concurrency: u32,
    /// One permit per concurrent call.
    slots: Arc<Semaphore>,
    keys: Mutex<KeyRing>,
}

#[derive(Clone)]
pub struct ProviderManager {
    inner: Arc<RwLock<HashMap<Provider, Arc<ProviderRuntime>>>>,
}

/// One call slot plus the key chosen for it. The slot is free again when the
/// guard is dropped.
pub struct ProviderGuard {
    provider: Provider,
    key_index: usize,
    credential: ApiCredential,
    runtime: Arc<ProviderRuntime>,
    _slot: OwnedSemaphorePermit,
}

#[async_trait::async_trait]
pub trait ProviderClient: Send + Sync {
    fn provider(&self) -> Provider;
    fn config(&self) -> ProviderConfig;

    async fn call(
        &self,
        req: &ProviderRequest,
        credential: &ApiCredential,
    ) -> Result<ProviderResponse, ProviderError>;

    fn is_auth_error(&self, status: u16, body: &str) -> bool;
    fn is_quota_error(&self, status: u16, body: &str) -> bool;

    /// Errors tied to one key's account rather than to the request
    /// (see `ProviderError::KeyRejected`). Default: none.
    fn is_key_specific_error(&self, _status: u16, _body: &str) -> bool {
        false
    }

    /// True if every key also needs `{PREFIX}_ACCOUNT_n` (e.g. Cloudflare account id).
    fn requires_account(&self) -> bool {
        false
    }

    /// Temporary service-side failures (see `ProviderError::Unavailable`).
    fn is_transient_error(&self, status: u16, _body: &str) -> bool {
        matches!(status, 500 | 502 | 503 | 504)
    }

    async fn read_json<T>(
        &self,
        res: reqwest::Response,
    ) -> Result<T, ProviderError>
    where
        T: serde::de::DeserializeOwned,
        Self: Sized,
    {
        let status = res.status();

        let body = res.text().await.unwrap_or_default();

        self.ensure_success(status, &body)?;

        serde_json::from_str(&body).map_err(|e| {
            ProviderError::InvalidResponse {
                provider: self.provider().to_string(),
                error: e.to_string(),
            }
        })
    }

    async fn read_bytes(
        &self,
        res: reqwest::Response,
    ) -> Result<Vec<u8>, ProviderError>
    {
        let status = res.status();

        let bytes = res.bytes().await.map_err(|e| {
            ProviderError::InvalidResponse {
                provider: self.provider().to_string(),
                error: e.to_string(),
            }
        })?;

        if !status.is_success() {
            let body = String::from_utf8_lossy(&bytes);

            self.ensure_success(status, &body)?;
        }

        Ok(bytes.to_vec())
    }

    fn ensure_success(
        &self,
        status: reqwest::StatusCode,
        body: &str,
    ) -> Result<(), ProviderError> {
        let code = status.as_u16();

        if self.is_auth_error(code, body) {
            return Err(ProviderError::RequestUnauthorized {
                provider: self.provider().to_string(),
                body: body.to_string(),
            });
        }

        if self.is_transient_error(code, body) {
            return Err(ProviderError::Unavailable {
                provider: self.provider().to_string(),
                body: body.to_string(),
            });
        }

        if self.is_key_specific_error(code, body) {
            return Err(ProviderError::KeyRejected {
                provider: self.provider().to_string(),
                body: body.to_string(),
            });
        }

        if self.is_quota_error(code, body) {
            let config = self.config();
            return Err(ProviderError::RequestExceeded {
                provider: self.provider().to_string(),
                retry_after: config.retry_after,
                body: body.to_string(),
            });
        }

        if !status.is_success() {
            return Err(ProviderError::Http {
                provider: self.provider().to_string(),
                status: code,
                body: body.to_string(),
            });
        }

        Ok(())
    }
}

impl ProviderManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn register_with_keys(
        &self,
        client: Arc<dyn ProviderClient>,
        concurrency: u32,
        env_prefix: &str,
    ) {
        let provider = client.provider();
        let config = client.config();
        let requires_account = client.requires_account();

        let runtime = Arc::new(ProviderRuntime {
            client,
            concurrency,
            slots: Arc::new(Semaphore::new(concurrency as usize)),
            keys: Mutex::new(KeyRing {
                next_index: 0,
                keys: vec![],
                circuit: CircuitBreaker {
                    failure_count: 0,
                    last_failure_time: 0,
                    is_open: false,
                },
            }),
        });

        {
            // Only lock write operations when hardcoded at app startup.
            let mut map = self.inner.write().await;
            map.insert(provider.clone(), runtime);
        }

        self.load_keys_from_env(&provider, &config, env_prefix, requires_account).await;
    }

    async fn runtime(&self, provider: &Provider) -> Option<Arc<ProviderRuntime>> {
        self.inner.read().await.get(provider).cloned()
    }

    pub async fn acquire(&self, provider: &Provider) -> Option<ProviderGuard> {
        let runtime = self.runtime(provider).await?;

        loop {
            let slot = runtime.slots.clone().acquire_owned().await.ok()?;
            let mut ring = runtime.keys.lock().await;
            let now = Self::now_secs();

            if ring.circuit.is_open {
                if now.saturating_sub(ring.circuit.last_failure_time) < 60 {
                    return None;
                }
                ring.circuit.is_open = false;
                ring.circuit.failure_count = 0;
            }

            if ring.keys.is_empty() {
                return None;
            }

            if let Some(idx) = ring.pick(now, &[]) {
                let running = (runtime.concurrency as usize).saturating_sub(runtime.slots.available_permits());
                // Never log the key itself.
                println!(
                    "[{}] acquired key #{} | used today: {} | running: {}/{}",
                    provider, idx + 1, ring.keys[idx].daily_used, running, runtime.concurrency,
                );
                return Some(ProviderGuard {
                    provider: provider.clone(),
                    key_index: idx,
                    credential: ring.keys[idx].credential.clone(),
                    runtime: runtime.clone(),
                    _slot: slot,
                });
            }

            // No usable key right now. If the soonest one frees up later than
            // MAX_ACQUIRE_WAIT_SECS (disabled until tomorrow, daily limit), return
            // None so the job fails and the queue retries it with its backoff,
            // instead of blocking this agent for hours.
            let soonest = ring.keys
                .iter()
                .map(|k| {
                    let over_limit = k.daily_limit.is_some_and(|l| k.daily_used >= l);
                    if over_limit { Self::next_day_timestamp() } else { k.blocked_until }
                })
                .min()
                .unwrap_or(now);
            if soonest.saturating_sub(now) > MAX_ACQUIRE_WAIT_SECS {
                eprintln!("🔴 [{}] all keys are blocked or over their daily limit", provider);
                return None;
            }

            // Free the lock and the slot while waiting.
            drop(ring);
            drop(slot);

            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    }

    pub async fn add_key(
        &self,
        provider: &Provider,
        config: &ProviderConfig,
        credential: ApiCredential,
    ) {
        if let Some(runtime) = self.runtime(provider).await {
            runtime.keys.lock().await.keys.push(ApiKeyState {
                credential,
                daily_used: 0,
                daily_limit: config.daily_limit,
                blocked_until: 0,
                last_reset_day: Self::now_secs() / 86400,
            });
        }
    }

    #[cfg(test)]
    async fn count_key(&self, provider: &Provider) -> usize {
        match self.runtime(provider).await {
            Some(runtime) => runtime.keys.lock().await.keys.len(),
            None => 0,
        }
    }

    /// Block the key at `index` for `seconds`.
    #[cfg(test)]
    async fn block_key_index(&self, provider: &Provider, index: usize, seconds: u64) {
        if let Some(runtime) = self.runtime(provider).await {
            runtime.keys.lock().await.block(index, Self::now_secs() + seconds);
        }
    }

    /// Test helper: disable the first key holding `api_key` until tomorrow.
    #[cfg(test)]
    async fn block_until_tomorrow(&self, provider: Provider, api_key: &str) {
        if let Some(runtime) = self.runtime(&provider).await {
            let mut ring = runtime.keys.lock().await;
            if let Some(index) = ring.keys.iter().position(|k| k.credential.api_key == api_key) {
                ring.block(index, Self::next_day_timestamp());
            }
        }
    }

    async fn load_keys_from_env(
        &self,
        provider: &Provider,
        config: &ProviderConfig,
        prefix: &str,
        requires_account: bool,
    ) {
        let vars: HashMap<String, String> = std::env::vars().collect();
        let credentials = credentials_from_vars(prefix, &vars, requires_account);
        let loaded = credentials.len();

        for credential in credentials {
            self.add_key(provider, config, credential).await;
        }

        if loaded == 0 {
            println!(
                "⚠️  [{}] no usable keys ({}_KEY or {}_KEY_1, ...): this provider is disabled",
                provider, prefix, prefix
            );
        } else {
            println!("🔑 [{}] {} key(s) loaded", provider, loaded);
        }
    }

    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }

    fn next_day_timestamp() -> u64 {
        ((Self::now_secs() / 86400) + 1) * 86400
    }
}

/// Only errors that say the provider itself is unhealthy count towards the
/// circuit breaker; a rejected request (HTTP 4xx, blocked prompt) does not.
fn counts_for_circuit(error: &ProviderError) -> bool {
    matches!(
        error,
        ProviderError::ClientResponse { .. }
            | ProviderError::Unavailable { .. }
            | ProviderError::InvalidResponse { .. }
            | ProviderError::UnexpectedResponse
    )
}

impl ProviderGuard {
    async fn block_key(&self, index: usize, until: u64) {
        self.runtime.keys.lock().await.block(index, until);
    }

    async fn record_success(&self) {
        let mut ring = self.runtime.keys.lock().await;
        ring.circuit.failure_count = 0;
        ring.circuit.is_open = false;
    }

    async fn record_failure(&self) {
        let mut ring = self.runtime.keys.lock().await;
        ring.circuit.failure_count += 1;
        ring.circuit.last_failure_time = ProviderManager::now_secs();
        if ring.circuit.failure_count >= 5 {
            ring.circuit.is_open = true;
        }
    }

    pub async fn call(
        self,
        req: ProviderRequest,
    ) -> Result<ProviderResponse, ProviderError> {
        let max_keys = self.runtime.keys.lock().await.keys.len();
        let client = self.runtime.client.clone();

        // Use the key `acquire` already picked (and counted). Rotate to another key
        // only for key-level problems; the request itself (prompt, seed, voice) is
        // identical on every key, so which key answers doesn't change the result.
        let mut index = self.key_index;
        let mut credential = self.credential.clone();
        let mut tried = vec![index];
        let mut last_error = None;
        let mut transient_retries = 0;

        for _ in 0..max_keys.max(1) {
            // Overload/5xx: same answer on every key, so wait and retry the same
            // request a few times instead of burning keys or the job's attempts.
            let mut result = client.call(&req, &credential).await;
            while matches!(result, Err(ProviderError::Unavailable { .. })) && transient_retries < TRANSIENT_RETRIES {
                let wait = transient_backoff(transient_retries);
                transient_retries += 1;
                println!(
                    "⏳ [{}] temporarily unavailable, retry {}/{} in {:?}",
                    self.provider, transient_retries, TRANSIENT_RETRIES, wait
                );
                tokio::time::sleep(wait).await;
                result = client.call(&req, &credential).await;
            }

            match result {
                Ok(v) => {
                    self.record_success().await;
                    return Ok(v);
                }
                Err(e) => match &e {
                    // Rate-limited: skip this key briefly.
                    ProviderError::RequestExceeded { retry_after, .. } => {
                        self.block_key(index, ProviderManager::now_secs() + *retry_after).await;
                        last_error = Some(e);
                    }
                    // Invalid/revoked key: park it until tomorrow so it stops being picked.
                    ProviderError::RequestUnauthorized { .. } => {
                        eprintln!(
                            "🔴 [{}] key #{} rejected as unauthorized, disabled until tomorrow: {}",
                            self.provider, index + 1, e,
                        );
                        self.block_key(index, ProviderManager::next_day_timestamp()).await;
                        last_error = Some(e);
                    }
                    // This account can't serve the request; another key's account may.
                    ProviderError::KeyRejected { .. } => {
                        self.block_key(index, ProviderManager::now_secs() + KEY_REJECTED_BLOCK_SECS).await;
                        last_error = Some(e);
                    }
                    _ => {
                        if counts_for_circuit(&e) {
                            self.record_failure().await;
                        }
                        return Err(e);
                    }
                },
            }

            let mut ring = self.runtime.keys.lock().await;
            match ring.pick(ProviderManager::now_secs(), &tried) {
                Some(next) => {
                    index = next;
                    credential = ring.keys[next].credential.clone();
                    tried.push(next);
                }
                None => break,
            }
        }

        Err(last_error.unwrap_or_else(|| ProviderError::AllKeysExhausted(self.provider.to_string())))
    }
}

impl ProviderResponse {
    pub fn into_text(self) -> Result<String, ProviderError> {
        match self {
            ProviderResponse::Text(t) => Ok(t),
            ProviderResponse::Bytes(_) => Err(ProviderError::UnexpectedResponse),
        }
    }

    pub fn into_bytes(self) -> Result<Vec<u8>, ProviderError> {
        match self {
            ProviderResponse::Bytes(b) => Ok(b),
            ProviderResponse::Text(_) => Err(ProviderError::UnexpectedResponse),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    struct AlwaysFails;

    #[async_trait::async_trait]
    impl ProviderClient for AlwaysFails {
        fn provider(&self) -> Provider { Provider::Gemini }
        fn config(&self) -> ProviderConfig {
            ProviderConfig { daily_limit: None, retry_after: 5 }
        }
        async fn call(&self, _: &ProviderRequest, _: &ApiCredential) -> Result<ProviderResponse, ProviderError> {
            Err(ProviderError::ClientResponse { client: "test".into(), error: "boom".into() })
        }
        fn is_auth_error(&self, _: u16, _: &str) -> bool { false }
        fn is_quota_error(&self, _: u16, _: &str) -> bool { false }
    }

    fn req() -> ProviderRequest {
        ProviderRequest::Script(ScriptRequest {
            system: String::new(), prompt: String::new(), temperature: None, max_tokens: None, json_mode: false,
        })
    }

    /// Rejects the key "bad" as unauthorized and the key "nov" with an
    /// account-specific error; answers with the key it was called with otherwise.
    struct PicksGoodKey;

    #[async_trait::async_trait]
    impl ProviderClient for PicksGoodKey {
        fn provider(&self) -> Provider { Provider::ElevenLabs }
        fn config(&self) -> ProviderConfig {
            ProviderConfig { daily_limit: None, retry_after: 5 }
        }
        async fn call(&self, _: &ProviderRequest, c: &ApiCredential) -> Result<ProviderResponse, ProviderError> {
            match c.api_key.as_str() {
                "bad" => Err(ProviderError::RequestUnauthorized { provider: "t".into(), body: "invalid key".into() }),
                "nov" => Err(ProviderError::KeyRejected { provider: "t".into(), body: "voice_not_found".into() }),
                k => Ok(ProviderResponse::Text(k.to_string())),
            }
        }
        fn is_auth_error(&self, _: u16, _: &str) -> bool { false }
        fn is_quota_error(&self, _: u16, _: &str) -> bool { false }
    }

    #[tokio::test]
    async fn rotates_past_bad_keys_and_stops_picking_them() {
        let manager = ProviderManager::new();
        manager.register_with_keys(Arc::new(PicksGoodKey), 10, "VIDEO_STUDIO_TEST_UNSET").await;
        for key in ["bad", "nov", "good"] {
            manager.add_key(&Provider::ElevenLabs, &PicksGoodKey.config(), ApiCredential { api_key: key.into(), account_id: None }).await;
        }

        // Whatever key acquire() starts with, the call ends on "good".
        for _ in 0..4 {
            let guard = manager.acquire(&Provider::ElevenLabs).await.unwrap();
            let answer = guard.call(req()).await.unwrap().into_text().unwrap();
            assert_eq!(answer, "good");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        // Both bad keys are now blocked, so only "good" is handed out.
        for _ in 0..3 {
            let guard = manager.acquire(&Provider::ElevenLabs).await.unwrap();
            assert_eq!(guard.credential.api_key, "good");
        }
    }

    /// Answers `Unavailable` for the first `fail_first` calls, then succeeds.
    struct Flaky {
        fail_first: u32,
        calls: std::sync::atomic::AtomicU32,
    }

    #[async_trait::async_trait]
    impl ProviderClient for Flaky {
        fn provider(&self) -> Provider { Provider::CFWorker }
        fn config(&self) -> ProviderConfig {
            ProviderConfig { daily_limit: None, retry_after: 5 }
        }
        async fn call(&self, _: &ProviderRequest, c: &ApiCredential) -> Result<ProviderResponse, ProviderError> {
            let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if n < self.fail_first {
                Err(ProviderError::Unavailable { provider: "t".into(), body: "high demand".into() })
            } else {
                Ok(ProviderResponse::Text(c.api_key.clone()))
            }
        }
        fn is_auth_error(&self, _: u16, _: &str) -> bool { false }
        fn is_quota_error(&self, _: u16, _: &str) -> bool { false }
    }

    async fn flaky_manager(fail_first: u32) -> (ProviderManager, Arc<Flaky>) {
        let client = Arc::new(Flaky { fail_first, calls: Default::default() });
        let manager = ProviderManager::new();
        manager.register_with_keys(client.clone(), 10, "VIDEO_STUDIO_TEST_UNSET").await;
        manager.add_key(&Provider::CFWorker, &client.config(), ApiCredential { api_key: "k".into(), account_id: None }).await;
        (manager, client)
    }

    #[tokio::test]
    async fn overload_is_retried_in_place() {
        let (manager, client) = flaky_manager(2).await;
        let guard = manager.acquire(&Provider::CFWorker).await.unwrap();
        assert_eq!(guard.call(req()).await.unwrap().into_text().unwrap(), "k");
        assert_eq!(client.calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn lasting_overload_returns_unavailable_after_retries() {
        let (manager, client) = flaky_manager(u32::MAX).await;
        let guard = manager.acquire(&Provider::CFWorker).await.unwrap();
        assert!(matches!(guard.call(req()).await, Err(ProviderError::Unavailable { .. })));
        assert_eq!(client.calls.load(std::sync::atomic::Ordering::SeqCst), 1 + TRANSIENT_RETRIES);
    }

    struct NeedsAccount;

    #[async_trait::async_trait]
    impl ProviderClient for NeedsAccount {
        fn provider(&self) -> Provider { Provider::CFWorker }
        fn config(&self) -> ProviderConfig {
            ProviderConfig { daily_limit: None, retry_after: 5 }
        }
        fn requires_account(&self) -> bool { true }
        async fn call(&self, _: &ProviderRequest, c: &ApiCredential) -> Result<ProviderResponse, ProviderError> {
            Ok(ProviderResponse::Text(c.api_key.clone()))
        }
        fn is_auth_error(&self, _: u16, _: &str) -> bool { false }
        fn is_quota_error(&self, _: u16, _: &str) -> bool { false }
    }

    #[tokio::test]
    async fn empty_and_incomplete_keys_are_skipped() {
        // Like a .env with KEY_2/ACCOUNT_2 left empty and KEY_3 without an account.
        std::env::set_var("VS_TEST_SKIP_KEY_1", "good");
        std::env::set_var("VS_TEST_SKIP_ACCOUNT_1", "acc");
        std::env::set_var("VS_TEST_SKIP_KEY_2", "");
        std::env::set_var("VS_TEST_SKIP_ACCOUNT_2", "");
        std::env::set_var("VS_TEST_SKIP_KEY_3", "no-account");

        let manager = ProviderManager::new();
        manager.register_with_keys(Arc::new(NeedsAccount), 10, "VS_TEST_SKIP").await;
        assert_eq!(manager.count_key(&Provider::CFWorker).await, 1);
        for _ in 0..3 {
            let guard = manager.acquire(&Provider::CFWorker).await.unwrap();
            assert_eq!(guard.credential.api_key, "good");
        }
    }

    #[tokio::test]
    async fn acquire_gives_up_when_all_keys_are_disabled() {
        let manager = ProviderManager::new();
        manager.register_with_keys(Arc::new(NeedsAccount), 10, "VS_TEST_UNSET").await;
        manager.add_key(&Provider::CFWorker, &NeedsAccount.config(), ApiCredential { api_key: "k".into(), account_id: Some("a".into()) }).await;
        manager.block_until_tomorrow(Provider::CFWorker, "k").await;

        let started = std::time::Instant::now();
        assert!(manager.acquire(&Provider::CFWorker).await.is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "must not wait for tomorrow");
    }

    #[tokio::test]
    async fn circuit_opens_after_repeated_failures() {
        let manager = ProviderManager::new();
        manager.register_with_keys(Arc::new(AlwaysFails), 10, "VIDEO_STUDIO_TEST_UNSET").await;
        manager.add_key(&Provider::Gemini, &AlwaysFails.config(), ApiCredential { api_key: "k".into(), account_id: None }).await;

        for _ in 0..5 {
            let guard = manager.acquire(&Provider::Gemini).await.expect("closed circuit hands out the key");
            assert!(guard.call(req()).await.is_err());
            // Let the guard's Drop (which spawns `release`) run.
            tokio::task::yield_now().await;
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }

        assert!(manager.acquire(&Provider::Gemini).await.is_none(), "circuit should be open after 5 failures");
    }

    fn vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn pairs(creds: Vec<ApiCredential>) -> Vec<(String, Option<String>)> {
        creds.into_iter().map(|c| (c.api_key, c.account_id)).collect()
    }

    #[test]
    fn credentials_single_unsuffixed_key() {
        let got = credentials_from_vars("P", &vars(&[("P_KEY", "a")]), false);
        assert_eq!(pairs(got), vec![("a".to_string(), None)]);
    }

    #[test]
    fn credentials_unsuffixed_then_numbered_with_gaps() {
        let got = credentials_from_vars(
            "P",
            &vars(&[("P_KEY", "a"), ("P_KEY_10", "d"), ("P_KEY_2", "c"), ("P_KEY_1", "b")]),
            false,
        );
        let keys: Vec<String> = got.into_iter().map(|c| c.api_key).collect();
        assert_eq!(keys, ["a", "b", "c", "d"]);

        let got = credentials_from_vars("P", &vars(&[("P_KEY_3", "x")]), false);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].api_key, "x");
    }

    #[test]
    fn credentials_skip_empty_duplicate_and_unpaired() {
        let got = credentials_from_vars(
            "P",
            &vars(&[
                ("P_KEY", "a"), ("P_ACCOUNT", "x"),
                ("P_KEY_1", "a"), ("P_ACCOUNT_1", "x"),
                ("P_KEY_2", ""),
                ("P_KEY_3", "b"),
                ("P_KEY_4", "c"), ("P_ACCOUNT_4", "y"),
            ]),
            true,
        );
        assert_eq!(
            pairs(got),
            vec![("a".to_string(), Some("x".to_string())), ("c".to_string(), Some("y".to_string()))]
        );
    }

    #[test]
    fn credentials_ignore_other_names() {
        let got = credentials_from_vars(
            "P",
            &vars(&[("P_KEYS", "a"), ("P_KEY_X", "b"), ("P_KEY_", "c"), ("OTHER_KEY", "d")]),
            false,
        );
        assert!(got.is_empty());
    }

    #[test]
    fn env_example_lists_one_key_per_provider() {
        let text = include_str!("../.env.example");
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        for name in ["GEMINI_KEY=", "ELEVEN_LABS_KEY=", "CF_WORKER_KEY=", "CF_WORKER_ACCOUNT="] {
            assert!(lines.contains(&name), "{name} missing from .env.example");
        }
        for line in lines.iter().filter(|l| !l.starts_with('#')) {
            let name = line.split('=').next().unwrap_or("");
            let numbered = ["_KEY_", "_ACCOUNT_"].iter().any(|m| {
                name.rsplit_once(m).is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            });
            assert!(!numbered, "numbered key in .env.example: {name}");
        }
    }

    fn cfg() -> ProviderConfig {
        ProviderConfig { daily_limit: None, retry_after: 5 }
    }

    fn key(k: &str) -> ApiCredential {
        ApiCredential { api_key: k.into(), account_id: None }
    }

    #[tokio::test]
    async fn blocking_is_by_key_index() {
        let manager = ProviderManager::new();
        manager.register_with_keys(Arc::new(AlwaysFails), 10, "VIDEO_STUDIO_TEST_UNSET").await;
        manager.add_key(&Provider::Gemini, &cfg(), key("k")).await;
        manager.add_key(&Provider::Gemini, &cfg(), key("k")).await;

        manager.block_key_index(&Provider::Gemini, 0, 3600).await;

        for _ in 0..3 {
            let guard = manager.acquire(&Provider::Gemini).await.expect("second entry is still usable");
            assert_eq!(guard.key_index, 1);
        }
    }

    /// Records how many calls run at the same time.
    struct Counting {
        in_flight: std::sync::atomic::AtomicU32,
        max: std::sync::atomic::AtomicU32,
    }

    #[async_trait::async_trait]
    impl ProviderClient for Counting {
        fn provider(&self) -> Provider { Provider::ElevenLabs }
        fn config(&self) -> ProviderConfig { cfg() }
        async fn call(&self, _: &ProviderRequest, c: &ApiCredential) -> Result<ProviderResponse, ProviderError> {
            use std::sync::atomic::Ordering::SeqCst;
            let now = self.in_flight.fetch_add(1, SeqCst) + 1;
            self.max.fetch_max(now, SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            self.in_flight.fetch_sub(1, SeqCst);
            Ok(ProviderResponse::Text(c.api_key.clone()))
        }
        fn is_auth_error(&self, _: u16, _: &str) -> bool { false }
        fn is_quota_error(&self, _: u16, _: &str) -> bool { false }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn provider_concurrency_limit_holds() {
        let client = Arc::new(Counting { in_flight: Default::default(), max: Default::default() });
        let manager = ProviderManager::new();
        manager.register_with_keys(client.clone(), 2, "VIDEO_STUDIO_TEST_UNSET").await;
        manager.add_key(&Provider::ElevenLabs, &cfg(), key("k")).await;

        let mut tasks = Vec::new();
        for _ in 0..50 {
            let manager = manager.clone();
            tasks.push(tokio::spawn(async move {
                let guard = manager.acquire(&Provider::ElevenLabs).await.expect("slot");
                guard.call(req()).await.is_ok()
            }));
        }
        for task in tasks {
            assert!(task.await.unwrap());
        }
        let max = client.max.load(std::sync::atomic::Ordering::SeqCst);
        assert!(max <= 2, "{max} calls ran at once");
        assert!(max >= 1);
    }

    #[tokio::test]
    async fn dropped_guard_frees_slot_at_once() {
        let manager = ProviderManager::new();
        manager.register_with_keys(Arc::new(AlwaysFails), 1, "VIDEO_STUDIO_TEST_UNSET").await;
        manager.add_key(&Provider::Gemini, &cfg(), key("k")).await;

        let guard = manager.acquire(&Provider::Gemini).await.unwrap();
        drop(guard);
        let second = tokio::time::timeout(
            std::time::Duration::from_millis(100),
            manager.acquire(&Provider::Gemini),
        )
        .await;
        assert!(matches!(second, Ok(Some(_))), "slot was not free right after the drop");
    }

    /// Always answers HTTP 400 (a bad request, not a provider outage).
    struct RejectsRequests;

    #[async_trait::async_trait]
    impl ProviderClient for RejectsRequests {
        fn provider(&self) -> Provider { Provider::Gemini }
        fn config(&self) -> ProviderConfig { cfg() }
        async fn call(&self, _: &ProviderRequest, _: &ApiCredential) -> Result<ProviderResponse, ProviderError> {
            Err(ProviderError::Http { provider: "t".into(), status: 400, body: "bad prompt".into() })
        }
        fn is_auth_error(&self, _: u16, _: &str) -> bool { false }
        fn is_quota_error(&self, _: u16, _: &str) -> bool { false }
    }

    #[tokio::test]
    async fn request_errors_do_not_open_circuit() {
        let manager = ProviderManager::new();
        manager.register_with_keys(Arc::new(RejectsRequests), 10, "VIDEO_STUDIO_TEST_UNSET").await;
        manager.add_key(&Provider::Gemini, &cfg(), key("k")).await;

        for _ in 0..6 {
            let guard = manager.acquire(&Provider::Gemini).await.expect("circuit stays closed");
            assert!(guard.call(req()).await.is_err());
            tokio::task::yield_now().await;
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(manager.acquire(&Provider::Gemini).await.is_some());
    }

    #[test]
    fn success_answers_are_never_errors() {
        use crate::providers::cf_worker::CFWorkerClient;
        use crate::providers::eleven_labs::ElevenLabsClient;
        use crate::providers::gemini::GeminiClient;

        let ok = reqwest::StatusCode::OK;
        for body in ["quota", "overloaded", "high demand", "UNAVAILABLE", "rate limit", "RESOURCE_EXHAUSTED", "quota_exceeded"] {
            let text = format!("a script that talks about {body} and more");
            assert!(GeminiClient.ensure_success(ok, &text).is_ok(), "gemini: {body}");
            assert!(CFWorkerClient.ensure_success(ok, &text).is_ok(), "cf: {body}");
            assert!(ElevenLabsClient.ensure_success(ok, &text).is_ok(), "eleven: {body}");
        }
    }
}
