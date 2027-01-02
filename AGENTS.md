# AGENTS.md

## Overview

> This file describes the **pipeline agents** in `src/agents/`, which run when the studio produces videos. The **coding agents** that develop this repository (`vs-architect`, `vs-coder`) and their skills are defined in `.ai/` and are a different thing.

Video Studio is a job-queue pipeline of single-purpose agents. It produces short vertical videos of any type and publishes them to YouTube Shorts. The kind of video is not hard-coded: it is defined by a **studio profile**, its **categories** and its **characters**, all rows of the database (see `docs/catalog.md`), that the Producer, Planner, Writer, Builder and Publisher read.

Agents never call each other and share no in-memory state. Each agent reads one JSON payload from its job, does one piece of work and hands the result to the next agent by creating the next job (`db.handoff_job`). All state lives in PostgreSQL (`DATABASE_URL`).

A **production** is one video from topic to upload. It is made of jobs, one per agent step, linked by `production_id`.

```text
Producer -> Planner -> Writer -> Builder -> Renderer -> Publisher -> Cleaner
   ProductionOrder  Brief  Storyboard  Timeline  FinalCut  DistributionReport
```

---

## Engine

`Studio` (`src/studio.rs`) owns one `AgentEntry` (an `Agent` implementation and an `AgentPool`) per `AgentType` (`src/agent.rs`).

| Agent | Pool concurrency |
|---|---|
| Producer | 1 |
| Planner | 10 |
| Writer | 2 |
| Builder | 1 |
| Renderer | 1 |
| Publisher | 2 |
| Cleaner | 1 |

**Scheduler task** (`start_scheduler`, `schedule_tick`): loops every 30 seconds. If `should_create_production` holds (no Producer and no Planner job pending or processing), it reads `list_enabled_profiles`, `count_productions_today_by_profile` and `last_production_at_by_profile` (an error skips the pass) and the set of YouTube accounts that are logged in (`oauth::has_auth_token`). `choose_profile` keeps the profiles whose account is logged in and whose count today is below `productions_per_day`, then picks the one with the fewest videos today, then the oldest last production (never produced first), then the lowest id. It calls `db.create_production(profile_id, ...)` and creates the first job: parent and agent `Producer`, payload `{}`. Waiting for both agents keeps it to one new production at a time.

**Dispatch loop** (`dispatch`): builds the list of agents whose pool has a free slot (`AgentPool::has_capacity`). With none it sleeps 1 s. Otherwise it calls `db.claim_job(&free)`, which atomically moves the oldest pending job of one of those agents (`version = APP_VERSION`, `locked_at IS NULL`, `run_after` empty or past) to `processing`, then `AgentPool::try_spawn`. A full pool therefore never holds back the jobs of other agents. If `try_spawn` still fails the job goes back with `db.release_job` (retry count untouched). With no job the loop sleeps 5 s, and 1 s between jobs.

**AgentPool** (`src/agent.rs`): a semaphore of the pool's size. `try_spawn` runs `agent.run(state, job)` in a task. On `Err`:

- `agent::should_retry(retry_count, max_retry)`, i.e. `retry_count + 1 < max_retry` (`max_retry` = 3 total attempts): `db.retry_job` sets the job back to `pending`, increments `retry_count` and sets `run_after` to now plus `db::retry_delay_secs(retry_count)` (60 s, doubling, capped at 3600 s). The error text is stored in `jobs.result`.
- otherwise: `db.fail_job` marks the job `failed` and the production `failed`.

**Recovery**: at startup `main.rs` calls `db.recover_interrupted_jobs()`, which turns every `processing` job back into `pending`.

**Completion**: the Cleaner calls `db.complete_production`, which completes its job and marks the production `completed` in one transaction.

**Handoff**: `db.handoff_job(job, next, payload)` runs in one transaction: it completes the current job with the payload as its result, only if it is still `processing`, and inserts a job `{production_id, parent: job.agent, agent: next, payload}`. A second handoff of the same job fails and changes nothing. It is the last fallible step of every agent. `retry_job` and `fail_job` also act only on a `processing` job, so a finished job is never put back in the queue.

### Tables (`migrations/`)

At startup `DbManager` creates the database if it is missing and applies each new migration once (tracked in `_sqlx_migrations`). To change the schema, add `migrations/NNNN_name.sql`; never edit or delete an applied one.

