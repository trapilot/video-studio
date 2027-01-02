use std::sync::Arc;
use async_trait::async_trait;

use crate::AppState;
use crate::agent::*;
use crate::models::*;
use crate::entities::*;


pub struct PlannerAgent;

#[async_trait]
impl Agent for PlannerAgent {
    async fn run(&self, state: &Arc<AppState>, job: &Job) -> Result<(), AgentError> {
        let profile = job_profile(state, job).await?;
        let category = job_category(state, job).await?;
        println!(
            "🧠 [Planner] Creating topic for profile \"{}\", category \"{}\"...",
            profile.id,
            category.as_ref().map(|c| c.name.as_str()).unwrap_or("free choice"),
        );

        // Topics of this profile from the last 30 days, to avoid repeats.
        let history = state.services.db
            .get_recent_topics(&profile.id, 30, 30)
            .await
            .unwrap_or_default();

        let (system, prompt) = build_prompt(&profile, category.as_ref(), &history);

        let resp = super::llm::generate_json(state, &system, &prompt, Some(0.9))
            .await
            .map_err(AgentError::Execute)?;

        let mut brief = Brief::from_llm_json(&resp).map_err(AgentError::Decode)?;

        validate_brief(&profile, &mut brief, &history)?;
        println!("🧠 [Planner] Topic will be \"{}\"", brief.topic);

        let payload =
            serde_json::to_string(&brief)
                .map_err(|e| AgentError::Encode(e.to_string()))?;

        state.services.db
            .save_topic(&job.production_id, brief.topic.clone())
            .await
            .map_err(|e| AgentError::Handoff(e.to_string()))?;

        state.services.db
            .handoff_job(job, AgentType::Writer, payload)
            .await
            .map_err(|e| AgentError::Handoff(e.to_string()))?;

        Ok(())
    }
}

/// The Planner's system and user prompt. Structure lives here; the content
/// (audience, tone, category, characters) comes from the database.
pub fn build_prompt(profile: &StudioProfile, category: Option<&Category>, history: &[String]) -> (String, String) {
    let cast = profile.has_cast();

    let mut rules = vec![
        format!("Write topic, angle and key_points in {}.", profile.language),
        "The topic fits the CATEGORY and the audience.".to_string(),
        format!(
            "The topic is one concrete question or idea that can be explained in {} seconds.",
            profile.duration_secs.1
        ),
        "Never repeat or paraphrase a topic from PREVIOUS TOPICS.".to_string(),
        "angle: one sentence that makes a viewer stop scrolling.".to_string(),
        "key_points: 2 to 4 short points the video must make, in order.".to_string(),
    ];
    if cast {
        rules.extend([
            "main_character must be one of the SPOTLIGHT CHARACTERS and must fit the topic.".to_string(),
            "spotlight_characters: other SPOTLIGHT CHARACTERS who take part, may be empty.".to_string(),
            "supporting_characters: SUPPORTING CHARACTERS the story needs, may be empty.".to_string(),
            "Use only the characters listed, with their exact names.".to_string(),
        ]);
    } else {
        rules.push(
            "This channel has no cast: return \"main_character\": \"\" and empty character lists.".to_string(),
        );
    }
    let rules = rules
        .iter()
        .enumerate()
        .map(|(i, r)| format!("{}. {}", i + 1, r))
        .collect::<Vec<_>>()
        .join("\n");

    let system = format!(
        "You are the content planner of \"{name}\", a YouTube Shorts channel that publishes {format}.\n\
         Audience: {audience}\n\
         Tone: {tone}\n\
         Language: {language}\n\
         \n\
         Pick ONE topic for the next video.\n\
         \n\
         Rules:\n\
         {rules}\n\
         \n\
         Return JSON only:\n\
         {{\"topic\": \"...\", \"angle\": \"...\", \"key_points\": [\"...\"], \"main_character\": \"...\", \"spotlight_characters\": [\"...\"], \"supporting_characters\": [\"...\"]}}",
        name = profile.name,
        format = profile.format,
        audience = profile.audience,
        tone = profile.tone,
        language = profile.language,
        rules = rules,
    );

    let mut lines: Vec<String> = Vec::new();
    match category {
        Some(c) => {
            lines.push(format!("CATEGORY: {}", c.name));
            lines.push(c.description.clone());
            if !c.example_topics.is_empty() {
                lines.push(format!(
                    "Example topics (for style only, do not copy): {}",
                    c.example_topics.join("; ")
                ));
            }
        }
        None => {
            lines.push("CATEGORY: free choice".to_string());
            lines.push(profile.topic_brief.clone());
        }
    }
    lines.push(String::new());

    if cast {
        lines.push("SPOTLIGHT CHARACTERS:".to_string());
        lines.extend(profile.enabled_cast().filter(|c| c.spotlight).map(|c| {
            format!(
                "- {} (topic domain: {})\n  Age: {}\n  Personality: {}\n  Relations: {}",
                c.name, c.topic_domain, c.age_label(), c.personality_prompt, c.relationship_prompt
            )
        }));
        lines.push(String::new());

        lines.push("SUPPORTING CHARACTERS:".to_string());
        let supporting: Vec<String> = profile
            .enabled_cast()
            .filter(|c| !c.spotlight)
            .map(|c| {
                format!(
                    "- {} ({})\n  Age: {}\n  Role: {}\n  Personality: {}\n  Relations: {}",
                    c.name, c.profession, c.age_label(), c.role, c.personality_prompt, c.relationship_prompt
                )
            })
            .collect();
        if supporting.is_empty() {
            lines.push("- none".to_string());
        } else {
            lines.extend(supporting);
        }
        lines.push(String::new());
    }

    lines.push("PREVIOUS TOPICS:".to_string());
    if history.is_empty() {
        lines.push("- none yet".to_string());
    } else {
        lines.extend(history.iter().map(|t| format!("- {}", t)));
    }

    (system, lines.join("\n"))
}

