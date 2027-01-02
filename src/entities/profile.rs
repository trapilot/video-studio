//! Studio profiles: one profile = one kind of video the studio can produce.
//!
//! A profile tells the agents *what* to make: the format, audience, tone,
//! visual style, length, extra content rules, its recurring cast and how to
//! publish the result. Profiles, their categories and characters live in the
//! database (`profiles`, `categories`, `characters`) and are loaded per job by
//! `DbManager::load_profile`; see `docs/catalog.md` to change them with SQL.
//! Agent code itself is format-agnostic.
//!
//! Every profile with `enabled = TRUE` produces videos. Each production stores
//! its profile id, so in-flight work keeps the profile it started with.

use super::character::Character;

/// Speaker name used for voice-over when a profile has no cast.
pub const NARRATOR: &str = "Narrator";

#[derive(Debug, Clone)]
pub struct StudioProfile {
    /// Stable slug. Used in topic dedup and as the catalog key.
    /// Never rename it once videos have been produced, or dedup history is lost.
    pub id: String,
    pub enabled: bool,
    /// Human-readable name (shown in logs and given to the LLM as the show/channel name).
    pub name: String,
    /// What kind of video this is, as a phrase completing "producing ...".
    pub format: String,
    /// Who the video is for.
    pub audience: String,
    /// Voice and mood of the content.
    pub tone: String,
    /// What the Planner should come up with when the production has no category.
    pub topic_brief: String,
    /// Language for all spoken and written content.
    pub language: String,
    /// Art style prepended to every image prompt, so all shots look consistent.
    pub visual_style: String,
    /// Target total length in seconds (min, max).
    pub duration_secs: (u16, u16),
    /// Number of shots (min, max). Each shot is one image with 1-2 spoken sentences.
    pub shot_count: (u8, u8),
    /// Videos per day for this profile.
    pub productions_per_day: u32,
    /// Characters the profile needs (0 = narrator only). When it has none, the
    /// Producer has the LLM design this many once.
    pub cast_size: u8,
    /// What kind of cast to design.
    pub cast_brief: String,
    /// Extra rules appended to the Writer prompt (safety, brand, cultural constraints).
    pub content_rules: Vec<String>,
    pub publish: PublishProfile,
    /// Every character of the profile, enabled or not, in `sort_order, id` order.
    pub cast: Vec<Character>,
}

#[derive(Debug, Clone)]
pub struct PublishProfile {
    pub description: String,
    pub tags: Vec<String>,
    /// YouTube category id, e.g. "27" Education, "28" Science & Technology, "22" People & Blogs.
    pub youtube_category: String,
    /// YouTube "made for kids" flag. Must be true for content aimed at children (COPPA).
    pub made_for_kids: bool,
    /// `oauth_tokens.provider` of the YouTube login this profile publishes with.
    pub youtube_account: String,
}

impl StudioProfile {
    /// Recurring characters, enabled or not. Empty = narrator-only video.
    pub fn cast(&self) -> &[Character] {
        &self.cast
    }

    pub fn enabled_cast(&self) -> impl Iterator<Item = &Character> {
        self.cast.iter().filter(|c| c.enabled)
    }

    pub fn has_cast(&self) -> bool {
        self.enabled_cast().next().is_some()
    }

    /// Find an enabled character by full name or nickname.
    pub fn character(&self, name: &str) -> Option<&Character> {
        self.enabled_cast().find(|c| c.answers_to(name))
    }

    /// Check the data a database row set can get wrong. Errors start with `profile {id}: `.
    pub fn validate(&self) -> Result<(), String> {
        let fail = |msg: String| Err(format!("profile {}: {}", self.id, msg));

        if self.id.is_empty() || !self.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
            return fail("id must be a non-empty lowercase slug ([a-z0-9_])".to_string());
        }
        if self.duration_secs.0 == 0 || self.duration_secs.0 > self.duration_secs.1 {
            return fail(format!("bad duration {:?}", self.duration_secs));
        }
        if self.shot_count.0 == 0 || self.shot_count.0 > self.shot_count.1 {
            return fail(format!("bad shot count {:?}", self.shot_count));
        }

        for c in &self.cast {
            if c.name.trim().is_empty() {
                return fail("a character has an empty name".to_string());
            }
            if c.name == NARRATOR || c.nickname == NARRATOR {
                return fail(format!("\"{}\" is reserved for narration (character {})", NARRATOR, c.name));
            }
        }

        // Names and nicknames must all be distinct, or "who is speaking" becomes ambiguous.
        for (i, c) in self.cast.iter().enumerate() {
            for other in &self.cast[i + 1..] {
                let clash = c.answers_to(&other.name)
                    || (!other.nickname.is_empty() && c.answers_to(&other.nickname));
                if clash {
                    return fail(format!("name/nickname of \"{}\" clashes with \"{}\"", other.name, c.name));
                }
            }
        }

        if self.has_cast() && !self.enabled_cast().any(|c| c.spotlight) {
            return fail("cast has no enabled character with `spotlight` (needed for the main character)".to_string());
        }
        Ok(())
    }
}

/// Profiles shaped like the seeded rows, for unit tests that need no database.
#[cfg(test)]
pub mod fixtures {
    use super::*;

    fn character(name: &str, nickname: &str, spotlight: bool, birth_year: i32, sort_order: i32) -> Character {
        Character {
            spotlight,
            sort_order,
            nickname: nickname.to_string(),
            birth_year: Some(birth_year),
            role: format!("{} role", name),
            profession: format!("{} profession", name),
            topic_domain: format!("{} domain", name),
            speaking_style: format!("{} speaks kindly", name),
            visual_template: format!("A 3D Pixar style illustration of {}, age {{age}}, friendly look with a warm smile", name),
            personality_prompt: format!("{} is a kind person", name),
            relationship_prompt: format!("{} is part of the family", name),
            ..super::super::character::minimal(name, spotlight)
        }
    }

