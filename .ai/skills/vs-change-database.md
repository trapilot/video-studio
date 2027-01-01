```
name: vs-change-database
description: "Change the PostgreSQL storage: schema (migrations/schema_01.sql), queries in src/db.rs, row types in src/models/, or a job payload. Use when adding a column, table or query, or when a payload struct changes."
config:
  scope: workspace
  tags:
    - database
    - postgres
    - queue
```

## Purpose

Change how the studio stores its state without losing jobs or claiming one twice. `DbManager` (`src/db.rs`) is the only code that runs SQL; row types are in `src/models/`.

### How it works

- Tables: `productions`, `jobs`, `oauth_tokens`, and `providers` (reserved, not read by code).
- `DATABASE_URL` is required. `DbManager::new` connects (at most 10 connections) and applies `migrations/schema_01.sql` at every startup, in one transaction that holds an advisory lock.
- The schema only creates what is missing. It never alters an existing table.
- `claim_job` selects with `FOR UPDATE SKIP LOCKED`, so concurrent claims get different jobs.
- A job payload is the JSON of the previous agent's output struct. Only jobs with `version = APP_VERSION` are claimed or counted busy.

## Steps

1. Read `src/db.rs`, `src/models/` and `migrations/schema_01.sql`.
2. Schema change: edit `migrations/schema_01.sql` and the matching struct and queries. The project is not deployed, so the local database is then dropped and recreated (`dropdb video_studio`, `createdb video_studio`). That deletes the stored YouTube login: ask the user first.
3. Payload change: add fields as `Option<T>` or `#[serde(default)]` so queued jobs still decode. For an incompatible change bump `APP_VERSION`; older jobs are then ignored.
4. Add a test that uses `test_support::TestDb`, is marked `#[ignore = "needs TEST_DATABASE_URL"]` and has `postgres` in its name.
5. Run the checks of `vs-verify-change`, including the database tests.

## Rules

- Keep every schema statement idempotent (`IF NOT EXISTS`).
- Use `BIGINT` for values read as `i64` and `INTEGER` for `i32`; PostgreSQL does not convert between them and has no unsigned types.
- Use bound parameters (`$1`, `$2`, ...), never values formatted into the SQL text. Quote reserved names such as `"limit"`.
- Keep `FOR UPDATE SKIP LOCKED` in `claim_job`.
- Timestamps are Unix seconds (`i64`).
- On a database error do nothing costly: callers must not read an error as zero or empty when that starts a production.
- Tests use `TEST_DATABASE_URL` only, never `DATABASE_URL`.
- Never log `DATABASE_URL` or token columns.
