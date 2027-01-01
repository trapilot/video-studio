# PRD: single keys in `.env.example`, and fix the holes in the pipeline

Issue: VS-1. Risk tier: **T1-C**. One pull request, organized in commits (see "Commit plan").

## Goal and background

The user asked for two things:

1. `.env.example` should show one key per provider (`GEMINI_KEY=`, not `GEMINI_KEY_1=`, `GEMINI_KEY_2=`). The code keeps supporting several keys per provider.
2. Refactor the source code: "there are still many holes".

An audit of `main` (b3418cf) found the holes below. Each has its root cause with `file:line` on `main`. This PRD fixes all of them. It is not a rewrite: module layout, payloads, prompts, profiles and the Renderer stay.

| ID | Hole | Evidence | Consequence |
|---|---|---|---|
| H1 | Keys are only read as `{P}_KEY_1`, `{P}_KEY_2`, ... and loading stops at the first missing number. | `src/provider.rs:657-663` | `GEMINI_KEY=...` is ignored; `GEMINI_KEY_2` without `GEMINI_KEY_1` is ignored; the provider is silently disabled. |
| H2 | `read_json` calls `ensure_success` on **successful** responses, and the classifiers look for words in the body. | `src/provider.rs:230-234`, `src/providers/gemini.rs` `is_quota_error` (`"quota"`), `is_transient_error` (`"overloaded"`, `"high demand"`, `"UNAVAILABLE"`), `src/providers/cf_worker.rs` `is_quota_error` (`"quota"`) | A 200 answer whose generated script contains "quota" or "overloaded" is treated as a quota error or an outage; a Cloudflare base64 image containing `quota` (about 1 in 1000 images) is rejected and the key is blocked. |
| H3 | No HTTP timeouts: every call uses `reqwest::Client::new()`. | `src/providers/gemini.rs` `script`, `src/providers/cf_worker.rs` `image`, `src/providers/eleven_labs.rs` `audio`, `src/uploaders/youtube.rs:117`, `src/oauth.rs:178,301` | A stalled connection never returns. The Builder pool has one slot (`src/studio.rs:62`), so the whole pipeline stops until restart. |
| H4 | A provider slot is freed by `tokio::spawn` inside `Drop`, and `acquire` busy-polls every 500 ms for a free slot. | `src/provider.rs:386-391`, `src/provider.rs:715-724` | The slot is still taken for a while after the guard is dropped; dropping a guard outside a runtime panics; waiting agents spin. |
| H5 | Keys are found by their secret string (`find(|k| k.credential.api_key == api_key)`). | `src/provider.rs:513,532,566` | Two entries with the same key (for example `GEMINI_KEY` and `GEMINI_KEY_1` set to the same value after this change) are blocked and counted as one. |
| H6 | Head-of-line blocking: `claim_job` takes the oldest pending job of **any** agent; when that agent's pool is full the job is released and the same job is claimed again one second later. | `src/db.rs:191-205`, `src/studio.rs:118-121` | While the single Builder slot is busy, an older pending Builder job is claimed and released every second and newer Writer, Renderer or Publisher jobs of other productions never start. |
| H7 | `handoff_job` inserts the next job and completes the current one in two separate statements, without checking the current job is still `processing`. | `src/db.rs:352-374` | A crash or database error between the two leaves the current job `processing`; startup recovery runs it again and creates a second next-stage job. The production then runs twice, up to a second public upload. |
| H8 | Work after the handoff can fail the already completed job, and `retry_job` / `fail_job` update a job whatever its status. | `src/agents/planner.rs:117-125` (`save_topic` after handoff), `src/agents/publisher.rs:78-86` (second `complete_job` after handoff), `src/db.rs:249-296` | If `save_topic` or the second `complete_job` fails, `AgentPool` calls `retry_job` on a completed job, which puts it back to `pending`: a second Writer job, or a second upload. |
| H9 | Uploads are not idempotent. | `src/agents/publisher.rs:35-86`, `src/uploader.rs:82-109` | A Publisher retry after YouTube stored the video (crash, database error, lost connection after the upload) publishes the same video again. |
| H10 | The YouTube answer is not read: the video id is lost. | `src/uploaders/youtube.rs:124-133` | Nothing records which video was published. |
| H11 | OAuth: no `state` check, the callback server never stops, `warp::serve(..).run` panics when port 8080 is busy, the login starts with an empty client id, `client_id` is not URL-encoded, and two `.unwrap()` on database results. | `src/oauth.rs:64-79`, `src/oauth.rs:121-158`, `src/oauth.rs:251`, `src/oauth.rs:367` | Any local page can deliver a forged code to the callback; the server stays on :8080 forever; a busy port kills the OAuth task with a panic; missing config gives a useless Google URL. |
| H12 | The Planner parses the LLM answer strictly. | `src/agents/planner.rs:108-110`, `Brief` in `src/entities/storyboard.rs` has no `#[serde(default)]` | An answer in a ```` ```json ```` fence, or without an empty list field, fails to decode: a paid call is wasted and the job retried. |
| H13 | The Builder does not stop its other shot tasks when one fails, and Piper writes its output in place. | `src/agents/builder.rs:104-176` (`tokio::spawn` per shot, awaited in order, never aborted), `src/agents/builder.rs:437-463` | After the first error the job is retried while the old tasks keep calling paid APIs and writing the same files. A killed Piper leaves a truncated segment. Every retry synthesizes all segments again, also the ones that succeeded. |
| H14 | Dead and duplicated code. | `PlannerAgent::execute` = `WriterAgent::execute`; `ProviderConfig::{reset_daily, reset_monthly, reset_time}` never read; `ProviderManager::next_key` duplicates the key loop of `acquire`; `DbManager::revert_job` unused; `ProducerAgent` prints "Running production..." | Two copies to keep in sync; misleading fields. |
| H15 | The crate does not build without a system OpenSSL: `reqwest` default features pull `native-tls`. | `Cargo.toml:9`, `cargo tree -i openssl-sys` -> `native-tls` -> `reqwest` | `cargo check` fails on this machine ("Could not find directory of OpenSSL installation"). |
| H16 | The circuit breaker counts request errors (HTTP 4xx, a blocked prompt) as provider failures. | `src/provider.rs:788-791` | Five rejected prompts disable Gemini for every agent for 60 s. |

## Scope

- H1 to H16 as designed below.
- `.env.example` and the docs (`README.md`, `AGENTS.md`, `CLAUDE.md`).

## Non-goals

- No change to prompts, profiles, character data, the Renderer, `Motion`, `Transition`, timing, pool sizes, provider concurrency, the scheduler policy or `productions_per_day`.
- No payload change that needs `APP_VERSION` to move (it stays `1`).
- No TikTok registration. `src/uploaders/tiktok.rs` only follows the new `Uploader` signature.
- No upgrade of `reqwest`, `warp` or `sqlx` versions.
- Do not edit older PRDs or applied migrations.

## Design

### 1. Keys (H1, H5) — `src/provider.rs`

New pure function, unit-testable without touching the process environment:

```rust
/// Credentials for `prefix`, in this order: `{P}_KEY` (+ `{P}_ACCOUNT`), then
/// `{P}_KEY_<n>` (+ `{P}_ACCOUNT_<n>`) by ascending number. Gaps are allowed.
pub fn credentials_from_vars(
    prefix: &str,
    vars: &HashMap<String, String>,
    requires_account: bool,
) -> Vec<ApiCredential>
```

Rules:

- A variable is a key only if its name is exactly `{P}_KEY` or `{P}_KEY_<digits>` (`<digits>` parsed as `u32`, sorted numerically: `_2` before `_10`). Anything else (`GEMINI_KEYS`, `GEMINI_KEY_X`, `GEMINI_FALLBACK_MODEL`) is ignored.
- Values are trimmed. An empty key is skipped with `⚠️  [{provider}] {NAME} is empty, skipped`.
- The account of `{P}_KEY` is `{P}_ACCOUNT`; the account of `{P}_KEY_<n>` is `{P}_ACCOUNT_<n>`. A numbered key never borrows the unsuffixed account. Empty account = missing. With `requires_account` a key without account is skipped with the existing `🔴 ... key skipped` message.
- A credential equal to one already accepted (same key and same account) is skipped with `⚠️  [{provider}] {NAME} repeats an earlier key, skipped`.
- Never print a key or account value.

`load_keys_from_env` becomes: `credentials_from_vars(prefix, &std::env::vars().collect(), requires_account)`, `add_key` for each, then print `🔑 [{provider}] {n} key(s) loaded`, or the existing "disabled" warning reworded to `no usable keys ({P}_KEY or {P}_KEY_1, ...)`.

Keys are identified by their index in the key list from now on (see section 2), never by their value.

### 2. Provider manager (H4, H5, H16) — `src/provider.rs`

Replace the runtime structure:

```rust
pub struct ProviderManager {
    inner: Arc<RwLock<HashMap<Provider, Arc<ProviderRuntime>>>>,
}