| Table | Holds |
|---|---|
| `productions` | `id`, `profile`, `task`, `topic`, `category_id` (set by the Producer), `status` (`pending`/`running`/`completed`/`failed`) |
| `profiles` | One kind of video: audience, tone, visual style, length, rules, YouTube settings (`docs/catalog.md`) |
| `categories` | Sub-topics of a profile: description, story structure, example topics. Disable, never delete, a used one |
| `characters` | Recurring characters of a profile, with their prompts, looks and voices |
| `jobs` | `id`, `production_id`, `agent`, `parent`, `version`, `status`, `payload`, `result`, `retry_count`, `max_retry` (3), `locked_at`, `run_after` |
| `uploads` | One row per `(production_id, channel)`: `status` (`started`/`uploaded`), `external_id` (the YouTube video id), `error`. Makes publishing at most once |
| `providers` | reserved, not read by code |
| `oauth_tokens` | OAuth tokens, `provider` is the primary key: one YouTube login per account (`youtube`, `youtube_mystery`, ...) |

---

## Shared types

| Type | File | Purpose |
|---|---|---|
| `AgentType`, `Agent`, `AgentPool`, `AgentError` | `src/agent.rs` | Agent contract. `AgentError` has `Handoff`, `Execute`, `Encode`, `Decode`. |
| `job_profile(state, job)` | `src/agent.rs` | The validated `Arc<StudioProfile>` of the job's production, loaded from the database per job. |
| `job_category(state, job)` | `src/agent.rs` | The `Category` the Producer stored on the production, if any. |
| `Job`, `Production`, `JobStatus`, `ProductionStatus` | `src/models/job.rs` | Queue rows. `models::production_path(created_at, id)` builds the output folder; agents get it with `db.production_output_path` (dated by the production's creation). |
| `ProductionOrder`, `Brief`, `Storyboard`, `Shot`, `Actor`, `Dialogue`, `Environment`, `Camera` | `src/entities/storyboard.rs` | Producer, Planner and Writer output. |
| `Timeline`, `Clip`, `FinalCut` | `src/entities/storyboard.rs` | Builder and Renderer output. |
| `Motion`, `Transition`, `Position` | `src/entities/storyboard.rs` | LLM-facing enums (lowercase names), each with an `ALL` list. |
| `DistributionReport`, `UploaderError`, `Channel`, `ChannelConfig` | `src/uploader.rs` | Publisher output and upload config. |
| `StudioProfile`, `PublishProfile` | `src/entities/profile.rs` | Per-video-type settings. |
| `Category`, `choose_next` | `src/entities/category.rs` | Sub-topic of a profile and the rotation rule. |
| `Character` | `src/entities/character.rs` | Cast member, a row of `characters`. |
| `AppState` | `src/main.rs` | `services` (db, providers, uploaders), `config`. |

---

## Agents

### Producer

- **File**: `src/agents/producer.rs`
- **Purpose**: choose the category of the new production, so topics rotate.
- **Input**: payload ignored (`{}`). Profile from `job_profile`.
- **Process**:
  1. If the production already has a category (a retry), keeps it.
  2. Otherwise `category::choose_next` over `list_enabled_categories(profile)` and `category_last_used(profile)`: an enabled category never used (lowest `sort_order`, then `id`), else the one used longest ago. Failed productions do not count as a use. `assign_production_category` stores it in one statement (`COALESCE`), so the first choice wins even with concurrent calls.
  3. A profile with no enabled category gets none: the Planner then uses the profile's `topic_brief`.
  4. Hands off to the Planner.
- **Output**: `ProductionOrder`, informational only (the Planner reads the category from the database)

```json
{ "category_id": "kids_why_nature" }
```

### Planner

- **File**: `src/agents/planner.rs`
- **Purpose**: choose a topic, its hook and key points (and, with a cast, the characters) for a new video.
- **Input**: payload ignored (old jobs carry plain text). Profile from `job_profile`, category from `job_category`.
- **Provider**: Gemini (`ProviderRequest::Script`, JSON mode, temperature 0.9).
- **Profile usage**: `name`, `format`, `audience`, `tone`, `language`, `duration_secs`, `topic_brief` (no category only); the category `name`, `description`, `example_topics`; the cast (`enabled_cast`).
- **Process**:
  1. Reads topics of this profile from the last 30 days (`get_recent_topics`, failed productions excluded, across categories).
  2. `build_prompt` (a pure function, unit tested) writes the system prompt and the user prompt: category, spotlight characters (name, topic domain, age, personality, relations), supporting characters (name, profession, age, role, personality, relations) and previous topics.
  3. Parses the answer as `Brief` and runs `validate_brief`: the topic must be non-empty and must not equal a previous topic (trimmed, lowercased; retried otherwise); `angle` is trimmed and `key_points` are trimmed, blanks dropped, at most 4. With a cast, `main_character` must be an enabled spotlight character, every listed name must resolve with `profile.character()` (full name or nickname) and is stored as a full name, duplicates and the main character are removed from the lists. Without a cast all character fields are cleared.
  4. Saves the topic on the production (`save_topic`) and hands off to the Writer.
- **Output**: `Brief`

```json
{
  "topic": "Why is the sky blue?",
  "angle": "The sun hides a whole rainbow inside its light.",
  "key_points": ["Sunlight holds every color", "Air scatters blue light the most"],
  "main_character": "Quốc Khánh",
  "spotlight_characters": [],
  "supporting_characters": ["Nam"]
}
```

### Writer

- **File**: `src/agents/writer.rs`
- **Purpose**: turn the topic into a storyboard of short shots, plus the video's description and hashtags.
- **Input**: `Brief`. Profile from `job_profile`, category from `job_category`.
- **Provider**: Gemini (JSON mode, temperature 0.7).
- **Profile usage**: `name`, `format`, `audience`, `tone`, `visual_style`, `language`, `duration_secs`, `shot_count`, `content_rules`, the cast; the category `structure`.
- **Process**:
  1. `build_prompt` (a pure function, unit tested) writes both prompts. The system prompt has the audience, tone, visual style, the story `structure` of the category (a generic hook / payoff / recap when there is none), the characters of the brief (`Character::describe()` of each, including `Appearance`) or the narrator-only instruction, the allowed motions, transitions and positions (`Motion::ALL`, `Transition::ALL`, `Position::ALL`) and numbered rules.
  2. The rules set a word budget from the length (`duration_min * 2` to `duration_max * 2.5` words), 1-2 dialogue lines of at most 20 words per shot, a hook in shot 1, a payoff or recap in the last shot, every key point in order, and **no description of a character's looks** in `visual_prompt`: `Shot::image_prompt` already adds each character's `visual_template`. Then the cast rules and `profile.content_rules`.
  3. The user prompt has the topic, angle, key points and characters of the brief.
  4. Parses the answer with `Storyboard::from_llm_json` (see below), then `finalize_storyboard`: trims the title (empty = the topic, at most 100 characters) and description, cleans the hashtags (`normalize_hashtags`: no `#`, letters, digits and `_`, no duplicates, at most 5), turns nicknames into full names and any `Narrator` speaker into exactly `Narrator` (without a cast every speaker is `Narrator`).
- **Output**: `Storyboard`

```json
{
  "title": "The Blue Sky",
  "description": "Find out why the sky is blue and not green.",
  "hashtags": ["science", "kids", "sky"],
  "shots": [
    {
      "shot_id": 1,
      "transition": "fade",
      "motion": "zoomin",
      "environment": { "location": "backyard", "time_of_day": "day", "weather": "clear" },
      "camera": { "shot_type": "wide", "angle": "low", "movement": "static" },
      "visual_prompt": "A boy looks up at a bright blue sky",
      "actors": [
        { "character": "Quốc Khánh", "position": "center", "action": "pointing up", "emotion": "amazed" }
      ],
      "dialogues": [
        { "character": "Quốc Khánh", "text": "Why is the sky blue?" }
      ]
    }
  ]
}
```

`Storyboard::from_llm_json` is lenient: motion, transition and position names match case-insensitively and ignoring `_`, `-` and spaces (`ZoomIn`, `zoom_in` become `zoomin`); unknown values fall back to `none`, `fade` and `center`; empty dialogue lines are dropped; shots without dialogue are removed; shots are sorted and renumbered 1..n (ids become folder names). No remaining shot is an error.

`Shot::image_prompt(profile)` builds the image prompt: `profile.visual_style`, the Writer's `visual_prompt`, `Characters:` with each actor's `visual_anchor()` (looked up with `profile.character`), action, emotion and position, the setting, the camera, and "vertical 9:16 composition, subject centered, no text, no captions, no logos". It is capped at 2000 characters.

### Builder

- **File**: `src/agents/builder.rs`
- **Purpose**: generate the assets of every shot and compute the timing.
- **Input**: `Storyboard`
- **Providers**: Cloudflare Workers AI through `ProviderManager` for images. Speech: at runtime the Builder checks that `./tools/piper/piper` and `./tools/models/en_US-lessac-medium.onnx` both exist. If so it runs local Piper; otherwise it logs that and uses ElevenLabs through the provider manager (`ELEVEN_LABS_KEY`, concurrency 2).
- **Profile usage**: `shot.image_prompt(&profile)`; the `Timeline` carries the Storyboard's `description` and `hashtags` on (`timeline_from`); in ElevenLabs mode `profile.character(speaker)` to find the speaker's `voice_id`.
- **Process** (shots run concurrently, bounded by provider concurrency):
  1. Creates `{output}/shot_N/`.
  2. If `image.png` is missing: generates the image, rejects non-image bytes (`helper::is_image`), writes atomically.
  3. If `audio.wav` is missing: synthesizes each dialogue line, with Piper (up to 4 at a time) or ElevenLabs (22.05 kHz 16-bit mono PCM wrapped as WAV; voice is the speaker's `voice_id`, else `config.voice.base_voice`; `config.tts` settings apply), then concatenates the WAV segments with `hound` into `audio.wav.part`, renames it, removes the segments. All segments must have the same WAV format.
  4. Measures the audio length with `ffprobe`.
  5. Computes the timeline. Each clip lasts `speech + Transition::DURATION` (2 s). Speech starts after half of that. Consecutive clips overlap by `Transition::fade_between(prev, current)`, the same value the Renderer uses for `xfade`, so subtitle times match the final video.
- **Output**: `Timeline`

```json
{
  "title": "The Blue Sky",
  "description": "Find out why the sky is blue and not green.",
  "hashtags": ["science", "kids", "sky"],
  "final_path": "./output/20260101/<production_id>/final_video.mp4",
  "video_path": "./output/20260101/<production_id>/video.mp4",
  "subtitle_path": "./output/20260101/<production_id>/subtitle.ass",
  "clips": [
    {
      "shot_id": 1,
      "audio_path": ".../shot_1/audio.wav",
      "visual_path": ".../shot_1/image.png",
      "video_path": ".../shot_1/video.mp4",
      "start_time": 1.0,
      "end_time": 4.2,
      "duration": 5.2,
      "subtitle": "Why is the sky blue?",
      "acrossfade": 0.0,
      "transition": "fade",
      "motion": "zoomin"
    }
  ]
}
```

### Renderer

- **File**: `src/agents/renderer.rs`
- **Purpose**: render the final video with FFmpeg.
- **Input**: `Timeline`
- **Profile usage**: none. Frame size and fps come from `config.video` (1080x1920 at 25 fps). It copies `description` and `hashtags` from the `Timeline` into the `FinalCut` (`final_cut`), also when `final_video.mp4` already exists.
- **Process**:
  1. Checks that `ffmpeg` and `ffprobe` run; rejects an empty timeline.
  2. If `final_video.mp4` exists, returns immediately.
  3. For each clip without `shot_N/video.mp4`: scales and center-crops the image to the frame, applies the `zoompan` filter of the shot's `Motion`, delays the speech by half the transition and pads it with silence, encodes to `video.mp4.part` and renames.
  4. Joins the clips: one clip is re-muxed; several are joined with `xfade` (the previous clip's transition) and `acrossfade` of `Transition::fade_between`.
  5. Writes `subtitle.ass` (one line per clip between `start_time` and `end_time`) and burns it in, producing `final_video.mp4` through `.part`.
- **Output**: `FinalCut`

```json
{ "title": "The Blue Sky", "video_path": "./output/20260101/<production_id>/final_video.mp4" }
```

### Publisher

- **File**: `src/agents/publisher.rs`
- **Purpose**: upload the finished video.
- **Input**: `FinalCut`
- **Profile usage**: `publish.youtube_account`, `publish.youtube_category`, `publish.tags`, `publish.description`, `publish.made_for_kids`.
- **Process**: `publish_metadata` merges the video's own `description` and `hashtags` (from the `FinalCut`) with the profile's: description = video description, profile description and `#tag` line joined by blank lines (`<` and `>` removed, at most 4900 characters); tags = profile tags then hashtags, without duplicates, at most 450 characters in total. `youtube_config` builds the YouTube config from them (with the profile's `youtube_account`) and a TikTok config is built too; then `UploaderManager::upload_all` runs the registered uploaders concurrently. Only YouTube is registered (`main.rs`), so TikTok is skipped. The YouTube uploader gets the token of the config's account with `oauth::get_youtube_token(db, account)` (refreshing it when it expires within 5 minutes), sanitizes the title (no `<` or `>`, at most 100 characters, `Untitled` if empty) and uploads with `privacyStatus: "public"`. Each channel first claims its row in `uploads` (`db.begin_upload`), so a production is published **at most once** per channel: a retry after a published upload only logs "already published", and a retry after an upload whose result is unknown (timeout, lost connection) fails with a message asking the operator to check the channel and delete the row to upload again. An upload that was certainly refused (HTTP error, not connected) removes its row and can be retried. The YouTube video id is stored in `uploads.external_id`. If no uploader succeeded the agent returns an error (retry). Per-channel errors are recorded in the output. `handoff_job` to the Cleaner is the last step.
- **Output**: `DistributionReport`

```json
{ "all_uploaded": true, "any_uploaded": true, "errors": { "youtube": null, "tiktok": null } }
```

### Cleaner

- **File**: `src/agents/cleaner.rs`
- **Purpose**: close the production.
- **Input**: `DistributionReport`
- **Process**: prints any per-channel error, deletes `shot_*/`, `video.mp4` and leftover `.part` files in `DistributionReport.output_dir` (only inside `./output/.../<production_id>`, skipped when `cleanup.keep_intermediates`), completes its job with `DONE` and sets the production status to `completed`.
- **Output**: none.

---

## Providers

`ProviderManager` (`src/provider.rs`) hides provider keys, concurrency and quota handling from agents.

| Provider | Client | Use | Keys (env) | Concurrency |
|---|---|---|---|---|
| `Gemini` | `providers/gemini.rs` | `ProviderRequest::Script` | `GEMINI_KEY` (and `GEMINI_KEY_n`) | 2 |
| `CFWorker` | `providers/cf_worker.rs` | `ProviderRequest::Image` | `CF_WORKER_KEY` + `CF_WORKER_ACCOUNT` (and `_n`) | 10 |
| `ElevenLabs` | `providers/eleven_labs.rs` | `ProviderRequest::Audio` (speech fallback when Piper is not installed) | `ELEVEN_LABS_KEY` (and `ELEVEN_LABS_KEY_n`) | 2 |

Agents use `manager.acquire(&Provider::X)` then `guard.call(request)`. `acquire` returns `None` for an unregistered provider, a provider with no keys or an open circuit; it waits when the concurrency limit is reached or all keys are blocked. `call` uses the key `acquire` picked and, on a quota error (`RequestExceeded`), blocks that key for `retry_after` and tries the next one. Errors are mapped to `ProviderError`. Keys are never logged and never put in URLs (Gemini uses the `x-goog-api-key` header).

---

## Profiles

A `StudioProfile` is one kind of video, loaded from the database with its characters (`DbManager::load_profile`). The catalog (columns, validation, SQL examples) is documented in `docs/catalog.md`. No character is seeded: `profiles.cast_size` and `cast_brief` tell the Producer to design the cast once (`agents/casting.rs`: `build_cast_prompt`, `cast_from_llm_json`, `ensure_cast`; `DbManager::count_characters`, `insert_cast_if_empty`, which locks the profile row). Migration `0004` seeds `kids_life_skills` and `whodunit` (enabled) and `kids_english` and `cultivation_saga` (disabled).

- Every profile with `enabled = TRUE` produces videos; startup stops if none is enabled or one is invalid. `STUDIO_PROFILE` is gone.
- Each profile publishes with its own YouTube login, `profiles.youtube_account` (`oauth_tokens.provider`), and has its own `productions_per_day`.
- `productions.profile` stores the id. Agents call `job_profile(state, job)`.
- The catalog is read per job: editing a profile, category or character applies to the next job without a restart.
- Helpers: `StudioProfile::cast()`, `enabled_cast()`, `has_cast()`, `character(name)` (full name or nickname, enabled characters only), `validate()`.

---

## Design principles

1. **One responsibility per agent.** Plan, write, build, render, publish, clean up. Do not merge stages.
2. **Agents communicate only through job payloads.** The payload is a serialized struct (`ProductionOrder`, `Brief`, `Storyboard`, `Timeline`, `FinalCut`, `DistributionReport`). Anything an agent needs about the production, such as its profile, is read from the database with the production id.
3. **Providers sit behind `ProviderManager`.** Agents ask for a `Provider` and send a `ProviderRequest`. They do not build HTTP calls to LLM or image APIs.
4. **Profile-driven and format-agnostic.** Audience, tone, language, visual style, length, rules and publish metadata come from the profile. Characters and categories come from the database. Agent code does not name a specific show or character.
5. **Errors, not panics.** Agents return `AgentError`. Never `unwrap()` LLM output, provider responses or files. A returned error becomes a retry with backoff and finally a failed production.
6. **Idempotent and atomic.** A retried job must be safe to run again: skip finished assets, write files through `.part` and rename.

---

## Future agents

Ideas that fit the contract (a new `AgentType`, a payload struct, a registry entry in `Studio::new`, a handoff from the previous agent):

- **Reviewer** between Writer and Builder: score or reject a storyboard (safety, length) before spending image credits.
- **Thumbnailer**: generate a cover image from the storyboard.
- **Analytics**: read back view counts and feed topic selection.
- **Cleaner extensions**: delete or archive `output/` folders of completed productions.
