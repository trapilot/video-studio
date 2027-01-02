CREATE TABLE IF NOT EXISTS profiles (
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
    productions_per_day INTEGER NOT NULL DEFAULT 3 CHECK (productions_per_day >= 0),
    youtube_account TEXT NOT NULL DEFAULT 'youtube' CHECK (youtube_account ~ '^youtube(_[a-z0-9]+)*$'),
    cast_size INTEGER NOT NULL DEFAULT 0 CHECK (cast_size BETWEEN 0 AND 6),
    cast_brief TEXT NOT NULL DEFAULT '',
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    CHECK (duration_min > 0 AND duration_min <= duration_max AND duration_max <= 600),
    CHECK (shot_min > 0 AND shot_min <= shot_max AND shot_max <= 60)
);

CREATE TABLE IF NOT EXISTS categories (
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
CREATE INDEX IF NOT EXISTS idx_categories_profile ON categories(profile_id, sort_order);

CREATE TABLE IF NOT EXISTS characters (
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
CREATE INDEX IF NOT EXISTS idx_characters_profile ON characters(profile_id, sort_order);

ALTER TABLE productions ADD COLUMN IF NOT EXISTS category_id TEXT REFERENCES categories(id);
CREATE INDEX IF NOT EXISTS idx_production_profile_category ON productions(profile, category_id, created_at);
