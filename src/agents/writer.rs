use std::sync::Arc;
use async_trait::async_trait;

use crate::AppState;
use crate::agent::*;
use crate::helper;
use crate::models::*;
use crate::entities::*;


pub struct WriterAgent;

#[async_trait]
impl Agent for WriterAgent {
    async fn run(&self, state: &Arc<AppState>, job: &Job) -> Result<(), AgentError> {
        println!("✍️  [Writer] Generating artifact...");

        let brief: Brief =
            serde_json::from_str(&job.payload)
            .map_err(|e| AgentError::Decode(e.to_string()))?;

        let profile = job_profile(state, job).await?;
        let category = job_category(state, job).await?;

        let (system, prompt) = build_prompt(&profile, category.as_ref(), &brief);

        let resp = super::llm::generate_json(state, &system, &prompt, Some(0.7))
            .await
            .map_err(AgentError::Execute)?;

        let mut storyboard = Storyboard::from_llm_json(&resp)
            .map_err(AgentError::Decode)?;
        finalize_storyboard(&profile, &brief, &mut storyboard);
        println!("✍️  [Writer] \"{}\": {} shots", storyboard.title, storyboard.shots.len());

        let payload =
            serde_json::to_string(&storyboard)
            .map_err(|e| AgentError::Encode(e.to_string()))?;

        state.services.db
            .handoff_job(job, AgentType::Builder, payload)
            .await
            .map_err(|e| AgentError::Handoff(e.to_string()))?;

        Ok(())
    }
}

/// Spoken-word budget of a video: about 2 to 2.5 words per second.
fn word_budget(profile: &StudioProfile) -> (u32, u32) {
    (
        u32::from(profile.duration_secs.0) * 2,
        u32::from(profile.duration_secs.1) * 5 / 2,
    )
}

fn bullet_list<T: std::fmt::Display>(items: &[T]) -> String {
    items.iter().map(|i| format!("- {}", i)).collect::<Vec<_>>().join("\n")
}

