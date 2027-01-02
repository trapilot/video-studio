# PRD: profiles, categories and characters in the database; rewritten agent prompts

Issue: VS-2. Risk tier: **T2** (schema redesign, the Producer becomes a real pipeline stage). One pull request, organized in the commits of "Commit plan".

## Goal and background

The user asked (translated): "Rewrite all agents, fix their prompts and context. Store in the database each topic / type / category used to create a video. Store the character list in the database too. I don't know video production, so decide the database and the prompts yourself."

Today on `main` (684339b):

| Fact | Evidence |
|---|---|
| Video types (profiles) are Rust constants: changing one needs a rebuild. | `src/entities/profile.rs:108` `PROFILES` |
| Characters are TOML files loaded once at startup into a `OnceLock`. | `src/entities/character.rs:141-157`, `data/characters/kids_edu/*.toml` |
| There is no topic category: every Planner run gets the same one-line `topic_brief`, so topics drift and repeat in style. | `src/agents/planner.rs:90-101` |
| A production stores only `profile` and `topic`; nothing records what kind of topic it was. | `migrations/0001_schema.sql:1-10` |
| The prompts are built inline in `run()`, so no test covers them. | `src/agents/planner.rs:24-101`, `src/agents/writer.rs:22-205` |
| The Writer gets no word budget, no hook/payoff structure, and is told to keep character looks consistent although `Shot::image_prompt` already appends each look, so looks are described twice and can conflict. | `src/agents/writer.rs:78-91`, `src/entities/storyboard.rs:293-305` |
| Publish metadata is the same for every video (fixed description and tags); the title is the only per-video field. | `src/agents/publisher.rs:25-30` |
| The Producer agent does nothing; the scheduler creates the Planner job. | `src/agents/producer.rs:14-17`, `src/studio.rs:144-165` |

This PRD moves the catalog (profiles, categories, characters) into PostgreSQL, records the category of every production, adds a Producer stage that picks the category, rewrites the Planner and Writer prompts as tested pure functions, and carries per-video description and hashtags to the Publisher.

## Scope

1. Schema: tables `profiles`, `categories`, `characters`; column `productions.category_id`. Seed with the two current profiles, the four current characters and the categories below.
2. `StudioProfile`, `Character`, new `Category` loaded from the database; `PROFILES`, TOML loading, `STUDIO_DATA_DIR`, `data/characters/` and the `toml` dependency removed.
3. Producer stage: chooses the category of the production (least recently used), hands off to the Planner. Scheduler creates a Producer job.
4. Planner: new prompt, category context, `angle` and `key_points` in `Brief`, rejects a repeated topic.
5. Writer: new prompt (structure, word budget, no look duplication), `description` and `hashtags`, name canonicalization.
6. Builder and Renderer carry `description` and `hashtags` through `Timeline` and `FinalCut`; the Publisher builds description and tags from them.
7. Docs: `README.md`, `AGENTS.md`, `CLAUDE.md`, `.env.example`, new `docs/catalog.md` (replaces `data/characters/README.md`).

## Non-goals

- No change to the Builder's asset generation, speech engines, the Renderer's FFmpeg filters, `Motion`, `Transition`, `Position`, timing (`Transition::fade_between`), pool sizes, provider concurrency or `productions_per_day`.
- No admin UI or CLI for the catalog. The catalog is edited with SQL (documented in `docs/catalog.md`).
- No prompt templates in the database: prompt *structure* stays in Rust, prompt *content* (audience, tone, style, rules, category guidance, characters) comes from the database.
- `APP_VERSION` stays `1`: every payload change is additive with `#[serde(default)]`, and old queued jobs keep working (see Contracts).
- Do not edit older PRDs or applied migrations (`0001`, `0002`).
- No `cargo run`, no paid API call, no upload.

## Design

### 1. Schema — `migrations/0003_catalog.sql`

LF endings, UTF-8.

```sql
CREATE TABLE profiles (
    id TEXT PRIMARY KEY CHECK (id ~ '^[a-z0-9_]+$'),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    name TEXT NOT NULL,
    format TEXT NOT NULL,
    audience TEXT NOT NULL,
    tone TEXT NOT NULL,
    topic_brief TEXT NOT NULL,
    language TEXT NOT NULL,
    visual_style TEXT NOT NULL,
    duration_min INTEGER NOT NULL,
    duration_max INTEGER NOT NULL,
    shot_min INTEGER NOT NULL,
    shot_max INTEGER NOT NULL,
    content_rules TEXT[] NOT NULL DEFAULT '{}',
    publish_description TEXT NOT NULL DEFAULT '',
    publish_tags TEXT[] NOT NULL DEFAULT '{}',
    youtube_category TEXT NOT NULL,
    made_for_kids BOOLEAN NOT NULL,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    CHECK (duration_min > 0 AND duration_min <= duration_max AND duration_max <= 600),
    CHECK (shot_min > 0 AND shot_min <= shot_max AND shot_max <= 60)
);

CREATE TABLE categories (
    id TEXT PRIMARY KEY CHECK (id ~ '^[a-z0-9_]+$'),
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    sort_order INTEGER NOT NULL DEFAULT 0,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    structure TEXT NOT NULL DEFAULT '',
    example_topics TEXT[] NOT NULL DEFAULT '{}',
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);
CREATE INDEX idx_categories_profile ON categories(profile_id, sort_order);

CREATE TABLE characters (
    id BIGSERIAL PRIMARY KEY,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    spotlight BOOLEAN NOT NULL DEFAULT FALSE,
    sort_order INTEGER NOT NULL DEFAULT 0,
    name TEXT NOT NULL CHECK (btrim(name) <> '' AND name <> 'Narrator'),
    nickname TEXT NOT NULL DEFAULT '' CHECK (nickname <> 'Narrator'),
    voice_id TEXT NOT NULL DEFAULT '',
    birth_year INTEGER,
    role TEXT NOT NULL DEFAULT '',
    family_role TEXT NOT NULL DEFAULT '',
    story_function TEXT NOT NULL DEFAULT '',
    profession TEXT NOT NULL DEFAULT '',
    topic_domain TEXT NOT NULL DEFAULT '',
    catchphrase TEXT NOT NULL DEFAULT '',
    speaking_style TEXT NOT NULL DEFAULT '',
    visual_template TEXT NOT NULL DEFAULT '',
    strengths TEXT NOT NULL DEFAULT '',
    weaknesses TEXT NOT NULL DEFAULT '',
    core_values TEXT NOT NULL DEFAULT '',
    relationship_prompt TEXT NOT NULL DEFAULT '',
    personality_prompt TEXT NOT NULL DEFAULT '',
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    UNIQUE (profile_id, name)
);
CREATE INDEX idx_characters_profile ON characters(profile_id, sort_order);

ALTER TABLE productions ADD COLUMN category_id TEXT REFERENCES categories(id);
CREATE INDEX idx_production_profile_category ON productions(profile, category_id, created_at);
```

