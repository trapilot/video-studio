# CLAUDE.md

Architecture and agent contracts live in @AGENTS.md. This file covers how the code is laid out and how to work in it.

## Commands

```bash
cargo build                  # compile
cargo check                  # fast type-check (use after every edit)
cargo clippy                 # lints
cargo test                   # unit tests
cargo test renders -- --ignored   # real FFmpeg render on generated assets (no API calls)
TEST_DATABASE_URL=postgres://... cargo test postgres -- --ignored   # database tests, needs a PostgreSQL server and a role with CREATEDB
cargo run   # scheduler + agents, runs forever
```

- Do not `cargo run` without asking: it calls paid APIs, may open an OAuth browser flow on :8080 and uploads videos publicly to YouTube.
- Requires `ffmpeg` and `ffprobe` on PATH, a PostgreSQL server (the database is created on first start if the role has `CREATEDB`, otherwise run `createdb` once) and a `.env` copied from `.env.example` with `DATABASE_URL` set.
- Speech: local Piper in `tools/` (gitignored) if present, otherwise ElevenLabs (`ELEVEN_LABS_KEY`).
- No minimum Rust version is pinned; use a recent stable toolchain.
- Verify with `cargo check` and `cargo test`.

## Code map

| Concern | Where |
|---|---|
| Startup, `AppState`, provider and uploader registration | `src/main.rs` |
| Engine: scheduler task + dispatch loop + pool sizes | `src/studio.rs` (`Studio`) |
| `Agent` trait, `AgentType`, `AgentPool` (retry/fail), `AgentError`, `job_profile`, `job_category` | `src/agent.rs` |
| Agents | `src/agents/{producer,planner,writer,builder,renderer,publisher,cleaner}.rs`; the shared Gemini JSON call is `src/agents/llm.rs` (`generate_json`) |
| Payloads, `Motion`, `Transition`, `Position`, `Storyboard::from_llm_json`, `Shot::image_prompt` | `src/entities/storyboard.rs` |
| Profiles (`StudioProfile`, `validate`, test fixtures) | `src/entities/profile.rs` |
| Categories (`Category`, `choose_next`) | `src/entities/category.rs` |
| Characters (`Character`, `describe`) | `src/entities/character.rs` |
| Catalog (profiles, categories, characters) in the database: `load_profile`, `list_enabled_categories`, `category_last_used`, `assign_production_category` | `src/db.rs`, `migrations/0003_catalog.sql`, `migrations/0004_seed_catalog.sql`; docs in `docs/catalog.md` |
| Queue, productions, topics, OAuth tokens, upload ledger | `src/db.rs`, `migrations/` |
| `Job`, `Production`, statuses, `OAuthToken` | `src/models/` |
| Provider manager (keys, round-robin, limits) | `src/provider.rs` |
| Provider clients | `src/providers/{gemini,cf_worker,eleven_labs}.rs` |
| Uploaders and manager | `src/uploader.rs`, `src/uploaders/{youtube,tiktok}.rs` |
| YouTube OAuth, one login per account (callback server on :8080, refresh) | `src/oauth.rs` |
| Static settings (`video`, `image`, `tts`, `voice`) | `src/config.rs` |
| Atomic writes, `is_image`, `truncate_chars`, `http_client()` (shared client with timeouts), `extract_json` | `src/helper.rs` |

## Provider wiring

- Script LLM: Gemini `gemini-3.8-flash` (`Provider::Gemini`, `providers::gemini::DEFAULT_GEMINI_MODEL`, override with `GEMINI_MODEL`), used by Planner and Writer. All keys use the same model.
- Image: Cloudflare Workers AI `flux-1-schnell` (`Provider::CFWorker`), used by Builder.
- Speech: Builder checks at runtime for `./tools/piper/piper` and `./tools/models/en_US-lessac-medium.onnx`. Both present: local Piper. Otherwise: ElevenLabs (`Provider::ElevenLabs`, concurrency 2). `voice_id` applies in ElevenLabs mode only.
- Registered in `AppState::build`: Gemini (2), CFWorker (10), ElevenLabs (2). Uploaders: YouTube only; `TiktokUploader` exists but is not registered.

Keys: `{P}_KEY` first, then `{P}_KEY_<n>` by number (`provider::credentials_from_vars`); keys are identified by index, never by value. Every HTTP call uses `helper::http_client()` (timeouts); error answers are classified only on non-2xx responses. Only provider failures count for the circuit breaker.

Agents never call HTTP APIs directly. They use `state.services.providers.acquire(&Provider::X)` then `guard.call(request)`. Keep it that way.

## State and resume semantics

