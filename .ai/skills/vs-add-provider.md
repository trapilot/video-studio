```
name: vs-add-provider
description: "Add or swap an AI provider (LLM, image, TTS) behind ProviderManager: implement ProviderClient in src/providers/, register it in AppState::build, add the Provider enum variant and KEY_n env vars. Use when integrating a new API or changing which provider an agent uses."
config:
  scope: workspace
  tags:
    - provider
    - api
    - integration
```

## Purpose

Integrate a new AI API or switch the provider an agent uses. Agents never call HTTP APIs directly: they go through `ProviderManager` (`src/provider.rs`), which handles keys, concurrency and quotas.

Reference implementations: `src/providers/gemini.rs` (JSON script), `src/providers/cf_worker.rs` (base64 image, needs an account id), `src/providers/eleven_labs.rs` (audio bytes).

## Steps

1. Add a variant to `Provider` in `src/provider.rs` (strum lowercase).
2. Create a module in `src/providers/` with `pub struct XClient;` implementing `ProviderClient`:
   - required: `provider()`, `config()` (`daily_limit`, `retry_after`, `reset_daily`, `reset_monthly`, `reset_time`), `call(&ProviderRequest, &ApiCredential)`, `is_auth_error`, `is_quota_error`;
   - optional overrides: `is_transient_error` (default 500, 502, 503, 504), `is_key_specific_error`, `requires_account`.
3. Handle only the request kinds you support (`Script`, `Image`, `Audio`); return `ProviderError::NotSupported` otherwise.
4. Export it in `src/providers/mod.rs`.
5. Register it in `AppState::build` (`src/main.rs`): `providers.register_with_keys(Arc::new(providers::XClient), <concurrency>, "X").await`.
6. Add `X_KEY_1`, ... (and `X_ACCOUNT_n` if needed) to `.env.example`. Numbering starts at 1 and stops at the first missing variable; empty values are skipped. The account id reaches the client as `credential.account_id`.
7. Switch the call site in the agent: `state.services.providers.acquire(&provider::Provider::X)`, then `guard.call(ProviderRequest::...)` and `into_text()` or `into_bytes()`.
8. Validate bytes before saving (`helper::is_image` for images) and write atomically (`helper::write_atomic`).
9. Run `cargo check` and `cargo test`.

## Rules

- Read responses with `self.read_json` or `self.read_bytes`: they map failures to `ProviderError` through your `is_*_error` methods.
- A quota error blocks the key for `retry_after` and rotates; an unauthorized key is disabled until the next UTC day; a key-specific error blocks the key for 1 h. `Unavailable` is retried in place (3 times) without blocking keys.
- `acquire` returns `None` for an unregistered provider, no usable key, an open circuit (5 failures, 60 s) or keys that stay blocked more than 60 s. The agent must turn that into an error.
- Requests must be self-contained so that any key gives the same result.
- Send keys in headers, never in the URL; map reqwest errors with `e.without_url()`. Never log keys.
- Never `unwrap()` a response.
- Real API calls spend credits: ask the user first.
