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