    pub fn kids_profile() -> StudioProfile {
        StudioProfile {
            id: "kids_life_skills".into(),
            enabled: true,
            name: "Bin's Life Skills".into(),
            format: "a short animated story that teaches young children one everyday life skill, told through a recurring family cast".into(),
            audience: "children aged 4-8 and their parents".into(),
            tone: "warm, playful, gentle, encouraging".into(),
            topic_brief: "one everyday life skill a young child can learn and try today".into(),
            language: "English".into(),
            visual_style: "3D Pixar style animation, bright colors, soft lighting, child-friendly".into(),
            duration_secs: (45, 75),
            shot_count: (8, 15),
            productions_per_day: 3,
            cast_size: 4,
            cast_brief: "A small, warm family: one curious child of about 6 who is the main character, the child's best friend of the same age, and the child's mother and father. Everyone is kind; the child makes small mistakes and learns from them.".into(),
            content_rules: vec![
                "Every shot must contain dialogue from the characters.".into(),
                "Content and visual prompts must be kid-friendly.".into(),
                "Suitable for the main character's age.".into(),
                "No Chinese elements.".into(),
                "Use English context only.".into(),
                "Use simple words a five-year-old understands.".into(),
                "Show a small problem or question, never real danger; every worry ends calmly and safely.".into(),
                "No brand names, real celebrities or copyrighted characters.".into(),
                "Show the skill as small, concrete steps the child can copy.".into(),
                "End with the child proudly doing the skill.".into(),
            ],
            publish: PublishProfile {
                description: "Short animated stories that teach kids everyday life skills with Bin and his family.".into(),
                tags: ["kids", "life skills", "cartoon", "education", "children", "parenting"].map(String::from).to_vec(),
                youtube_category: "27".into(),
                made_for_kids: true,
                youtube_account: "youtube".into(),
            },
            cast: vec![
                character("Quốc Khánh", "Bin", true, 2020, 1),
                character("Hoàng Yến", "Hoàng Yến", false, 2020, 2),
                character("Nam", "Nam", false, 1990, 3),
                character("Diễm Sương", "Suong", false, 1993, 4),
            ],
        }
    }

    pub fn whodunit_profile() -> StudioProfile {
        StudioProfile {
            id: "whodunit".into(),
            enabled: true,
            name: "Spot the Suspect".into(),
            format: "a short mystery video that shows one small case and three or four suspects, gives the viewer a few visual clues, and challenges them to find the most suspicious person".into(),
            audience: "teenagers and adults who enjoy puzzles and detective stories".into(),
            tone: "suspenseful, clever, playful, fair to the viewer".into(),
            topic_brief: "a small everyday mystery with three or four suspects and one fair, visible clue that points to the culprit".into(),
            language: "English".into(),
            visual_style: "cinematic realistic digital illustration, moody lighting, high detail, clear faces and objects".into(),
            duration_secs: (45, 75),
            shot_count: (8, 14),
            productions_per_day: 3,
            cast_size: 0,
            cast_brief: String::new(),
            content_rules: vec![
                "The narrator is a detective who speaks to the viewer and quotes what each suspect says.".into(),
                "Cases are small and harmless: a missing item, a broken object, a spoiled surprise, a prank. No murder, blood, weapons or injuries.".into(),
                "Exactly one suspect is the culprit, and one clear clue proves it.".into(),
                "No real people, brands or real crimes.".into(),
            ],
            publish: PublishProfile {
                description: "A short mystery: watch the clues and find the suspect before the reveal.".into(),
                tags: ["mystery", "detective", "puzzle", "whodunit", "riddle", "brain teaser"].map(String::from).to_vec(),
                youtube_category: "24".into(),
                made_for_kids: false,
                youtube_account: "youtube_mystery".into(),
            },
            cast: vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    #[test]
    fn validate_accepts_fixtures() {
        kids_profile().validate().unwrap();
        whodunit_profile().validate().unwrap();
    }

    #[test]
    fn validate_rejects_bad_profiles() {
        type Edit = Box<dyn Fn(&mut StudioProfile)>;
        let cases: Vec<(&str, Edit)> = vec![
            ("duplicate name", Box::new(|p| p.cast[2].name = "Hoàng Yến".into())),
            ("nickname equals another name", Box::new(|p| p.cast[2].nickname = "Bin".into())),
            ("name Narrator", Box::new(|p| p.cast[2].name = "Narrator".into())),
            ("nickname Narrator", Box::new(|p| p.cast[2].nickname = "Narrator".into())),
            ("no spotlight", Box::new(|p| p.cast[0].spotlight = false)),
            ("disabled clash", Box::new(|p| { p.cast[2].enabled = false; p.cast[2].nickname = "Bin".into() })),
            ("empty name", Box::new(|p| p.cast[1].name = "  ".into())),
            ("duration zero", Box::new(|p| p.duration_secs = (0, 10))),
            ("duration reversed", Box::new(|p| p.duration_secs = (60, 30))),
            ("shots reversed", Box::new(|p| p.shot_count = (5, 3))),
            ("bad id", Box::new(|p| p.id = "Kids-Edu".into())),
        ];
        for (label, edit) in cases {
            let mut p = kids_profile();
            edit(&mut p);
            let err = p.validate().expect_err(label);
            assert!(err.starts_with("profile "), "{}: {}", label, err);
        }
    }

    #[test]
    fn nickname_equal_to_own_name_is_allowed() {
        let p = kids_profile();
        assert_eq!(p.cast[1].name, p.cast[1].nickname);
        p.validate().unwrap();
    }
}
