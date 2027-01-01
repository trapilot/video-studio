```
name: vs-change-upload
description: "Work on the Publisher agent and uploaders (src/agents/publisher.rs, src/uploader.rs, src/uploaders/, src/oauth.rs): YouTube upload, YouTube OAuth, TikTok, profile publish metadata. Use for upload failures, OAuth problems or adding a channel."
config:
  scope: workspace
  tags:
    - publisher
    - youtube
    - oauth
    - pipeline
```

## Purpose

Change or debug how finished videos are uploaded. The code is `src/agents/publisher.rs`, `src/uploader.rs` (`Uploader` trait, `UploaderManager`, `DistributionReport`), `src/uploaders/youtube.rs`, `src/uploaders/tiktok.rs` and `src/oauth.rs`. The pool size is 2.

### Contract

- Input: `FinalCut`. Output (handoff to the Cleaner): `DistributionReport { all_uploaded, any_uploaded, errors: { youtube, tiktok }, output_dir }`.
- If no uploader succeeded the agent returns an error (retry with backoff, then the production fails). One success is enough to continue; other errors are recorded in the report.
- Metadata comes from the production's profile: `publish.youtube_category`, `tags`, `description`, `made_for_kids`.

### YouTube

- `youtube_title` removes `<` and `>`, trims, keeps at most 100 characters and uses `Untitled` if empty. Privacy is always `public`.
- `get_youtube_token` needs a stored refresh token and refreshes the access token when it is missing or expires within 5 minutes.
- At startup, if `YOUTUBE_REFRESH_TOKEN` is set and no login exists, `oauth::seed_from_env` stores it (needs `YOUTUBE_CLIENT_ID` and `YOUTUBE_CLIENT_SECRET`).
- If there is still no refresh token (`oauth::has_auth_token`), `start_oauth_server` saves the client, prints the Google URL, opens the browser and serves `127.0.0.1:8080/auth/callback`. Tokens are stored in the `oauth_tokens` table (provider `youtube`).
- The redirect URI `http://localhost:8080/auth/callback` must be registered in the Google OAuth client.

### TikTok

`TiktokUploader` (`TIKTOK_ACCESS_TOKEN`, single-chunk upload) exists but is not registered in `AppState::build`, so the Publisher skips it. To enable it: `uploaders.register(Arc::new(uploaders::TiktokUploader::new()))`.

## Steps

1. Read the files above for the part you change.
2. To add a channel: add a `Channel` and a `ChannelConfig` variant, an `Uploader` impl, a field in `UploaderError`, the registration in `src/main.rs`, a config entry and error match arm in the Publisher, and the error print in `src/agents/cleaner.rs`.
3. Keep publish metadata in the profile (`src/entities/profile.rs`), not in the agent.
4. Run `cargo check` and `cargo test` (`youtube_title_is_sanitized`; the OAuth database test runs with `TEST_DATABASE_URL=... cargo test postgres -- --ignored`).

## Rules

- Never upload for real or run the OAuth flow without the user's OK: uploads are public.
- Never log tokens; strip URLs from reqwest errors (`e.without_url()`).
- Authorization counts as done only when a refresh token is stored. Until then every startup reruns the OAuth flow and uploads fail.
- Uploads are not idempotent: a Publisher job retried after a successful upload (for example a database error during handoff) uploads the video again.
