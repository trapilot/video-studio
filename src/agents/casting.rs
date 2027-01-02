//! Designs the fixed cast of a profile once, with the LLM, and stores it. Not
//! a pipeline agent: the Producer calls `ensure_cast` before it picks a category.

use std::future::Future;

use crate::db::DbManager;
use crate::entities::*;

/// System and user prompt that ask the LLM for the cast of `profile`.
pub fn build_cast_prompt(profile: &StudioProfile) -> (String, String) {
    let system = format!(
        r#"You design the recurring cast of an animated video channel.

CHANNEL
- Name: {name}
- Format: {format}
- Audience: {audience}
- Tone: {tone}
- Language: {language}
- Visual style: {style}

CAST BRIEF
{brief}

Design exactly {n} characters for this channel.

RULES
1. Return exactly {n} characters.
2. In the whole cast exactly one has "spotlight": true (the main character); all others are false.
3. Names are short, easy to say and distinct from each other, never "Narrator".
4. "visual_template" describes the face, hair and clothes in the visual style above, contains the placeholder {{age}} where the age belongs, and has no written words.
5. Every text field is written in {language}.
6. "relationship_prompt" names the other characters and says how this one relates to each.

Return only this JSON, "age" being a whole number of years:
{{"characters": [{{"name": "", "nickname": "", "spotlight": false, "age": 0, "role": "", "family_role": "", "story_function": "", "profession": "", "topic_domain": "", "catchphrase": "", "speaking_style": "", "visual_template": "", "strengths": "", "weaknesses": "", "core_values": "", "relationship_prompt": "", "personality_prompt": ""}}]}}"#,
        name = profile.name,
        format = profile.format,
        audience = profile.audience,
        tone = profile.tone,
        language = profile.language,
        style = profile.visual_style,
        brief = profile.cast_brief,
        n = profile.cast_size,
    );
    let prompt = format!("Design the cast of {} now: {} characters.", profile.name, profile.cast_size);
    (system, prompt)
}

/// One character as the LLM writes it. Missing fields take their defaults.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct Drafted {
    name: String,
    nickname: String,
    spotlight: bool,
    age: serde_json::Value,
    role: String,
    family_role: String,
    story_function: String,
    profession: String,
    topic_domain: String,
    catchphrase: String,
    speaking_style: String,
    visual_template: String,
    strengths: String,
    weaknesses: String,
    core_values: String,
    relationship_prompt: String,
    personality_prompt: String,
}

#[derive(serde::Deserialize)]
struct Answer {
    characters: Vec<Drafted>,
}

/// Parse the LLM's answer into the cast of `profile`, or say why it cannot be used.
pub fn cast_from_llm_json(profile: &StudioProfile, text: &str, current_year: i32) -> Result<Vec<Character>, String> {
    let answer: Answer = serde_json::from_str(crate::helper::extract_json(text))
        .map_err(|e| format!("cast answer is not valid JSON: {}", e))?;
    let size = profile.cast_size as usize;

    let mut cast: Vec<Character> = answer
        .characters
        .into_iter()
        .filter(|d| !d.name.trim().is_empty())
        .take(size)
        .enumerate()
        .map(|(i, d)| {
            let t = |s: String| s.trim().to_string();
            let age = d.age.as_i64().filter(|a| *a > 0 && *a < 200);
            Character {
                enabled: true,
                spotlight: d.spotlight,
                sort_order: i as i32 + 1,
                name: t(d.name),
                nickname: t(d.nickname),
                voice_id: String::new(),
                birth_year: age.map(|a| current_year - a as i32),
                role: t(d.role),
                family_role: t(d.family_role),
                story_function: t(d.story_function),
                profession: t(d.profession),
                topic_domain: t(d.topic_domain),
                catchphrase: t(d.catchphrase),
                speaking_style: t(d.speaking_style),
                visual_template: t(d.visual_template),
                strengths: t(d.strengths),
                weaknesses: t(d.weaknesses),
                core_values: t(d.core_values),
                relationship_prompt: t(d.relationship_prompt),
                personality_prompt: t(d.personality_prompt),
            }
        })
        .collect();

    if cast.len() < size {
        return Err(format!("the LLM designed {} usable characters, {} are needed", cast.len(), size));
    }

    // Exactly one main character: the first one marked, else the first one.
    let main = cast.iter().position(|c| c.spotlight).unwrap_or(0);
    for (i, c) in cast.iter_mut().enumerate() {
        c.spotlight = i == main;
    }

    let mut checked = profile.clone();
    checked.cast = cast.clone();
    checked.validate()?;
    Ok(cast)
}

