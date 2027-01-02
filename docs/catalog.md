# Catalog: profiles, categories and characters

What the studio makes is data in PostgreSQL, not code. Three tables describe it, and every job reads them when it starts. **Edits apply to the next job without a restart or a rebuild.** Only the check of the enabled profiles (they must load and be valid) runs once at startup.

- **Profile** (`profiles`): one kind of video or channel: audience, tone, visual style, length, rules, YouTube settings.
- **Category** (`categories`): a sub-topic of a profile. The Producer gives each new video the category used least recently, so topics rotate.
- **Character** (`characters`): a recurring on-screen person of a profile. A profile without enabled characters is narrator-only.

Each production stores its profile and category (`productions.profile`, `productions.category_id`), so history shows what kind of video each one was.

Migration `0004` seeds four profiles: `kids_life_skills` (enabled, Bin's family, 6 categories), `whodunit` (enabled, narrator only, 6 categories), `kids_english` (disabled, Bin's family, 6 categories) and `cultivation_saga` (disabled, narrator only, 3 categories). Use `psql "$DATABASE_URL"` for every example below.

## Tables

### `profiles`

| Column | Meaning | Used by |
|---|---|---|
| `id` | Slug `[a-z0-9_]+`. Never rename it after producing videos: topic history is keyed by it. | all |
| `enabled` | `true` = the scheduler produces videos for it. Startup stops if no profile is enabled or an enabled one is invalid. | startup, scheduler |
| `name`, `format`, `audience`, `tone`, `language` | Who the channel is and how it speaks. | Planner, Writer |
| `topic_brief` | What to plan when the production has no category. | Planner |
| `visual_style` | Art style put in front of every image prompt. | Writer, image prompts |
| `duration_min`, `duration_max` | Target length in seconds (1 to 600). Sets the Writer's word budget: `min * 2` to `max * 2.5` words. | Writer |
| `shot_min`, `shot_max` | Number of shots (1 to 60). | Writer |
| `content_rules` | Extra rules appended to the Writer's rule list. | Writer |
| `publish_description`, `publish_tags` | Channel description and tags, merged with the video's own. | Publisher |
| `youtube_category` | YouTube category id (`27` Education, `24` Entertainment, `28` Science & Technology). | Publisher |
| `productions_per_day` | Videos per day for this profile (0 = none). | Scheduler |
| `youtube_account` | `oauth_tokens.provider` of the YouTube login it publishes with: `youtube`, or `youtube_<suffix>` (lowercase letters and digits). Profiles may share an account. | Scheduler, Publisher |
| `cast_size` | Characters the LLM designs for this profile (0 to 6). 0 = narrator-only, no cast is designed. | Producer |
| `cast_brief` | Who the cast should be, given to the LLM when it designs the cast. | Producer |
| `made_for_kids` | YouTube "made for kids" flag. Must be `true` for content aimed at children. | Publisher |

### `categories`

| Column | Meaning |
|---|---|
| `id` | Slug `[a-z0-9_]+`. |
| `profile_id` | Owner profile. |
| `enabled` | `false` stops offering it to new productions. A production that already picked it keeps it. |
| `sort_order` | Order of rotation for categories never used (lowest first). |
| `name`, `description` | Shown to the Planner as `CATEGORY`. |
| `structure` | Story shape given to the Writer. Empty = a generic hook / payoff / recap structure. |
| `example_topics` | Examples for the Planner (style only, it must not copy them). |

### `characters`

| Column | Meaning | Used in |
|---|---|---|
| `profile_id`, `sort_order` | Owner profile, position in prompts (lowest first). | all |
| `enabled` | `false` retires the character. A disabled character is invisible to the pipeline. | Planner, Writer |
| `spotlight` | `true` = can be the main character; `false` = supporting character. | Planner |
| `name` | Required, unique per profile. `Narrator` is reserved. The LLM uses it (or `nickname`) as actor and speaker name. | all |
| `nickname` | Short name. Names the LLM returns are matched against `name` or `nickname`; the stored name is the full one. | Planner, Writer |
| `voice_id` | ElevenLabs voice id. Empty = the base voice. Piper ignores it. | Builder |
| `birth_year` | Age is computed from it at run time. `NULL` = `unspecified`. | Planner, Writer, `{age}` |
| `role`, `family_role`, `story_function`, `profession`, `topic_domain` | Narrative role, relationship, what they do in a story, job, topics they fit. | Planner, Writer |
| `catchphrase`, `speaking_style` | How they talk. | Writer |
| `visual_template` | What they look like. `{age}` is replaced with the age. Added automatically to the image prompt of every shot they appear in, so the Writer never describes looks. | image prompts, Writer |
| `strengths`, `weaknesses`, `core_values` | Traits that drive the story. | Writer |
| `relationship_prompt`, `personality_prompt` | Who they are and how they relate to the others. | Planner, Writer |

## How the data reaches the agents

1. **Producer**: picks an enabled category of the profile (never used first, else the oldest use; failed productions do not count) and stores it on the production. A retry keeps the first choice.
2. **Planner**: the prompt has the category (`description`, `example_topics`), the spotlight and supporting characters and the last 30 days of topics. It returns `topic`, `angle` (the hook), `key_points` (2 to 4 facts) and the cast of the video. A topic equal to an earlier one is rejected and retried.
3. **Writer**: the prompt has the category `structure`, the word budget, the `describe()` of the characters in the brief and the key points. It returns the storyboard plus `description` and `hashtags`.
4. **Builder**: image prompt = `visual_style` + the shot + each actor's `visual_template`; speech uses the speaker's `voice_id`.
5. **Publisher**: uploads with the profile's `youtube_account`. YouTube description = the video's description, the profile's `publish_description`, then the hashtags. Tags = `publish_tags` then the hashtags.

