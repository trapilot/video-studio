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
        println!("🧠 [Planner] Creating topic for profile \"{}\"...", profile.id);

        // Topics of this profile from the last 30 days, to avoid repeats.
        let history_list = state.services.db
            .get_recent_topics(&profile.id, 30, 30)
            .await
            .unwrap_or_default();

        let cast_rules = if profile.has_cast() {
            r#"
            4. main_character must be one of the SPOTLIGHT CHARACTERS.
            5. spotlight_characters must come from SPOTLIGHT CHARACTERS, depending on what suits the story.
            6. supporting_characters must come from RELATION CHARACTERS, only if the story needs them.
            7. Only the characters provided may be used. Use their exact names.
            8. The topic must fit the main character."#
        } else {
            r#"
            4. This format has no cast: return "main_character": "" and empty arrays for both character lists."#
        };

        let system = format!(r#"
            You are the Content Director for "{}", which publishes {}.
            Audience: {}
            Tone: {}

            Returns JSON:
            {{
                "topic": "...",
                "main_character": "...",
                "spotlight_characters": ["...", "..."],
                "supporting_characters": ["...", "..."]
            }}
            Rules:
            1. Write the topic in {}.
            2. The topic must suit the audience and the format.
            3. Avoid repeating or closely paraphrasing previous topics.{}
            "#,
            profile.name,
            profile.format,
            profile.audience,
            profile.tone,
            profile.language,
            cast_rules,
        );

        let cast_section = if profile.has_cast() {
            let spotlight_chars = profile.enabled_cast()
                .filter(|c| c.spotlight)
                .map(|c| format!(
                    "- {} ({})\n  Age: {}\n  Personality: {}\n  Relations: {}",
                    c.name, c.topic_domain, c.age_label(), c.personality_prompt, c.relationship_prompt
                ))
                .collect::<Vec<_>>()
                .join("\n");

            let relation_chars = profile.enabled_cast()
                .filter(|c| !c.spotlight)
                .map(|c| format!(
                    "- {} ({})\n  Age: {}\n  Role: {}\n  Personality: {}\n  Relations: {}",
                    c.name, c.profession, c.age_label(), c.role, c.personality_prompt, c.relationship_prompt
                ))
                .collect::<Vec<_>>()
                .join("\n");

            format!("SPOTLIGHT CHARACTERS:\n{}\n\nRELATION CHARACTERS:\n{}\n\n", spotlight_chars, relation_chars)
        } else {
            String::new()
        };

        let prompt = format!(r#"
            {}PREVIOUS TOPICS:
            {}

            Tasks:
            1. Create {}.
            2. Choose the cast if this format has one.
            3. Returns JSON in the correct format.
            "#,
            cast_section,
            if history_list.is_empty() { "Not yet".to_string() } else { history_list.join(", ") },
            profile.topic_brief,
        );

        let resp = super::llm::generate_json(state, &system, &prompt)
            .await
            .map_err(AgentError::Execute)?;

        let mut brief = Brief::from_llm_json(&resp).map_err(AgentError::Decode)?;

        validate_brief(&profile, &mut brief, &[])?;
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

/// Reject an unusable plan (so the job is retried) and canonicalize character names.
fn validate_brief(profile: &StudioProfile, ctx: &mut Brief, _history: &[String]) -> Result<(), AgentError> {
    ctx.topic = ctx.topic.trim().to_string();
    if ctx.topic.is_empty() {
        return Err(AgentError::Execute("Planner returned an empty topic".to_string()));
    }

    if !profile.has_cast() {
        // Narrator-only format: ignore whatever names the LLM returned.
        ctx.main_character.clear();
        ctx.spotlight_characters.clear();
        ctx.supporting_characters.clear();
        return Ok(());
    }

    let main = profile
        .character(&ctx.main_character)
        .filter(|c| c.spotlight)
        .ok_or_else(|| AgentError::Execute(format!("Unknown main character: {}", ctx.main_character)))?;
    ctx.main_character = main.name.clone();

    // Accept nicknames, store full names.
    for list in [&mut ctx.spotlight_characters, &mut ctx.supporting_characters] {
        for name in list.iter_mut() {
            let c = profile
                .character(name)
                .ok_or_else(|| AgentError::Execute(format!("Unknown character: {}", name)))?;
            *name = c.name.clone();
        }
    }
    Ok(())
}

/// The Planner's system and user prompt. Structure lives here; the content
/// (audience, tone, category, characters) comes from the database.
pub fn build_prompt(_profile: &StudioProfile, _category: Option<&Category>, _history: &[String]) -> (String, String) {
    (String::new(), String::new())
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