- `productions.profile` gets **no** foreign key: existing rows may hold any text and the migration must not fail on them.
- Cross-name clashes (a nickname equal to another character's name) are checked in code, see §2.

### 2. Seed — `migrations/0004_seed_catalog.sql`

Every `INSERT` ends with `ON CONFLICT DO NOTHING` (for `characters`: `ON CONFLICT (profile_id, name) DO NOTHING`). `created_at` and `updated_at` are `EXTRACT(EPOCH FROM now())::BIGINT`. Strings are SQL literals with `'` doubled. Arrays use `ARRAY['...', '...']`.

**Profiles.** Copy every value of the two `StudioProfile` entries in `src/entities/profile.rs` on `main` verbatim (`duration_secs` → `duration_min`/`duration_max`, `shot_count` → `shot_min`/`shot_max`, `publish.*` → `publish_*`, `youtube_category`, `made_for_kids`), with these changes to `content_rules` only:

- `kids_edu`: keep the five existing rules in order, then append:
  - `Use simple words a five-year-old understands.`
  - `Show a small problem or question, never real danger; every worry ends calmly and safely.`
  - `No brand names, real celebrities or copyrighted characters.`
- `explainer`: keep the three existing rules in order, then append:
  - `No brand names or real people unless the topic is about them.`
  - `Use concrete everyday comparisons instead of jargon.`

**Characters.** One row per file of `data/characters/kids_edu/` on `main`, `profile_id = 'kids_edu'`, `sort_order` = the file number (`01_bin.toml` → 1, `02_yen.toml` → 2, `03_nam.toml` → 3, `04_suong.toml` → 4). Every field present in the file is copied byte for byte into the column of the same name; a field absent from the file takes the column default (`voice_id` stays `''`). The `explainer` profile has no characters.

**Categories.** Columns: `id`, `profile_id`, `sort_order`, `name`, `description`, `structure`, `example_topics`. All enabled.

`kids_edu` — every row has this `structure`:
`Shot 1: the main character notices something and asks a question or meets a small problem. Middle shots: the characters explore, try or ask an adult, one small step per shot. Payoff: the answer or solution in one simple sentence. Last shot: the main character says the lesson in their own words, happily.`

| sort | id | name | description | example_topics |
|---|---|---|---|---|
| 1 | `kids_why_nature` | Why? Nature and science | A "why" question a young child asks about nature, weather, plants, water, light or simple physics, answered with one simple, true fact. | `Why is the sky blue?`, `Where does rain come from?`, `Why do leaves fall in autumn?` |
| 2 | `kids_animals` | Animal friends | One surprising, true fact about a real animal and how it lives, eats or grows. | `How do bees make honey?`, `Why do cats purr?`, `How do fish breathe underwater?` |
| 3 | `kids_healthy_habits` | Healthy habits | One everyday healthy habit (washing hands, brushing teeth, sleeping, eating vegetables, drinking water, moving) and why it helps the body. | `Why do we brush our teeth?`, `Why do we need to sleep?`, `Why should we wash our hands?` |
| 4 | `kids_feelings_kindness` | Feelings and kindness | Social and emotional learning: naming a feeling, sharing, waiting your turn, saying sorry, helping, being a good friend. | `What to do when you feel angry`, `Why sharing makes friends happy`, `How to say sorry` |
| 5 | `kids_how_things_work` | How things work | How an everyday machine or technology at home or in town works, explained simply, often by a parent. | `How does a fridge keep food cold?`, `How does a light bulb light up?`, `How does a bicycle move?` |
| 6 | `kids_staying_safe` | Staying safe | One safety rule for young children (crossing the street, hot things, water, sharp things, getting lost), taught calmly and without fear. | `How to cross the street safely`, `Why we don't touch a hot stove`, `What to do if you get lost` |

`explainer` — every row has this `structure`:
`Shot 1: a hook, a surprising question or fact, in the first three seconds. Middle shots: one step of the explanation per shot, each building on the last, with one concrete comparison. Payoff: the clear answer in one sentence. Last shot: a one-line recap the viewer can repeat.`

| sort | id | name | description | example_topics |
|---|---|---|---|---|
| 1 | `explainer_science` | Science | A physics, chemistry or earth-science phenomenon people see every day but cannot explain. | `Why does ice float?`, `How do rainbows form?`, `Why is the ocean salty?` |
| 2 | `explainer_technology` | Technology | How a common piece of technology works under the hood. | `How does Wi-Fi send data through the air?`, `How does GPS know where you are?`, `How does a touchscreen feel your finger?` |
| 3 | `explainer_human_body` | Human body | A strange but normal thing the human body does, and why. | `Why do we yawn?`, `Why do fingers wrinkle in water?`, `What are goosebumps for?` |
| 4 | `explainer_everyday` | Everyday life | The hidden reason behind an ordinary object, food or habit. | `Why do onions make you cry?`, `Why does bread go stale?`, `Why are manhole covers round?` |
| 5 | `explainer_history` | History in a minute | The surprising origin of something we still use today. | `Why do we have leap years?`, `Why are keyboards QWERTY?`, `Why is a week seven days?` |

### 3. Entities — `src/entities/`

**`profile.rs`.** `StudioProfile` and `PublishProfile` hold owned data:

```rust
#[derive(Debug, Clone)]
pub struct StudioProfile {
    pub id: String,
    pub enabled: bool,
    pub name: String,
    pub format: String,
    pub audience: String,
    pub tone: String,
    pub topic_brief: String,
    pub language: String,
    pub visual_style: String,
    pub duration_secs: (u16, u16),
    pub shot_count: (u8, u8),
    pub content_rules: Vec<String>,
    pub publish: PublishProfile,
    /// Every character of the profile, enabled or not, in `sort_order, id` order.
    pub cast: Vec<Character>,
}
#[derive(Debug, Clone)]
pub struct PublishProfile { pub description: String, pub tags: Vec<String>, pub youtube_category: String, pub made_for_kids: bool }
```

- Keep `DEFAULT_PROFILE_ID`, `NARRATOR`, `cast()` (now `&self.cast`), `enabled_cast()`, `has_cast()`, `character(name)`; the iterators borrow from `self` (no `'static`).
- Remove `PROFILES`, `profile_by_id`, `active_profile`.
- Add `pub fn active_profile_id() -> String`: `STUDIO_PROFILE` trimmed, `DEFAULT_PROFILE_ID` when unset or empty.
- Add `pub fn validate(&self) -> Result<(), String>`, errors prefixed with `profile {id}: `:
  1. `id` non-empty, only `[a-z0-9_]`;
  2. `0 < duration_secs.0 <= duration_secs.1`, `0 < shot_count.0 <= shot_count.1`;
  3. every character: `name` trimmed non-empty; neither `name` nor `nickname` equals `NARRATOR`;
  4. over **all** characters (enabled and disabled), every name and non-empty nickname answers to at most one character (a nickname equal to the character's own name is allowed);
  5. if any character is enabled, at least one enabled character has `spotlight`.
- `#[cfg(test)] pub mod fixtures` with `kids_profile()` (the seeded `kids_edu` values, with the four characters' `name`, `nickname`, `spotlight`, `birth_year`, `sort_order` and a non-empty `visual_template` containing `{age}`; other character fields may be shorter texts) and `explainer_profile()` (no cast). Every unit test that needs a profile uses these.

**`character.rs`.** `Character` derives `Debug, Clone, sqlx::FromRow`, has the columns of `characters` except `id`, `profile_id`, `created_at`, `updated_at` (use `#[sqlx(default)]` nowhere; select the columns explicitly). Keep `age`, `age_label`, `visual_anchor`, `answers_to`, `voice`, `describe` unchanged. Remove `DEFAULT_DATA_DIR`, `CASTS`, `init`, `cast_for`, `load_all`, `load_cast`, `read_sorted`, `init_for_tests`, and the `serde::Deserialize` derive.

**New `category.rs`.**

```rust
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Category {
    pub id: String,
    pub profile_id: String,
    pub enabled: bool,
    pub sort_order: i32,
    pub name: String,
    pub description: String,
    pub structure: String,
    pub example_topics: Vec<String>,
}

/// Next category for a new production: an enabled category never used before
/// (lowest `sort_order`, then `id`), else the one whose last use is oldest
/// (ties: lowest `sort_order`, then `id`). `None` when no category is enabled.
pub fn choose_next<'a>(categories: &'a [Category], last_used: &HashMap<String, i64>) -> Option<&'a Category>
```

`entities/mod.rs` re-exports `category::*`.

### 4. Database — `src/db.rs`, `src/models/job.rs`

New methods on `DbManager`:

| Method | SQL / behaviour |
|---|---|
| `load_profile(&self, id: &str) -> Result<Option<StudioProfile>, String>` | Profile row by id (enabled or not) plus all its characters `ORDER BY sort_order, id`. Integer columns convert with `u16::try_from` / `u8::try_from`; a failed conversion is `Err`. Does **not** call `validate`. |
| `list_profile_ids(&self) -> Result<Vec<String>, sqlx::Error>` | `SELECT id FROM profiles ORDER BY id`. |
| `load_category(&self, id: &str) -> Result<Option<Category>, sqlx::Error>` | One row, enabled or not. |
| `list_enabled_categories(&self, profile_id: &str) -> Result<Vec<Category>, sqlx::Error>` | `enabled` rows of the profile `ORDER BY sort_order, id`. |
| `category_last_used(&self, profile_id: &str) -> Result<HashMap<String, i64>, sqlx::Error>` | `SELECT category_id, MAX(created_at) FROM productions WHERE profile = $1 AND category_id IS NOT NULL AND status <> 'failed' GROUP BY category_id`. |
| `assign_production_category(&self, production_id: &str, category_id: &str) -> Result<Option<String>, sqlx::Error>` | One statement: `UPDATE productions SET category_id = COALESCE(category_id, $1), updated_at = $2 WHERE id = $3 RETURNING category_id`. Returns the stored value: the first assignment wins, later calls return it unchanged. `None` = no such production. |
| `get_production_category(&self, production_id: &str) -> Result<Option<String>, sqlx::Error>` | `category_id` of the production (`None` when NULL or missing). |

`Production` gains `pub category_id: Option<String>`. `get_recent_topics` is unchanged (dedup stays profile-wide across categories).

### 5. Agent context — `src/agent.rs`

- `job_profile(state, job) -> Result<Arc<StudioProfile>, AgentError>`: reads the production's profile id, `db.load_profile`, then `validate()`. Missing production, missing profile or invalid profile → `AgentError::Execute` with the reason.
- New `job_category(state, job) -> Result<Option<Category>, AgentError>`: `get_production_category`; `None` → `Ok(None)`; an id whose row is missing → `AgentError::Execute`.
- The Builder passes `Arc<StudioProfile>` (cloned into each shot task) instead of `&'static StudioProfile`; `text_to_audio` and `Shot::image_prompt` take `&StudioProfile`.

### 6. Startup and scheduler — `src/main.rs`, `src/studio.rs`

- `main`: remove `character::init` and `STUDIO_DATA_DIR`. `AppState::build()` takes no argument. After building the state, `main` calls `db.load_profile(&active_profile_id())`:
  - `None` → error `Unknown STUDIO_PROFILE '{id}'. Known profiles: {list_profile_ids joined by ", "}`;
  - `enabled == false` → error `Profile '{id}' is disabled`;
  - `validate()` error → that error.
  All three stop startup. The banner becomes `🚀 Video Studio v{ver} | profile: {id} ({name}) | categories: {n} | cast: {names or "narrator only"}` with `n` = `list_enabled_categories(id).len()`.
- `AppState.profile` is replaced by `pub profile_id: String`, set by `main` before the state is wrapped in `Arc` (`AppState::build` sets it to `active_profile_id()`; `main` validates it as above).
- New pure `pub fn should_create_production(producer_busy: bool, planner_busy: bool, today: i64, per_day: i64) -> bool` = `!producer_busy && !planner_busy && today < per_day`. The scheduler computes both busy flags with `agent_is_busy` (`unwrap_or(true)` each), and, when true, calls `create_production(&state.profile_id, format!("Create a video of profile {}", state.profile_id))` and `create_job(production_id, AgentType::Producer, AgentType::Producer, "{}")`.

### 7. Producer — `src/agents/producer.rs`

Log prefix `🎬 [Producer]`. `run`:

1. `profile = job_profile(...)` (validates the profile).
2. If `get_production_category` is `Some(id)`: keep it (retry).
   Else: `choose_next(&list_enabled_categories(profile.id), &category_last_used(profile.id))`; if `Some(c)`, `assign_production_category(production_id, &c.id)` and use the returned value (`None` returned → `AgentError::Execute("Production {id} not found")`). If no category is enabled, the production has no category.
3. Log `🎬 [Producer] Category: {name}` or `🎬 [Producer] No category, using the profile's topic brief`.
4. `handoff_job(job, AgentType::Planner, serde_json::to_string(&ProductionOrder { category_id }))` as the last fallible step.

`ProductionOrder { #[serde(default)] pub category_id: Option<String> }` lives in `src/entities/storyboard.rs` next to `Brief`. It is informational: the Planner reads the category from the database, never from the payload (old Planner jobs carry the text `Create new production`).

### 8. Planner — `src/agents/planner.rs`

`run`: `profile`, `category = job_category(...)`, `history = get_recent_topics(profile.id, 30, 30)` (`unwrap_or_default` as today), `(system, prompt) = build_prompt(&profile, category.as_ref(), &history)`, `generate_json(state, &system, &prompt, Some(0.9))`, `Brief::from_llm_json`, `validate_brief(&profile, &mut brief, &history)`, encode, `save_topic`, `handoff_job(Writer)` (same order as today).

`Brief` gains, with `#[serde(default)]` (the struct already has it):

```rust
pub angle: String,           // one-sentence hook
pub key_points: Vec<String>, // 2-4 facts, in order
```

`pub fn build_prompt(profile: &StudioProfile, category: Option<&Category>, history: &[String]) -> (String, String)`. Lines are joined with `\n`, no leading indentation. `{..}` are values; a line in `[brackets]` is conditional.

System:

```text
You are the content planner of "{profile.name}", a YouTube Shorts channel that publishes {profile.format}.
Audience: {profile.audience}
Tone: {profile.tone}
Language: {profile.language}

Pick ONE topic for the next video.

Rules:
1. Write topic, angle and key_points in {profile.language}.
2. The topic fits the CATEGORY and the audience.
3. The topic is one concrete question or idea that can be explained in {profile.duration_secs.1} seconds.
4. Never repeat or paraphrase a topic from PREVIOUS TOPICS.
5. angle: one sentence that makes a viewer stop scrolling.
6. key_points: 2 to 4 short, true facts the video must say, in order.
[cast]    7. main_character must be one of the SPOTLIGHT CHARACTERS and must fit the topic.
[cast]    8. spotlight_characters: other SPOTLIGHT CHARACTERS who take part, may be empty.
[cast]    9. supporting_characters: SUPPORTING CHARACTERS the story needs, may be empty.
[cast]    10. Use only the characters listed, with their exact names.
[no cast] 7. This channel has no cast: return "main_character": "" and empty character lists.

Return JSON only:
{"topic": "...", "angle": "...", "key_points": ["..."], "main_character": "...", "spotlight_characters": ["..."], "supporting_characters": ["..."]}
```

(`[cast]` / `[no cast]` mark which lines appear; the marker itself is not in the prompt.)

Prompt:

```text
CATEGORY: {category.name}
{category.description}
[if example_topics non-empty] Example topics (for style only, do not copy): {example_topics joined by "; "}
[no category: the two lines "CATEGORY: free choice" and "{profile.topic_brief}"]

[cast] SPOTLIGHT CHARACTERS:
[cast] {one block per enabled spotlight character: "- {name} (topic domain: {topic_domain})\n  Age: {age_label}\n  Personality: {personality_prompt}\n  Relations: {relationship_prompt}"}
[cast]
[cast] SUPPORTING CHARACTERS:
[cast] {one block per enabled non-spotlight character: "- {name} ({profession})\n  Age: {age_label}\n  Role: {role}\n  Personality: {personality_prompt}\n  Relations: {relationship_prompt}", or "- none"}

PREVIOUS TOPICS:
{one "- {topic}" line per history entry, or "- none yet"}
```

`validate_brief(profile, brief, history) -> Result<(), AgentError>`: today's checks and canonicalization, plus:

- `angle` trimmed; `key_points` trimmed, empty entries dropped, truncated to the first 4;
- a topic equal to a history entry after trimming and Unicode lowercasing → `AgentError::Execute("Planner repeated a previous topic: {topic}")` (retry);
- names in `spotlight_characters` and `supporting_characters` deduplicated after canonicalization, keeping the first; the main character is removed from both lists.

### 9. Writer — `src/agents/writer.rs`

`run`: decode `Brief`, `profile`, `category = job_category(...)`, `(system, prompt) = build_prompt(&profile, category.as_ref(), &brief)`, `generate_json(..., Some(0.7))`, `Storyboard::from_llm_json`, `finalize_storyboard(&profile, &brief, &mut board)`, encode, `handoff_job(Builder)`.

`Storyboard` gains `#[serde(default)] pub description: String` and `#[serde(default)] pub hashtags: Vec<String>`.

Word budget: `words_min = duration_secs.0 * 2`, `words_max = duration_secs.1 * 5 / 2` (integer arithmetic, `u32`).

`pub fn build_prompt(profile: &StudioProfile, category: Option<&Category>, brief: &Brief) -> (String, String)`. Same conventions as the Planner.

System:

```text
You are the scriptwriter and storyboard director of "{profile.name}". You write {profile.format} as a vertical 9:16 short video for YouTube Shorts, TikTok and Reels.

AUDIENCE: {profile.audience}
TONE: {profile.tone}
VISUAL STYLE: {profile.visual_style}
LANGUAGE: {profile.language}

STORY STRUCTURE:
{category.structure if non-empty, else: "Shot 1 is a hook. One idea per shot. A clear payoff. The last shot is a short recap."}

{cast block: "CHARACTERS IN THIS STORY:\n" + describe() of each enabled character the Brief names (main, spotlight, supporting), in cast order}
{no cast: "VOICE:\nThere is no cast. Every dialogue uses \"character\": \"Narrator\" and speaks to the viewer. \"actors\" may be empty."}

MOTION MUST BE ONE OF:
{"- {m}" per Motion::ALL}

TRANSITION MUST BE ONE OF:
{"- {t}" per Transition::ALL}

ACTOR POSITION MUST BE ONE OF:
{"- {p}" per Position::ALL}

Motion guidelines:
- Dialogue or emotional moment -> zoomin
- Walking or travelling -> panleft or panright
- Landscape or wide setting -> kenburns
- Last shot -> zoomout

Transition guidelines:
- Same place -> fade
- New place -> slideleft
- Time skip -> fadeblack
- Big reveal -> circleopen

Rules:
{numbered list, see below}

Return JSON only:
{"title": "...", "description": "...", "hashtags": ["..."], "shots": [{"shot_id": 1, "transition": "...", "motion": "...", "environment": {"location": "...", "time_of_day": "...", "weather": "..."}, "camera": {"shot_type": "close_up | medium | wide", "angle": "front | low | high | side", "movement": "static"}, "visual_prompt": "...", "actors": [{"character": "...", "position": "...", "action": "...", "emotion": "..."}], "dialogues": [{"character": "...", "text": "..."}]}]}
```

Rules, numbered from 1 in this order:

1. `Write every title, description, hashtag and dialogue in {language}.`
2. `Total length {d0}-{d1} seconds: {words_min}-{words_max} spoken words in total.`
3. `Use {s0}-{s1} shots. Each shot is one still image showing one idea.`
4. `Shot 1 is the hook: it asks the question or shows the surprise in its first line.`
5. `The last shot gives the payoff or a short recap.`
6. `Cover every KEY POINT, in order.`
7. `Each shot has 1 or 2 dialogue lines of at most 20 words each.`
8. `Every shot has at least one dialogue.`
9. `visual_prompt describes one still image: subject, action, setting and composition, in one or two sentences.`
10. `Never describe how a character looks (face, hair, clothes) in visual_prompt; each character's appearance is added automatically.`
11. `Keep the main subject in the center: the image is cropped to a vertical 9:16 frame.`
12. `Never put written words, signs, captions or logos in a visual_prompt.`
13. `Use only the motion, transition and position names listed above.`
14. `title: at most 60 characters, no hashtags, no emoji.`
15. `description: one or two sentences that tell a viewer what they will learn.`
16. `hashtags: 3 to 5 single words without spaces or #.`

then, with a cast: `Only the characters listed above appear or speak, with their exact names.`, `The main character drives the story and speaks in the first shot.`, `Each character speaks in their own speaking style.`; without a cast: `Narration only: no dialogue between characters.`; then each of `profile.content_rules`.

Prompt:

```text
TOPIC: {brief.topic}
[if angle non-empty] ANGLE: {brief.angle}
[if key_points non-empty] KEY POINTS:
[if key_points non-empty] {"{i}. {point}" per key point, from 1}
[cast] MAIN CHARACTER: {main_character}
[cast] SPOTLIGHT CHARACTERS: {joined by ", ", or "none"}
[cast] SUPPORTING CHARACTERS: {joined by ", ", or "none"}

Write the storyboard. Return JSON only.
```

`pub fn finalize_storyboard(profile: &StudioProfile, brief: &Brief, board: &mut Storyboard)` (after `from_llm_json`, which is unchanged):

- `title`: trimmed; empty → `brief.topic`; then at most 100 characters (`helper::truncate_chars`).
- `description`: trimmed.
- `hashtags = normalize_hashtags(...)` (§10).
- With a cast: every `actor.character` and `dialogue.character` that `profile.character()` resolves becomes the full name; a dialogue speaker equal to `Narrator` (case-insensitive) becomes exactly `Narrator`; other names are left as they are.
- Without a cast: every `dialogue.character` becomes `Narrator`.

### 10. Metadata to the Publisher

- `src/entities/storyboard.rs`: `pub fn normalize_hashtags(tags: &[String]) -> Vec<String>`: for each tag, strip leading `#`, keep only characters where `char::is_alphanumeric()` or `_`; drop empty; drop case-insensitive duplicates keeping the first; keep the first 5. Stored without `#`.
- `Timeline` and `FinalCut` gain `#[serde(default)] pub description: String` and `#[serde(default)] pub hashtags: Vec<String>`. The Builder copies them from the `Storyboard` into the `Timeline`; the Renderer copies them from the `Timeline` into the `FinalCut` (also on the early return when `final_video.mp4` exists).
- `src/agents/publisher.rs`: new `pub fn publish_metadata(profile: &StudioProfile, cut: &FinalCut) -> (String, Vec<String>)`:
  - description = the non-empty parts among `cut.description.trim()`, `profile.publish.description.trim()` and the hashtag line (`#a #b #c`, from `cut.hashtags`) joined with `\n\n`; then `<` and `>` removed; then at most 4900 characters;
  - tags = `profile.publish.tags` then `cut.hashtags`, case-insensitive duplicates dropped keeping the first; a tag is added only while the sum of the character counts of the kept tags plus one per tag stays at most 450.
  The YouTube config uses these two values; TikTok is unchanged.

### 11. Remove TOML and the data folder

Delete `data/characters/` (the four `.toml` files and `README.md`) and the `data/` folder if it is then empty. Remove `toml` from `Cargo.toml`. Remove `STUDIO_DATA_DIR` from `.env.example` and the code.

### 12. Docs

- New `docs/catalog.md`: the three tables and their columns (the character field table of the old `data/characters/README.md`, adapted), how each field reaches the prompts (Planner, Writer, image prompt, speech), validation rules (§3), and SQL examples: add a character, retire one (`enabled = false`), add a category, add a profile with its categories, switch `STUDIO_PROFILE`. State that changes apply to the next job without a restart (the catalog is read per job), except the active profile's existence check at startup.
- `AGENTS.md`: Producer section (category choice), Planner/Writer inputs and outputs with the new fields, the pipeline diagram `Producer -> Planner -> ...` with `ProductionOrder`, the new tables, profile section pointing to `docs/catalog.md`.
- `CLAUDE.md`: code map (`category.rs`, catalog in `src/db.rs`), remove TOML mentions, convention "catalog data lives in the database; never in Rust".
- `README.md`: replace the "Fields", "Built-in profiles", "Characters" and "Create a new video type" sections with a short summary and a link to `docs/catalog.md`; remove `STUDIO_DATA_DIR` from the env table and the tree.

## Contracts and invariants

- **Payloads** stay decodable, `APP_VERSION` stays `1`:
  - an old Planner job (payload `Create new production`, production without category) runs: the Planner never decodes its payload and uses `topic_brief` when the category is `None`;
  - old `Brief`, `Storyboard`, `Timeline`, `FinalCut` JSON decode with the new fields empty (tests S20-S23).
- **Ordering**: Producer → Planner → Writer → Builder → Renderer → Publisher → Cleaner, every step through `handoff_job` as its last fallible step.
- **Idempotency**: a Producer retry keeps the category stored first (`COALESCE` in one statement); a Planner or Writer retry is a new LLM call, as today. Builder and Renderer asset skipping is unchanged.
- **Ownership**: one scheduler creates productions; with the Producer in front, the scheduler waits while a Producer **or** Planner job is pending or processing, so it never creates more than one production at a time.
- **Synchronization**: Builder/Renderer timing untouched.
- **Persistence**: migrations `0003` and `0004` are new files; `0001`/`0002` unchanged. The seed is idempotent (`ON CONFLICT DO NOTHING`).

## Edge cases and risks

| Case | Behaviour |
|---|---|
| Profile has no enabled category | Producer stores none; Planner uses `topic_brief`. |
| A category is disabled after a production picked it | That production keeps and loads it (`load_category` ignores `enabled`). |
| A character is edited in the database to clash with another | `validate` fails: startup stops (active profile) or the job errors and retries, then fails. |
| Operator deletes a category used by productions | Refused by the foreign key. Document "disable, do not delete". |
| Planner repeats a topic | Error, retry with backoff (max 3 attempts). |
| LLM returns unknown speaker names | Left as they are (base voice, no look), as today. |
| `birth_year` NULL | Age `unspecified`, as today. |
| Existing database already at migration 2 | `0003` adds tables and a nullable column; `0004` seeds. Covered by `postgres_schema_applies_twice` and S1. |

## Risk tier and test matrix

Tier **T2**. All tests below are new unless marked "rewritten" (the old test depended on removed static data; the requirement changed as this PRD says). Unit tests go in the `tests` module of the named file.

| ID | Group | Given / When / Then | Test name | Level | Invariant |
|---|---|---|---|---|---|
| S1 | catalog-db | fresh schema / load `kids_edu` and `explainer` / both exist and `validate()`; kids cast is `[Quốc Khánh, Hoàng Yến, Nam, Diễm Sương]` in order with nicknames `[Bin, Hoàng Yến, Nam, Suong]`, only the first is spotlight, `visual_anchor()` has no `{age}`; explainer cast empty; 6 and 5 enabled categories in `sort_order` | `postgres_seeded_catalog_loads` (`src/db.rs`) | integration | persistence |
| S2 | catalog-db | seed applied / run `0004` SQL again / row counts unchanged | `postgres_seed_is_idempotent` (`src/db.rs`) | integration | persistence |
| S3 | catalog-db | unknown id / `load_profile` / `Ok(None)` | `postgres_unknown_profile_is_none` (`src/db.rs`) | integration | |
| S4 | catalog-db | productions: cat A used at t1, cat B at t2, cat C failed, other profile uses D / `category_last_used` / `{A:t1, B:t2}` | `postgres_category_last_used_ignores_failed_and_other_profiles` (`src/db.rs`) | integration | |
| S5 | catalog-db | production without category / assign A then B / both calls return A, stored A; unknown production → `None` | `postgres_category_assignment_first_wins` (`src/db.rs`) | integration | idempotency |
| S6 | catalog-db | one production / 20 concurrent `assign_production_category` with 20 distinct ids / all return the same id, equal to the stored one | `postgres_concurrent_category_assignment_single_winner` (`src/db.rs`) | stress | idempotency |
| S7 | entities | kids fixture / `validate` / Ok; explainer fixture Ok | `validate_accepts_fixtures` (`profile.rs`) | unit | |
| S8 | entities | cases: duplicate name; nickname equal to another name; name `Narrator`; nickname `Narrator`; enabled cast without spotlight; disabled clash still rejected; `duration (0,10)`, `(60,30)`; `shot (5,3)` / `validate` / each `Err` (rewritten from `rejects_bad_data`, `profiles_are_well_formed`) | `validate_rejects_bad_profiles` (`profile.rs`) | unit | |
| S9 | entities | one character with only `name`, `spotlight` / `validate`, `age_label`, `voice` / Ok, `unspecified`, `None` (rewritten from `minimal_file_only_needs_a_name`) | `minimal_character_is_valid` (`character.rs`) | unit | |
| S10 | entities | `STUDIO_PROFILE` unset / empty / `" explainer "` → `kids_edu`, `kids_edu`, `explainer`. Use a pure helper `active_profile_id_from(Option<&str>)` called by `active_profile_id()` so the test does not touch the process env | `active_profile_id_defaults_and_trims` (`profile.rs`) | unit | |
| S11 | producer | categories A(sort 1), B(2), C(3), all enabled; last_used `{A: 10, B: 5}` / `choose_next` / C; with `{A:10,B:5,C:7}` → B; ties equal times → lower sort; none enabled / empty slice → `None` | `choose_next_prefers_unused_then_oldest` (`category.rs`) | unit | |
| S12 | producer | production already has category A, B is least used / Producer step logic / keeps A. Extract `async fn resolve_category(db, production_id, profile_id) -> Result<Option<String>, String>` in `producer.rs` and test it against `TestDb` | `postgres_producer_keeps_assigned_category` (`producer.rs`) | integration | idempotency |
| S13 | producer | seeded `kids_edu`, no productions / `resolve_category` / `kids_why_nature` stored; profile with no enabled category → `None`, column stays NULL | `postgres_producer_picks_least_recent_category` (`producer.rs`) | integration | |
| S14 | scheduler | `should_create_production` truth table: producer busy → false; planner busy → false; today == per_day → false; all clear → true | `scheduler_waits_for_producer_and_planner` (`studio.rs`) | unit | ownership |
| S15 | planner | kids fixture + category + history `["Why stars twinkle"]` / `build_prompt` / system has name, format, audience, tone, language, rules 7-10 and the JSON keys `angle`, `key_points`; prompt has category name, description, examples, the spotlight block of Quốc Khánh, the supporting block of Nam, `- Why stars twinkle` | `planner_prompt_has_category_cast_and_history` (`planner.rs`) | unit | |
| S16 | planner | explainer fixture, no category, empty history / `build_prompt` / has `CATEGORY: free choice`, `topic_brief`, `- none yet`, the no-cast rule, no `SPOTLIGHT CHARACTERS` | `planner_prompt_without_cast_or_category` (`planner.rs`) | unit | |
| S17 | planner | (rewritten from `validates_and_canonicalizes_cast`) nickname → full name; non-spotlight main → Err; unknown name → Err; narrator-only clears names; plus: topic `" why stars TWINKLE "` with history `["Why stars twinkle"]` → Err; 6 key points with one blank → 4 kept, trimmed; duplicate/main names removed from lists | `validate_brief_canonicalizes_and_rejects_repeats` (`planner.rs`) | unit | |
| S18 | writer | kids fixture + category + brief with angle and 2 key points / `build_prompt` / system has `category.structure`, `CHARACTERS IN THIS STORY` with Quốc Khánh's `describe()`, not a non-chosen character (Diễm Sương when not in the brief), every `Motion::ALL` name, the word budget `90-187`, rule 10, each `content_rules` entry; prompt has `ANGLE:`, `1. ` and `2. ` key points, `MAIN CHARACTER: Quốc Khánh` | `writer_prompt_has_structure_budget_cast_and_key_points` (`writer.rs`) | unit | |
| S19 | writer | explainer fixture, no category, brief without angle/key points / `build_prompt` / default structure line, `VOICE:` block, `Narration only`, no `ANGLE:`, no `KEY POINTS:`, no `MAIN CHARACTER` | `writer_prompt_narrator_only_defaults` (`writer.rs`) | unit | |
| S20 | writer | kids fixture; board with speakers `Bin`, `narrator`, `Ghost`, actor `Suong`, empty title, hashtags `["#Science", "science", "a b", "", "x","y","z","w"]` / `finalize_storyboard` / `Quốc Khánh`, `Narrator`, `Ghost`, `Diễm Sương`, title = brief topic, hashtags `["Science", "ab", "x", "y", "z"]`; explainer: every speaker `Narrator` | `finalize_storyboard_canonicalizes_names_title_and_hashtags` (`writer.rs`) | unit | |
| S21 | payloads | old JSON of `Brief` (existing test), `Storyboard` (no description/hashtags), `Timeline`, `FinalCut` as produced on `main` / decode / Ok, new fields empty | `queued_payloads_still_decode` (`storyboard.rs`; keep `queued_brief_payload_still_decodes`) | unit | persistence |
| S22 | payloads | `Brief` with angle and key points / encode then decode / equal fields | `brief_round_trips_new_fields` (`storyboard.rs`) | unit | persistence |
| S23 | metadata | `Storyboard` with description and hashtags / Builder's timeline assembly copies them; Renderer's `FinalCut` copies them. Extract pure `fn final_cut(timeline: &Timeline) -> FinalCut` in `renderer.rs`; the Builder assembles the `Timeline` in a pure fn `fn timeline_from(storyboard: &Storyboard, clips: Vec<Clip>, output: &str) -> Timeline` | `timeline_and_final_cut_carry_metadata` (`builder.rs` and `renderer.rs`, one test each: `builder::timeline_carries_metadata`, `renderer::final_cut_carries_metadata`) | unit | |
| S24 | metadata | kids fixture, cut with description `"Learn <why> the sky is blue."`, hashtags `["Science","education"]` / `publish_metadata` / description `"Learn why the sky is blue.\n\n{profile description}\n\n#Science #education"`; tags = profile tags then `Science` (`education` dropped as duplicate of profile tag); with empty description and hashtags → only the profile description; 100 tags of 20 chars → total ≤ 450 | `publish_metadata_merges_profile_and_video` (`publisher.rs`) | unit | |
| S25 | catalog-prompt | kids fixture, shot with actor `Bin` / `image_prompt(&profile)` / as today (rewritten to use the fixture instead of `init_for_tests`) | `image_prompt_uses_style_shot_and_character_look` (`storyboard.rs`) | unit | |
| S26 | catalog-db | `postgres_schema_applies_twice`, `postgres_changed_migration_is_refused`, and all other existing `postgres_*` tests still pass with 4 migrations | existing | integration | persistence |

The stress run for T2: `postgres_concurrent` (S6 plus the existing `postgres_concurrent_claims_are_distinct`, `postgres_concurrent_first_start`, `postgres_concurrent_publishers_upload_once`).

## Acceptance criteria

| # | Criterion | Check |
|---|---|---|
| 1 | Profiles, categories and characters live in PostgreSQL and are seeded with today's two profiles, the 4 characters and 11 categories. | S1, S2 |
| 2 | Each production records its category; the Producer picks the least recently used enabled category and keeps it on retry. | S4, S5, S6, S11-S13 |
| 3 | No Rust constant or file holds catalog data: `PROFILES`, TOML loading, `data/characters/`, `STUDIO_DATA_DIR` and `toml` are gone. | `git grep -n "PROFILES\|STUDIO_DATA_DIR\|toml::\|data/characters"` in `src/`, `Cargo.toml`, `.env.example` → no match |
| 4 | Startup refuses an unknown, disabled or invalid active profile. | S8, S10; G8 reads `main.rs` |
| 5 | The Planner prompt includes category, cast and history; it returns angle and key points; repeated topics are rejected. | S15-S17 |
| 6 | The Writer prompt has structure, word budget, key points and no duplicated looks; names are canonicalized; description and hashtags are produced. | S18-S20 |
| 7 | Description and hashtags reach YouTube merged with the profile's. | S23, S24 |
| 8 | Queued jobs of `main` keep working; `APP_VERSION` is `1`. | S21, S22; G8 reads `db.rs` |
| 9 | The scheduler never starts a production while a Producer or Planner job is open. | S14 |
| 10 | Docs describe the catalog and the new stage. | `docs/catalog.md` exists; G8 reads the docs |

## Verification commands

```bash
cargo check
cargo clippy --all-targets      # no new warnings compared to main
cargo test
TEST_DATABASE_URL=postgres://... cargo test postgres -- --ignored
for i in $(seq 20); do cargo test postgres_concurrent -q -- --ignored || break; done   # 20/20
cargo test renders -- --ignored  # the Renderer gets final_cut(); must still render
```

## Commit plan

Red first (T2): one `test(...) [red]` commit per group below with its matrix tests and the minimum stubs to compile, then the Green commit of that group. S6 (invariant) gets its own Red and Green commit.

1. `catalog-db`: migrations `0003`, `0004`; `db.rs` methods; `Production.category_id`. (S1-S6, S26)
2. `entities`: owned `StudioProfile`, `validate`, fixtures, `Character` from rows, `Category`, removal of TOML loading; `agent.rs` `job_profile` / `job_category`; `main.rs` startup; Builder `Arc<StudioProfile>`. (S7-S10, S25)
3. `producer`: Producer agent, `should_create_production`, scheduler. (S11-S14)
4. `planner`: `Brief` fields, `build_prompt`, `validate_brief`, `generate_json` temperature argument. (S15-S17, S22)
5. `writer`: `Storyboard` fields, `build_prompt`, `finalize_storyboard`, `normalize_hashtags`. (S18-S21)
6. `metadata`: `Timeline`/`FinalCut` fields, Builder/Renderer copies, `publish_metadata`. (S23, S24)
7. `docs`: delete `data/`, update docs and `.env.example`.

## Assumptions

- The channel stays one profile per running studio (`STUDIO_PROFILE`), because one YouTube login is one channel.
- Category choice is least-recently-used, not weighted or random, so it is deterministic and testable.
- The content of the two existing profiles is kept (including the `kids_edu` rules "No Chinese elements." and "Use English context only." and its tags); only the rules listed in §2 are added.
- Temperatures: Planner 0.9 (variety), Writer 0.7 (follows rules).