struct ProviderRuntime {
    client: Arc<dyn ProviderClient>,
    config: ProviderConfig,
    /// One permit per concurrent call (the `concurrency` of `register_with_keys`).
    slots: Arc<tokio::sync::Semaphore>,
    keys: tokio::sync::Mutex<KeyRing>,
}

struct KeyRing {
    next_index: usize,
    keys: Vec<ApiKeyState>,
    circuit: CircuitBreaker,
}

pub struct ProviderGuard {
    provider: Provider,
    key_index: usize,
    credential: ApiCredential,
    runtime: Arc<ProviderRuntime>,
    _slot: tokio::sync::OwnedSemaphorePermit,
}
```

- Delete `impl Drop for ProviderGuard`, `ProviderState::{running, maximum}`, `release`, `next_key`.
- `KeyRing::pick(&mut self, now: u64, skip: &[usize]) -> Option<usize>`: the one key-selection loop (round-robin from `next_index`, day reset, `blocked_until`, `daily_limit`, skip indices already tried). It increments `daily_used` of the chosen key. `acquire` and the rotation in `call` both use it.
- `acquire(&self, provider) -> Option<ProviderGuard>`, in a loop:
  1. Look up the runtime (`None` if unregistered).
  2. `runtime.slots.clone().acquire_owned().await` (no polling).
  3. Lock `keys`. Circuit open and opened less than 60 s ago -> return `None`. Open and older -> close it.
  4. No keys -> `None`. `pick(now, &[])` gives an index -> return the guard. Keep the existing log line (`acquired key #{index+1} | used today: ...`), with `running` computed as `concurrency - slots.available_permits()`.
  5. No usable key: compute `soonest` as today; if more than `MAX_ACQUIRE_WAIT_SECS` away -> `None`. Otherwise drop the lock **and the permit**, sleep 1 s, loop.