/// Reject an unusable plan (so the job is retried), canonicalize character
/// names and tidy the angle and key points.
fn validate_brief(profile: &StudioProfile, brief: &mut Brief, history: &[String]) -> Result<(), AgentError> {
    brief.topic = brief.topic.trim().to_string();
    if brief.topic.is_empty() {
        return Err(AgentError::Execute("Planner returned an empty topic".to_string()));
    }

    let key = |t: &str| t.trim().to_lowercase();
    if history.iter().any(|h| key(h) == key(&brief.topic)) {
        return Err(AgentError::Execute(format!("Planner repeated a previous topic: {}", brief.topic)));
    }

    brief.angle = brief.angle.trim().to_string();
    brief.key_points = brief
        .key_points
        .iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .take(4)
        .collect();

    if !profile.has_cast() {
        // Narrator-only format: ignore whatever names the LLM returned.
        brief.main_character.clear();
        brief.spotlight_characters.clear();
        brief.supporting_characters.clear();
        return Ok(());
    }

    let main = profile
        .character(&brief.main_character)
        .filter(|c| c.spotlight)
        .ok_or_else(|| AgentError::Execute(format!("Unknown main character: {}", brief.main_character)))?;
    let main_name = main.name.clone();
    brief.main_character = main_name.clone();

    // Accept nicknames, store full names once each, never the main character again.
    for list in [&mut brief.spotlight_characters, &mut brief.supporting_characters] {
        let mut names: Vec<String> = Vec::new();
        for name in list.iter() {
            let c = profile
                .character(name)
                .ok_or_else(|| AgentError::Execute(format!("Unknown character: {}", name)))?;
            if c.name != main_name && !names.contains(&c.name) {
                names.push(c.name.clone());
            }
        }
        *list = names;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::category::category;
    use crate::entities::profile::fixtures::{kids_profile, whodunit_profile};

    fn brief(main: &str, spot: &[&str], sup: &[&str]) -> Brief {
        Brief {
            topic: " Why is the sky blue? ".into(),
            main_character: main.into(),
            spotlight_characters: spot.iter().map(|s| s.to_string()).collect(),
            supporting_characters: sup.iter().map(|s| s.to_string()).collect(),
            ..Brief::default()
        }
    }

    #[test]
    fn planner_prompt_has_category_cast_and_history() {
        let kids = kids_profile();
        let mut cat = category("life_healthy_habits", 1);
        cat.example_topics = vec!["Why we wash our hands before eating".into(), "Brushing teeth for two minutes".into()];
        let (system, prompt) = build_prompt(&kids, Some(&cat), &["Why stars twinkle".to_string()]);

        for needle in [
            kids.name.as_str(), kids.format.as_str(), kids.audience.as_str(), kids.tone.as_str(), kids.language.as_str(),
            "7. main_character must be one of the SPOTLIGHT CHARACTERS",
            "8. spotlight_characters", "9. supporting_characters", "10. Use only the characters listed",
            "\"angle\"", "\"key_points\"",
            "6. key_points: 2 to 4 short points the video must make, in order.",
        ] {
            assert!(system.contains(needle), "system lacks {needle:?}:\n{system}");
        }
        assert!(!system.contains("no cast"));

        assert!(prompt.starts_with(&format!("CATEGORY: {}\n{}", cat.name, cat.description)));
        assert!(prompt.contains("Example topics (for style only, do not copy): Why we wash our hands before eating; Brushing teeth for two minutes"));
        assert!(prompt.contains("SPOTLIGHT CHARACTERS:\n- Quốc Khánh (topic domain: Quốc Khánh domain)\n  Age: "));
        assert!(prompt.contains("SUPPORTING CHARACTERS:\n- Hoàng Yến (Hoàng Yến profession)"));
        assert!(prompt.contains("- Nam (Nam profession)\n  Age: "));
        assert!(prompt.ends_with("PREVIOUS TOPICS:\n- Why stars twinkle"));
        // Only the spotlight character is in the spotlight block.
        let spotlight_block = prompt.split("SUPPORTING CHARACTERS:").next().unwrap();
        assert!(!spotlight_block.contains("- Nam ("));
    }

    #[test]
    fn planner_prompt_without_cast_or_category() {
        let narrator_only = whodunit_profile();
        let (system, prompt) = build_prompt(&narrator_only, None, &[]);

        assert!(system.contains("7. This channel has no cast"));
        assert!(!system.contains("SPOTLIGHT CHARACTERS"));
        assert!(prompt.starts_with(&format!("CATEGORY: free choice\n{}", narrator_only.topic_brief)));
        assert!(prompt.contains("- none yet"));
        assert!(!prompt.contains("SPOTLIGHT CHARACTERS"));
        assert!(!prompt.contains("SUPPORTING CHARACTERS"));
    }

    #[test]
    fn validate_brief_canonicalizes_and_rejects_repeats() {
        let kids = kids_profile();

        let mut ok = brief("Bin", &["Bin", "Hoàng Yến", "Yến"], &["Nam", "Nam", "Quốc Khánh"]);
        ok.key_points = vec!["  one ".into(), "".into(), "two".into(), "three".into(), "four".into(), "five".into()];
        ok.angle = "  A hook ".into();
        // "Yến" is not a name or nickname: unknown names are rejected first.
        assert!(validate_brief(&kids, &mut ok.clone(), &[]).is_err(), "unknown name");
        ok.spotlight_characters = vec!["Bin".into(), "Hoàng Yến".into(), "Hoàng Yến".into()];
        validate_brief(&kids, &mut ok, &[]).unwrap();
        assert_eq!(ok.topic, "Why is the sky blue?");
        assert_eq!(ok.main_character, "Quốc Khánh");
        assert_eq!(ok.spotlight_characters, vec!["Hoàng Yến"], "main removed, duplicate dropped");
        assert_eq!(ok.supporting_characters, vec!["Nam"], "duplicate and main removed");
        assert_eq!(ok.angle, "A hook");
        assert_eq!(ok.key_points, vec!["one", "two", "three", "four"], "blank dropped, trimmed, first 4");

        assert!(validate_brief(&kids, &mut brief("Nam", &[], &[]), &[]).is_err(), "not a spotlight character");
        assert!(validate_brief(&kids, &mut brief("Bin", &[], &["Ghost"]), &[]).is_err(), "unknown name");

        let narrator_only = whodunit_profile();
        let mut narr = brief("Someone", &["X"], &["Y"]);
        validate_brief(&narrator_only, &mut narr, &[]).unwrap();
        assert!(narr.main_character.is_empty() && narr.spotlight_characters.is_empty() && narr.supporting_characters.is_empty());

        let mut repeated = brief("Bin", &[], &[]);
        repeated.topic = " why is the SKY blue? ".into();
        let err = validate_brief(&kids, &mut repeated, &["Why is the sky blue?".to_string()]).unwrap_err();
        assert!(err.to_string().contains("repeated a previous topic"), "{err}");

        let mut empty = brief("Bin", &[], &[]);
        empty.topic = "  ".into();
        assert!(validate_brief(&kids, &mut empty, &[]).is_err());
    }
}