/// Design and store the cast when the profile needs one and has no character
/// row at all. Returns whether this call stored a cast. `design` is the LLM call.
pub async fn ensure_cast<F, Fut>(db: &DbManager, profile: &StudioProfile, design: F) -> Result<bool, String>
where
    F: FnOnce(String, String) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    if profile.cast_size == 0 || db.count_characters(&profile.id).await.map_err(|e| e.to_string())? > 0 {
        return Ok(false);
    }
    println!("🎬 [Producer] Designing the cast of {} ({} characters)...", profile.id, profile.cast_size);
    let (system, prompt) = build_cast_prompt(profile);
    let answer = design(system, prompt).await?;
    let cast = cast_from_llm_json(profile, &answer, chrono::Datelike::year(&chrono::Utc::now()))?;
    let stored = db.insert_cast_if_empty(&profile.id, &cast).await.map_err(|e| e.to_string())?;
    if stored {
        println!("🎬 [Producer] Cast: {}", cast.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "));
    }
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::TestDb;
    use crate::entities::profile::fixtures::{kids_profile, whodunit_profile};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// What a well-behaved LLM answers for `n` characters.
    fn cast_json(n: usize) -> String {
        let names = ["Mia", "Lan", "Ben", "Anh", "Tom", "Uyen"];
        let characters = (0..n)
            .map(|i| {
                format!(
                    r#"{{"name":"{n}","nickname":"{n}y","spotlight":{s},"age":{a},"role":"Role {i}","family_role":"","story_function":"Does things","profession":"","topic_domain":"","catchphrase":"Hi!","speaking_style":"Kind","visual_template":"A 3D Pixar style illustration of {n}, age {{age}}, short hair, blue shirt","strengths":"","weaknesses":"","core_values":"","relationship_prompt":"Knows the others","personality_prompt":"Nice"}}"#,
                    n = names[i], s = i == 0, a = 6 + i, i = i
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(r#"{{"characters":[{}]}}"#, characters)
    }

    #[test]
    fn cast_prompt_has_brief_size_and_style() {
        let kids = kids_profile();
        let (system, prompt) = build_cast_prompt(&kids);

        for needle in [
            kids.name.as_str(), kids.format.as_str(), kids.audience.as_str(), kids.tone.as_str(),
            kids.language.as_str(), kids.visual_style.as_str(), kids.cast_brief.as_str(),
            "exactly 4 characters",
            "exactly one has \"spotlight\": true",
            "never \"Narrator\"",
            "{age}",
            "no written words",
            "in English",
            "relationship_prompt",
            "{\"characters\": [{\"name\"",
        ] {
            assert!(system.contains(needle), "system lacks {needle:?}:\n{system}");
        }
        assert!(!prompt.trim().is_empty());
    }

    #[test]
    fn cast_from_llm_json_is_lenient_and_valid() {
        let kids = kids_profile();
        let parse = |text: &str| cast_from_llm_json(&kids, text, 2027);

        // Fenced JSON parses; ages become birth years; the first character is the main one.
        let cast = parse(&format!("```json\n{}\n```", cast_json(4))).unwrap();
        assert_eq!(cast.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Mia", "Lan", "Ben", "Anh"]);
        assert_eq!(cast.iter().map(|c| c.sort_order).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(cast.iter().map(|c| c.spotlight).collect::<Vec<_>>(), [true, false, false, false]);
        assert_eq!(cast[0].birth_year, Some(2021));
        assert!(cast.iter().all(|c| c.enabled && c.visual_template.contains("{age}")));

        // Extra entries are cut, too few is an error.
        assert_eq!(parse(&cast_json(6)).unwrap().len(), 4);
        assert!(parse(&cast_json(3)).is_err());
        assert!(parse("not json").is_err());

        // No spotlight: the first becomes one. Two spotlights: only the first stays.
        let none = cast_json(4).replace("\"spotlight\":true", "\"spotlight\":false");
        let cast = parse(&none).unwrap();
        assert_eq!(cast.iter().map(|c| c.spotlight).collect::<Vec<_>>(), [true, false, false, false]);
        let two = cast_json(4).replace("\"spotlight\":false", "\"spotlight\":true");
        let cast = parse(&two).unwrap();
        assert_eq!(cast.iter().map(|c| c.spotlight).collect::<Vec<_>>(), [true, false, false, false]);

        // A missing field takes its default; age can be absent or not a number.
        let sparse = r#"{"characters":[{"name":" A ","spotlight":true},{"name":"B","age":"x"},{"name":"C","age":0},{"name":"D"}]}"#;
        let cast = parse(sparse).unwrap();
        assert_eq!(cast[0].name, "A");
        assert!(cast.iter().all(|c| c.birth_year.is_none()));

        // An entry with an empty name is dropped (and the rest must still fill the cast).
        let blank = cast_json(5).replacen("\"name\":\"Lan\"", "\"name\":\"  \"", 1);
        let cast = parse(&blank).unwrap();
        assert_eq!(cast.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Mia", "Ben", "Anh", "Tom"]);

        // Reserved or ambiguous names are refused by the profile validation.
        assert!(parse(&cast_json(4).replace("\"name\":\"Lan\"", "\"name\":\"Narrator\"")).is_err());
        assert!(parse(&cast_json(4).replace("\"nickname\":\"Beny\"", "\"nickname\":\"Lany\"")).is_err());
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_ensure_cast_designs_only_when_empty() {
        let test = TestDb::new().await;
        let db = &test.db;
        let calls = AtomicUsize::new(0);
        let design = |answer: String| {
            let calls = &calls;
            move |_system: String, _prompt: String| {
                calls.fetch_add(1, Ordering::SeqCst);
                async move { Ok::<String, String>(answer) }
            }
        };

        // A profile without a cast never asks the LLM.
        let whodunit = db.load_profile("whodunit").await.unwrap().unwrap();
        assert!(!ensure_cast(db, &whodunit, design(cast_json(4))).await.unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // The first call designs and stores the cast, the second finds it.
        let kids = db.load_profile("kids_life_skills").await.unwrap().unwrap();
        assert_eq!(db.count_characters("kids_life_skills").await.unwrap(), 0);
        assert!(ensure_cast(db, &kids, design(cast_json(4))).await.unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(db.count_characters("kids_life_skills").await.unwrap(), 4);
        let stored = db.load_profile("kids_life_skills").await.unwrap().unwrap();
        assert_eq!(stored.cast.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Mia", "Lan", "Ben", "Anh"]);
        stored.validate().unwrap();
        assert!(!ensure_cast(db, &stored, design(cast_json(4))).await.unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Disabling every character does not trigger a new cast.
        sqlx::query("UPDATE characters SET enabled = FALSE WHERE profile_id = 'kids_life_skills'").execute(&db.pool).await.unwrap();
        assert!(!ensure_cast(db, &kids, design(cast_json(4))).await.unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Deleting them does, and an answer that cannot be parsed stores nothing.
        sqlx::query("DELETE FROM characters WHERE profile_id = 'kids_life_skills'").execute(&db.pool).await.unwrap();
        assert!(ensure_cast(db, &kids, design("not json".to_string())).await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(db.count_characters("kids_life_skills").await.unwrap(), 0);
        assert!(ensure_cast(db, &kids, design(cast_json(4))).await.unwrap());
        assert_eq!(db.count_characters("kids_life_skills").await.unwrap(), 4);

        test.drop_schema().await;
    }
}