- `ProviderGuard::call(self, req)`: same behaviour as today (transient retries in place, rotate on `RequestExceeded`, `RequestUnauthorized`, `KeyRejected`), but blocks keys by `key_index`, rotates with `pick(now, &tried)`, and records a circuit failure only for `ClientResponse`, `Unavailable` (after the in-place retries), `InvalidResponse` and `UnexpectedResponse`. `Http`, `NotSupported` and `ClientUnauthorized` are returned without touching the circuit (H16). The slot is freed when `self` (and so `_slot`) is dropped at the end of `call`.
- Keep `register_with_keys(client, concurrency, env_prefix)`, `add_key`, and a `#[cfg(test)]` or private `count_key`. `add_key` and the blocking helpers work by index.
- Rename `now_day` to `now_secs`. Remove `ProviderConfig::{reset_daily, reset_monthly, reset_time}` and update the three clients and the test configs.

### 3. HTTP (H2, H3) — `src/helper.rs`, `src/provider.rs`, clients

- `ensure_success`: first line `if status.is_success() { return Ok(()); }`. Classifiers then only ever see error answers.
- `src/helper.rs`:

```rust
pub const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Whole-request limit for provider calls (LLM, image, speech).
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(180);

/// Shared client with timeouts (`OnceLock`), reused by every HTTP call.
pub fn http_client() -> &'static reqwest::Client
/// Client builder used by `http_client`, exposed for tests.
pub fn build_http_client(timeout: Duration) -> reqwest::Client
```

  `build_http_client` sets `connect_timeout(HTTP_CONNECT_TIMEOUT)` and `timeout(timeout)`; on a build error it falls back to `reqwest::Client::new()` (never panic).
- Replace every `reqwest::Client::new()` in `src/` with `helper::http_client()`. The YouTube upload request sets `.timeout(YOUTUBE_UPLOAD_TIMEOUT)` = 900 s on its `RequestBuilder`; the two OAuth token requests set 30 s.
- ElevenLabs: URL-encode `voice_id` in the path (`urlencoding::encode`).

### 4. Build (H15) — `Cargo.toml`

```toml
reqwest = { version = "0.11", default-features = false, features = ["json", "multipart", "rustls-tls"] }
```

`cargo tree -i openssl-sys` must then report no match. `Cargo.lock` is updated by cargo.

### 5. Queue (H6, H7, H8) — `src/db.rs`, `src/agent.rs`, `src/studio.rs`

- `claim_job(&self, agents: &[AgentType]) -> Result<Option<Job>, sqlx::Error>`: adds `AND agent = ANY($6)` (bind `Vec<String>` of the lowercase names). An empty slice returns `Ok(None)` without a query.
- `AgentPool::has_capacity(&self) -> bool` = `available_permits() > 0`.
- `Studio::dispatch`: each loop builds the list of agent types in `registry` whose pool has capacity. Empty -> sleep 1 s, continue. Otherwise `claim_job(&free)`. Keep `release_job` when `try_spawn` still returns `false`. Only the dispatch loop spawns, so capacity can only grow between the check and the spawn. Jobs of agents not in `registry` are never claimed, so delete the "unknown agent" branch.
- `handoff_job(&self, job, next, payload) -> Result<(), String>` (signature unchanged), in **one transaction**:
  1. `UPDATE jobs SET status='completed', result=$payload, updated_at=$now WHERE id=$id AND status='processing'`.
  2. 0 rows -> rollback, return `Err("job {id} is no longer processing, handoff skipped")`.
  3. If `next != job.agent`: insert the next job (same columns as `create_job`; move the insert into a private fn taking `impl sqlx::PgExecutor`).
  4. Commit.
