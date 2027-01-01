# PRD: PostgreSQL storage and `.ai/` agents and skills

## Goal and background

1. The studio stores its queue, productions and OAuth tokens in a local SQLite file (`data_history.db`). Move this to PostgreSQL.
2. Recreate the project's agents and skills under `.ai/agents` and `.ai/skills`, using the formats in `templates/AGENT.md` and `templates/SKILL.md`.

## Non-goals

- No data migration tool: the project is not deployed and there is no local `data_history.db`.
- No SQLite fallback and no dual backend.
- No change to agent behaviour, payloads, profiles, providers or uploaders.
- `.claude/skills/` stays (Claude Code only loads skills from there). Only its stale SQLite facts are corrected.
- No multi-instance support: one studio process per database (see Risks).

## Part A: PostgreSQL

### Design

- **Dependency**: in `Cargo.toml` replace the sqlx `sqlite` feature with `postgres`. Keep the other features.
- **Configuration**: new required env var `DATABASE_URL` (`postgres://user:password@localhost:5432/video_studio`). Missing or blank stops startup with a message that names the variable. Never print the URL: it holds the password.
- **`DbManager`** (`src/db.rs`):
  - `pool: PgPool`.
  - `new(db_url: &str)` parses the URL into `PgConnectOptions` and calls `with_options(options)`, which connects (max 10 connections) and applies the schema.
  - Every public method keeps its name and signature.
- **Schema** (`migrations/schema_01.sql`), PostgreSQL syntax:
  - Every statement is idempotent (`CREATE TABLE IF NOT EXISTS`, `CREATE INDEX IF NOT EXISTS`), because it now runs at every startup.
  - Applied with `sqlx::raw_sql` in one transaction that first takes `pg_advisory_xact_lock(<constant>)`: concurrent `CREATE ... IF NOT EXISTS` can fail with a duplicate key error.
  - Timestamps and counters that Rust reads as `i64` are `BIGINT` (PostgreSQL `INTEGER` is 4 bytes and does not decode into `i64`).
  - `retry_count` and `max_retry` are `NOT NULL` with the same defaults.
  - `version` becomes `INTEGER NOT NULL`; `APP_VERSION` and `Job.version` become `i32` (PostgreSQL has no `u8`).
  - The reserved column name `limit` in `providers` must be double-quoted.
  - Remove the fixed 2 s sleep and the file creation code.
- **Queries**:
  - Placeholders become `$1..$n`, numbered in bind order.
  - `claim_job`: the inner `SELECT` gets `FOR UPDATE SKIP LOCKED`, so concurrent claims never return the same job. Keep `WHERE id = (subquery)`, not `IN`.
  - `agent_is_busy`: `EXISTS` returns `bool`.
  - `get_recent_topics`: bind the limit as `i64`.
- **Failure behaviour, now that the DB is reached over a connection** (`src/studio.rs`):
  - `count_productions_today().await.unwrap_or(0)` becomes `unwrap_or(i64::MAX)`: a transient DB error must not look like "no video made today" and exceed the daily limit (paid APIs, public uploads).
  - `dispatch` logs a `claim_job` error (`🔴 Claim job ERR: ...`) before its existing 5 s sleep. Today the error is swallowed.

### Tests

- DB tests need a real server, given by `TEST_DATABASE_URL`. They never read `DATABASE_URL`.
- They are `#[ignore = "needs TEST_DATABASE_URL"]`, so a plain `cargo test` reports them as ignored instead of silently passing. Their names contain `postgres`, so `cargo test postgres -- --ignored` runs only them. Running them without the variable panics with a clear message.
- Isolation: a `#[cfg(test)] pub mod test_support` in `src/db.rs` creates a uniquely named schema, connects with `search_path` set to it through `PgConnectOptions::options`, and drops only that schema at the end. The `oauth.rs` test uses the same helper.
- Convert the two existing DB tests (`db::tests::queue_topics_backoff_and_recovery`, `oauth::tests::half_finished_login_is_not_authorized`), keeping every assertion, and add:
  - concurrent claims: 20 jobs, more than 20 concurrent `claim_job` calls on the pool; repeat until 20 are claimed; all ids distinct;
  - applying the schema twice keeps existing rows;
  - `agent_is_busy` is true with a pending job and false after it completes.

### Files

