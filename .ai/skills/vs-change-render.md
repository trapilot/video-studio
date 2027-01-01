```
name: vs-change-render
description: "Work on the Renderer agent (src/agents/renderer.rs): FFmpeg clips, zoompan motion, xfade joins, ASS subtitles. Use when changing the video look, transitions, subtitles or fixing FFmpeg errors."
config:
  scope: workspace
  tags:
    - renderer
    - ffmpeg
    - video
    - pipeline
```

## Purpose

Change or debug the FFmpeg rendering of the final video. The code is `src/agents/renderer.rs`; the filters are `Motion::ffmpeg_filter` and `Transition` in `src/entities/storyboard.rs`. The pool size is 1.

### Contract

- Input: `Timeline`. Output (handoff to the Publisher): `FinalCut { title, video_path }`, where `video_path` is `final_video.mp4`.
- Needs `ffmpeg` and `ffprobe` on PATH (`ffmpeg_check`). An empty timeline is an error.
- Frame size, fps and subtitle burn-in come from `config.video` (1080x1920, 25 fps, `burn_subtitles`).

### How it works

1. If `final_video.mp4` exists, everything is skipped.
2. `render_clip` per shot (skips an existing `shot_N/video.mp4`): scale and center-crop to the frame, `zoompan` per `Motion`, delay the speech by half the transition (`adelay`) and pad with silence (`apad`), encode to `.part`, rename.
3. `join_clips`: one clip is re-muxed; otherwise `xfade` (the previous clip's transition) plus `acrossfade`, both of length `Transition::fade_between`.
4. `build_ass` writes `subtitle.ass`. With `burn_subtitles` it is burned in with the `subtitles=` filter; otherwise the joined video is copied. Both produce `final_video.mp4` through `.part`.

## Steps

1. Read `src/agents/renderer.rs` and the `Motion` and `Transition` implementations.
2. Make the change.
3. Delete `shot_N/video.mp4` or `final_video.mp4` of a test production to force a re-render.
4. Run `cargo check` and `cargo test`.
5. Run the real render test on generated assets (no API calls, needs ffmpeg and ffprobe): `cargo test renders -- --ignored`.

## Rules

- Every clip must share size, fps, pixel format and audio layout or `xfade` fails: keep the scale/crop, `format=yuv420p` and `aformat` in `render_clip`.
- Keep `Transition::fade_between` as the single source of the overlap, shared with the Builder's subtitle timing.
- ASS header lines must not be indented (libass).
- Escape paths used inside filters with `escape_filter_path`.
- Write outputs through `helper::part_path` and `helper::commit_part`.