- `complete_production(&self, job, result) -> Result<(), String>`: one transaction, completes the job with the same `status='processing'` guard (0 rows -> rollback + `Err`) and sets the production `completed`. The Cleaner uses it instead of `complete_job` + `set_production_status`.
- `retry_job` and `fail_job`: add `AND status = 'processing'` to the job update. `fail_job` runs in a transaction and marks the production failed only if the job row was updated. Both keep their signatures and return `Ok(())` when nothing was updated; in that case the db method prints one line, `⚠️  job {id} already finished, retry ignored` (or `fail ignored`).
- Delete `revert_job` and `complete_job` if no caller remains (the Cleaner and Publisher stop using it). Keep `set_production_status` (used by `fail_job`).
- Planner: call `save_topic` **before** `handoff_job`. Publisher: remove the second `complete_job` after `handoff_job`. In every agent `handoff_job` (or `complete_production`) is the last fallible step.

### 6. Upload ledger (H9, H10) — new migration, `src/db.rs`, `src/uploader.rs`, uploaders, Publisher

Delivery is **at most once**: when we cannot know whether YouTube stored the video, we never upload again automatically.

`migrations/0002_uploads.sql` (LF):

```sql
CREATE TABLE IF NOT EXISTS uploads (
    production_id TEXT NOT NULL,
    channel TEXT NOT NULL,
    status TEXT NOT NULL,
    external_id TEXT,
    error TEXT,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (production_id, channel)
);
```

`status` is `started` or `uploaded`.

`src/db.rs`:

```rust
pub enum UploadClaim {
    /// No earlier attempt: this caller owns the upload.
    Fresh,
    /// Already published; the id if the channel returned one.
    Uploaded(Option<String>),
    /// An earlier attempt may have published the video.
    Unknown,
}
pub async fn begin_upload(&self, production_id: &str, channel: &str) -> Result<UploadClaim, sqlx::Error>
pub async fn finish_upload(&self, production_id: &str, channel: &str, external_id: Option<&str>) -> Result<(), sqlx::Error>
/// Only for attempts that certainly did not publish: deletes a `started` row.
pub async fn abandon_upload(&self, production_id: &str, channel: &str) -> Result<(), sqlx::Error>
/// Keeps the `started` row and stores why the outcome is unknown.
pub async fn mark_upload_unknown(&self, production_id: &str, channel: &str, error: &str) -> Result<(), sqlx::Error>
```

`begin_upload`: `INSERT ... VALUES ($1, $2, 'started', ...) ON CONFLICT (production_id, channel) DO NOTHING`; 1 row -> `Fresh`; else read the row: `uploaded` -> `Uploaded(external_id)`, `started` -> `Unknown`. The primary key makes concurrent callers safe.

`src/uploader.rs`:

```rust
pub enum UploadError {
    /// The channel certainly did not store the video (nothing sent, or an HTTP error answer). Safe to retry.
    Rejected(String),
    /// The video may have been stored (timeout or connection lost after sending). Never retried automatically.
    Uncertain(String),
}

#[async_trait]
pub trait Uploader: Send + Sync {
    fn channel(&self) -> Channel;
    /// Ok = published, with the channel's id for the video if it returned one.
    async fn upload(&self, db: &Arc<DbManager>, video_path: &str, title: &str, config: ChannelConfig)
        -> Result<Option<String>, UploadError>;
}
```

`UploaderManager::upload_all(db, production_id, path, title, configs) -> Vec<(Channel, Result<(), String>)>` (new `production_id` argument). Per registered channel:

| `begin_upload` | Action | Result |
|---|---|---|
| `Fresh` | call `upload` | `Ok(id)` -> `finish_upload`, log `📤 [Publisher] {channel}: published {id}` -> `Ok`. `Err(Rejected(e))` -> `abandon_upload` -> `Err(e)`. `Err(Uncertain(e))` -> `mark_upload_unknown` -> `Err` with the text below. |
| `Uploaded(id)` | no call | log `already published`, `Ok` |
| `Unknown` | no call | `Err("{channel}: an earlier upload of production {id} may have been published; check the channel, then delete its row in uploads to upload again")` |
| database error | no call | `Err` |

A failing `finish_upload` after a successful upload returns `Err` but leaves the `started` row, so a retry lands in `Unknown`, never in a second upload.

YouTube (`src/uploaders/youtube.rs`):

- Token errors, file read errors and an empty file -> `Rejected`.
- `send()` error: `e.is_connect()` -> `Rejected`, otherwise -> `Uncertain`. Use `e.without_url()` in messages.
- Pure fn `read_upload_answer(status: u16, body: &str) -> Result<Option<String>, UploadError>`: 2xx -> `Ok(parse id)` (`body["id"]` string, `None` if missing or not JSON); other status -> `Rejected("upload failed: {status}, body: {body}")`. An error while reading the body of a 2xx answer -> `Ok(None)`.
- Log `https://youtube.com/shorts/{id}` on success.

