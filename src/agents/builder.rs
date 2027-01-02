
use std::sync::Arc;
use async_trait::async_trait;
use futures::StreamExt;
use futures::TryStreamExt;

use crate::AppState;
use crate::agent::*;
use crate::models::*;
use crate::entities::*;
use crate::provider;
use crate::config;
use crate::helper;


#[derive(Debug, Clone)]
pub struct ShotAssets {
    pub root_path: String,
    pub image_path: String,
    pub audio_path: String,
    pub video_path: String,
}

pub struct ProducedShot {
    pub shot_id: u32,
    pub image_path: String,
    pub audio_path: String,
    pub video_path: String,
    pub subtitle: String,
    pub duration: f64,
    pub motion: Motion,
    pub transition: Transition,
}

impl ShotAssets {
    pub fn new(base: &str, shot_id: u32) -> Self {
        let root = format!("{base}/shot_{shot_id}");

        Self {
            image_path: format!("{root}/image.png"),
            audio_path: format!("{root}/audio.wav"),
            video_path: format!("{root}/video.mp4"),
            root_path: root,
        }
    }

    pub async fn create_dir_all(&self) -> Result<(), String> {
        tokio::fs::create_dir_all(&self.root_path)
            .await
            .map_err(|e| format!("create {}: {}", self.root_path, e))
    }
}

pub struct BuilderAgent;

#[async_trait]
impl Agent for BuilderAgent {
    async fn run(&self, state: &Arc<AppState>, job: &Job) -> Result<(), AgentError> {
        println!("🔧 [Builder] Generating assets...");
        
        let storyboard: Storyboard =
            serde_json::from_str(&job.payload)
            .map_err(|e| AgentError::Decode(e.to_string()))?;

        let profile = job_profile(state, job).await?;
        let output_path = state.services.db
            .production_output_path(&job.production_id)
            .await
            .map_err(|e| AgentError::Execute(e.to_string()))?;

        let timeline: Timeline = self.execute(
                &state,
                profile.clone(),
                &storyboard,
                output_path,
            )
            .await
            .map_err(|e| AgentError::Execute(e.to_string()))?;

        let payload = serde_json::to_string(&timeline)
            .map_err(|e| AgentError::Encode(e.to_string()))?;

        state.services.db
            .handoff_job(job, AgentType::Renderer, payload)
            .await
            .map_err(|e| AgentError::Handoff(e.to_string()))?;

        Ok(())
    }
}

