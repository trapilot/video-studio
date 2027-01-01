CREATE TABLE IF NOT EXISTS productions (
    id TEXT PRIMARY KEY,
    profile TEXT NOT NULL,
    task TEXT NOT NULL,
    topic TEXT,
    status TEXT NOT NULL,
    threshold_at BIGINT,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS jobs (
    id TEXT PRIMARY KEY,
    production_id TEXT NOT NULL,
    agent TEXT NOT NULL,
    parent TEXT NOT NULL,
    version INTEGER NOT NULL,
    status TEXT NOT NULL,
    payload TEXT NOT NULL,
    result TEXT,
    retry_count BIGINT NOT NULL DEFAULT 0,
    max_retry BIGINT NOT NULL DEFAULT 3,
    locked_at BIGINT,
    run_after BIGINT,
    threshold_at BIGINT,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS providers (
    name TEXT PRIMARY KEY,
    running BIGINT DEFAULT 0,
    "limit" BIGINT DEFAULT 1,
    blocked_until BIGINT DEFAULT 0
);

CREATE TABLE IF NOT EXISTS oauth_tokens (
    provider TEXT PRIMARY KEY,
    client_id TEXT NOT NULL,
    client_secret TEXT NOT NULL,
    access_token TEXT,
    refresh_token TEXT,
    auth_code TEXT,
    expires_at BIGINT,
    updated_at BIGINT NOT NULL
);


CREATE INDEX IF NOT EXISTS idx_production_profile_created ON productions(profile, created_at);

CREATE INDEX IF NOT EXISTS idx_jobs_agent_status ON jobs(agent, status);

CREATE INDEX IF NOT EXISTS idx_jobs_production ON jobs(production_id);

CREATE INDEX IF NOT EXISTS idx_jobs_parent ON jobs(parent);
