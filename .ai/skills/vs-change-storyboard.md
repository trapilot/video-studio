```
name: vs-change-storyboard
description: "Work on the Writer agent (src/agents/writer.rs) and the Storyboard types: prompt rules, Motion/Transition/Position enums, lenient LLM JSON parsing, image prompts. Use when changing the script prompt, shot schema or enums."
config:
  scope: workspace
  tags:
    - writer
    - storyboard
    - llm
    - pipeline
```

## Purpose

Change or debug how a topic becomes a storyboard. The code is `src/agents/writer.rs`; types and parsing are in `src/entities/storyboard.rs`. The pool size is 2.

### Contract

- Input: `Brief`. Output (handoff to the Builder): `Storyboard { title, shots: [Shot] }`.
- `Shot`: `shot_id`, `visual_prompt`, `motion`, `transition`, `actors[]` (character, position, action, emotion), `dialogues[]` (character, text), `environment`, `camera`.

### How it works

- With a cast, the prompt contains `Character::describe()` of each chosen character (every non-empty field plus `Appearance` from `visual_template`). Without a cast it requires the speaker `Narrator` (`NARRATOR`) and allows empty `actors`.
- Numbered rules are the generic rules (language, `duration_secs`, `shot_count`, one idea per shot, text-free visuals, 9:16 framing), then the cast rules, then `profile.content_rules`.
- Allowed motions, transitions and positions are printed from `Motion::ALL`, `Transition::ALL` and `Position::ALL`. The prompt also has hand-written motion and transition guidelines that use those names.
- `Storyboard::from_llm_json` parses leniently: enum names match ignoring case, `_`, `-` and spaces; unknown values fall back to `none`, `fade` and `center`; empty dialogue lines and dialogue-less shots are dropped; shots are sorted and renumbered 1..n. No remaining shot is an error.
- `Shot::image_prompt(profile)` joins `visual_style`, `visual_prompt`, each actor's `visual_anchor()` with action, emotion and position, the setting, the camera and the "vertical 9:16 ... no text" suffix. It is capped at 2000 characters.

## Steps

1. Read `src/agents/writer.rs` and `src/entities/storyboard.rs`.
2. Change the prompt, the schema or the enums.
3. A new `Motion`, `Transition` or `Position` variant needs: the enum variant, an entry in `ALL`, lowercase `Display`/`FromStr` (strum) and serde names, plus a `zoompan` filter in `ffmpeg_filter` for a motion, or an `ffmpeg_name` (a valid FFmpeg xfade name) for a transition.
4. A new `Shot` field must be `Option<T>` or `#[serde(default)]` so queued jobs still decode.
5. Run `cargo check` and `cargo test` (`storyboard_parsing_is_lenient_and_safe`, `image_prompt_uses_style_shot_and_character_look`).

## Rules

- Do not tell the LLM names the enums cannot parse, including in the guidelines.
- Keep the prompt generic: no show- or character-specific text. That belongs in the profile or the character files.
- Parse LLM output leniently and never `unwrap()` it.
- No real Gemini calls without the user's OK.