impl BuilderAgent {
    async fn execute(
        &self,
        state: &Arc<AppState>,
        profile: Arc<StudioProfile>,
        storyboard: &Storyboard,
        target_path: String
    ) -> Result<Timeline, String> {
        // One seed per production: the same prompt then gives the same image on any
        // Cloudflare account/key, so retries and key rotation stay consistent.
        let seed = stable_seed(&target_path);

        let mut tasks = tokio::task::JoinSet::new();

        for shot in storyboard.shots.iter().cloned().filter(|shot| !shot.dialogues.is_empty()) {
            let providers = state.services.providers.clone();
            let config = state.config.clone();
            let target_path = target_path.clone();
            let profile = profile.clone();

            {
                tasks.spawn(async move {
                    let assets = ShotAssets::new(&target_path, shot.shot_id);
                    assets.create_dir_all().await?;

                    let exists_image = tokio::fs::try_exists(&assets.image_path).await.unwrap_or(false);
                    let exists_audio = tokio::fs::try_exists(&assets.audio_path).await.unwrap_or(false);
                    
                    if !exists_image {
                        text_to_image(
                            shot.image_prompt(&profile),
                            seed,
                            assets.clone(),
                            config.clone(),
                            providers.clone()
                        ).await.map_err(|e| format!("Shot {} image: {}", shot.shot_id, e))?;
                    }

                    if !exists_audio {
                        text_to_audio(
                            shot.dialogues.clone(),
                            assets.clone(),
                            &profile,
                            config.clone(),
                            providers.clone()
                        ).await.map_err(|e| format!("Shot {} audio: {}", shot.shot_id, e))?;
                    }
                    
                    let duration = get_audio_duration(&assets.audio_path).await?;

                    Ok::<_, String>(ProducedShot {
                        shot_id: shot.shot_id,
                        image_path: assets.image_path,
                        audio_path: assets.audio_path,
                        video_path: assets.video_path,
                        subtitle: shot.dialogues
                            .iter()
                            .map(|d| d.text.as_str())
                            .collect::<Vec<_>>()
                            .join(" "),
                        duration,
                        transition: shot.transition,
                        motion: shot.motion,
                    })
                });
            }
        }

        // A failing shot stops the others (they would keep calling paid APIs).
        let mut produced_shots = join_all_or_abort(tasks).await?;

        produced_shots.sort_by_key(|v| v.shot_id);
        
        if produced_shots.is_empty() {
            return Err("No shots to build".to_string());
        }

        let transition_duration = Transition::DURATION;

        // Each clip is padded by the transition length: speech starts after half of
        // it (adelay) and the rest is silence. Consecutive clips overlap by
        // `Transition::fade_between` (the same value the Renderer uses for xfade),
        // so each clip starts where the previous one ends minus that overlap.
        // start/end_time are when the speech is heard in the final video, for subtitles.
        let mut clip_start = 0.0;
        let mut prev_duration: Option<f64> = None;
        let mut clips = Vec::new();
    
        for shot in produced_shots {
            let duration = shot.duration + transition_duration;
            // Overlap with the previous clip (none for the first one).
            let fade = prev_duration.map(|p| Transition::fade_between(p, duration)).unwrap_or(0.0);
            clip_start -= fade;
            let start_time = clip_start + transition_duration / 2.0;
            let end_time = start_time + shot.duration;
            clip_start += duration;
            prev_duration = Some(duration);

            clips.push(Clip {
                shot_id: shot.shot_id,
                visual_path: shot.image_path,
                audio_path: shot.audio_path,
                video_path: shot.video_path,
                subtitle: shot.subtitle,
                duration,
                start_time,
                end_time,
                acrossfade: fade,
                transition: shot.transition,
                motion: shot.motion,
            });
        }

        Ok(timeline_from(storyboard, clips, &target_path))
    }
}

/// The Timeline handed to the Renderer; carries the publish metadata of the storyboard.
fn timeline_from(storyboard: &Storyboard, clips: Vec<Clip>, output: &str) -> Timeline {
    Timeline {
        title: storyboard.title.clone(),
        final_path: format!("{}/final_video.mp4", output),
        video_path: format!("{}/video.mp4", output),
        subtitle_path: format!("{}/subtitle.ass", output),
        clips,
        description: storyboard.description.clone(),
        hashtags: storyboard.hashtags.clone(),
    }
}

async fn text_to_image(
    prompt: String,
    seed: u32,
    assets: ShotAssets,
    config: Arc<config::Config>,
    providers: Arc<provider::ProviderManager>,
) -> Result<(), String> {
    let req =
        provider::ProviderRequest::Image(
            provider::ImageRequest {
                prompt: prompt,
                seed: Some(seed),
                num_steps: Some(config.image.num_steps),
                guidance: Some(config.image.guidance),
                width: None,
                height: None,
            },
        );

    let provider = provider::Provider::CFWorker;

    let guard = providers
        .acquire(&provider)
        .await
        .ok_or_else(|| {
            "Cloudflare unavailable: no usable CF_WORKER_KEY/CF_WORKER_ACCOUNT (or all keys blocked)".to_string()
        })?;

    let image = guard
        .call(req)
        .await
        .map_err(|e| e.to_string())?
        .into_bytes()
        .map_err(|e| e.to_string())?;

    if !helper::is_image(&image) {
        return Err(format!("Provider returned no image: {}", helper::preview(&image)));
    }

    helper::write_atomic(&assets.image_path, &image).await
}