TikTok: same signature; all its errors are `Rejected`, success `Ok(None)`.

Publisher passes `job.production_id` to `upload_all`; the report and the rest are unchanged.

### 7. LLM parsing (H12, H14) — `src/helper.rs`, `src/entities/storyboard.rs`, new `src/agents/llm.rs`

- `helper::extract_json(text: &str) -> &str`: trim; if it starts with ```` ``` ````, drop the first line and a trailing ```` ``` ````; if the result does not start with `{`, take the slice from the first `{` to the last `}` (both included); if there is none, return the trimmed text (the JSON parser then reports the error).
- `Brief`: add `#[serde(default)]` on the struct. Old payloads keep decoding.
- `Brief::from_llm_json(text) -> Result<Brief, String>` = `serde_json::from_str(extract_json(text))`, error prefixed `Brief is not valid JSON: `. The Planner uses it (error -> `AgentError::Decode`).
- `Storyboard::from_llm_json` parses `extract_json(text)`.
- `src/agents/llm.rs`: `pub async fn generate_json(state: &Arc<AppState>, system: &str, prompt: &str) -> Result<String, String>` holding the body now duplicated in Planner and Writer (Gemini, JSON mode, no temperature or token override). Message when no key: `gemini unavailable: no usable GEMINI_KEY (or all keys are blocked)`. Delete both `execute` methods.

### 8. Builder (H13) — `src/agents/builder.rs`

- Run the shot tasks in a `tokio::task::JoinSet`. New helper:

```rust
/// Wait for every task; on the first error (or panic) return it at once.
/// The remaining tasks are aborted when the set is dropped.
async fn join_all_or_abort<T: 'static>(set: JoinSet<Result<T, String>>) -> Result<Vec<T>, String>
```

  The results are sorted by `shot_id` afterwards, as now.
- Segments: `fn missing_segments(root: &str, count: usize) -> Vec<usize>` returns the indices whose `audio.part_{i}.wav` does not exist. Only those are synthesized; existing ones are reused. The payload of a job never changes, so index `i` is always the same line.
- Piper writes to `helper::part_path(segment)` and the file is moved into place with `helper::commit_part` after a successful exit. Set `kill_on_drop(true)` on the Piper child.
- The WAV concatenation (hound, blocking I/O) runs in `tokio::task::spawn_blocking`.
- Remove the dead silent-audio branch (shots without dialogue are filtered out before, and `Storyboard::from_llm_json` already drops them). If `dialogues` is empty, return `Err("Shot has no dialogue")`.
- Update the key hints in error messages: `CF_WORKER_KEY/CF_WORKER_ACCOUNT`, `ELEVEN_LABS_KEY`.

### 9. OAuth (H11) — `src/oauth.rs`, `src/main.rs`

- `fn client_credentials() -> Result<(String, String), String>`: trimmed `YOUTUBE_CLIENT_ID` and `YOUTUBE_CLIENT_SECRET`, `Err("set YOUTUBE_CLIENT_ID and YOUTUBE_CLIENT_SECRET, or YOUTUBE_REFRESH_TOKEN")` if either is empty. Split into a pure `fn check_client_credentials(id: &str, secret: &str) -> Result<(String, String), String>` for tests.
- `start_oauth_server(db)`: calls `client_credentials()` first; on error logs `🔴 YouTube: {e}` and returns without starting anything.
- `pub fn authorize_url(client_id: &str, state: &str) -> String` built with `reqwest::Url::parse_with_params` (every parameter encoded): `client_id`, `redirect_uri` = `REDIRECT_URI` const `http://localhost:8080/auth/callback`, `response_type=code`, `scope=https://www.googleapis.com/auth/youtube.upload`, `access_type=offline`, `prompt=consent`, `state`.
- `state` = `uuid::Uuid::new_v4().simple().to_string()`, kept in memory and passed to the callback filter. `fn state_matches(params: &HashMap<String, String>, expected: &str) -> bool`. On mismatch the callback answers `Authorization failed: invalid state. Restart the studio to try again.`, logs it, and does not exchange the code.
- `async fn serve_callback(db, state, addr: SocketAddr) -> Result<(), String>`: `warp::serve(routes).try_bind_with_graceful_shutdown(addr, shutdown)`; a bind error returns `Err("cannot listen on {addr}: {e}")` (logged by the caller, never a panic). After a successful exchange the handler fires a `tokio::sync::oneshot` (or `Notify`) and the server stops; log `🔑 YouTube: authorized, callback server stopped`. Production code passes `127.0.0.1:8080`.
- Replace the two `.unwrap()` on `save_oauth_token` results with `.ok_or_else(|| "Store YouTube token error: no row returned".to_string())?`.

### 10. Cleanups (H14)

- `ProducerAgent` stays registered (the scheduler uses `Producer` as parent) but its log becomes `🎬 [Producer] nothing to do` and the unused `job` binding is `_job`.
- Remove commented-out code in the functions you touch.
- Fix the typos `reponse` in error texts you touch.