- State is the `jobs` and `productions` tables in the PostgreSQL database `DATABASE_URL`. Run one studio per database. A job payload is the JSON of the previous agent's output; handoff is `db.handoff_job`, one transaction that completes the job (only while `processing`) and queues the next. Make it the last fallible step of an agent. `retry_job` and `fail_job` ignore finished jobs. The dispatch loop claims only jobs of agents with a free pool slot (`claim_job(&free)`).
- Failure: `AgentPool` calls `retry_job` (backoff via `jobs.run_after`, 60 s doubling to 1 h, `db::retry_delay_secs`) while `agent::should_retry` allows it (`max_retry` = 3 total attempts), then `fail_job` (job and production `failed`).
- Startup: `recover_interrupted_jobs` requeues jobs left `processing`.
- The Cleaner calls `db.complete_production` (job and production `completed` in one transaction).
- Uploads are at most once: the Publisher goes through the `uploads` ledger (`db.begin_upload`, `finish_upload`, ...). An upload with an unknown result is never repeated automatically; the operator checks the channel and deletes the `uploads` row.
- `APP_VERSION` (`src/db.rs`) filters which jobs are claimed and counted busy. Bump it after an incompatible payload change so old jobs are ignored.
- At startup the database is created if missing and pending files of `migrations/` are applied once each, in order. To change the schema, add `migrations/NNNN_name.sql` with the next number (LF endings). Never edit or delete an applied migration: startup stops with an error.
- New fields on payload structs should be `Option<T>` or `#[serde(default)]` so queued jobs still decode.
- Assets are idempotent: Builder skips existing `shot_N/image.png` and `audio.wav`; Renderer skips existing `shot_N/video.mp4` and `final_video.mp4`. Delete them to force regeneration.
- Output path: `./output/{YYYYMMDD}/{production_id}/` (`db.production_output_path`, dated by the production's creation, local time). The Cleaner deletes intermediates after publishing unless `cleanup.keep_intermediates`.
- Several keys per provider: requests must stay self-contained (full context in each prompt, fixed image seed per production) so any key gives the same result. Bad keys rotate (`RequestUnauthorized`, `KeyRejected`); temporary overload (`Unavailable`, 5xx) is retried in place without blocking keys.

## Conventions

- Errors: agents return `AgentError` (`Decode`, `Encode`, `Execute`, `Handoff`); internal helpers return `Result<T, String>`; providers return `ProviderError`. Never panic on external data.
- Parse LLM output leniently and never `unwrap()` it. Unknown enum values fall back (see `Storyboard::from_llm_json`).
- Validate character names with `profile.character(name)` (full name or nickname). Store full names.
- Never hardcode audience, format, language, visual style or publish data. Read them from the profile (`job_profile`). Catalog data (profiles, categories, characters) lives in the database, never in Rust; prompt structure stays in Rust, prompt content comes from the catalog.
- Profile ids are persisted in `productions.profile`: do not rename them. Disable a category or character instead of deleting it.
- Never log secrets or put keys in URLs (Gemini uses a header). Use `e.without_url()` on reqwest errors.
- Write generated files atomically with `helper::write_atomic`, or `helper::part_path` plus `helper::commit_part`.
- Check provider bytes before saving (`helper::is_image`).
- Logs are emoji-prefixed `println!` per agent (`🎬 [Producer]`, `🧠 [Planner]`, `✍️  [Writer]`, `🔧 [Builder]`, `🎥 [Renderer]`, `📤 [Publisher]`, `📤 [Cleaner]`). Match that.
- LLM-facing enums (`Motion`, `Transition`, `Position`) need an `ALL` entry, `strum` lowercase `Display`/`FromStr`, and serde lowercase. The Writer prompt is built from `ALL`.
- Planner and Writer prompts are the pure functions `planner::build_prompt` and `writer::build_prompt`; change them with a unit test. Unit tests that need a profile use `entities::profile::fixtures`.
- Do not run real uploads or `cargo run` unless the user asks.

## Coding agents (`.ai/`)

`.ai/agents` and `.ai/skills` are imported into Multica. They define the agents that develop this repository and their skills. They are not the runtime pipeline agents (Planner, Writer, ...) in `src/agents/`.

- `vs-architect` (default assignee): receives every task, prepares the task folder (`hub-workspace`, `hub-graph`), investigates, writes the spec, assigns, reviews pull requests at gate G8 and merges with `hub-workspace merge`. Never edits production code.
- `vs-coder`: implements the spec in that folder and opens the pull request with the G8 evidence.
- Flow: new task -> `vs-architect` (spec) -> `vs-coder` (pull request) -> `vs-architect` (G8 review) -> merged, or back to `vs-coder` with findings.
- Skills: `vs-plan-task` (write the spec, split and assign the work; `vs-architect`) and `vs-tdd` (risk tiers, test matrix, checks, G8 evidence; both agents).
- Agents pass work on by assigning the issue, as the last action of the run; the assignee is the agent working on it now, also while it only tests or reviews. Naming an agent in a comment starts no run.
- `.ai/workflows` holds the n8n workflows of the workspace, imported by `ai-automation-stack`; see `.ai/workflows/README.md`.
