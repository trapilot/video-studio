//! Characters are data, not code: one row of the `characters` table per
//! character, loaded with their profile (`DbManager::load_profile`) for every
//! job. See `docs/catalog.md` for the column reference and SQL examples.

use chrono::{Datelike, Utc};

/// A recurring on-screen character (a row of `characters`). Only `name` is required.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Character {
    /// `false` retires the character without deleting the row.
    pub enabled: bool,
    /// `true` = can be chosen as the main character.
    pub spotlight: bool,
    /// Position in prompts (lowest first).
    pub sort_order: i32,

    /// Unique within the profile. The LLM uses it (or `nickname`) as the actor/speaker name.
    pub name: String,
    pub nickname: String,
    /// TTS voice for this character. Empty = the default voice.
    pub voice_id: String,
    /// Used to compute the age shown to the LLM and `{age}` in `visual_template`.
    pub birth_year: Option<i32>,

    pub role: String,
    pub family_role: String,
    pub story_function: String,

    pub profession: String,
    pub topic_domain: String,

    pub catchphrase: String,
    pub speaking_style: String,
    /// What the character looks like, for image prompts. `{age}` is replaced with the current age.
    pub visual_template: String,

    pub strengths: String,
    pub weaknesses: String,
    pub core_values: String,

    /// How this character relates to the others. Read by the LLM.
    pub relationship_prompt: String,
    /// Who this character is. Read by the LLM.
    pub personality_prompt: String,
}

impl Character {
    pub fn age(&self) -> Option<i32> {
        self.birth_year.map(|y| Utc::now().year() - y)
    }

    /// Age for prompts: a number, or "unspecified" when `birth_year` is omitted.
    pub fn age_label(&self) -> String {
        self.age()
            .map(|a| a.to_string())
            .unwrap_or_else(|| "unspecified".to_string())
    }

    /// `visual_template` with `{age}` filled in.
    pub fn visual_anchor(&self) -> String {
        self.visual_template.replace("{age}", &self.age_label())
    }

    /// True if `name` refers to this character by full name or nickname.
    pub fn answers_to(&self, name: &str) -> bool {
        let name = name.trim();
        self.name == name || (!self.nickname.is_empty() && self.nickname == name)
    }

    pub fn voice(&self) -> Option<&str> {
        let v = self.voice_id.trim();
        (!v.is_empty()).then_some(v)
    }

    /// Prompt block with every non-empty field, so whatever is written in the
    /// file actually reaches the LLM.
    pub fn describe(&self) -> String {
        let age = self.age_label();
        let anchor = self.visual_anchor();
        let fields = [
            ("Nickname", self.nickname.as_str()),
            ("Age", age.as_str()),
            ("Role", self.role.as_str()),
            ("Family role", self.family_role.as_str()),
            ("Story function", self.story_function.as_str()),
            ("Profession", self.profession.as_str()),
            ("Personality", self.personality_prompt.as_str()),
            ("Speaking style", self.speaking_style.as_str()),
            ("Catchphrase", self.catchphrase.as_str()),
            ("Strengths", self.strengths.as_str()),
            ("Weaknesses", self.weaknesses.as_str()),
            ("Core values", self.core_values.as_str()),
            ("Relations", self.relationship_prompt.as_str()),
            ("Appearance", anchor.as_str()),
        ];
        let body = fields
            .iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| format!("  {}: {}", k, v))
            .collect::<Vec<_>>()
            .join("\n");
        format!("- {}\n{}", self.name, body)
    }
}

#[cfg(test)]
pub(crate) fn minimal(name: &str, spotlight: bool) -> Character {
    Character {
        enabled: true,
        spotlight,
        sort_order: 0,
        name: name.to_string(),
        nickname: String::new(),
        voice_id: String::new(),
        birth_year: None,
        role: String::new(),
        family_role: String::new(),
        story_function: String::new(),
        profession: String::new(),
        topic_domain: String::new(),
        catchphrase: String::new(),
        speaking_style: String::new(),
        visual_template: String::new(),
        strengths: String::new(),
        weaknesses: String::new(),
        core_values: String::new(),
        relationship_prompt: String::new(),
        personality_prompt: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::profile::fixtures;

    #[test]
    fn minimal_character_is_valid() {
        let mut profile = fixtures::whodunit_profile();
        profile.cast = vec![minimal("Mia", true)];
        assert!(profile.validate().is_ok());
        let mia = &profile.cast[0];
        assert!(mia.enabled);
        assert_eq!(mia.age_label(), "unspecified");
        assert_eq!(mia.voice(), None);
    }
}
