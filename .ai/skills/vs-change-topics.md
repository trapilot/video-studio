```
name: vs-change-topics
description: "Work on the Planner agent (src/agents/planner.rs): topic and cast selection, topic dedup, Brief validation. Use when changing how topics or characters are chosen, or when the Planner fails or repeats topics."
config:
  scope: workspace
  tags:
    - planner
    - llm
    - pipeline
```

## Purpose

Change or debug how the studio picks a topic and a cast for a new video. The code is `src/agents/planner.rs` (`PlannerAgent`, `validate_brief`); the pool size is 10.

### Contract

- Input: the job payload is ignored. The profile comes from `job_profile(state, job)`.
- Calls Gemini in JSON mode through `ProviderManager`.
- Output (handoff to the Writer): `Brief { topic, main_character, spotlight_characters, supporting_characters }`.
- The topic is saved on the production (`db.save_topic`) after the handoff.

### How it works

- The system prompt is built from `profile.name`, `format`, `audience`, `tone` and `language`. The user prompt lists `PREVIOUS TOPICS` and asks to "Create {topic_brief}".
- Previous topics come from `db.get_recent_topics(profile.id, 30, 30)`: same profile, last 30 days, at most 30, failed productions excluded. A query error is treated as an empty history.
- With a cast (`profile.has_cast()`) the prompt lists spotlight characters (name, topic_domain, age, personality, relations) and relation characters (name, profession, age, role, personality, relations).
- `validate_brief`: an empty topic is an error. With a cast, the main character must be an enabled `spotlight` character and every name must resolve with `profile.character()` (nickname accepted, full name stored). Without a cast all character fields are cleared.

## Steps

1. Read `src/agents/planner.rs`, `src/entities/profile.rs` and `data/characters/README.md`.
2. Make the change in the prompt or in `validate_brief`. Take audience, language and cast from the profile.
3. If `Brief` changes, remember it is the Writer's input: add fields with `#[serde(default)]` or bump `APP_VERSION` in `src/db.rs`.
4. Run `cargo check` and `cargo test` (tests in `agents::planner::tests`).

## Rules

- Never hardcode a cast, audience or language: use the profile.
- An unusable LLM answer returns `AgentError::Decode` or `AgentError::Execute`, so the job is retried with backoff. `max_retry` (3) is the total number of attempts. Never `unwrap()` the answer.
- Dedup is per `profile.id`. Renaming a profile id loses its topic history.
- The handoff happens before `save_topic`; keep this in mind when reordering or adding steps, because a retried job runs the whole agent again.
- Do not `cargo run` without the user's OK: it calls paid APIs and uploads publicly.
