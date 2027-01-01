```
name: vs-debug-production
description: "Inspect and fix a stuck or failed production in PostgreSQL and output/: jobs and productions tables, requeue or fail jobs, find generated files, OAuth token problems. Use when a run is stuck, failing, retrying or the user asks what state the studio is in."
config:
  scope: workspace
  tags:
    - debugging
    - postgres
    - queue
```

## Purpose

Find out what state the studio is in and repair a stuck or failed production. State is in PostgreSQL, in the database named by `DATABASE_URL` (schema: `migrations/schema_01.sql`); generated files are under `./output/`.

### How the queue behaves

- `claim_job` takes the oldest `pending` job with `version = APP_VERSION`, `locked_at IS NULL` and `run_after` empty or past, using `FOR UPDATE SKIP LOCKED`. Jobs with another `version` are never claimed.
- Failure: `retry_job` sets `pending`, `retry_count + 1` and `run_after` = now + 60 s, doubling, capped at 1 h. `max_retry` (3) is the total number of attempts: after the third failure the job and its production become `failed`.
- A restart requeues jobs left in `processing` (`recover_interrupted_jobs`).
- The scheduler creates a production only when no Planner job is pending or processing and fewer than `productions_per_day` productions were created today (local day). A stuck Planner job blocks new productions. A database error also makes it create nothing.
- The schema is applied at every startup (idempotent `IF NOT EXISTS`) and never alters an existing table.
- Run only one studio per database: a second instance requeues the first one's running jobs and can upload twice.

### Output folders

`./output/{YYYYMMDD}/{production_id}/` holds `shot_N/{image.png,audio.wav,video.mp4}`, `video.mp4`, `subtitle.ass` and `final_video.mp4`. `*.part` files are leftovers of an interrupted write and are safe to delete. After publishing, the Cleaner removes `shot_*`, `video.mp4` and `.part` files.

## Steps

1. Set `DATABASE_URL` in the shell (the studio reads `.env`, `psql` does not). In PowerShell use `$env:DATABASE_URL`. Do not print it: it holds the password.
2. Inspect:

```bash
psql "$DATABASE_URL" -c "SELECT id, profile, status, topic, to_timestamp(created_at) FROM productions ORDER BY created_at DESC LIMIT 10;"
psql "$DATABASE_URL" -c "SELECT id, production_id, agent, status, version, retry_count, max_retry, to_timestamp(run_after), left(result, 200) FROM jobs ORDER BY created_at DESC LIMIT 15;"
psql "$DATABASE_URL" -c "SELECT provider, to_timestamp(expires_at), to_timestamp(updated_at) FROM oauth_tokens;"
```

`jobs.result` holds the last error of a retried or failed job, or the payload of a completed one.

3. Match the error:
   - "YouTube is not authorized yet" or "Youtube token not found": no refresh token is stored. Restart the studio to run the browser login again (callback on `127.0.0.1:8080`), or set `YOUTUBE_REFRESH_TOKEN` first to skip it. A failed login prints `🔴 YouTube: ...`.
   - Builder audio errors: without the Piper binary and model, ElevenLabs is used and needs `ELEVEN_LABS_KEY_1`.
   - "ffmpeg not found in PATH" or "ffprobe not found in PATH": install them.
   - "unavailable: no usable ..._KEY_n (or all keys blocked)": check the key variables (numbered from 1, no gaps), quotas and daily limits.
   - "uses unknown profile": the id in `productions.profile` no longer exists in `PROFILES`.
4. After the user confirms, apply the fix with `psql "$DATABASE_URL" -c "..."`:
   - Retry a failed job now: `UPDATE jobs SET status='pending', retry_count=0, locked_at=NULL, run_after=NULL WHERE id='<id>';` then `UPDATE productions SET status='running' WHERE id='<production_id>';`
   - Skip the backoff wait: `UPDATE jobs SET run_after=NULL WHERE id='<id>';`
   - Abandon a production: `UPDATE productions SET status='failed' WHERE id='<id>'; UPDATE jobs SET status='failed' WHERE production_id='<id>' AND status IN ('pending','processing');`
   - Force regeneration: delete files in the output folder. The Builder skips existing `shot_N/image.png` and `audio.wav`; the Renderer skips `shot_N/video.mp4` and `final_video.mp4`.
   - Schema change: edit `migrations/schema_01.sql`, then drop and recreate the local database (`dropdb video_studio`, `createdb video_studio`). This also deletes the stored OAuth tokens.
5. Verify with the same queries. For code changes run `cargo check`, `cargo test` and `TEST_DATABASE_URL=... cargo test postgres -- --ignored`.

## Rules

- Confirm with the user before changing the database or deleting files.
- Never `cargo run` to reproduce a problem without the user's OK (paid APIs, public uploads).
- Never print or log `DATABASE_URL`, tokens or keys; do not select token columns.
- `TEST_DATABASE_URL` is for tests only; tests never read `DATABASE_URL`.
