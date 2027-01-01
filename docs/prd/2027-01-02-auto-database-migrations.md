# PRD: create the database and apply migrations at startup

## Goal and background

Today the user must run `createdb video_studio` by hand, and `DbManager::with_options` (`src/db.rs`) executes `migrations/schema_01.sql` at every startup. That file can only create what is missing, so any change to an existing table means dropping the database, which also deletes the stored YouTube login. `migrations/schema_02.sql` exists but is empty and never used.

The studio should create its database when it is missing and apply every new migration once.

## Scope

- Create the database named in `DATABASE_URL` when it does not exist.
- Apply pending files of `migrations/` in order, once each, at every startup.
- Keep databases made by the previous code working, without data loss.
- Update the docs.

## Non-goals

- No down migrations, no CLI, no separate migration command, no automatic schema diffing.
- No change to tables, queries, payloads or `APP_VERSION`.
- No creation of the PostgreSQL server or role.

## Design

Use sqlx's built-in migrator (`sqlx::migrate!`), which is already available through the default features. It records name, checksum and time in the table `_sqlx_migrations`, takes an advisory lock, and runs each migration in its own transaction.

### Migrations

- `git mv migrations/schema_01.sql migrations/0001_schema.sql`, content unchanged. sqlx needs `<number>_<name>.sql`. Its statements are `IF NOT EXISTS`, so a database made by the previous code accepts it and is tracked from then on.
- `git rm migrations/schema_02.sql` (empty).
- New `.gitattributes` with `migrations/*.sql text eol=lf`. The checksum covers the raw bytes, and `core.autocrlf` on Windows would otherwise give a different checksum than Linux for the same file. Make sure the working copy of `0001_schema.sql` has LF endings.
- New `build.rs` printing `cargo:rerun-if-changed=migrations`. Without it cargo does not notice a newly added file and the binary misses it.

### `src/db.rs`

- `static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();` (default path `./migrations`).
- `with_options(options)`:
  1. Call `connect_pool(options.clone())` (max 10 connections, as now).
  2. If it fails with SQLSTATE `3D000` (database does not exist), call `create_database(&options)` and connect again. Any other error is returned unchanged. Connecting first means a role without access to the `postgres` database still works when the database exists.
  3. `MIGRATOR.run(&pool).await?` (`MigrateError` converts into `sqlx::Error`).
- `create_database(options: &PgConnectOptions) -> Result<(), sqlx::Error>`:
  - The name is `options.get_database()`, or the user name when the URL has none (PostgreSQL's own default). If sqlx makes that awkward, return a configuration error that says `DATABASE_URL` must name a database.
  - Connect one `PgConnection` to the maintenance database `postgres` with the same options.
  - Run `CREATE DATABASE "<name>" ENCODING 'UTF8' TEMPLATE template0`, name quoted with `"` doubled. UTF8 is explicit because a Windows cluster may default to WIN1252, which cannot store Vietnamese names.
  - Ignore `42P04` (already exists) and `23505` (concurrent creation). Close the connection.
  - Log `🗄️  [Database] Created database <name>`. Never log the URL.
- Remove `SCHEMA_LOCK_ID`, the manual lock and transaction, and the commented-out date code there.
- Public method names and signatures stay.

### Tests in `src/db.rs`

Ignored ones use the existing `#[ignore = "needs TEST_DATABASE_URL"]` and have `postgres` in the name.

- `migrations_are_numbered_and_lf` (no database): `MIGRATOR` has at least one migration, versions are strictly increasing, and no migration SQL contains `\r`.
- `postgres_creates_missing_database`: connect with options for a random database name that holds a double quote or uppercase letter (proves quoting); assert it works, server encoding is UTF8, a production can be created, and a second `with_options` succeeds and keeps it. Drop the database at the end.
- `postgres_concurrent_first_start`: several `with_options` at once on one missing database all succeed. Drop it at the end.
- `postgres_adopts_untracked_database`: in a `TestDb`, insert a production, drop `_sqlx_migrations`, reconnect; the row survives and the migration is recorded again.
- `postgres_changed_migration_is_refused`: in a `TestDb`, alter the stored checksum of version 1; `with_options` returns an error.
- Keep the existing tests; `postgres_schema_applies_twice` also asserts that `_sqlx_migrations` has one row per migration.

### Docs

`README.md` (prerequisites, quick start, project tree, "The database"), `AGENTS.md` (Tables heading), `CLAUDE.md` (requirements, code map, state section, `TEST_DATABASE_URL` role needs `CREATEDB`), `.env.example` comment. Content:

- The database is created on first start; the role needs `CREATEDB` for that, otherwise run `createdb` once.
- To change the schema, add `migrations/NNNN_name.sql` with the next number. Never edit or delete a migration that was already applied: startup stops with an error. No more dropping the database.
- Remove every statement that this makes false. Do not edit older PRDs.

## Edge cases and risks

- A failing migration is rolled back and the studio stops at startup; earlier ones stay applied.
- An older binary on a newer database is refused by sqlx (applied migration missing). This is intended.
- A mistyped database name in `DATABASE_URL` now creates an empty database; the log line makes that visible.
- Migrations must not contain statements that cannot run in a transaction unless the file starts with `-- no-transaction`.

## Acceptance criteria

1. Empty server: one start creates the database and all tables.
2. Second start applies nothing and keeps data.
3. A database from the previous code keeps its rows and becomes tracked.
4. Concurrent first starts all succeed.
5. An edited applied migration stops startup with an error.
6. No doc still says to run `createdb` as a required step, to edit `schema_01.sql`, or to drop the database for a schema change.

## Verification

```bash
cargo check
cargo clippy
cargo test
TEST_DATABASE_URL=postgres://... cargo test postgres -- --ignored
grep -rnE "schema_0[12]|dropdb" README.md AGENTS.md CLAUDE.md .env.example .ai src   # no output
```

The database tests run against a throwaway PostgreSQL 16 cluster, never against the user's server.
