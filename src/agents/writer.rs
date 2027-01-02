use std::sync::Arc;
use async_trait::async_trait;

use crate::AppState;
use crate::agent::*;
use crate::models::*;
use crate::entities::*;


pub struct WriterAgent;

#[async_trait]
impl Agent for WriterAgent {
    async fn run(&self, state: &Arc<AppState>, job: &Job) -> Result<(), AgentError> {
        println!("✍️  [Writer] Generating artifact...");
        
        let profile = job_profile(state, job).await?;

        let brief: Brief =
            serde_json::from_str(&job.payload)
            .map_err(|e| AgentError::Decode(e.to_string()))?;

        // Cast block: everything the character files say about the chosen characters.
        let (cast_block, cast_rules) = if profile.has_cast() {
            let mut names = vec![brief.main_character.clone()];
            names.extend(brief.spotlight_characters.iter().cloned());
            names.extend(brief.supporting_characters.iter().cloned());

            let chosen = profile.enabled_cast()
                .filter(|c| names.iter().any(|n| c.answers_to(n)))
                .map(|c| c.describe())
                .collect::<Vec<_>>()
                .join("\n");

            (
                format!("CHARACTERS IN THIS STORY:\n{}", chosen),
                vec![
                    "Only the characters listed above may appear or speak. Use their exact names.".to_string(),
                    "The main character must drive the story.".to_string(),
                    "Keep each character's appearance consistent with their Appearance in every shot.".to_string(),
                ],
            )
        } else {
            (
                format!(
                    "VOICE:\nThere is no cast. Every dialogue must use \"character\": \"{}\", speaking directly to the viewer. \"actors\" may be empty.",
                    NARRATOR
                ),
                vec!["Narration only; no on-screen dialogue between characters.".to_string()],
            )
        };

        let all_motions = Motion::ALL
            .iter()
            .map(|m| format!("- {}", m))
            .collect::<Vec<_>>()
            .join("\n");

        let all_transitions = Transition::ALL
            .iter()
            .map(|m| format!("- {}", m))
            .collect::<Vec<_>>()
            .join("\n");

        let all_positions = Position::ALL
            .iter()
            .map(|m| format!("- {}", m))
            .collect::<Vec<_>>()
            .join("\n");

        // Generic rules, then cast rules, then the profile's own rules.
        let rules = [
            format!("Entire content must be in {}.", profile.language),
            format!("Total video length: {}-{} seconds.", profile.duration_secs.0, profile.duration_secs.1),
            format!("The storyboard must have {}-{} shots.", profile.shot_count.0, profile.shot_count.1),
            "Each shot should represent only ONE visual idea.".to_string(),
            "Each shot should contain approximately 1-2 spoken sentences, spoken in roughly 3-5 seconds.".to_string(),
            "If a narration is too long, split it into multiple shots.".to_string(),
            "Every shot must have at least one dialogue.".to_string(),
            "Every shot must have a detailed visual_prompt describing one still image suitable for image generation.".to_string(),
            "Keep the main subject centered: images are cropped to a vertical 9:16 frame.".to_string(),
            "Never put written text, captions or logos in a visual_prompt.".to_string(),
            "Describe what each actor is doing and feeling.".to_string(),
            "Camera movement should be simple and realistic.".to_string(),
            "Never invent new motion, transition or position names.".to_string(),
        ]
            .into_iter()
            .chain(cast_rules)
            .chain(profile.content_rules.iter().map(|r| r.to_string()))
            .enumerate()
            .map(|(i, r)| format!("{}. {}", i + 1, r))
            .collect::<Vec<_>>()
            .join("\n");

        let system = format!(r#"
            You are an expert film storyboard artist and AI video director for "{}", producing {}.

            AUDIENCE: {}
            TONE: {}
            VISUAL STYLE: {}

            Your task is to turn the topic into a sequence of SHORT VIDEO SHOTS suitable for TikTok, Reels, and YouTube Shorts.

            {}

            MOTION MUST BE ONE OF:
            {}

            TRANSITION MUST BE ONE OF:
            {}

            ACTOR POSITION MUST BE ONE OF:
            {}

            Motion guidelines:
            - Dialogue scene -> zoomin
            - Walking scene -> panleft or panright
            - Landscape scene -> kenburns
            - Emotional moment -> zoomin
            - Ending scene -> zoomout

            Transition guidelines:
            - Same location -> fade
            - New location -> slideleft
            - Time skip -> fadeblack
            - Important reveal -> circleopen

            Rules:
            {}

            Return STRICT JSON ONLY:
            {{
                "title": "...",
                "shots": [
                    {{
                        "shot_id": 1,
                        "transition": "...",
                        "motion": "...",
                        "environment":
                            {{
                                "location": "...",
                                "time_of_day": "...",
                                "weather": "..."
                            }},
                        "camera":
                            {{
                                "shot_type": "close_up | medium | wide",
                                "angle": "front | low | high | side",
                                "movement": "static | zoom_in | zoom_out | pan_left | pan_right"
                            }},
                        "visual_prompt": "...",
                        "actors": [
                            {{
                                "character": "...",
                                "position": "...",
                                "action": "...",
                                "emotion": "..."
                            }}
                        ],
                        "dialogues": [
                            {{
                                "character": "...",
                                "text": "..."
                            }}
                        ]
                    }}
                ]
            }}
            "#,
            profile.name,
            profile.format,
            profile.audience,
            profile.tone,
            profile.visual_style,
            cast_block,
            all_motions,
            all_transitions,
            all_positions,
            rules,
        );

        let prompt = if profile.has_cast() {
            format!(r#"
            TOPIC: {}

            MAIN CHARACTER: {}
            SPOTLIGHT CHARACTERS: {}
            SUPPORTING CHARACTERS: {}

            Create:
                - complete story
                - shot breakdown
                - visual prompts
                - actors MUST NOT be empty
                - dialogues MUST NOT be empty

            Return JSON only.
            "#,
                brief.topic,
                brief.main_character,
                brief.spotlight_characters.join(", "),
                brief.supporting_characters.join(", "),
            )
        } else {
            format!(r#"
            TOPIC: {}

            Create:
                - complete narration
                - shot breakdown
                - visual prompts
                - dialogues MUST NOT be empty (speaker "{}")

            Return JSON only.
            "#,
                brief.topic,
                NARRATOR,
            )
        };

        let resp = super::llm::generate_json(state, &system, &prompt, Some(0.7))
            .await
            .map_err(AgentError::Execute)?;

        let storyboard = Storyboard::from_llm_json(&resp)
            .map_err(AgentError::Decode)?;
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

/// The Writer's system and user prompt. Structure lives here; the content
/// (audience, tone, style, rules, story structure, characters) comes from the
/// database.
pub fn build_prompt(_profile: &StudioProfile, _category: Option<&Category>, _brief: &Brief) -> (String, String) {
    (String::new(), String::new())
}

/// Tidy the Writer's answer (after `Storyboard::from_llm_json`): title,
/// description, hashtags and canonical character names.
pub fn finalize_storyboard(_profile: &StudioProfile, _brief: &Brief, _board: &mut Storyboard) {}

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
