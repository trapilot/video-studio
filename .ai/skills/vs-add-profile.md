```
name: vs-add-profile
description: Add a new studio profile (video type) in src/entities/profile.rs, optionally with a cast in data/characters/<id>/. Use when the user wants a new kind of video.
config:
  scope: workspace
  tags:
    - profile
    - characters
    - configuration
```

## Purpose

Add a new kind of video. A profile defines what the studio produces; agent code is format-agnostic, so a new type needs no agent changes.

## Steps

1. In `src/entities/profile.rs`, append a `StudioProfile` to `PROFILES` with: `id`, `name`, `format`, `audience`, `tone`, `topic_brief`, `language`, `visual_style`, `duration_secs: (u16, u16)`, `shot_count: (u8, u8)`, `content_rules: &[&str]` and `publish: PublishProfile { description, tags, youtube_category, made_for_kids }`.
2. Optional cast: create `data/characters/<id>/` with `NN_name.toml` files, at least one with `spotlight = true` (see `data/characters/README.md`). For narrator-only, create nothing.
3. Run `cargo check` and `cargo test` (a test validates ids, durations and shot counts; the character loader test reads the repository data).
4. Select it with `STUDIO_PROFILE=<id>`. An unknown id stops startup. Only new productions use it; existing ones keep their stored profile.

## Rules

- `id` is a unique lowercase slug (`[a-z0-9_]`). It is stored in `productions.profile` and used as a folder name: never rename it.
- `format` completes "producing ...". `topic_brief` completes "Create ...". Both are pasted into prompts.
- A shot is about 3-5 s of speech: choose `shot_count` to match `duration_secs`.
- `visual_style` prefixes every image prompt, which already ends with "no text, no captions, no logos".
- Set `made_for_kids: true` for anything aimed at children.
- A character folder name must equal a profile id, or startup fails.
- A language other than English makes the Builder use ElevenLabs even when Piper is installed.
- Do not `cargo run` without the user's OK (paid APIs, public uploads).