### 11. `.env.example` and docs

`.env.example` provider block becomes:

```dotenv
# Gemini model (default: gemini-3.8-flash)
GEMINI_MODEL=
# Optional: model to try when the main one is overloaded (503 high demand)
GEMINI_FALLBACK_MODEL=
GEMINI_KEY=

ELEVEN_LABS_KEY=

# API token with the Workers AI permission, and its account id
CF_WORKER_KEY=
CF_WORKER_ACCOUNT=

# More keys per provider are optional: add GEMINI_KEY_1, GEMINI_KEY_2, ...
# (CF_WORKER_KEY_n pairs with CF_WORKER_ACCOUNT_n).
```

Remove the three empty lines before `YOUTUBE_CLIENT_ID`. The rest of the file is unchanged. An existing `.env` with numbered keys keeps working (no migration for users).

Docs:

- `README.md`: the environment table (lines 208-210), the provider sections (174-175, 246-254, 267), the queue section (claim only for agents with a free slot, atomic handoff), a new subsection on the upload ledger (`uploads` table, at-most-once, how to allow a new upload by deleting the row), HTTP timeouts.
- `AGENTS.md`: provider table key names (236-238, 155), Tables (add `uploads`), Dispatch loop and Handoff text, Publisher process.
- `CLAUDE.md`: speech line (19), code map (`agents/llm.rs`, `helper::http_client`, `helper::extract_json`), state section (atomic handoff, finished jobs are not retried, upload ledger), provider wiring (keys and timeouts).

## Contracts and invariants

- Payloads: `Brief`, `Storyboard`, `Timeline`, `FinalCut`, `DistributionReport` keep their JSON shape. `Brief` only gains defaults. `APP_VERSION` stays `1`; queued jobs still decode.
- Stages hand off only through `handoff_job`, which is atomic and completes a job at most once.
- A job that is not `processing` is never retried, failed or handed off again.
- A production is published at most once per channel (`uploads` primary key).
- Provider concurrency never exceeds `register_with_keys(.., concurrency, ..)`; a slot is free as soon as the guard is dropped.
- Builder assets stay idempotent and written through `.part` files; the Builder/Renderer timing is untouched.
- Secrets: never log key or account values, the database URL, OAuth tokens or client secrets.
- `migrations/0001_schema.sql` is not edited.

## Edge cases and risks

- Both `GEMINI_KEY` and `GEMINI_KEY_1` set to the same value: loaded once.
- Only `GEMINI_KEY_3` set: loaded.
- `CF_WORKER_KEY` set without `CF_WORKER_ACCOUNT`: skipped with a message; provider disabled if nothing else.
- A production stuck in `Unknown` upload fails after its 3 attempts; the operator checks YouTube and deletes the `uploads` row, then requeues. Documented in README.
- Database created by older code: `0002` is applied at startup as a new migration (sqlx).
- `rustls` uses its own root store (webpki-roots). Google, Cloudflare and ElevenLabs endpoints use public CAs.
- `claim_job` with `ANY($6)` and `FOR UPDATE SKIP LOCKED` keeps the concurrent-claims guarantee.
- The OAuth callback stopping after success means a second browser login needs a restart, as today.

## Test matrix

Levels follow `vs-tdd`. Database tests: `#[ignore = "needs TEST_DATABASE_URL"]`, `postgres` in the name, `TestDb`. "Stress" = run 20 times with the loop in Verification.