/// The Writer's system and user prompt. Structure lives here; the content
/// (audience, tone, style, rules, story structure, characters) comes from the
/// database.
pub fn build_prompt(profile: &StudioProfile, category: Option<&Category>, brief: &Brief) -> (String, String) {
    let cast = profile.has_cast();
    let (words_min, words_max) = word_budget(profile);

    let structure = category
        .map(|c| c.structure.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Shot 1 is a hook. One idea per shot. A clear payoff. The last shot is a short recap.");

    let cast_block = if cast {
        let mut names = vec![brief.main_character.clone()];
        names.extend(brief.spotlight_characters.iter().cloned());
        names.extend(brief.supporting_characters.iter().cloned());

        let chosen = profile.enabled_cast()
            .filter(|c| names.iter().any(|n| c.answers_to(n)))
            .map(|c| c.describe())
            .collect::<Vec<_>>()
            .join("\n");
        format!("CHARACTERS IN THIS STORY:\n{}", chosen)
    } else {
        format!(
            "VOICE:\nThere is no cast. Every dialogue uses \"character\": \"{}\" and speaks to the viewer. \"actors\" may be empty.",
            NARRATOR
        )
    };

    let mut rules = vec![
        format!("Write every title, description, hashtag and dialogue in {}.", profile.language),
        format!(
            "Total length {}-{} seconds: {}-{} spoken words in total.",
            profile.duration_secs.0, profile.duration_secs.1, words_min, words_max
        ),
        format!("Use {}-{} shots. Each shot is one still image showing one idea.", profile.shot_count.0, profile.shot_count.1),
        "Shot 1 is the hook: it asks the question or shows the surprise in its first line.".to_string(),
        "The last shot gives the payoff or a short recap.".to_string(),
        "Cover every KEY POINT, in order.".to_string(),
        "Each shot has 1 or 2 dialogue lines of at most 20 words each.".to_string(),
        "Every shot has at least one dialogue.".to_string(),
        "visual_prompt describes one still image: subject, action, setting and composition, in one or two sentences.".to_string(),
        if cast {
            "Never describe how a character looks (face, hair, clothes) in visual_prompt; each character's appearance is added automatically.".to_string()
        } else {
            "Give every person a short fixed look (age, build, hair, clothes) and repeat that look word for word in every visual_prompt where the person appears.".to_string()
        },
        "Keep the main subject in the center: the image is cropped to a vertical 9:16 frame.".to_string(),
        "Never put written words, signs, captions or logos in a visual_prompt.".to_string(),
        "Use only the motion, transition and position names listed above.".to_string(),
        "title: at most 60 characters, no hashtags, no emoji.".to_string(),
        "description: one or two sentences that tell a viewer what they will learn.".to_string(),
        "hashtags: 3 to 5 single words without spaces or #.".to_string(),
    ];
    if cast {
        rules.extend([
            "Only the characters listed above appear or speak, with their exact names.".to_string(),
            "The main character drives the story and speaks in the first shot.".to_string(),
            "Each character speaks in their own speaking style.".to_string(),
        ]);
    } else {
        rules.push("Narration only: no dialogue between characters.".to_string());
    }
    rules.extend(profile.content_rules.iter().cloned());
    let rules = rules
        .iter()
        .enumerate()
        .map(|(i, r)| format!("{}. {}", i + 1, r))
        .collect::<Vec<_>>()
        .join("\n");

    let system = format!(
        "You are the scriptwriter and storyboard director of \"{name}\". You write {format} as a vertical 9:16 short video for YouTube Shorts, TikTok and Reels.\n\
         \n\
         AUDIENCE: {audience}\n\
         TONE: {tone}\n\
         VISUAL STYLE: {style}\n\
         LANGUAGE: {language}\n\
         \n\
         STORY STRUCTURE:\n\
         {structure}\n\
         \n\
         {cast_block}\n\
         \n\
         MOTION MUST BE ONE OF:\n\
         {motions}\n\
         \n\
         TRANSITION MUST BE ONE OF:\n\
         {transitions}\n\
         \n\
         ACTOR POSITION MUST BE ONE OF:\n\
         {positions}\n\
         \n\
         Motion guidelines:\n\
         - Dialogue or emotional moment -> zoomin\n\
         - Walking or travelling -> panleft or panright\n\
         - Landscape or wide setting -> kenburns\n\
         - Last shot -> zoomout\n\
         \n\
         Transition guidelines:\n\
         - Same place -> fade\n\
         - New place -> slideleft\n\
         - Time skip -> fadeblack\n\
         - Big reveal -> circleopen\n\
         \n\
         Rules:\n\
         {rules}\n\
         \n\
         Return JSON only:\n\
         {{\"title\": \"...\", \"description\": \"...\", \"hashtags\": [\"...\"], \"shots\": [{{\"shot_id\": 1, \"transition\": \"...\", \"motion\": \"...\", \"environment\": {{\"location\": \"...\", \"time_of_day\": \"...\", \"weather\": \"...\"}}, \"camera\": {{\"shot_type\": \"close_up | medium | wide\", \"angle\": \"front | low | high | side\", \"movement\": \"static\"}}, \"visual_prompt\": \"...\", \"actors\": [{{\"character\": \"...\", \"position\": \"...\", \"action\": \"...\", \"emotion\": \"...\"}}], \"dialogues\": [{{\"character\": \"...\", \"text\": \"...\"}}]}}]}}",
        name = profile.name,
        format = profile.format,
        audience = profile.audience,
        tone = profile.tone,
        style = profile.visual_style,
        language = profile.language,
        structure = structure,
        cast_block = cast_block,
        motions = bullet_list(Motion::ALL),
        transitions = bullet_list(Transition::ALL),
        positions = bullet_list(Position::ALL),
        rules = rules,
    );

    let mut lines = vec![format!("TOPIC: {}", brief.topic)];
    if !brief.angle.trim().is_empty() {
        lines.push(format!("ANGLE: {}", brief.angle));
    }
    if !brief.key_points.is_empty() {
        lines.push("KEY POINTS:".to_string());
        lines.extend(brief.key_points.iter().enumerate().map(|(i, p)| format!("{}. {}", i + 1, p)));
    }
    if cast {
        let list = |names: &[String]| if names.is_empty() { "none".to_string() } else { names.join(", ") };
        lines.push(format!("MAIN CHARACTER: {}", brief.main_character));
        lines.push(format!("SPOTLIGHT CHARACTERS: {}", list(&brief.spotlight_characters)));
        lines.push(format!("SUPPORTING CHARACTERS: {}", list(&brief.supporting_characters)));
    }
    lines.push(String::new());
    lines.push("Write the storyboard. Return JSON only.".to_string());

    (system, lines.join("\n"))
}

/// Tidy the Writer's answer (after `Storyboard::from_llm_json`): title,
/// description, hashtags and canonical character names.
pub fn finalize_storyboard(profile: &StudioProfile, brief: &Brief, board: &mut Storyboard) {
    board.title = board.title.trim().to_string();
    if board.title.is_empty() {
        board.title = brief.topic.clone();
    }
    board.title = helper::truncate_chars(&board.title, 100);
    board.description = board.description.trim().to_string();
    board.hashtags = normalize_hashtags(&board.hashtags);

    let has_cast = profile.has_cast();
    let canonical = |name: &str| -> Option<String> {
        if !has_cast {
            return None;
        }
        profile.character(name).map(|c| c.name.clone())
    };

    for shot in &mut board.shots {
        for actor in &mut shot.actors {
            if let Some(full) = canonical(&actor.character) {
                actor.character = full;
            }
        }
        for dialogue in &mut shot.dialogues {
            if !has_cast || dialogue.character.trim().eq_ignore_ascii_case(NARRATOR) {
                dialogue.character = NARRATOR.to_string();
            } else if let Some(full) = canonical(&dialogue.character) {
                dialogue.character = full;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::category::category;
    use crate::entities::profile::fixtures::{kids_profile, whodunit_profile};

    fn kids_brief() -> Brief {
        Brief {
            topic: "Why is the sky blue?".into(),
            angle: "Sunlight hides a rainbow".into(),
            key_points: vec!["Sunlight holds every color".into(), "Blue scatters the most".into()],
            main_character: "Quốc Khánh".into(),
            spotlight_characters: vec![],
            supporting_characters: vec!["Nam".into()],
        }
    }

    #[test]
    fn writer_prompt_has_structure_budget_cast_and_key_points() {
        let kids = kids_profile();
        let mut cat = category("life_healthy_habits", 1);
        cat.structure = "Shot 1: ask. Payoff: answer.".into();
        let (system, prompt) = build_prompt(&kids, Some(&cat), &kids_brief());

        assert!(system.contains("STORY STRUCTURE:\nShot 1: ask. Payoff: answer."));
        assert!(system.contains("CHARACTERS IN THIS STORY:\n- Quốc Khánh"));
        assert!(system.contains(&kids.cast[0].describe()));
        assert!(system.contains(&kids.cast[2].describe()), "Nam is in the brief");
        assert!(!system.contains("Diễm Sương"), "not in the brief");
        for m in Motion::ALL {
            assert!(system.contains(&format!("- {}", m)), "motion {m}");
        }
        assert!(system.contains("Total length 45-75 seconds: 90-187 spoken words in total."));
        assert!(system.contains("10. Never describe how a character looks (face, hair, clothes) in visual_prompt; each character's appearance is added automatically."));
        assert!(!system.contains("repeat that look word for word"));
        for rule in &kids.content_rules {
            assert!(system.contains(rule.as_str()), "rule {rule}");
        }

        assert!(prompt.contains("ANGLE: Sunlight hides a rainbow"));
        assert!(prompt.contains("KEY POINTS:\n1. Sunlight holds every color\n2. Blue scatters the most"));
        assert!(prompt.contains("MAIN CHARACTER: Quốc Khánh"));
        assert!(prompt.contains("SPOTLIGHT CHARACTERS: none"));
        assert!(prompt.contains("SUPPORTING CHARACTERS: Nam"));
    }

    #[test]
    fn writer_prompt_narrator_only_defaults() {
        let narrator_only = whodunit_profile();
        let brief = Brief { topic: "Why does ice float?".into(), ..Brief::default() };
        let (system, prompt) = build_prompt(&narrator_only, None, &brief);

        assert!(system.contains("Shot 1 is a hook. One idea per shot. A clear payoff. The last shot is a short recap."));
        assert!(system.contains("VOICE:\nThere is no cast."));
        assert!(system.contains("Narration only"));
        assert!(system.contains("10. Give every person a short fixed look (age, build, hair, clothes) and repeat that look word for word in every visual_prompt where the person appears."));
        assert!(!system.contains("each character's appearance is added automatically"));
        assert!(!system.contains("CHARACTERS IN THIS STORY"));
        assert!(!prompt.contains("ANGLE:"));
        assert!(!prompt.contains("KEY POINTS:"));
        assert!(!prompt.contains("MAIN CHARACTER"));
        assert!(prompt.starts_with("TOPIC: Why does ice float?"));
    }

    fn board(speakers: &[&str], actor: &str) -> Storyboard {
        let dialogues = speakers
            .iter()
            .map(|s| format!(r#"{{"character":"{}","text":"Hi"}}"#, s))
            .collect::<Vec<_>>()
            .join(",");
        let json = format!(
            r##"{{"title":"  ","description":"  Learn why.  ","hashtags":["#Science","science","a b","","x","y","z","w"],
                "shots":[{{"shot_id":1,"visual_prompt":"v","actors":[{{"character":"{}"}}],"dialogues":[{}]}}]}}"##,
            actor, dialogues
        );
        Storyboard::from_llm_json(&json).unwrap()
    }

    #[test]
    fn finalize_storyboard_canonicalizes_names_title_and_hashtags() {
        let brief = Brief { topic: "Why is the sky blue?".into(), ..Brief::default() };

        let kids = kids_profile();
        let mut b = board(&["Bin", "narrator", "Ghost"], "Suong");
        finalize_storyboard(&kids, &brief, &mut b);
        let speakers: Vec<_> = b.shots[0].dialogues.iter().map(|d| d.character.as_str()).collect();
        assert_eq!(speakers, vec!["Quốc Khánh", "Narrator", "Ghost"]);
        assert_eq!(b.shots[0].actors[0].character, "Diễm Sương");
        assert_eq!(b.title, "Why is the sky blue?");
        assert_eq!(b.description, "Learn why.");
        assert_eq!(b.hashtags, vec!["Science", "ab", "x", "y", "z"]);

        let mut long = board(&["Bin"], "Bin");
        long.title = "é".repeat(150);
        finalize_storyboard(&kids, &brief, &mut long);
        assert_eq!(long.title.chars().count(), 100);

        let narrator_only = whodunit_profile();
        let mut n = board(&["Bin", "Ghost"], "Bin");
        finalize_storyboard(&narrator_only, &brief, &mut n);
        assert!(n.shots[0].dialogues.iter().all(|d| d.character == "Narrator"));
    }
}