const PIPER_BIN: &str = "./tools/piper/piper";
const PIPER_MODEL: &str = "./tools/models/en_US-lessac-medium.onnx";
/// Language of `PIPER_MODEL`. Profiles in other languages use ElevenLabs.
const PIPER_LANGUAGE: &str = "English";
const TTS_CONCURRENCY: usize = 4;
/// Piper's lessac-medium model and the ElevenLabs request both produce this
/// format, so segments from either engine can be concatenated.
const TTS_SAMPLE_RATE: u32 = 22050;

/// Which speech engine the Builder uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TtsEngine {
    /// Local Piper (free, offline). Used when its binary and model are installed.
    Piper,
    /// ElevenLabs API through the provider manager. Fallback when Piper is missing.
    ElevenLabs,
}

impl TtsEngine {
    /// Piper if its binary and model exist and the profile speaks the model's
    /// language (English); otherwise ElevenLabs (multilingual).
    pub fn detect(language: &str) -> Self {
        let installed = std::path::Path::new(PIPER_BIN).is_file()
            && std::path::Path::new(PIPER_MODEL).is_file();
        let engine = Self::choose(installed, language);

        // Log each distinct choice once, so it is visible without flooding the log.
        static LOGGED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        let key = format!("{:?}/{}", engine, language);
        if let Ok(mut seen) = LOGGED.lock() {
            if !seen.contains(&key) {
                seen.push(key);
                match (engine, installed) {
                    (TtsEngine::Piper, _) => println!("🔊 [Builder] Speech: Piper ({})", PIPER_MODEL),
                    (TtsEngine::ElevenLabs, false) => println!(
                        "🔊 [Builder] Speech: Piper not found ({} / {}), using ElevenLabs", PIPER_BIN, PIPER_MODEL
                    ),
                    (TtsEngine::ElevenLabs, true) => println!(
                        "🔊 [Builder] Speech: Piper's model is English, profile language is {}, using ElevenLabs", language
                    ),
                }
            }
        }
        engine
    }

    fn choose(piper_installed: bool, language: &str) -> Self {
        if piper_installed && language.trim().eq_ignore_ascii_case(PIPER_LANGUAGE) {
            TtsEngine::Piper
        } else {
            TtsEngine::ElevenLabs
        }
    }
}

async fn text_to_audio(
    dialogues: Vec<Dialogue>,
    assets: ShotAssets,
    profile: &StudioProfile,
    config: Arc<config::Config>,
    providers: Arc<provider::ProviderManager>,
) -> Result<(), String> {
    if dialogues.is_empty() {
        return Err("Shot has no dialogue".to_string());
    }

    let engine = TtsEngine::detect(&profile.language);
    let final_path = assets.audio_path.clone();
    let root_path = assets.root_path.clone();
    let count = dialogues.len();

    // A retried job only synthesizes the segments that are not on disk yet.
    let missing = missing_segments(&root_path, count);

    futures::stream::iter(missing)
        .map(|i| {
            let dialogue = dialogues[i].clone();
            let segment_path = segment_path(&root_path, i);
            let config = config.clone();
            let providers = providers.clone();

            async move {
                match engine {
                    TtsEngine::Piper => piper_tts(&dialogue.text, &segment_path).await,
                    TtsEngine::ElevenLabs => {
                        // The speaker's own voice if the character file sets one.
                        let voice = profile
                            .character(&dialogue.character)
                            .and_then(|c| c.voice())
                            .unwrap_or(&config.voice.base_voice)
                            .to_string();
                        elevenlabs_tts(&dialogue.text, voice, &config, &providers, &segment_path).await
                    }
                }
            }
        })
        .buffer_unordered(TTS_CONCURRENCY)
        .try_collect::<Vec<()>>()
        .await?;

    let paths: Vec<String> = (0..count).map(|i| segment_path(&root_path, i)).collect();
    let tmp_path = helper::part_path(&final_path);

    let concat_paths = paths.clone();
    let concat_output = tmp_path.clone();
    tokio::task::spawn_blocking(move || concat_wavs(&concat_paths, &concat_output))
        .await
        .map_err(|e| format!("Audio concat task failed: {e}"))??;
    helper::commit_part(&final_path).await?;

    for path in &paths {
        let _ = tokio::fs::remove_file(path).await;
    }

    Ok(())
}