`Cargo.toml`, `Cargo.lock`, `migrations/schema_01.sql`, `src/db.rs`, `src/main.rs`, `src/models/job.rs`, `src/studio.rs`, `src/oauth.rs` (test only), `.env.example`, `README.md`, `AGENTS.md`, `CLAUDE.md`, `.claude/skills/debug-production/SKILL.md`.

Docs: replace every SQLite and `data_history.db` statement. Document `DATABASE_URL`, creating the database (`createdb video_studio`), the test command, that the schema is applied at every startup but never alters an existing table (change `schema_01.sql`, then drop and recreate the local database), and `psql "$DATABASE_URL"` with `to_timestamp(...)` in the debug skill. Percent-encode special characters in the password; use `?sslmode=require` for a remote server, since the database holds OAuth tokens.

### Acceptance criteria

- `cargo check`, `cargo clippy` (no new warnings) and `cargo test` pass.
- `cargo test postgres -- --ignored` passes against a real PostgreSQL 16 and leaves no schema behind.
- No SQLite reference remains in code or docs outside this PRD, and `cargo tree -i sqlx-sqlite` finds nothing (`Cargo.lock` still lists it as an optional dependency of sqlx).

## Part B: `.ai/agents` and `.ai/skills`

### Layout

One flat file per item, named like its `name` field, with the prefix `vs-`. Agents are roles that own an area of the code; skills are actions.

| Agent | Owns | Skills (besides `vs-verify-change`) |
|---|---|---|
| `vs-engine` | scheduler, queue, `src/db.rs`, `src/models/`, `migrations/`, Producer, Cleaner | `vs-change-database`, `vs-debug-production` |
| `vs-content` | Planner, Writer, `src/entities/`, `data/characters/` | `vs-change-topics`, `vs-change-storyboard`, `vs-add-profile` |
| `vs-media` | Builder, Renderer, `src/provider.rs`, `src/providers/` | `vs-change-assets`, `vs-change-render`, `vs-add-provider` |
| `vs-publishing` | Publisher, `src/uploader.rs`, `src/uploaders/`, `src/oauth.rs` | `vs-change-upload`, `vs-debug-production` |
| `vs-reviewer` | nothing: reviews diffs and runs checks, never edits | every `vs-change-*` skill |

Skills from `.claude/skills`: `planner-agent` -> `vs-change-topics`, `writer-agent` -> `vs-change-storyboard`, `builder-agent` -> `vs-change-assets`, `renderer-agent` -> `vs-change-render`, `publisher-agent` -> `vs-change-upload`; `add-profile`, `add-provider` and `debug-production` only get the prefix. New: `vs-change-database` and `vs-verify-change` (checks and shared code rules, so agents do not repeat them).

### Format

- Follow the templates literally, including the metadata block delimited by triple backticks on the first line, the key names and their order, and the section headings (`## 1. Responsibilities`, `## 2. Workflow`, `## 3. Restrictions` for agents; `## Purpose`, `## Steps`, `## Rules` for skills). Use `###` subsections inside them for detail.
- The metadata block must be valid YAML. Quote any value that contains `: `.
- Agents: `name` equals the file name (`vs-content`), `runtime-id: claude`, `model: claude-sonnet-5-5`, `thinking-level: medium` (`vs-reviewer`: `claude-opus-5-5`, `high`), `max-concurrent-tasks: 1`, `default-assignee: false`. `env`, `integrations` and `mcp-config` as in the template. Two conversation starters specific to the stage.
- Skills: `config.scope: workspace` and relevant tags. Keep every technical fact of the `.claude/skills` version, checked against the code; correct the ones that are wrong. `vs-debug-production` describes PostgreSQL.
- Every agent states: no `cargo run`, uploads, OAuth flow or paid API call without the user's OK. The other shared code rules live in `vs-verify-change`.

### Acceptance criteria

- 5 agents and 10 skills; every metadata block parses as YAML; every skill an agent lists exists; every file path mentioned exists.

## Risks and edge cases

- **Two studios on one database**: `recover_interrupted_jobs` requeues every `processing` job at startup, so a second instance would re-run the first one's jobs and could upload twice. Document: one running studio per database.
- **Schema drift**: `IF NOT EXISTS` does not alter an existing table. Documented above.
- **Secrets**: connection errors must not include the URL.

## Verification

```bash
cargo check
cargo clippy
cargo test
TEST_DATABASE_URL=postgres://... cargo test postgres -- --ignored
```