| ID | Group | Given / When / Then | Test name | Level | Invariant |
|---|---|---|---|---|---|
| S1 | keys | only `P_KEY=a` / load / `[a]` | `credentials_single_unsuffixed_key` | unit | |
| S2 | keys | `P_KEY=a`, `P_KEY_10=d`, `P_KEY_2=c`, `P_KEY_1=b` / load / `[a, b, c, d]`; only `P_KEY_3=x` / `[x]` | `credentials_unsuffixed_then_numbered_with_gaps` | unit | |
| S3 | keys | requires account: `P_KEY=a`+`P_ACCOUNT=x`; `P_KEY_1=a`+`P_ACCOUNT_1=x`; `P_KEY_2=""`; `P_KEY_3=b` with no `P_ACCOUNT_3` but `P_ACCOUNT` set; `P_KEY_4=c`+`P_ACCOUNT_4=y` / load / `[(a,x), (c,y)]` | `credentials_skip_empty_duplicate_and_unpaired` | unit | |
| S4 | keys | `P_KEYS=a`, `P_KEY_X=b`, `P_KEY_=c`, `OTHER_KEY=d` / load for `P` / `[]` | `credentials_ignore_other_names` | unit | |
| S5 | keys | `.env.example` (`include_str!`) / scan lines / has `GEMINI_KEY=`, `ELEVEN_LABS_KEY=`, `CF_WORKER_KEY=`, `CF_WORKER_ACCOUNT=`; no uncommented line matches `^[A-Z_]+_(KEY|ACCOUNT)_[0-9]+=` | `env_example_lists_one_key_per_provider` | unit | |
| S6 | keys | keys `k` and `k` (same value) added, first blocked by index / acquire / the second entry is still handed out | `blocking_is_by_key_index` | unit | yes |
| S7 | slots | concurrency 2, fake client sleeping 10 ms and recording the in-flight maximum / 50 concurrent `acquire`+`call` / all succeed, maximum in flight ≤ 2 | `provider_concurrency_limit_holds` | stress | yes |
| S8 | slots | concurrency 1 / acquire, drop the guard, acquire again under a 100 ms timeout / second acquire succeeds | `dropped_guard_frees_slot_at_once` | unit | yes |
| S9 | slots | existing `rotates_past_bad_keys_and_stops_picking_them`, `overload_is_retried_in_place`, `lasting_overload_returns_unavailable_after_retries`, `empty_and_incomplete_keys_are_skipped`, `acquire_gives_up_when_all_keys_are_disabled` / unchanged assertions / pass | existing names | unit | |
| S10 | circuit | fake returning `ClientResponse` 5 times / acquire / `None` (update `AlwaysFails` of `circuit_opens_after_repeated_failures` to return `ClientResponse`; assertions unchanged) | `circuit_opens_after_repeated_failures` | unit | |
| S11 | circuit | fake returning `Http { status: 400 }` 6 times / acquire / `Some` | `request_errors_do_not_open_circuit` | unit | |
| S12 | http | status 200 with a body containing `quota`, `overloaded`, `high demand`, `UNAVAILABLE`, `rate limit` / `ensure_success` of Gemini, CFWorker, ElevenLabs / `Ok` | `success_answers_are_never_errors` | unit | |
| S13 | http | local `TcpListener` that accepts and never answers / `build_http_client(200 ms)` GET / error with `is_timeout()` in under 2 s | `http_client_times_out_on_silent_server` | unit | |
| S14 | queue | claimed job / `handoff_job` to the next agent / one next job, current `completed`; second `handoff_job` of the same job -> `Err`, still one next job | `postgres_handoff_completes_once` | integration | yes |
| S15 | queue | trigger in the test schema raising on insert of a `renderer` job / Builder job `handoff_job` to Renderer / `Err`, Builder job still `processing`, no Renderer job | `postgres_handoff_is_atomic` | integration | yes |
| S16 | queue | completed job / `retry_job` and `fail_job` / status `completed`, `retry_count` unchanged, production still `running` | `postgres_finished_jobs_are_not_retried_or_failed` | integration | yes |
| S17 | queue | older pending Builder job and newer Writer job / `claim_job(&[Writer])` / Writer job; `claim_job(&[])` -> `None`; Builder job still `pending` | `postgres_claim_only_agents_with_capacity` | integration | yes |
| S18 | queue | existing concurrent claims test, updated to pass every agent / 30 concurrent claims of 20 jobs / each claimed once | `postgres_concurrent_claims_are_distinct` | stress | yes |
| S19 | queue | claimed Cleaner job / `complete_production` / job and production `completed`; second call `Err` | `postgres_complete_production_once` | integration | |
| S20 | uploads | fake uploader returning `Ok(Some("v1"))` / `upload_all` twice / 1 call, both `Ok`, row `uploaded` with `v1` | `postgres_published_video_is_not_uploaded_again` | integration | yes |
| S21 | uploads | fake returning `Rejected` then `Ok` / `upload_all` twice / first `Err` and no row, second `Ok`, 2 calls | `postgres_rejected_upload_can_be_retried` | integration | |
| S22 | uploads | fake returning `Uncertain` / `upload_all` twice / both `Err`, second mentions "may have been published", 1 call | `postgres_uncertain_upload_is_never_repeated` | integration | yes |
| S23 | uploads | fake sleeping 20 ms then `Ok` / 10 concurrent `upload_all` for one production / exactly 1 call | `postgres_concurrent_publishers_upload_once` | stress | yes |
| S24 | uploads | `read_upload_answer(200, {"id":"abc"})` -> `Ok(Some("abc"))`; `(200, "x")` -> `Ok(None)`; `(403, ..)` -> `Rejected` | `youtube_answer_is_classified` | unit | |
| S25 | llm | fenced JSON, JSON after prose, `{"topic":"X"}` only / `Brief::from_llm_json` / topic `X`, empty lists; `"nope"` -> `Err` | `brief_parses_fenced_and_partial_json` | unit | |
| S26 | llm | full `Brief` JSON as queued today / `serde_json::from_str::<Brief>` / same values | `queued_brief_payload_still_decodes` | unit | yes |
| S27 | llm | storyboard JSON in a ```` ```json ```` fence / `Storyboard::from_llm_json` / parses as the unfenced one | `storyboard_accepts_fenced_json` | unit | |
| S28 | builder | set with one task failing at once and one sleeping 5 s then setting a flag / `join_all_or_abort` / `Err` in under 1 s; 200 ms later the flag is unset | `shot_tasks_abort_on_first_error` | unit | yes |
| S29 | builder | temp dir with `audio.part_0.wav` and `audio.part_2.wav` / `missing_segments(dir, 4)` / `[1, 3]` | `existing_segments_are_reused` | unit | |
| S30 | oauth | `authorize_url("id &x", "s1")` parsed with `Url` / `client_id` = `id &x`, `state` = `s1`, `redirect_uri`, `scope`, `access_type=offline` | `authorize_url_encodes_every_parameter` | unit | |
| S31 | oauth | params with `state=s1`, `state=s2`, none / `state_matches(.., "s1")` / true, false, false | `callback_requires_matching_state` | unit | |
| S32 | oauth | `check_client_credentials("", "x")`, `(" id ", " s ")` / `Err`, `Ok(("id", "s"))` | `oauth_needs_client_credentials` | unit | |
| S33 | oauth | port taken by a `TcpListener` on `127.0.0.1:0` / `serve_callback` on that port / returns `Err` containing `cannot listen`, no panic | `callback_server_bind_error_is_returned` | unit | |
| S34 | build | `cargo tree -i openssl-sys` / no package matches; `cargo check` passes on a machine without OpenSSL | check (not a test) | check | |

Keep every existing test. The only allowed test edit is the error value of `AlwaysFails` (S10), required by H16, and the new `claim_job` / `upload_all` arguments in existing tests.

## Acceptance criteria

1. `.env.example` lists one key per provider and explains that numbered keys are optional -> S5, diff review.
2. `GEMINI_KEY` alone, numbered keys alone (with gaps), and both together all load; duplicates and unpaired Cloudflare keys are skipped -> S1-S4, S6.
3. Provider concurrency holds and slots are freed at once -> S7, S8, stress 20/20.
4. Successful answers are never classified as errors; request errors do not open the circuit -> S11, S12.
5. Every HTTP call has a timeout -> S13, and `grep -rn "Client::new()" src` only finds the fallback in `helper.rs`.
6. A stage completes and hands off at most once, atomically; finished jobs are never retried -> S14-S16, S19.
7. A full pool no longer blocks other agents' jobs -> S17, S18 stress 20/20.
8. A video is never uploaded twice for one production and channel -> S20-S23, S23 stress 20/20.
9. The YouTube video id is stored -> S20, S24.
10. The Planner accepts fenced or partial JSON; queued payloads still decode -> S25-S27.
11. A failing shot stops its sibling tasks; finished segments are reused -> S28, S29.
12. OAuth checks `state`, encodes the URL, needs credentials, stops after success and never panics on a busy port -> S30-S33, and `grep -n "unwrap()" src/oauth.rs` only in tests.
13. The crate builds without system OpenSSL -> S34.
14. Docs match the code (key names, queue, upload ledger) -> diff review.

## Commit plan

1. `build: use rustls for reqwest` (H15). Needed before anything builds here; no Red.
2. Red commits per `vs-tdd` (T1-C: one Red and one Green commit per invariant group): keys, slots/circuit, http, queue, uploads, llm, builder, oauth. Stubs may return `todo!()`-free placeholders (for example an empty `Vec`, `Ok(None)`) so the Red failures are assertion failures, not panics from missing code.
3. Green commits in the same order.
4. `refactor` commits for H14 with the tests unchanged.
5. `docs` commit for `.env.example`, README, AGENTS, CLAUDE.

## Verification

Run in the task folder:

```bash
cargo check
cargo clippy            # no new warnings compared to commit 1 (main does not build here)
cargo test
cargo tree -i openssl-sys   # must report no match
TEST_DATABASE_URL=<local role URL> cargo test postgres -- --ignored
for i in $(seq 20); do cargo test provider_concurrency_limit_holds -q || break; done
for i in $(seq 20); do TEST_DATABASE_URL=<local role URL> cargo test postgres_concurrent_claims_are_distinct -q -- --ignored || break; done
for i in $(seq 20); do TEST_DATABASE_URL=<local role URL> cargo test postgres_concurrent_publishers_upload_once -q -- --ignored || break; done
```

`TEST_DATABASE_URL`: the local role from `.env.example` with the database `multica`, never `DATABASE_URL`. That role has no `CREATEDB` on this machine, so `postgres_creates_missing_database` and `postgres_concurrent_first_start` fail with a permission error here; report them as "not run: role lacks CREATEDB" unless the role is granted it. Every other `postgres` test must pass.

The Renderer, `Motion` and `Transition` are not changed, so `cargo test renders -- --ignored` is not required (ffmpeg is not installed here).

No `cargo run`, no real upload, no paid API call, no OAuth flow.