async fn get_audio_duration(path: &str) -> Result<f64, String> {
    let output = tokio::process::Command::new("ffprobe")
        .args([
            "-v", "error",
            "-show_entries", "format=duration",
            "-of", "default=noprint_wrappers=1:nokey=1",
            path,
        ])
        .output()
        .await
        .map_err(|e| e.to_string())?;

    if !output.status.success() {
        return Err(format!("ffprobe failed on {}: {}", path, String::from_utf8_lossy(&output.stderr)));
    }

    let s = String::from_utf8_lossy(&output.stdout);
    let duration = s.trim().parse::<f64>()
        .map_err(|e| format!("Parse duration {} --> {}", path, e))?;
    if !(duration.is_finite() && duration > 0.0) {
        return Err(format!("Audio {} has no length", path));
    }
    Ok(duration)
}
async fn piper_tts(text: &str, segment_path: &str) -> Result<(), String> {
    // Piper writes to a `.part` file that is moved into place after a clean exit,
    // so a killed Piper never leaves a truncated segment.
    let part = helper::part_path(segment_path);
    let mut child = tokio::process::Command::new(PIPER_BIN)
        .args(["--model", PIPER_MODEL, "--output_file", part.as_str()])
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Piper spawn failed: {e}"))?;

    // Dropping stdin at the end of this block closes it, so Piper sees EOF.
    if let Some(mut stdin) = child.stdin.take() {
        tokio::io::AsyncWriteExt::write_all(&mut stdin, text.as_bytes())
            .await
            .map_err(|e| format!("Piper stdin failed: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .await
        .map_err(|e| format!("Piper wait failed: {e}"))?;

    if !output.status.success() {
        return Err(format!("Piper synthesis failed: {}", String::from_utf8_lossy(&output.stderr)));
    }
    helper::commit_part(segment_path).await
}

async fn elevenlabs_tts(
    text: &str,
    voice_id: String,
    config: &config::Config,
    providers: &provider::ProviderManager,
    segment_path: &str,
) -> Result<(), String> {
    let req = provider::ProviderRequest::Audio(provider::AudioRequest {
        text: text.to_string(),
        voice_id: Some(voice_id),
        language: None,
        speed: Some(config.tts.speed),
        stability: Some(config.tts.stability),
        similarity_boost: Some(config.tts.similarity_boost),
        format: Some(provider::AudioFormat::Wav { sample_rate: TTS_SAMPLE_RATE }),
    });

    let guard = providers
        .acquire(&provider::Provider::ElevenLabs)
        .await
        .ok_or_else(|| "ElevenLabs unavailable: Piper is not installed and no ELEVEN_LABS_KEY is set (or all keys are blocked)".to_string())?;

    let wav = guard
        .call(req)
        .await
        .map_err(|e| e.to_string())?
        .into_bytes()
        .map_err(|e| e.to_string())?;

    if !wav.starts_with(b"RIFF") {
        return Err(format!("ElevenLabs returned no WAV audio: {}", helper::preview(&wav)));
    }
    helper::write_atomic(segment_path, &wav).await
}

/// Wait for every task; on the first error (or panic) return it at once.
/// The remaining tasks are aborted when the set is dropped.
async fn join_all_or_abort<T: 'static>(
    mut set: tokio::task::JoinSet<Result<T, String>>,
) -> Result<Vec<T>, String> {
    let mut results = Vec::new();
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok(Ok(value)) => results.push(value),
            Ok(Err(e)) => return Err(e),
            Err(e) => return Err(format!("task failed: {}", e)),
        }
    }
    Ok(results)
}

/// Indices below `count` whose `audio.part_{i}.wav` does not exist yet.
fn missing_segments(root: &str, count: usize) -> Vec<usize> {
    (0..count)
        .filter(|i| !std::path::Path::new(&segment_path(root, *i)).exists())
        .collect()
}

