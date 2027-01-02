# PRD: profiles, categories and characters in the database; rewritten agent prompts

Issue: VS-2. Risk tier: **T2** (schema redesign, the Producer becomes a real pipeline stage). One pull request, organized in the commits of "Commit plan".

## Revision 2: the user's video types, one YouTube channel per type

After the first G8 review (PR #2 at `d25dc64`), the user gave the video types they want, with their status, and chose **one YouTube channel per type**. This revision **overrides** every section below where they conflict. Sections it does not mention stay as written. PR #2 is not merged, so `0003_catalog.sql` and `0004_seed_catalog.sql` are edited in place: no new migration file.

### R1. Catalog content — `0004_seed_catalog.sql`

- **Remove `kids_edu` and `explainer` from the seed** (their profile rows, their 11 categories and the `kids_edu` characters): the user asked to keep only the four new types. Old productions of those profiles can no longer load their profile; a job still queued for one fails with `uses unknown profile`, which is accepted. Tests that used `kids_edu`, `kids_why_nature` and the other old ids switch to the new ids (for example `kids_life_skills`, `life_healthy_habits`), and `fixtures::kids_profile()` takes the `kids_life_skills` values; `fixtures::explainer_profile()` is replaced by `fixtures::whodunit_profile()` wherever a narrator-only profile is needed.
- Seed exactly the four profiles below. Columns that are not listed take these values: `language = 'English'`; `duration_min/max = 45/75`; `shot_min/max = 8/15` (`whodunit` uses 8/14).
- `KIDS_RULES` means these eight rules, in this order: `Every shot must contain dialogue from the characters.`, `Content and visual prompts must be kid-friendly.`, `Suitable for the main character's age.`, `No Chinese elements.`, `Use English context only.`, `Use simple words a five-year-old understands.`, `Show a small problem or question, never real danger; every worry ends calmly and safely.`, `No brand names, real celebrities or copyrighted characters.`
- `KIDS_STYLE` means `3D Pixar style animation, bright colors, soft lighting, child-friendly`.
- `FAMILY_CAST` means the four character rows now in `0004` under `kids_edu` (Quốc Khánh, Hoàng Yến, Nam, Diễm Sương), with every column value unchanged except `profile_id`: insert them once for `kids_life_skills` and once for `kids_english`. Their text stays byte-identical to the TOML files on `main`.

**Profile `kids_life_skills`** (enabled):

| Column | Value |
|---|---|
| name | `Bin's Life Skills` |
| format | `a short animated story that teaches young children one everyday life skill, told through a recurring family cast` |
| audience | `children aged 4-8 and their parents` |
| tone | `warm, playful, gentle, encouraging` |
| topic_brief | `one everyday life skill a young child can learn and try today` |
| visual_style | KIDS_STYLE |
| content_rules | KIDS_RULES, then `Show the skill as small, concrete steps the child can copy.`, `End with the child proudly doing the skill.` |
| publish_description | `Short animated stories that teach kids everyday life skills with Bin and his family.` |
| publish_tags | `kids`, `life skills`, `cartoon`, `education`, `children`, `parenting` |
| youtube_category / made_for_kids | `27` / TRUE |
| productions_per_day / youtube_account | 3 / `youtube` |
| characters | FAMILY_CAST |

`structure` of every `kids_life_skills` category:
`Shot 1: the main character meets a small everyday problem. Middle shots: the characters try, make a small mistake or ask an adult, one small step per shot. Payoff: the skill, shown as simple steps the child can copy. Last shot: the main character does the skill proudly and says the lesson in their own words.`

| sort | id | name | description | example_topics |
|---|---|---|---|---|
| 1 | `life_healthy_habits` | Healthy habits | One everyday healthy habit (washing hands, brushing teeth, sleeping on time, eating vegetables, drinking water, moving) and why it helps the body. | `Why we wash our hands before eating`, `Brushing teeth for two minutes`, `Why we go to bed on time` |
| 2 | `life_feelings_kindness` | Feelings and kindness | Naming a feeling and handling it well (anger, fear, sadness, jealousy), sharing, waiting your turn and saying sorry. | `What to do when you feel angry`, `How to say sorry`, `Sharing toys with a friend` |
| 3 | `life_staying_safe` | Staying safe | One safety rule for young children (crossing the street, hot things, water, sharp things, getting lost), taught calmly and without fear. | `How to cross the street safely`, `Why we don't touch a hot stove`, `What to do if you get lost` |
| 4 | `life_self_care` | Self-care and independence | Doing something by yourself: getting dressed, putting on shoes, packing a school bag, tidying toys. | `Putting on shoes by yourself`, `Packing your school bag`, `Tidying up your toys` |
| 5 | `life_manners_friendship` | Manners and friendship | Polite words and good behavior with others: please and thank you, greeting people, listening, table manners, making a new friend. | `Saying please and thank you`, `How to make a new friend`, `Good manners at the table` |
| 6 | `life_chores_responsibility` | Chores and responsibility | Small jobs at home and keeping promises: helping with chores, caring for a pet or plant, saving money, taking care of your things. | `Helping set the table`, `Taking care of a plant`, `Saving coins in a piggy bank` |

**Profile `kids_english`** (disabled):

| Column | Value |
|---|---|
| name | `Bin Learns English` |
| format | `a short animated story that teaches young children a few everyday English words or one simple English phrase, told through a recurring family cast` |
| audience | `Vietnamese children aged 4-8 who are starting to learn English, and their parents` |
| tone | `warm, playful, slow and clear, with lots of repetition` |
| topic_brief | `a small set of everyday English words or one simple phrase a young learner can use today` |
| visual_style | KIDS_STYLE |
| content_rules | KIDS_RULES, then `Teach 3 to 5 new English words or one short phrase per video.`, `Say each new word at least twice, in a short, simple sentence.`, `Show each new word as an object or action in the image, never as written text.` |
| publish_description | `Short animated stories that help kids learn everyday English words with Bin and his family.` |
| publish_tags | `learn english`, `english for kids`, `kids`, `cartoon`, `vocabulary` |
| youtube_category / made_for_kids | `27` / TRUE |
| productions_per_day / youtube_account | 3 / `youtube_english` |
| characters | FAMILY_CAST |

`structure` of every `kids_english` category:
`Shot 1: the main character meets a situation that needs the new words. Middle shots: a family member says each new word while showing it, and the child repeats it. Payoff: the child uses the new words in one sentence. Last shot: a quick recap of every new word.`

| sort | id | name | description | example_topics |
|---|---|---|---|---|
| 1 | `english_home` | Words at home | Names of everyday things at home: rooms, furniture, kitchen items, toys. | `Things in the kitchen`, `My bedroom`, `Bath time words` |
| 2 | `english_animals_colors` | Animals and colors | Names of common animals and colors. | `Farm animals`, `Colors of fruit`, `Animals at the zoo` |
| 3 | `english_greetings` | Greetings and polite phrases | Hello, goodbye, please, thank you, sorry, excuse me, and when to use them. | `Saying hello and goodbye`, `Please and thank you`, `Excuse me and sorry` |
| 4 | `english_numbers_shapes` | Numbers and shapes | Counting from one to ten and simple shapes. | `Counting to ten`, `Circles, squares and triangles`, `How many apples?` |
| 5 | `english_food` | Food | Names of fruit, vegetables and everyday meals. | `Fruit I like`, `Breakfast words`, `At the market` |
| 6 | `english_feelings` | Feelings | Words for feelings: happy, sad, angry, scared, tired, excited. | `Happy and sad`, `I am tired`, `I feel excited` |

**Profile `whodunit`** (enabled, no cast):

| Column | Value |
|---|---|
| name | `Spot the Suspect` |
| format | `a short mystery video that shows one small case and three or four suspects, gives the viewer a few visual clues, and challenges them to find the most suspicious person` |
| audience | `teenagers and adults who enjoy puzzles and detective stories` |
| tone | `suspenseful, clever, playful, fair to the viewer` |
| topic_brief | `a small everyday mystery with three or four suspects and one fair, visible clue that points to the culprit` |
| visual_style | `cinematic realistic digital illustration, moody lighting, high detail, clear faces and objects` |
| shot_min / shot_max | 8 / 14 |
| content_rules | `The narrator is a detective who speaks to the viewer and quotes what each suspect says.`, `Cases are small and harmless: a missing item, a broken object, a spoiled surprise, a prank. No murder, blood, weapons or injuries.`, `Introduce three or four suspects, each in their own shot, with a name, what they were doing and one visible detail.`, `Every clue needed to solve the case is shown in a visual_prompt or said in a dialogue before the question.`, `Exactly one suspect is the culprit, and one clear clue proves it.`, `Add one red herring that points to an innocent suspect.`, `The second-to-last shot asks the viewer who is the most suspicious and tells them to pause and guess.`, `The last shot reveals the culprit and the clue that proves it.`, `No real people, brands or real crimes.` |
| publish_description | `A short mystery: watch the clues and find the suspect before the reveal.` |
| publish_tags | `mystery`, `detective`, `puzzle`, `whodunit`, `riddle`, `brain teaser` |
| youtube_category / made_for_kids | `24` / FALSE |
| productions_per_day / youtube_account | 3 / `youtube_mystery` |

`structure` of every `whodunit` category:
`Shot 1: the hook, the case in one sentence (what went missing or wrong, where and when). Next shots: one suspect per shot, with what they claim and one visible detail. Then one or two shots that show the clues at the scene. Second-to-last shot: the detective asks the viewer who is the most suspicious and tells them to pause and guess. Last shot: the reveal, naming the culprit and the clue that proves it.`

| sort | id | name | description | example_topics |
|---|---|---|---|---|
| 1 | `whodunit_home` | Mystery at home | Something goes missing or gets broken in a family home; the suspects are family members, guests or neighbors. | `Who ate the birthday cake?`, `Who broke grandma's vase?`, `Who took the TV remote?` |
| 2 | `whodunit_office` | Office mystery | A small mystery at work: a missing lunch, a taken stapler, a deleted file, a spoiled presentation. | `Who took the lunch from the office fridge?`, `Who deleted the sales report?`, `Who took the last coffee pod?` |
| 3 | `whodunit_party` | Party mystery | Something goes wrong at a party or celebration: a missing gift, a ruined cake, a spoiled surprise. | `Who opened the present early?`, `Who knocked over the wedding cake?`, `Who spoiled the surprise party?` |
| 4 | `whodunit_neighborhood` | Neighborhood mystery | A small case on the street or in the building: a missing package, a dented car, a trampled garden. | `Who took the package from the doorstep?`, `Who dented the new car?`, `Who trampled the flower garden?` |
| 5 | `whodunit_travel` | Hotel and travel mystery | A small case in a hotel, on a train or plane, or on a trip: a lost passport, a swapped suitcase, a missing room key. | `Who swapped the suitcase?`, `Who took the passport from room 12?`, `Who ate the last sandwich on the train?` |
| 6 | `whodunit_school` | School mystery | A harmless case at school: a hidden trophy, a ruined science project, a message on the whiteboard. | `Who hid the class trophy?`, `Who ruined the science project?`, `Who wrote on the whiteboard?` |

**Profile `cultivation_saga`** (disabled, no cast):

| Column | Value |
|---|---|
| name | `Cultivation Saga` |
| format | `a long-form xianxia fantasy film about a young cultivator's rise, in the style of today's popular cultivation novels` |
| audience | `teenagers and adults who enjoy xianxia and fantasy stories` |
| tone | `epic, dramatic, mysterious, with moments of humor` |
| topic_brief | `one original episode of a young cultivator's journey: a trial, a discovery or a breakthrough` |
| visual_style | `xianxia fantasy digital painting, misty mountains, flowing robes, glowing spiritual energy, cinematic lighting` |
| duration_min / duration_max | 480 / 600 |
| shot_min / shot_max | 40 / 60 |
| content_rules | `Write an original story; never copy or adapt the plot, characters or names of an existing novel.`, `Each episode has one clear goal, one conflict and a cliffhanger ending.`, `Fights are shown as light and energy, never blood or gore.`, `Keep cultivation realms and terms consistent within the episode.` |
| publish_description | `An original xianxia cultivation story.` |
| publish_tags | `xianxia`, `cultivation`, `fantasy`, `wuxia`, `story` |
| youtube_category / made_for_kids | `24` / FALSE |
| productions_per_day / youtube_account | 1 / `youtube_cultivation` |

`structure` of every `cultivation_saga` category:
`Shot 1: a hook, the danger or mystery of the episode. Then the goal, the obstacles, a turning point and the climax, several shots each. Last shot: a cliffhanger that leads to the next episode.`

| sort | id | name | description | example_topics |
|---|---|---|---|---|
| 1 | `cultivation_sect_trials` | Sect trials | A young disciple faces an entrance test, a tournament or a task from the sect elders. | `The outer disciple's first trial`, `A duel on the stone arena`, `The elder's impossible task` |
| 2 | `cultivation_secret_realms` | Secret realms | A journey into a hidden realm, an ancient ruin or a spirit forest full of treasure and danger. | `The sealed cave behind the waterfall`, `The ruins of a fallen immortal`, `The spirit beast forest` |
| 3 | `cultivation_breakthrough` | Breakthrough and tribulation | A cultivator pushes to the next realm and survives a heavenly tribulation or an inner demon. | `Lightning tribulation on the mountain peak`, `Facing the inner demon`, `Forging the golden core` |

The pipeline still makes vertical 9:16 videos of at most 600 s. `cultivation_saga` is stored disabled for later work: true long-form 16:9 episodes with continuity between episodes are a separate task, and `docs/catalog.md` says so.

Seeded totals: 4 profiles (2 enabled), 21 categories (6 + 6 + 6 + 3), 8 characters (4 each in `kids_life_skills` and `kids_english`).

For each `youtube_account`, the value `youtube` is the existing stored login (the `oauth_tokens` row `youtube`). It goes to `kids_life_skills`, which continues the original kids channel.

### R2. Schema additions — `0003_catalog.sql`

Add to `profiles`:

```sql
productions_per_day INTEGER NOT NULL DEFAULT 3 CHECK (productions_per_day >= 0),
youtube_account TEXT NOT NULL DEFAULT 'youtube' CHECK (youtube_account ~ '^youtube(_[a-z0-9]+)*$'),
```

Every statement of `0003` uses `IF NOT EXISTS` (`CREATE TABLE`, `CREATE INDEX`, `ADD COLUMN`) so `postgres_adopts_untracked_database` can rerun it; this is accepted from PR #2.

`youtube_account` is the `oauth_tokens.provider` key of the YouTube login the profile publishes with. Profiles may share an account.

### R3. Several active profiles — replaces §6 and the `STUDIO_PROFILE` parts of §3, §12

- **Remove `STUDIO_PROFILE`**, `DEFAULT_PROFILE_ID`, `active_profile_id`, `AppState.profile_id` and `Config.productions_per_day`. A profile produces videos when `profiles.enabled` is TRUE. If `STUDIO_PROFILE` is set, print `⚠️  STUDIO_PROFILE is no longer used: enable profiles in the profiles table (docs/catalog.md)` at startup and ignore it.
- `PublishProfile` gains `youtube_account: String`; `StudioProfile` gains `productions_per_day: u32`. Extend `load_profile`; a negative value is `Err`.
- New in `src/db.rs`:
  - `list_enabled_profiles(&self) -> Result<Vec<ProfileQuota>, sqlx::Error>`, with `pub struct ProfileQuota { pub id: String, pub productions_per_day: i64, pub youtube_account: String }` (in `src/models/job.rs`, `sqlx::FromRow`), `ORDER BY id`.
  - `count_productions_today_by_profile(&self) -> Result<HashMap<String, i64>, sqlx::Error>`: every status, `created_at >= start_of_today_ts()`, `GROUP BY profile`.
  - `last_production_at_by_profile(&self) -> Result<HashMap<String, i64>, sqlx::Error>`: `MAX(created_at)` per profile, every status.
  - Keep `count_productions_today` (tests use it).
- `src/studio.rs`:
  - `should_create_production(producer_busy: bool, planner_busy: bool) -> bool` = `!producer_busy && !planner_busy`.
  - New pure `choose_profile(profiles: &[ProfileQuota], authorized: &HashSet<String>, today: &HashMap<String, i64>, last: &HashMap<String, i64>) -> Option<String>`. It keeps profiles whose `youtube_account` is in `authorized` and whose today count (missing = 0) is `< productions_per_day`. Among those it picks the one with the fewest today, then the oldest last production (never produced comes first), then the lowest `id`.
  - Scheduler loop, every 30 s: if `should_create_production`, read the three maps. An error on any read skips this tick. Build `authorized` from `oauth::has_auth_token(db, account)` for each distinct account. On `Some(id)`, call `create_production(&id, format!("Create a video of profile {}", id))` and queue the Producer job as in §6.
  - A profile whose channel is not logged in is skipped, so no API credits are spent on a video that cannot be published.
- `main.rs` startup:
  1. Build the state.
  2. `list_enabled_profiles`. If it is empty, stop with `No enabled profile: set enabled = TRUE on a row of the profiles table (see docs/catalog.md)`.
  3. For each enabled profile, `load_profile` and `validate()`. Any error stops startup.
  4. Print `🚀 Video Studio v{ver}`, then one line per enabled profile: `   🎬 {id} ({name}) | {per_day}/day | YouTube: {account} | categories: {n} | cast: {names or "narrator only"}`.
  5. YouTube logins: for each distinct account of the enabled profiles, in id order, call `seed_from_env(db, account)`. Collect the accounts still not authorized and call `start_oauth_server(db, logins)` once with them.

### R4. One YouTube login per account — `src/oauth.rs`, `src/uploader.rs`, `src/uploaders/youtube.rs`, `src/agents/publisher.rs`

- Every function that uses the literal `"youtube"` takes `account: &str` and uses it as `oauth_tokens.provider`: `has_auth_token(db, account)`, `seed_from_env(db, account)`, `pending_login(db, account, code)`, `init_youtube_oauth(db, account, ...)`, `get_youtube_token(db, account)`. `refresh_youtube_token` keeps the row's provider. The rows stay separate: authorizing one account never authorizes another.
- New pure `pub fn refresh_token_var(account: &str) -> String`: `youtube` → `YOUTUBE_REFRESH_TOKEN`; `youtube_<suffix>` → `YOUTUBE_REFRESH_TOKEN_<SUFFIX in upper case>` (for example `youtube_mystery` → `YOUTUBE_REFRESH_TOKEN_MYSTERY`). `YOUTUBE_CLIENT_ID` and `YOUTUBE_CLIENT_SECRET` are shared by every account.
- `pub struct YoutubeLogin { pub account: String, pub profiles: Vec<String> }`. `start_oauth_server(db, logins: Vec<YoutubeLogin>)` spawns one task that logs the accounts in **one after the other**, because the callback port 8080 is shared. For each login it:
  1. creates a new `state`;
  2. calls `init_youtube_oauth`;
  3. prints `Authorize YouTube account '{account}' for profile(s) {profiles joined by ", "}. In the Google screen, choose the channel these videos belong to:` followed by the URL;
  4. awaits `serve_callback(db, account, state, addr)` until that login succeeds, then continues with the next.

  A bind error prints the error and stops the task. The callback handler saves the token under the login's account.
- `ChannelConfig::Youtube` gains `account: String`. The YouTube uploader calls `get_youtube_token(db, &account)`.
- `publisher.rs`: extract `pub fn youtube_config(profile: &StudioProfile, cut: &FinalCut) -> ChannelConfig`, built from `publish_metadata` and `profile.publish.{youtube_category, made_for_kids, youtube_account}`. The `uploads` ledger is unchanged (`(production_id, "youtube")`): a production belongs to one profile, so it has one account.
- `.env.example`: remove `STUDIO_PROFILE`; under `YOUTUBE_REFRESH_TOKEN`, add a comment that other accounts use `YOUTUBE_REFRESH_TOKEN_<SUFFIX>`, for example `YOUTUBE_REFRESH_TOKEN_MYSTERY`.

### R5. Prompt changes for narrator-only profiles and story types — §8, §9

- Planner rule 6 becomes `key_points: 2 to 4 short points the video must make, in order.` (no "true facts": a mystery's points are clues). Facts stay accurate through each profile's `content_rules` and category descriptions.
- Writer rule 10 depends on the cast:
  - with a cast, it stays as written;
  - without a cast, it is `Give every person a short fixed look (age, build, hair, clothes) and repeat that look word for word in every visual_prompt where the person appears.`

  Images are generated one by one, so repeating the look is the only way to keep a suspect recognizable across shots.

### R6. Test matrix changes

| ID | Change |
|---|---|
| S1 | Rewritten. `list_profile_ids` = `[cultivation_saga, kids_english, kids_life_skills, whodunit]`. All four load and `validate()`. Enabled are exactly `kids_life_skills` and `whodunit`. Enabled category counts per profile: kids_life_skills 6, kids_english 6, whodunit 6, cultivation_saga 3; `kids_life_skills` starts with `life_healthy_habits`. `kids_life_skills` and `kids_english` casts are `[Quốc Khánh, Hoàng Yến, Nam, Diễm Sương]` with nicknames `[Bin, Hoàng Yến, Nam, Suong]`, only the first spotlight, equal to each other field by field, and `visual_anchor()` has no `{age}`. `whodunit` and `cultivation_saga` casts are empty. Accounts: kids_life_skills `youtube`, kids_english `youtube_english`, whodunit `youtube_mystery`, cultivation_saga `youtube_cultivation`. `whodunit` has made_for_kids FALSE and category `24`. `load_profile("kids_edu")` and `load_profile("explainer")` are `None`. |
| S2 | Counts become `(4, 21, 8)`. |
| S10 | Removed (`STUDIO_PROFILE` is removed). Replaced by S27. |
| S14 | `scheduler_waits_for_producer_and_planner` uses the two-argument `should_create_production`. |
| S15 | Asserts the new rule 6 text. |
| S19 | Also asserts the narrator-only rule 10 text, and that the cast rule 10 text is absent. S18 asserts the cast rule 10 text, and that the narrator-only text is absent. |
| S27 | New, unit, `studio.rs`: `choose_profile_balances_quota_and_authorization`. Cases: (a) A today 1/3 and B today 0/3, both authorized → B. (b) Both 0, A last at 100, B never produced → B. (c) Tie on everything → lowest id. (d) B's account not authorized → A. (e) A at its quota (3/3) and B not authorized → `None`. (f) A profile with `productions_per_day = 0` is never chosen. |
| S28 | New, integration, `db.rs`: `postgres_enabled_profiles_and_counts_by_profile`. `list_enabled_profiles` returns `kids_life_skills` and `whodunit` with 3 and their accounts. Productions created today and yesterday for two profiles give the right `count_productions_today_by_profile` (today only) and `last_production_at_by_profile`. |
| S29 | New, unit, `oauth.rs`: `refresh_token_var_per_account`. Maps `youtube`, `youtube_mystery` and `youtube_kids_2` as in R4. |
| S30 | New, integration, `oauth.rs`: `postgres_youtube_accounts_are_separate`. An authorized `youtube_mystery` row → `has_auth_token(db, "youtube")` is false and `has_auth_token(db, "youtube_mystery")` is true. `seed_from_env(db, "youtube_mystery")` reads `YOUTUBE_REFRESH_TOKEN_MYSTERY`, not `YOUTUBE_REFRESH_TOKEN`. Existing oauth tests pass `"youtube"`. |
| S31 | New, unit, `publisher.rs`: `youtube_config_uses_profile_account_and_metadata`. A whodunit-like fixture gives `account = youtube_mystery`, `made_for_kids = false`, category `24`, and the description and tags of `publish_metadata`. Add `fixtures::whodunit_profile()` (no cast, the R1 values). |

Stress run: unchanged (`postgres_concurrent`, 20/20).

### R7. Acceptance criteria changes

- AC1: the catalog holds only the 4 profiles of R1, exactly 2 of them enabled, with 21 categories and 8 characters; `kids_edu` and `explainer` are gone (S1, S2).
- AC4: startup refuses zero enabled profiles or an invalid enabled profile (G8 reads `main.rs`; S8).
- AC3 `git grep` also covers `STUDIO_PROFILE` and `DEFAULT_PROFILE_ID` in `src/` and `.env.example`. The only allowed hit is the warning string in `main.rs`.
- New AC11: each enabled profile publishes to its own `youtube_account`. The scheduler only starts videos for profiles whose account is logged in, and balances the daily quotas (S27-S31).

### R8. Process for the returned pull request

PR #2 failed G8 because the T2 Red commits are missing. Rebuild the `VS-2` history on top of the spec commits, with `git push --force-with-lease` to `VS-2` only. For each group of the commit plan:

- commit `test(<group>): ... [red]`, with that group's matrix tests and minimal stubs: functions that compile but return a wrong value, never `todo!()`. Run the group's tests with a narrow filter and record one failure line per test;
- then commit `feat|fix(<group>)` to make them pass.

S6 keeps its own Red/Green pair. The R2–R5 changes belong to their groups:

| Changes | Group |
|---|---|
| R1, R2 | `catalog-db` |
| R3 | `entities` and `producer` |
| R4 | new group `youtube-accounts`, after `metadata` |
| R5 | `planner` and `writer` |


## Revision 2, R9: no seeded characters; the cast is designed once by the LLM and stored

The user asked (2027-01-02) to remove the old characters and to let the pipeline create and store a fixed cast when a profile needs one (card answer `auto_cast`). R9 overrides R1, R6 and R7 where they conflict.

### R9.1 Seed and schema
- `0004`: seed **no characters**. Drop FAMILY_CAST.
- `0003`: add two columns to `profiles`:
  - `cast_size INTEGER NOT NULL DEFAULT 0 CHECK (cast_size BETWEEN 0 AND 6)`;
  - `cast_brief TEXT NOT NULL DEFAULT ''`.
- `StudioProfile` gains `cast_size: u8` and `cast_brief: String`.

| Profile | cast_size | cast_brief |
|---|---|---|
| `kids_life_skills` | 4 | `A small, warm family: one curious child of about 6 who is the main character, the child's best friend of the same age, and the child's mother and father. Everyone is kind; the child makes small mistakes and learns from them.` |
| `kids_english` | 3 | `A cheerful child of about 6 who is learning English and is the main character, an older sibling of about 10 who helps, and a friendly parent who teaches new words.` |
| `whodunit` | 0 | empty |
| `cultivation_saga` | 0 | empty |

- The kids profile texts of R1 stay as written. They assume a cast, and the cast exists before the Planner runs.

### R9.2 When the cast is created
- The Producer creates the cast before it chooses the category, only when `profile.cast_size > 0` **and the profile has no character rows at all** (enabled or not).
- Disabling characters never triggers a new cast. Deleting every character row of a profile does: the next production designs a fresh cast. Document both in `docs/catalog.md`.
- Order in `ProducerAgent::run`: `job_profile`, then `ensure_cast`, then the category (§7), then the handoff.

### R9.3 Code
- `src/agents/casting.rs` (new module, not an agent):
  - `pub fn build_cast_prompt(profile: &StudioProfile) -> (String, String)`.
    - The system prompt gives name, format, audience, tone, language, visual_style, `cast_brief` and `cast_size`, then these rules:
      1. exactly `cast_size` characters;
      2. exactly one has `"spotlight": true` and is the main character;
      3. names are short, easy to say, distinct, and never `Narrator`;
      4. `visual_template` describes face, hair and clothes in the profile's visual style, contains the placeholder `{age}`, and has no written words;
      5. every text field is in the profile language;
      6. `relationship_prompt` names the other characters.
    - JSON shape: `{"characters": [{"name", "nickname", "spotlight", "age", "role", "family_role", "story_function", "profession", "topic_domain", "catchphrase", "speaking_style", "visual_template", "strengths", "weaknesses", "core_values", "relationship_prompt", "personality_prompt"}]}`.
  - `pub fn cast_from_llm_json(profile: &StudioProfile, text: &str, current_year: i32) -> Result<Vec<Character>, String>`:
    - lenient: `helper::extract_json`, missing fields take their defaults;
    - trims every string and drops entries with an empty name;
    - keeps the first `cast_size` entries, and fewer than `cast_size` is `Err`;
    - `birth_year = current_year - age` when `age` is a positive integer, else `None`;
    - `enabled = true`, `sort_order` = 1..n;
    - if no entry is spotlight, the first one becomes spotlight; if several are, only the first stays;
    - finally `validate()` on a clone of the profile with this cast, with its error returned (this covers a `Narrator` name and duplicate names or nicknames).
  - `pub async fn ensure_cast<F, Fut>(db: &DbManager, profile: &StudioProfile, design: F) -> Result<bool, String> where F: FnOnce(String, String) -> Fut, Fut: Future<Output = Result<String, String>>`:
    - returns `Ok(false)` without calling `design` when `cast_size == 0` or `db.count_characters(profile.id) > 0`;
    - otherwise calls `design(system, prompt)`, parses the answer and calls `db.insert_cast_if_empty`, returning its result.

    The Producer passes a closure around `llm::generate_json(state, .., Some(0.9))`. Tests pass a fake.
- `src/db.rs`:
  - `count_characters(&self, profile_id: &str) -> Result<i64, sqlx::Error>`.
  - `insert_cast_if_empty(&self, profile_id: &str, cast: &[Character]) -> Result<bool, sqlx::Error>`, one transaction:
    1. `SELECT id FROM profiles WHERE id = $1 FOR UPDATE` (serializes concurrent callers);
    2. if any `characters` row of the profile exists, commit and return `false`;
    3. otherwise insert every character and return `true`.
- Log lines: `🎬 [Producer] Designing the cast of {id} ({n} characters)...` and `🎬 [Producer] Cast: {names}`.
- An LLM or parse error is `AgentError::Execute`, so the job retries. A retry after a successful insert finds the cast and skips the call: the paid call happens once per profile.

### R9.4 Tests (added to the matrix; S1 and S2 change)

| ID | Change |
|---|---|
| S1 | Every seeded profile has an empty cast. `cast_size`/`cast_brief` as in R9.1. |
| S2 | Counts `(4, 21, 0)`. |
| S32 | Unit, `casting.rs`: `cast_prompt_has_brief_size_and_style`. The kids fixture gives a system prompt containing `cast_brief`, `cast_size`, `visual_style`, language and the rules 1-6. |
| S33 | Unit, `casting.rs`: `cast_from_llm_json_is_lenient_and_valid`. Cases: fenced JSON parses; extra entries are cut to `cast_size`; too few is `Err`; no spotlight makes the first one spotlight; two spotlights keep only the first; `age: 6` with year 2027 gives `birth_year` 2021; a `Narrator` name is `Err`; a duplicate nickname is `Err`; an empty name entry is dropped. |
| S34 | Integration, `db.rs`: `postgres_insert_cast_if_empty_once`. The first insert returns true and stores n rows in `sort_order`; a second insert of another cast returns false and changes nothing. |
| S35 | Stress, `db.rs`: `postgres_concurrent_cast_insert_single_winner`. 20 concurrent `insert_cast_if_empty` calls with different casts: exactly one returns true, and exactly one cast of n rows is stored. Its own Red/Green pair (invariant). |
| S36 | Integration, `casting.rs`: `postgres_ensure_cast_designs_only_when_empty`. A fake `design` counts its calls. For `kids_life_skills`: the first call designs and stores, the second does not call `design`. For `whodunit`: never called. A profile with only disabled characters is not recast. A fake answer that fails to parse is `Err` and nothing is stored. |

- AC1 becomes: the catalog holds 4 profiles (2 enabled), 21 categories, 0 characters.
- New AC12: a profile with `cast_size > 0` and no characters gets exactly one LLM-designed cast, stored once and reused (S32-S36).
- Stress run: add S35 (`postgres_concurrent` already matches it).
- Commit group: `casting`, between `producer` and `planner`.

## Revision 2, R10: G8 round 2 finding, the account picker at every login

In `authorize_url` (`src/oauth.rs`), the consent URL uses `prompt=consent` only. When one Google account is signed in, Google can reuse it without asking, so the second login (for example `youtube_mystery`) can silently authorize the same channel as `youtube`. Mystery videos would then be published on the kids channel.

- Set `prompt` to `select_account consent`, so that Google always shows the account and channel picker.
- Update `authorize_url_encodes_every_parameter` so it expects `prompt=select_account+consent`, or the `%20` form, whichever `parse_with_params` produces.
- `docs/catalog.md` and the startup line: say that each account must be a **different** channel. The upload-only scope cannot list channels, so the studio cannot check which channel a login belongs to.
- Commit group: `youtube-accounts-fix`, with its own Red commit (the updated test) and its Green commit, after the `casting` group.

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
