```
name: vs-change-assets
description: "Work on the Builder agent (src/agents/builder.rs): per-shot image and speech generation (Cloudflare, Piper or ElevenLabs), asset layout, timeline and subtitle timing. Use when changing assets, TTS or timing."
config:
  scope: workspace
  tags:
    - builder
    - image
    - tts
    - pipeline
```

## Purpose

Change or debug how the assets and timing of each shot are produced. The code is `src/agents/builder.rs`. The pool size is 1; the shots of one production run concurrently.

### Contract

- Input: `Storyboard`. Output (handoff to the Renderer): `Timeline { title, final_path, video_path, subtitle_path, clips: [Clip] }`.
- Assets are `shot_N/image.png`, `shot_N/audio.wav` and `shot_N/video.mp4` under `db.production_output_path` (`ShotAssets`). The Renderer produces `video.mp4` later.

### How it works

- Image: `shot.image_prompt(profile)` goes to `Provider::CFWorker` (flux-1-schnell, settings in `config.image`), then `helper::is_image`, then `helper::write_atomic`. The seed is fixed per production (`stable_seed` of the output path), so any account or key gives the same image.
- Speech engine (`TtsEngine::detect`): Piper when `./tools/piper/piper` and `./tools/models/en_US-lessac-medium.onnx` are both files and the profile language is English. Otherwise ElevenLabs through the provider manager (voice = the speaker's `voice_id`, else `config.voice.base_voice`; settings in `config.tts`). The choice is logged once.
- Each dialogue line is synthesized separately (up to 4 at a time). Both engines give 22.05 kHz mono WAV; segments are concatenated with `hound` into `audio.wav.part`, renamed, and removed.
- Duration comes from `ffprobe`. Each clip lasts `speech + Transition::DURATION` (2 s), speech starts at half of it, and clips overlap by `Transition::fade_between(prev, cur)`. `start_time` and `end_time` are subtitle times in the final video.
- Existing `image.png` and `audio.wav` are skipped, so retries are idempotent.

## Steps

1. Read `src/agents/builder.rs` (and `src/provider.rs` if the provider call changes).
2. Make the change. For timing, change `Transition::fade_between` in `src/entities/storyboard.rs`, which the Renderer also uses.
3. Write every asset atomically (`helper::write_atomic`, or `helper::part_path` plus `helper::commit_part`).
4. Run `cargo check` and `cargo test`.

## Rules

- The Builder's overlap must match the Renderer's `xfade` and `acrossfade` offsets.
- Never leave a truncated asset: a retry would skip it.
- Propagate errors; never ignore a failed image or audio file.
- All WAV segments of a shot must have the same format.
- Images are generated without a size (the model's square default); the Renderer center-crops them to 9:16.
- `tools/` is gitignored. The Piper check looks for a file named exactly `piper`, so a Windows `piper.exe` alone is not detected. Without Piper, `ELEVEN_LABS_KEY_1` is needed.
- Real image or TTS calls spend quota: ask the user first.
