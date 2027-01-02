# Video Studio

Video Studio is an autonomous studio that produces short vertical videos of any kind you define and publishes them to YouTube Shorts. Kids stories, mysteries and explainers all run through the same pipeline. Only the **studio profile** changes.

It runs as a job queue. A **production** is one video from topic to upload, made of a chain of jobs. A scheduler creates a production, and a chain of agents (Planner, Writer, Builder, Renderer, Publisher, Cleaner) each pick up one job, do one piece of work and hand the result to the next agent. Everything is stored in PostgreSQL, so a crash or an API failure resumes where it stopped.

> **Warning.** Running the studio calls paid or quota-limited APIs (Gemini, Cloudflare Workers AI) and **uploads videos publicly** to YouTube. Read [Quick start](#quick-start) before the first run.

---

## How it works

```text
                         ┌────────────────────────────────────────────────┐
                         │                Studio                  │
                         │                                                │
 scheduler task ─────────┼─► productions + first job  ──┐                   │
 (every 30 s, up to      │                            ▼                   │
  productions_per_day)      │              ┌──────────────────────┐          │
                         │              │ jobs table (Postgres)│◄───┐     │
                         │              └──────────┬───────────┘    │     │
                         │       dispatch loop:    │ claim_job()    │     │
                         │                         ▼                │     │
                         │   ┌─────────┐ ┌────────┐ ┌─────────┐     │     │
                         │   │ Planner │ │ Writer │ │ Builder │ ... │     │
                         │   │  (x10)  │ │  (x2)  │ │  (x1)   │     │     │
                         │   └────┬────┘ └───┬────┘ └────┬────┘     │     │
                         │        └──────────┴───────────┴── handoff_job() │
                         └────────────────────────────────────────────────┘

Producer -> Planner -> Writer -> Builder -> Renderer -> Publisher -> Cleaner
           Brief  Storyboard  Timeline  FinalCut  DistributionReport
```

- **Scheduler** (`Studio::start_scheduler`, `src/studio.rs`): every 30 seconds, if no Producer or Planner job is pending or processing and it picks one enabled profile (`studio::choose_profile`) and creates a production for it with its first job, addressed to the Producer. A profile is eligible when its YouTube account is logged in and it made fewer than its `productions_per_day` videos today (local day); the one with the fewest videos today, then the oldest last production, goes first.
- **Dispatch loop** (`Studio::dispatch`): claims the oldest runnable job with `db.claim_job()` and runs it in the agent's `AgentPool`. If the pool is full, the job is released with its retry count untouched.
- **Agent pools** (concurrency per agent): Planner 10, Writer 2, Builder 1, Renderer 1, Publisher 2, Cleaner 1, Producer 1.
- **Handoff**: an agent finishes by calling `db.handoff_job(job, next_agent, payload)`. That creates the next job with a JSON payload and marks the current job completed. Agents never call each other.

### The agents

| Agent | Input payload | What it does | Output payload | File |
|---|---|---|---|---|
| Producer | `{}` | First designs the cast of the profile with Gemini when `cast_size > 0` and it has no character yet (once per profile). Then chooses the category of the production: the enabled category of the profile never used, else the used least recently (failed productions do not count). Stores it on the production; a retry keeps the first choice. | `ProductionOrder` | `src/agents/producer.rs` |
| Planner | `ProductionOrder` or any text (ignored; profile and category come from the database) | Asks Gemini for one topic that fits the category and the audience, avoiding the last 30 days of topics of the profile (a repeated topic is rejected and retried). Returns an `angle` (hook) and 2-4 `key_points`. With a cast it also picks the main, spotlight and supporting characters and validates every name. Saves the topic on the production. | `Brief` | `src/agents/planner.rs` |
| Writer | `Brief` | Builds a prompt from the profile and category (audience, tone, visual style, story structure, word budget, key points, rules, the chosen characters) and asks Gemini for a strict JSON storyboard with a title, description and hashtags. Parses it leniently and canonicalizes character names. | `Storyboard` | `src/agents/writer.rs` |
| Builder | `Storyboard` | For every shot: generates an image (Cloudflare `flux-1-schnell`) and speech (local Piper, or ElevenLabs when Piper is not installed), measures the audio with `ffprobe` and computes clip and subtitle timing. | `Timeline` | `src/agents/builder.rs` |
| Renderer | `Timeline` | Renders one clip per shot, joins them with `xfade`/`acrossfade`, burns in ASS subtitles. | `FinalCut` | `src/agents/renderer.rs` |
| Publisher | `FinalCut` | Uploads `final_video.mp4` to every registered uploader (YouTube today). The description and tags merge the video's own (from the Writer) with the profile's publish data. | `DistributionReport` | `src/agents/publisher.rs` |
| Cleaner | `DistributionReport` | Logs upload errors, deletes the per-shot files and the un-subtitled `video.mp4` (unless `cleanup.keep_intermediates`), completes its job and marks the production `completed`. | none | `src/agents/cleaner.rs` |

Payload types live in `src/entities/storyboard.rs` (`Brief`, `Storyboard`, `Timeline`, `FinalCut`) and `src/uploader.rs` (`DistributionReport`). See [AGENTS.md](AGENTS.md) for JSON examples and the full contract of each agent.

---

## Studio profiles, categories and characters

What the studio makes is data in PostgreSQL, not code:

- a **profile** (`profiles`) is one kind of video and its YouTube channel: audience, tone, visual style, length, rules, daily quota and YouTube settings;
- a **category** (`categories`) is a sub-topic of a profile. The Producer gives each new video the category used least recently, so topics rotate and every video records its category (`productions.category_id`);
- a **character** (`characters`) is a recurring on-screen person of a profile. A profile with `cast_size > 0` gets its cast designed by the LLM the first time it is needed (no character is seeded); a profile without enabled characters is narrator-only.

Migration `0004` seeds four profiles, all in English:

| id | Video | Enabled | YouTube account | Cast |
|---|---|---|---|---|
| `kids_life_skills` | Bin's Life Skills: short animated stories that teach young children one everyday life skill (6 categories) | yes | `youtube` | Bin's family |
| `whodunit` | Spot the Suspect: short mysteries with 3-4 suspects and visual clues; the viewer guesses the culprit (6 categories) | yes | `youtube_mystery` | none (detective narrator) |
| `kids_english` | Bin Learns English: short stories that teach a few English words or one phrase (6 categories) | no | `youtube_english` | Bin's family |
| `cultivation_saga` | Cultivation Saga: long xianxia fantasy episodes (3 categories) | no | `youtube_cultivation` | none |

`cultivation_saga` is stored for later: the pipeline still makes vertical 9:16 videos of at most 10 minutes, and true long-form 16:9 episodes with continuity between episodes are a separate task.

Every enabled profile produces videos, each to its own YouTube channel, and the scheduler alternates between them. To turn a type on or off: `UPDATE profiles SET enabled = TRUE WHERE id = 'kids_english';` and restart. The catalog is read by every job, so adding a character, retiring a category or creating a new video type is a SQL statement with no rebuild. Column reference, how each field reaches the prompts, validation rules and SQL examples: [docs/catalog.md](docs/catalog.md).

The startup log lists what is active:

```text
🚀 Video Studio v0.1.0
   🎬 kids_life_skills (Bin's Life Skills) | 3/day | YouTube: youtube | categories: 6 | cast: Quốc Khánh, Hoàng Yến, Nam, Diễm Sương
   🎬 whodunit (Spot the Suspect) | 3/day | YouTube: youtube_mystery | categories: 6 | cast: narrator only
```

Startup stops when no profile is enabled or an enabled profile is invalid. `STUDIO_PROFILE` is no longer used (a warning is printed if it is set).

---

## Quick start

### Prerequisites

- **Rust**, a recent stable toolchain (edition 2021; no minimum version is pinned in `Cargo.toml`).
- **FFmpeg and ffprobe** on `PATH`.
- **PostgreSQL** (tested with 16), a running server. The studio creates its database on first start if the role has `CREATEDB`; otherwise run `createdb video_studio` once.
- **Speech engine**, one of:
  - **Piper** (optional, free, local). Install it in `tools/`; if it is present the Builder uses it. Otherwise set `ELEVEN_LABS_KEY` and the Builder falls back to ElevenLabs.
  - **ElevenLabs** (paid/quota-limited): set `ELEVEN_LABS_KEY` (and `ELEVEN_LABS_KEY_1`, `_2`, ... if you have more keys).

  The `tools/` folder is gitignored (everything except its `.gitignore`), so to use Piper every checkout must provide:
  - the Piper binary at `./tools/piper/piper`: download a Piper release for your platform from the Piper project's releases and extract it so the executable is `tools/piper/piper`;
  - the voice model at `./tools/models/en_US-lessac-medium.onnx`, downloaded from the Piper voice collection. Keep the model's `.onnx.json` config next to it, as Piper expects.
- **API keys**: Gemini (script), Cloudflare Workers AI (images), YouTube OAuth client (uploads), and ElevenLabs unless Piper is installed.

### Run

```bash
cp .env.example .env     # then set DATABASE_URL and the keys, see Configuration
cargo check
cargo test
cargo run
```

Each enabled profile publishes to its own YouTube channel, named by `profiles.youtube_account` (the `oauth_tokens.provider` of its login). On the first run, for every account without a stored login, the studio starts a local callback server on `127.0.0.1:8080` and logs the accounts in one after the other: it prints `Authorize YouTube account '<account>' for profile(s) ...` with a Google URL and tries to open it in your browser. On the Google screen, choose the channel these videos belong to. The scheduler skips a profile whose account is not logged in, so no credits are spent on a video that cannot be published. Approve the `youtube.upload` scope. The tokens are saved in the `oauth_tokens` table and refreshed automatically afterwards. Add `http://localhost:8080/auth/callback` as an authorized redirect URI of your Google OAuth client. Each account must be a DIFFERENT Google account and channel: the upload-only scope cannot list channels, so the studio cannot check it. The login page always shows the account picker, so choose the right one each time.

`cargo run` starts the scheduler loop and runs until you stop it. It will create up to `profiles.productions_per_day` (3 by default) productions per day for each enabled profile, each one spending Gemini and Cloudflare quota and ending in a **public** YouTube upload. Do not run it casually.

---

## Configuration

### Environment variables (`.env`)

| Variable | Used by | Meaning |
|---|---|---|
| `DATABASE_URL` | `main.rs` | Required. PostgreSQL connection URL, `postgres://user:password@localhost:5432/video_studio`. Percent-encode special characters in the password. Add `?sslmode=require` for a remote server: the database holds OAuth tokens. |
| `GEMINI_FALLBACK_MODEL` | Gemini provider | Optional. Model tried when the main model answers "high demand" / 503 UNAVAILABLE. |
| `GEMINI_MODEL` | Gemini provider | Model for every Gemini key. Default `gemini-3.8-flash`. Change it when Google retires a model (error `NOT_FOUND ... no longer available`). |
| `GEMINI_KEY` | Gemini provider | Script LLM key. For more keys add `GEMINI_KEY_1`, `GEMINI_KEY_2`, ...: the code reads `GEMINI_KEY` first, then the numbered keys in ascending order (gaps are fine). Repeated values load once, and empty values (`KEY_2=`) are skipped with a warning, so placeholders are harmless. |
| `CF_WORKER_KEY` and `CF_WORKER_ACCOUNT` | Cloudflare provider | An **API Token** with the *Workers AI* permission (not the 32-character Global API Key, which Workers AI rejects as unauthorized) and that account's 32-character account id. More accounts: `CF_WORKER_KEY_n` with `CF_WORKER_ACCOUNT_n`. A key without its own account id is skipped at startup. |
| `ELEVEN_LABS_KEY` | ElevenLabs provider | Speech fallback used by the Builder when Piper is not installed. More keys: `ELEVEN_LABS_KEY_n`. |
| `YOUTUBE_CLIENT_ID`, `YOUTUBE_CLIENT_SECRET` | `oauth.rs` | Google OAuth client, used on the first run to authorize and later to refresh tokens. |
| `YOUTUBE_REFRESH_TOKEN`, `YOUTUBE_REFRESH_TOKEN_<SUFFIX>` | `oauth.rs` | Optional. If set and no login is stored for the account, it is saved as that login, so the browser flow is skipped (handy on headless machines). `youtube` reads `YOUTUBE_REFRESH_TOKEN`; `youtube_mystery` reads `YOUTUBE_REFRESH_TOKEN_MYSTERY`. Needs the client id and secret, which every account shares. |
| `TIKTOK_ACCESS_TOKEN` | TikTok uploader | Only read if the TikTok uploader is registered (it is not). |

`.env` is loaded with `dotenvy` and is gitignored.

### Static settings (`src/config.rs`, `build_config`)

| Setting | Value | Used by |
|---|---|---|
| `video` | 1080 x 1920 at 25 fps | Renderer (every shot is scaled and center-cropped to it), subtitle layout |
| `image` | `num_steps` 4, `guidance` 3.5 | Builder, passed to Cloudflare flux-1-schnell |
| `tts` | `speed`, `stability`, `similarity_boost` | Builder, ElevenLabs mode only |
| `voice` | `base_voice` | ElevenLabs voice for the narrator and speakers without a `voice_id`. Use a premade voice: custom voices exist only on the account that created them. |
| `video` | `width`, `height`, `fps`, `burn_subtitles` | Output frame (1080x1920 @ 25) and whether subtitles are burned in. The `.ass` file is always written. |
| `cleanup` | `keep_intermediates` | `true` keeps per-shot files and `video.mp4` after publishing (debugging). Default `false`. |

### Constants in code

| Where | Value |
|---|---|
| `db.rs` `APP_VERSION` | `1`. Only jobs with this version are claimed. |
| `db.rs` `DbManager::with_options` | up to 10 pooled database connections |
| Job `max_retry` | 3 (schema default) |
| `Transition::DURATION` | 2.0 s cross-fade, shortened to half of the shorter clip |

---

## Providers

Provider calls go through `ProviderManager` (`src/provider.rs`). Agents ask it for a guard with `acquire(&Provider::X)` and call `guard.call(request)`.

| Provider | Purpose | Used by | Model / endpoint | Keys |
|---|---|---|---|---|
| `Gemini` | Script LLM, JSON mode | Planner, Writer | `gemini-3.8-flash` (override with `GEMINI_MODEL`), key sent in the `x-goog-api-key` header | `GEMINI_KEY`, `GEMINI_KEY_n`, concurrency 2 |
| `CFWorker` | Image generation | Builder | Cloudflare Workers AI `@cf/black-forest-labs/flux-1-schnell` | `CF_WORKER_KEY` + `CF_WORKER_ACCOUNT` (or `_n`), concurrency 10, 100000 requests per key per day |
| `ElevenLabs` | Text to speech (fallback) | Builder, only when Piper is missing | `eleven_multilingual_v2`, 22.05 kHz 16-bit mono PCM wrapped as WAV | `ELEVEN_LABS_KEY` (or `_n`), concurrency 2 |

Speech engine choice happens at runtime in the Builder (`src/agents/builder.rs`): if both `./tools/piper/piper` and `./tools/models/en_US-lessac-medium.onnx` exist **and** the profile's language is English, it runs Piper locally; otherwise it logs why and uses ElevenLabs through the provider manager. Both engines produce the same WAV format, so segments concatenate either way. In ElevenLabs mode each line uses the speaker's `voice_id` (matched by name or nickname in the production's profile), otherwise `config.voice.base_voice`.

How the producer behaves:

- Keys are loaded from the environment at startup (`PREFIX_KEY`, then `PREFIX_KEY_1`, `PREFIX_KEY_2`, ... in numeric order, gaps allowed) and used round-robin. A key is identified by its position, so two entries with the same value never share a block.
- A key has an in-memory daily counter and an optional daily limit.
- A quota response (`RequestExceeded`) blocks that key for the provider's `retry_after` (5 s) and the call moves on to the next key.
- An invalid or revoked key (`RequestUnauthorized`) is disabled until tomorrow and the call moves on, so one bad key never fails a job.
- When every key is disabled or over its limit for more than a minute, `acquire` returns `None` and the job fails with a clear message; the queue retries it later.
- A temporary service failure (`Unavailable`: HTTP 500/502/503/504, Gemini "UNAVAILABLE" / "high demand") is the same on every key, so keys are not blocked: the same request is retried after 2 s, 4 s and 8 s (and Gemini tries `GEMINI_FALLBACK_MODEL` if set). If it still fails, the job fails and the queue retries it later with its own backoff.
- An account-specific refusal (`KeyRejected`, e.g. an ElevenLabs `voice_not_found` for a voice that lives on another account) skips that key for an hour and tries the next one.
- Only provider failures (`ClientResponse`, `Unavailable` after its retries, `InvalidResponse`, `UnexpectedResponse`) count for a circuit breaker: 5 in a row open it for 60 seconds, during which `acquire` returns `None` (the job fails and is retried with backoff). Request errors (HTTP 4xx, a rejected prompt) do not count. Any successful call closes it.
- Concurrency is a semaphore with one permit per slot: `acquire` waits for a permit, and the slot is free again the moment the guard is dropped. While every key is blocked for less than a minute `acquire` waits without holding a slot.
- Error answers are classified only on non-2xx responses: a successful answer is never searched for words like "quota" or "overloaded".
- Every HTTP call goes through `helper::http_client()` (10 s connect timeout, 180 s per request; the YouTube upload allows 900 s, the OAuth token requests 30 s).
- Error messages strip URLs, and logs print the key number, never the key.

**Several keys, same result.** Every request carries its full context, so it doesn't matter which key answers: Gemini calls are single-turn (the Planner gets topic history from the database, the Writer gets the story and cast in its prompt), Cloudflare image requests use a fixed seed per production (same prompt, same image on any account), and every ElevenLabs line uses the same voice id and settings. Keep custom ElevenLabs voices on every account whose key you add, or use premade voices.

To add a provider, implement `ProviderClient` in `src/providers/`, add the `Provider` variant in `src/provider.rs`, register it in `AppState::build` (`src/main.rs`) and add its `KEY` variable to `.env.example`.

---

## Output layout

Each production writes to `./output/{YYYYMMDD}/{production_id}/` (`db.production_output_path`; the date is the production's creation date in local time, so a production that runs past midnight stays in one folder). `output/` is gitignored.

```text
output/
└── 20260101/
    └── 6f1c0b9e-.../              # production id
        ├── shot_1/
        │   ├── image.png          # Builder: Cloudflare image (square)
        │   ├── audio.wav          # Builder: speech (Piper or ElevenLabs), segments concatenated
        │   └── video.mp4          # Renderer: one clip per shot
        ├── shot_2/ ...
        ├── video.mp4              # Renderer: clips joined with transitions
        ├── subtitle.ass           # Renderer: subtitles
        └── final_video.mp4        # Renderer: video + burned-in subtitles (uploaded)
```

---

## Reliability

- **Retries with backoff.** When an agent returns an error, `AgentPool` calls `db.retry_job`: the job goes back to `pending` with `retry_count + 1` and `jobs.run_after` set 60 s, 120 s, 240 s ... later (doubling, capped at 1 hour, `db::retry_delay_secs`). `claim_job` ignores jobs whose `run_after` is in the future.
- **Giving up.** `max_retry` (3) is the total number of attempts (`agent::should_retry`). After the third failed attempt `db.fail_job` marks the job and its production `failed`.
- **Crash recovery.** At startup `recover_interrupted_jobs` puts every job left in `processing` back to `pending`, so a crash never blocks the queue (a stuck Planner job would block new productions).
- **Pool full.** The dispatch loop claims only jobs of agents with a free slot (`claim_job(&free)`), so the single Builder slot never blocks other agents. A job that still cannot start is released with `release_job`, which keeps its retry count.
- **Atomic handoff.** `handoff_job` completes the job and creates the next one in one transaction, only while the job is `processing`. `retry_job` and `fail_job` ignore a job that already finished, so a late error never reruns a finished stage.
- **Completion.** A production becomes `completed` in the Cleaner (`complete_production`, one transaction), `failed` in `fail_job`.
- **Upload ledger.** The `uploads` table has one row per production and channel. A channel is uploaded at most once: after a published upload a retry does nothing; after an upload with an unknown result (timeout, connection lost after sending) the retry fails with "may have been published" instead of uploading again. Check the channel, then delete the row (`DELETE FROM uploads WHERE production_id = '...' AND channel = 'youtube'`) and requeue to upload again. The YouTube video id is kept in `uploads.external_id`.
- **HTTP timeouts.** All HTTP calls share `helper::http_client()` (10 s connect, 180 s per request; YouTube upload 900 s, OAuth token requests 30 s), so a stalled connection cannot hold a pool slot forever.
- **Lenient LLM JSON.** The Planner and Writer accept JSON inside a Markdown fence or with text around it (`helper::extract_json`).
- **Atomic files.** Images, audio, clips and videos are written to `<path>.part` and renamed, so a crash never leaves a truncated file that a later run would skip.
- **Idempotent skips.** The Builder skips shots whose `image.png` or `audio.wav` exists, the Renderer skips existing `shot_N/video.mp4` and an existing `final_video.mp4`. Delete a file to force regeneration.
- **Bad provider output.** The Builder rejects image responses that are not PNG, JPEG or WebP, and the storyboard parser falls back instead of failing on unknown motion, transition or position names.

---

## Project structure

```text
.
├── Cargo.toml
├── build.rs                     # rebuilds when a migration is added
├── .env.example
├── migrations/                  # 0001 schema, 0002 uploads, 0003 catalog tables, 0004 catalog seed
├── docs/catalog.md              # profiles, categories, characters: columns and SQL examples
├── tools/                       # gitignored: Piper binary and voice model
├── output/                      # gitignored: generated videos
├── .ai/agents/                  # coding agents that develop this repository
├── .ai/skills/                  # skills of the coding agents
├── .ai/workflows/               # n8n workflows, imported per workspace (see its README.md)
└── src/
    ├── main.rs                  # AppState, provider/uploader registration, startup
    ├── studio.rs                  # Studio: scheduler + dispatch loop
    ├── agent.rs                 # Agent trait, AgentType, AgentPool, AgentError, job_profile
    ├── agents/                  # producer, planner, writer, builder, renderer, publisher, cleaner
    ├── entities/
    │   ├── profile.rs           # StudioProfile, validate
    │   ├── category.rs          # Category, choose_next
    │   ├── character.rs         # Character
    │   └── storyboard.rs             # Brief, Storyboard, Shot, Timeline, Motion, Transition
    ├── models/                  # Job, Production, statuses, OAuthToken
    ├── db.rs                    # DbManager: queue, productions, topics, tokens
    ├── provider.rs              # ProviderManager, ProviderClient, keys, circuit breaker
    ├── providers/               # gemini.rs, cf_worker.rs, eleven_labs.rs
    ├── uploader.rs              # Uploader trait, UploaderManager, DistributionReport
    ├── uploaders/               # youtube.rs, tiktok.rs
    ├── oauth.rs                 # YouTube OAuth flow and token refresh
    ├── config.rs                # static settings
    └── helper.rs                # write_atomic, is_image, truncate_chars
```

### The database

PostgreSQL, given by `DATABASE_URL`. If the database does not exist, the studio creates it (UTF8) on first start; the role needs `CREATEDB` for that, otherwise run `createdb video_studio` once. The server and the role are never created for you, and a mistyped database name creates a new, empty database (the log says `Created database`).

The schema is the migrations in `migrations/`. **At every startup** the pending ones are applied in order, once each, and recorded in the `_sqlx_migrations` table. To change the schema, add `migrations/NNNN_name.sql` with the next number. Never edit or delete a migration that was already applied: startup stops with an error. A failing migration is rolled back and stops startup. Each one runs in a transaction unless its file starts with `-- no-transaction`.

Run **one studio per database**: at startup it requeues every `processing` job, so a second instance would run the first one's jobs again and could upload a video twice.

---

## Development

```bash
cargo check                # fast type-check, use after every edit
cargo clippy               # lints
cargo test                 # unit tests (profiles, categories, storyboard, prompts, renderer ASS, helpers, YouTube title)
cargo test renders -- --ignored    # real FFmpeg render on generated assets, no API calls
TEST_DATABASE_URL=postgres://user:password@localhost:5432/video_studio_test cargo test postgres -- --ignored    # database tests
```

Tests need `ffmpeg` and `ffprobe` on `PATH` only for the ignored render test. The database tests need a PostgreSQL server in `TEST_DATABASE_URL` (never `DATABASE_URL`) and a role that may create schemas and databases (`CREATEDB`): each test works in its own schema or temporary database and drops it at the end. A plain `cargo test` reports them as ignored. No test calls a paid API or uploads.

Do not use `cargo run` to test: it spends credits and uploads publicly.

---

## Known limitations

- **TikTok is not registered.** `TiktokUploader` exists, and the Publisher builds a TikTok config, but `main.rs` registers only the YouTube uploader, so TikTok is skipped silently.
- **Piper speaks English only.** It uses the English `en_US-lessac-medium` model, so the Builder uses Piper only for profiles whose `language` is English; other languages always go to ElevenLabs (`eleven_multilingual_v2`).
- **`voice_id` is ignored by Piper.** With Piper every character speaks with the same voice; per-character voices only work in ElevenLabs mode.
- **Images are square.** flux-1-schnell returns a square picture, which the Renderer center-crops to 9:16, so the Writer is told to keep the main subject centered.
- **Uploads are always public** (`privacyStatus: "public"`).
- **`acquire` can wait forever.** If every key of a provider is blocked or over its daily limit, `acquire` loops until one frees up instead of failing.

---

## License

MIT, see [LICENSE](LICENSE).