fn segment_path(root: &str, index: usize) -> String {
    format!("{}/audio.part_{}.wav", root, index)
}

/// Concatenate WAV files (blocking I/O) into `output`. All must share one format.
fn concat_wavs(paths: &[String], output: &str) -> Result<(), String> {
    let first = paths.first().ok_or_else(|| "No audio segments".to_string())?;
    let spec = hound::WavReader::open(first).map_err(|e| e.to_string())?.spec();
    let mut writer = hound::WavWriter::create(output, spec).map_err(|e| e.to_string())?;

    for path in paths {
        let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
        if reader.spec() != spec {
            return Err(format!("{} has a different WAV format than the first segment", path));
        }
        for sample in reader.samples::<i16>() {
            writer.write_sample(sample.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        }
    }
    writer.finalize().map_err(|e| e.to_string())
}

/// Deterministic 32-bit seed from a string (FNV-1a), stable across runs and Rust versions.
pub fn stable_seed(s: &str) -> u32 {
    s.bytes().fold(0x811c9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x01000193))
}

#[cfg(test)]
mod tests {
    #[test]
    fn timeline_carries_metadata() {
        let board: Storyboard = serde_json::from_str(
            r#"{"title":"Stars","description":"Why stars twinkle.","hashtags":["Space","kids"],"shots":[]}"#,
        ).unwrap();
        let timeline = super::timeline_from(&board, vec![], "out");
        assert_eq!(timeline.title, "Stars");
        assert_eq!(timeline.final_path, "out/final_video.mp4");
        assert_eq!(timeline.video_path, "out/video.mp4");
        assert_eq!(timeline.subtitle_path, "out/subtitle.ass");
        assert_eq!(timeline.description, "Why stars twinkle.");
        assert_eq!(timeline.hashtags, vec!["Space", "kids"]);
    }

    use super::*;

    #[test]
    fn tts_engine_follows_install_and_language() {
        assert_eq!(TtsEngine::choose(true, "English"), TtsEngine::Piper);
        assert_eq!(TtsEngine::choose(true, "english "), TtsEngine::Piper);
        assert_eq!(TtsEngine::choose(true, "Vietnamese"), TtsEngine::ElevenLabs);
        assert_eq!(TtsEngine::choose(false, "English"), TtsEngine::ElevenLabs);
    }

    #[tokio::test]
    async fn shot_tasks_abort_on_first_error() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let flag = Arc::new(AtomicBool::new(false));

        let mut set = tokio::task::JoinSet::new();
        set.spawn(async { Err::<u32, String>("shot 1 failed".to_string()) });
        let late = flag.clone();
        set.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            late.store(true, Ordering::SeqCst);
            Ok::<u32, String>(2)
        });

        let started = std::time::Instant::now();
        let result = join_all_or_abort(set).await;
        assert_eq!(result.unwrap_err(), "shot 1 failed");
        assert!(started.elapsed() < std::time::Duration::from_millis(300), "waited for the slow task");

        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        assert!(!flag.load(Ordering::SeqCst), "the sibling task kept running");
    }

    #[tokio::test]
    async fn join_all_or_abort_returns_every_result() {
        let mut set = tokio::task::JoinSet::new();
        for i in 0..3u32 {
            set.spawn(async move { Ok::<u32, String>(i) });
        }
        let mut got = join_all_or_abort(set).await.unwrap();
        got.sort();
        assert_eq!(got, vec![0, 1, 2]);
    }

    #[test]
    fn existing_segments_are_reused() {
        let dir = std::env::temp_dir().join(format!("vs_segments_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in [0, 2] {
            std::fs::write(dir.join(format!("audio.part_{i}.wav")), b"x").unwrap();
        }

        assert_eq!(missing_segments(dir.to_str().unwrap(), 4), vec![1, 3]);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn seed_is_stable() {
        assert_eq!(stable_seed("abc"), stable_seed("abc"));
        assert_ne!(stable_seed("abc"), stable_seed("abd"));
        assert_eq!(stable_seed(""), 0x811c9dc5);
    }
}