## Validation

The active profile is checked at startup and every job checks its own profile. An invalid profile stops startup, or makes the job error and retry, with a message that starts with `profile <id>:`:

- `id` is a slug; `0 < duration_min <= duration_max`; `0 < shot_min <= shot_max`;
- every character has a non-empty `name`, and neither `name` nor `nickname` is `Narrator`;
- across **all** characters, enabled or not, each name and nickname belongs to one character (a nickname equal to the character's own name is fine);
- if any character is enabled, at least one enabled character has `spotlight = true`.

The database also refuses a bad slug, a bad range, a duplicate `(profile_id, name)` and a category or character of an unknown profile.

## The cast is designed, not seeded

No character is seeded. When a production starts for a profile with `cast_size > 0` and **no character row at all** (enabled or not), the Producer asks Gemini once to design `cast_size` characters from the profile and its `cast_brief`, and stores them (the first is the main character). Later productions, and retries, reuse them: the paid call happens once per profile.

- Disabling characters never triggers a new cast.
- Deleting **every** character row of a profile makes the next production design a fresh cast.
- To use your own cast, insert the characters before the first production (see below); the Producer then leaves them alone.

## SQL examples

Add a character (`{age}` in `visual_template` becomes the age):

```sql
INSERT INTO characters (profile_id, sort_order, spotlight, name, nickname, birth_year, role,
                        speaking_style, visual_template, personality_prompt, relationship_prompt,
                        created_at, updated_at)
VALUES ('kids_life_skills', 5, FALSE, 'Lan', 'Lan', 2019, 'Little sister',
        'Shy, whispers, repeats the last word',
        'A 3D Pixar style illustration of a cute Vietnamese girl, age {age}, two braids, yellow dress',
        'A shy little girl who loves animals.',
        'Lan is Bin''s younger cousin.',
        EXTRACT(EPOCH FROM now())::BIGINT, EXTRACT(EPOCH FROM now())::BIGINT);
```

Retire a character (disable, do not delete: old productions may name them):

```sql
UPDATE characters SET enabled = FALSE, updated_at = EXTRACT(EPOCH FROM now())::BIGINT
WHERE profile_id = 'kids_life_skills' AND name = 'Lan';
```

Add a category (it enters the rotation as a never-used category):

```sql
INSERT INTO categories (id, profile_id, sort_order, name, description, structure, example_topics, created_at, updated_at)
VALUES ('kids_space', 'kids_life_skills', 7, 'Space',
        'One simple, true fact about the sun, moon, stars or planets.',
        'Shot 1: the main character looks up and asks a question. Middle shots: the family explains one step per shot. Payoff: the answer in one sentence. Last shot: the lesson.',
        ARRAY['Why does the moon change shape?', 'Why do stars twinkle?'],
        EXTRACT(EPOCH FROM now())::BIGINT, EXTRACT(EPOCH FROM now())::BIGINT);
```

Disable a category (never `DELETE` one that productions used: the foreign key refuses it):

```sql
UPDATE categories SET enabled = FALSE WHERE id = 'kids_space';
```

Add a profile with its categories (a narrator-only channel needs no characters), then enable it (the `youtube_account` column defaults to `youtube`; give it its own, for example `youtube_cooking`, to publish to another channel):

```sql
INSERT INTO profiles (id, enabled, name, format, audience, tone, topic_brief, language, visual_style,
                      duration_min, duration_max, shot_min, shot_max, content_rules,
                      publish_description, publish_tags, youtube_category, made_for_kids,
                      productions_per_day, youtube_account, created_at, updated_at)
VALUES ('cooking_tips', TRUE, 'Kitchen in a Minute', 'a short narrated cooking tip', 'home cooks',
        'friendly, practical', 'one practical cooking tip', 'English',
        'bright food photography style illustration', 30, 45, 6, 10,
        ARRAY['Name every ingredient.', 'No brand names.'],
        'A quick AI-generated cooking tip', ARRAY['cooking', 'tips', 'shorts'], '26', FALSE,
        2, 'youtube_cooking',
        EXTRACT(EPOCH FROM now())::BIGINT, EXTRACT(EPOCH FROM now())::BIGINT);

INSERT INTO categories (id, profile_id, sort_order, name, description, created_at, updated_at)
VALUES ('cooking_basics', 'cooking_tips', 1, 'Basics', 'A basic technique every cook should know.',
        EXTRACT(EPOCH FROM now())::BIGINT, EXTRACT(EPOCH FROM now())::BIGINT);
```

Turn a video type on or off: `UPDATE profiles SET enabled = TRUE WHERE id = 'kids_english';` and restart. The scheduler alternates between the enabled profiles; running productions keep the profile they started with.

`cultivation_saga` is stored disabled for later: the pipeline still makes vertical 9:16 videos of at most 10 minutes, and true long-form 16:9 episodes with continuity between episodes are a separate task.

A profile publishes only when its YouTube account is logged in: at startup the studio opens one Google login per missing account (or reads `YOUTUBE_REFRESH_TOKEN_<SUFFIX>`), and the scheduler skips profiles whose account has no login. Each account must be a DIFFERENT Google account and channel: the upload-only scope cannot list channels, so the studio cannot check it. The login page always shows the account picker, so choose the right one each time.
