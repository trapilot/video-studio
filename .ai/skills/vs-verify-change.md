```
name: vs-verify-change
description: "Check a change before reporting it done: which cargo checks and tests to run, and the code rules shared by the whole project. Use after every code, schema or character data change, and when reviewing a diff."
config:
  scope: workspace
  tags:
    - testing
    - review
    - conventions
```

## Purpose

Prove that a change works without spending credits or publishing anything, and keep it within the project's shared code rules.

## Steps

1. Always run `cargo check`, `cargo clippy` (no new warnings) and `cargo test`.
2. For changes to `src/db.rs`, `src/models/`, `src/oauth.rs` or `migrations/`, also run the database tests. They need a PostgreSQL server and a role that may create schemas:

```bash
TEST_DATABASE_URL=postgres://user:password@localhost:5432/video_studio_test cargo test postgres -- --ignored
```

3. For changes to `src/agents/renderer.rs`, `Motion` or `Transition`, also run the real render on generated assets. It needs `ffmpeg` and `ffprobe` on PATH:

```bash
cargo test renders -- --ignored
```

4. Read the diff once more against the rules below.
5. Update `README.md`, `AGENTS.md` and `CLAUDE.md` if they describe the changed behaviour.
6. Report the commands and their results. A plain `cargo test` lists the database and render tests as ignored: if they apply and could not run, say so.

## Rules

- Never use `cargo run` as a test: it calls paid APIs, may open the OAuth login and uploads videos publicly. Ask the user first.
- Write every code comment, doc comment and commit message in English.
- Never `unwrap()` external data (LLM output, provider responses, files, database rows). Agents return `AgentError`, internal helpers `Result<T, String>`, providers `ProviderError`.
- Never log secrets (API keys, tokens, `DATABASE_URL`) or put keys in URLs. Use `e.without_url()` on reqwest errors.
- Write generated files with `helper::write_atomic`, or `helper::part_path` plus `helper::commit_part`. A retried job must be safe to run again.
- Logs are emoji-prefixed `println!` lines per agent, such as `🔧 [Builder]`.
- Never weaken or delete a test to make it pass.
