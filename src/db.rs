use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};

use std::collections::HashMap;

use crate::agent;
use crate::entities::{Category, Character, PublishProfile, StudioProfile};
use crate::models::*;


pub const APP_VERSION: i32 = 1;

/// The files of `./migrations`, embedded in the binary. Applied ones must never change.
static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();

/// Delay before retry number `retry_count + 1`: 60 s doubling, capped at 1 h.
pub fn retry_delay_secs(retry_count: i64) -> i64 {
    (60_i64 << retry_count.clamp(0, 6)).min(3600)
}

async fn connect_pool(options: PgConnectOptions) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await
}

/// Whether the server rejected a request with one of these SQLSTATE codes.
fn has_code(error: &sqlx::Error, codes: &[&str]) -> bool {
    error
        .as_database_error()
        .and_then(|e| e.code())
        .is_some_and(|code| codes.contains(&code.as_ref()))
}

/// Create the database `options` point to, from the `postgres` maintenance database.
async fn create_database(options: &PgConnectOptions) -> Result<(), sqlx::Error> {
    // PostgreSQL defaults the database name to the user name.
    let name = options.get_database().unwrap_or(options.get_username());
    // UTF8 is explicit: a Windows cluster may default to WIN1252, which cannot
    // store Vietnamese names.
    let sql = format!(
        "CREATE DATABASE \"{}\" ENCODING 'UTF8' TEMPLATE template0",
        name.replace('"', "\"\"")
    );

    let mut conn = PgConnection::connect_with(&options.clone().database("postgres")).await?;
    match sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut conn).await {
        Ok(_) => println!("🗄️  [Database] Created database {}", name),
        // Another instance created it first (duplicate_database, unique_violation).
        Err(e) if has_code(&e, &["42P04", "23505"]) => {}
        Err(e) => return Err(e),
    }
    conn.close().await
}

/// What `begin_upload` found for a production and channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadClaim {
    /// No earlier attempt: this caller owns the upload.
    Fresh,
    /// Already published; the id if the channel returned one.
    Uploaded(Option<String>),
    /// An earlier attempt may have published the video.
    Unknown,
}

async fn insert_job(
    executor: impl sqlx::PgExecutor<'_>,
    production_id: String,
    parent: agent::AgentType,
    agent: agent::AgentType,
    payload: String,
) -> Result<(), sqlx::Error> {
    let now = chrono::Utc::now().timestamp();
    let next_24h = now + 24 * 60 * 60;

    sqlx::query(
        r#"
        INSERT INTO jobs (
            id,
            production_id,
            parent,
            agent,
            version,
            status,
            payload,
            threshold_at,
            created_at,
            updated_at
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
        "#
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(production_id)
    .bind(parent.to_string())
    .bind(agent.to_string())
    .bind(APP_VERSION)
    .bind(JobStatus::Pending.to_string())
    .bind(payload)
    .bind(next_24h)
    .bind(now)
    .bind(now)
    .execute(executor)
    .await?;

    Ok(())
}

async fn update_production_status(
    executor: impl sqlx::PgExecutor<'_>,
    production_id: &str,
    status: ProductionStatus,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE productions SET status = $1, updated_at = $2 WHERE id = $3")
        .bind(status.to_string())
        .bind(chrono::Utc::now().timestamp())
        .bind(production_id)
        .execute(executor)
        .await?;
    Ok(())
}

#[derive(Clone)]
pub struct DbManager {
    pub pool: PgPool,
}
impl DbManager {
    pub async fn new(db_url: &str) -> Result<Self, sqlx::Error> {
        Self::with_options(db_url.parse::<PgConnectOptions>()?).await
    }

    /// Connect, creating the database when it is missing, and apply pending migrations.
    async fn with_options(options: PgConnectOptions) -> Result<Self, sqlx::Error> {
        // Connect first: a role without access to the `postgres` database
        // still works when the database already exists.
        let pool = match connect_pool(options.clone()).await {
            Err(e) if has_code(&e, &["3D000"]) => {
                create_database(&options).await?;
                connect_pool(options).await?
            }
            other => other?,
        };
        MIGRATOR.run(&pool).await?;

        Ok(Self { pool })
    }

    pub async fn get_oauth_token(
        &self,
        provider: &str,
    ) -> Result<Option<OAuthToken>, sqlx::Error> {
        let token = sqlx::query_as::<_, OAuthToken>(
            r#"
            SELECT
                provider,
                client_id,
                client_secret,
                access_token,
                refresh_token,
                auth_code,
                expires_at,
                updated_at
            FROM oauth_tokens
            WHERE provider = $1
            "#
        )
        .bind(provider)
        .fetch_optional(&self.pool)
        .await?;

        Ok(token)
    }

    pub async fn save_oauth_token(
        &self,
        token: &OAuthToken,
    ) -> Result<Option<OAuthToken>, sqlx::Error> {
        let auth_token = sqlx::query_as::<_, OAuthToken>(
            r#"
            INSERT INTO oauth_tokens (
                provider,
                client_id,
                client_secret,
                access_token,
                refresh_token,
                auth_code,
                expires_at,
                updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT(provider)
            DO UPDATE SET
                client_id = excluded.client_id,
                client_secret = excluded.client_secret,
                access_token = excluded.access_token,
                refresh_token = excluded.refresh_token,
                auth_code = excluded.auth_code,
                expires_at = excluded.expires_at,
                updated_at = excluded.updated_at
            RETURNING *
            "#
        )
        .bind(&token.provider)
        .bind(&token.client_id)
        .bind(&token.client_secret)
        .bind(&token.access_token)
        .bind(&token.refresh_token)
        .bind(&token.auth_code)
        .bind(token.expires_at)
        .bind(token.updated_at)
        .fetch_optional(&self.pool)
        .await?;

        Ok(auth_token)
    }

    pub async fn create_job(
        &self,
        production_id: String,
        parent: agent::AgentType,
        agent: agent::AgentType,
        payload: String,
    ) -> Result<(), sqlx::Error> {
        insert_job(&self.pool, production_id, parent, agent, payload).await
    }

    /// Claim the oldest runnable job of one of `agents` (the agents whose pool
    /// has a free slot), so a full pool never holds back other agents' jobs.
    pub async fn claim_job(&self, agents: &[agent::AgentType]) -> Result<Option<Job>, sqlx::Error> {
        if agents.is_empty() {
            return Ok(None);
        }
        let names: Vec<String> = agents.iter().map(|a| a.to_string()).collect();
        let now = chrono::Utc::now().timestamp();

        let job = sqlx::query_as::<_, Job>(
            r#"
            UPDATE jobs
            SET status = $1, locked_at = $2
            WHERE id = (
                SELECT id
                FROM jobs
                WHERE version = $3 AND status = $4 AND locked_at IS NULL
                  AND (run_after IS NULL OR run_after <= $5)
                  AND agent = ANY($6)
                ORDER BY created_at
                LIMIT 1
                FOR UPDATE SKIP LOCKED
            )
            RETURNING *
            "#
        )
        .bind(JobStatus::Processing.to_string())
        .bind(now)
        .bind(APP_VERSION)
        .bind(JobStatus::Pending.to_string())
        .bind(now)
        .bind(names)
        .fetch_optional(&self.pool)
        .await?;

        Ok(job)
    }

    #[cfg(test)]
    pub async fn complete_job(
        &self,
        job_id: &str,
        result: String,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            UPDATE jobs
            SET status = $1, result = $2, updated_at = $3
            WHERE id = $4
            "#,
        )
        .bind(JobStatus::Completed.to_string())
        .bind(result)
        .bind(chrono::Utc::now().timestamp())
        .bind(job_id)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// Put a failed job back in the queue, runnable again after an exponential
    /// backoff (1 min, 2 min, 4 min, ... capped at 1 h) so a failing provider
    /// isn't hammered. A job that is no longer `processing` is left alone.
    pub async fn retry_job(
        &self,
        job_id: &str,
        retry_count: i64,
        error: String,
    ) -> Result<(), sqlx::Error> {
        let now = chrono::Utc::now().timestamp();
        let result = sqlx::query(
            r#"
            UPDATE jobs
            SET status = $1, result = $2, updated_at = $3, locked_at = NULL,
                retry_count = retry_count + 1, run_after = $4
            WHERE id = $5 AND status = $6
            "#,
        )
        .bind(JobStatus::Pending.to_string())
        .bind(error)
        .bind(now)
        .bind(now + retry_delay_secs(retry_count))
        .bind(job_id)
        .bind(JobStatus::Processing.to_string())
        .execute(&self.pool)
        .await?;

        if result.rows_affected() == 0 {
            println!("⚠️  job {} already finished, retry ignored", job_id);
        }
        Ok(())
    }

    /// Give up on a job and mark its production failed. A job that is no
    /// longer `processing` is left alone.
    pub async fn fail_job(
        &self,
        job: &Job,
        error: String,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let result = sqlx::query(
            r#"
            UPDATE jobs
            SET status = $1, result = $2, updated_at = $3, locked_at = NULL
            WHERE id = $4 AND status = $5
            "#,
        )
        .bind(JobStatus::Failed.to_string())
        .bind(error)
        .bind(chrono::Utc::now().timestamp())
        .bind(&job.id)
        .bind(JobStatus::Processing.to_string())
        .execute(&mut *tx)
        .await?;

        if result.rows_affected() == 0 {
            println!("⚠️  job {} already finished, fail ignored", job.id);
            return Ok(());
        }

        update_production_status(&mut *tx, &job.production_id, ProductionStatus::Failed).await?;
        tx.commit().await
    }

    pub async fn set_production_status(
        &self,
        production_id: &str,
        status: ProductionStatus,
    ) -> Result<(), sqlx::Error> {
        update_production_status(&self.pool, production_id, status).await
    }

    /// Unlock a claimed job that couldn't be started (agent pool full), without
    /// touching its retry count.
    pub async fn release_job(&self, job_id: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE jobs SET status = $1, locked_at = NULL WHERE id = $2")
            .bind(JobStatus::Pending.to_string())
            .bind(job_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// At startup nothing is running yet, so any job still marked processing was
    /// interrupted by a crash or restart. Requeue it; otherwise it stays locked
    /// forever and (for the Planner) blocks every new production.
    pub async fn recover_interrupted_jobs(&self) -> Result<u64, sqlx::Error> {
        let result = sqlx::query("UPDATE jobs SET status = $1, locked_at = NULL WHERE status = $2")
            .bind(JobStatus::Pending.to_string())
            .bind(JobStatus::Processing.to_string())
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected())
    }

    /// Claim the right to upload `production_id` to `channel`. The primary key of
    /// `uploads` makes concurrent callers safe: exactly one gets `Fresh`.
    pub async fn begin_upload(&self, production_id: &str, channel: &str) -> Result<UploadClaim, sqlx::Error> {
        let now = chrono::Utc::now().timestamp();

        // The row can vanish between the insert and the read (`abandon_upload` of a
        // concurrent attempt), so look twice before giving up.
        for _ in 0..3 {
            let inserted = sqlx::query(
                r#"
                INSERT INTO uploads (production_id, channel, status, created_at, updated_at)
                VALUES ($1, $2, 'started', $3, $3)
                ON CONFLICT (production_id, channel) DO NOTHING
                "#,
            )
            .bind(production_id)
            .bind(channel)
            .bind(now)
            .execute(&self.pool)
            .await?;

            if inserted.rows_affected() == 1 {
                return Ok(UploadClaim::Fresh);
            }

            let row: Option<(String, Option<String>)> = sqlx::query_as(
                "SELECT status, external_id FROM uploads WHERE production_id = $1 AND channel = $2",
            )
            .bind(production_id)
            .bind(channel)
            .fetch_optional(&self.pool)
            .await?;

            match row {
                Some((status, external_id)) if status == "uploaded" => return Ok(UploadClaim::Uploaded(external_id)),
                Some(_) => return Ok(UploadClaim::Unknown),
                None => continue,
            }
        }
        Ok(UploadClaim::Unknown)
    }

    /// Record that the channel stored the video, with its id if it returned one.
    pub async fn finish_upload(&self, production_id: &str, channel: &str, external_id: Option<&str>) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            UPDATE uploads
            SET status = 'uploaded', external_id = $3, error = NULL, updated_at = $4
            WHERE production_id = $1 AND channel = $2
            "#,
        )
        .bind(production_id)
        .bind(channel)
        .bind(external_id)
        .bind(chrono::Utc::now().timestamp())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Only for attempts that certainly did not publish: deletes a `started` row.
    pub async fn abandon_upload(&self, production_id: &str, channel: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM uploads WHERE production_id = $1 AND channel = $2 AND status = 'started'")
            .bind(production_id)
            .bind(channel)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Keeps the `started` row and stores why the outcome is unknown.
    pub async fn mark_upload_unknown(&self, production_id: &str, channel: &str, error: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE uploads SET error = $3, updated_at = $4 WHERE production_id = $1 AND channel = $2")
            .bind(production_id)
            .bind(channel)
            .bind(error)
            .bind(chrono::Utc::now().timestamp())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Complete `job` (only while it is `processing`) in transaction `tx`.
    async fn complete_processing(
        tx: &mut sqlx::PgConnection,
        job: &Job,
        result: String,
    ) -> Result<(), String> {
        let done = sqlx::query(
            r#"
            UPDATE jobs
            SET status = $1, result = $2, updated_at = $3
            WHERE id = $4 AND status = $5
            "#,
        )
        .bind(JobStatus::Completed.to_string())
        .bind(result)
        .bind(chrono::Utc::now().timestamp())
        .bind(&job.id)
        .bind(JobStatus::Processing.to_string())
        .execute(tx)
        .await
        .map_err(|e| e.to_string())?;

        if done.rows_affected() == 0 {
            return Err(format!("job {} is no longer processing, handoff skipped", job.id));
        }
        Ok(())
    }

    /// Complete `job` and queue the next stage in one transaction: either both
    /// happen or neither does, and a job is handed off at most once.
    pub async fn handoff_job(
        &self,
        job: &Job,
        agent: agent::AgentType,
        payload: String,
    ) -> Result<(), String> {
        let mut tx = self.pool.begin().await.map_err(|e| e.to_string())?;

        Self::complete_processing(&mut tx, job, payload.clone()).await?;

        if job.agent != agent {
            insert_job(&mut *tx, job.production_id.clone(), job.agent.clone(), agent, payload)
                .await
                .map_err(|e| e.to_string())?;
        }

        tx.commit().await.map_err(|e| e.to_string())
    }

    /// Last step of a production: complete the job and the production together.
    pub async fn complete_production(&self, job: &Job, result: String) -> Result<(), String> {
        let mut tx = self.pool.begin().await.map_err(|e| e.to_string())?;

        Self::complete_processing(&mut tx, job, result).await?;
        update_production_status(&mut *tx, &job.production_id, ProductionStatus::Completed)
            .await
            .map_err(|e| e.to_string())?;

        tx.commit().await.map_err(|e| e.to_string())
    }

    pub async fn create_production(
        &self,
        profile: &str,
        task: String,
    ) -> Result<String, sqlx::Error> {

        let production_id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now().timestamp();
        let next_24h = now + 24 * 60 * 60;

        sqlx::query(
            r#"
            INSERT INTO productions (
                id,
                profile,
                task,
                status,
                threshold_at,
                created_at,
                updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            "#,
        )
        .bind(&production_id)
        .bind(profile)
        .bind(task)
        .bind(ProductionStatus::Running.to_string())
        .bind(next_24h)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(production_id)
    }

    pub async fn count_productions_today(&self) -> Result<i64, sqlx::Error> {
        let start = self.start_of_today_ts();

        let count: (i64,) = sqlx::query_as(
            r#"
            SELECT COUNT(*)
            FROM productions
            WHERE created_at >= $1
            "#
        )
        .bind(start)
        .fetch_one(&self.pool)
        .await?;

        Ok(count.0)
    }

    pub async fn save_topic(
        &self,
        production_id: &str,
        topic: String,
    ) -> Result<Option<Production>, sqlx::Error> {
        let production = sqlx::query_as::<_, Production>(
            r#"
            UPDATE productions
            SET topic = $1, updated_at = $2
            WHERE id = $3
            RETURNING *
            "#,
        )
        .bind(topic)
        .bind(chrono::Utc::now().timestamp())
        .bind(production_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(production)
    }

    /// Topics of this profile's productions from the last `days` days, newest first.
    pub async fn get_recent_topics(&self, profile: &str, days: u8, limit: u32) -> Result<Vec<String>, sqlx::Error> {
        let since = self.start_of_recent_ts(days);
        let topics = sqlx::query_scalar::<_, String>(
            r#"
            SELECT topic
            FROM productions
            WHERE profile = $1 AND created_at >= $2 AND status != $3 AND topic IS NOT NULL
            ORDER BY created_at DESC
            LIMIT $4
            "#
        )
        .bind(profile)
        .bind(since)
        .bind(ProductionStatus::Failed.to_string())
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await?;

        Ok(topics)
    }
    
    /// Profile id a production was created with.
    pub async fn get_production_profile(&self, production_id: &str) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar::<_, String>("SELECT profile FROM productions WHERE id = $1")
            .bind(production_id)
            .fetch_optional(&self.pool)
            .await
    }

    /// A profile (enabled or not) with all its characters in `sort_order, id`
    /// order. Does not call `validate`.
    pub async fn load_profile(&self, id: &str) -> Result<Option<StudioProfile>, String> {
        #[derive(sqlx::FromRow)]
        struct Row {
            id: String,
            enabled: bool,
            name: String,
            format: String,
            audience: String,
            tone: String,
            topic_brief: String,
            language: String,
            visual_style: String,
            duration_min: i32,
            duration_max: i32,
            shot_min: i32,
            shot_max: i32,
            content_rules: Vec<String>,
            publish_description: String,
            publish_tags: Vec<String>,
            youtube_category: String,
            made_for_kids: bool,
            productions_per_day: i32,
            youtube_account: String,
            cast_size: i32,
            cast_brief: String,
        }

        let row = sqlx::query_as::<_, Row>(
            r#"
            SELECT id, enabled, name, format, audience, tone, topic_brief, language,
                   visual_style, duration_min, duration_max, shot_min, shot_max,
                   content_rules, publish_description, publish_tags, youtube_category,
                   made_for_kids, productions_per_day, youtube_account, cast_size, cast_brief
            FROM profiles
            WHERE id = $1
            "#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        let Some(row) = row else { return Ok(None) };

        let cast = sqlx::query_as::<_, Character>(
            r#"
            SELECT enabled, spotlight, sort_order, name, nickname, voice_id, birth_year,
                   role, family_role, story_function, profession, topic_domain,
                   catchphrase, speaking_style, visual_template, strengths, weaknesses,
                   core_values, relationship_prompt, personality_prompt
            FROM characters
            WHERE profile_id = $1
            ORDER BY sort_order, id
            "#,
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        let pid = row.id.clone();
        let bad = |what: &str, v: i32| format!("profile {}: {} {} is out of range", pid, what, v);
        let d0 = u16::try_from(row.duration_min).map_err(|_| bad("duration_min", row.duration_min))?;
        let d1 = u16::try_from(row.duration_max).map_err(|_| bad("duration_max", row.duration_max))?;
        let s0 = u8::try_from(row.shot_min).map_err(|_| bad("shot_min", row.shot_min))?;
        let s1 = u8::try_from(row.shot_max).map_err(|_| bad("shot_max", row.shot_max))?;
        let per_day = u32::try_from(row.productions_per_day).map_err(|_| bad("productions_per_day", row.productions_per_day))?;

        let cast_size = u8::try_from(row.cast_size).map_err(|_| bad("cast_size", row.cast_size))?;

        Ok(Some(StudioProfile {
            id: row.id,
            enabled: row.enabled,
            name: row.name,
            format: row.format,
            audience: row.audience,
            tone: row.tone,
            topic_brief: row.topic_brief,
            language: row.language,
            visual_style: row.visual_style,
            duration_secs: (d0, d1),
            shot_count: (s0, s1),
            productions_per_day: per_day,
            cast_size,
            cast_brief: row.cast_brief,
            content_rules: row.content_rules,
            publish: PublishProfile {
                description: row.publish_description,
                tags: row.publish_tags,
                youtube_category: row.youtube_category,
                made_for_kids: row.made_for_kids,
                youtube_account: row.youtube_account,
            },
            cast,
        }))
    }

    pub async fn list_profile_ids(&self) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT id FROM profiles ORDER BY id")
            .fetch_all(&self.pool)
            .await
    }

    /// One category, enabled or not.
    pub async fn load_category(&self, id: &str) -> Result<Option<Category>, sqlx::Error> {
        sqlx::query_as::<_, Category>(
            r#"
            SELECT id, profile_id, enabled, sort_order, name, description, structure, example_topics
            FROM categories
            WHERE id = $1
            "#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
    }

    pub async fn list_enabled_categories(&self, profile_id: &str) -> Result<Vec<Category>, sqlx::Error> {
        sqlx::query_as::<_, Category>(
            r#"
            SELECT id, profile_id, enabled, sort_order, name, description, structure, example_topics
            FROM categories
            WHERE profile_id = $1 AND enabled
            ORDER BY sort_order, id
            "#,
        )
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await
    }

    /// When each category of the profile was last used by a production that did not fail.
    pub async fn category_last_used(&self, profile_id: &str) -> Result<HashMap<String, i64>, sqlx::Error> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            r#"
            SELECT category_id, MAX(created_at)
            FROM productions
            WHERE profile = $1 AND category_id IS NOT NULL AND status <> $2
            GROUP BY category_id
            "#,
        )
        .bind(profile_id)
        .bind(ProductionStatus::Failed.to_string())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// Store the category of a production. The first assignment wins: later
    /// calls return the stored value unchanged. `None` = no such production.
    pub async fn assign_production_category(
        &self,
        production_id: &str,
        category_id: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        let stored: Option<Option<String>> = sqlx::query_scalar(
            r#"
            UPDATE productions
            SET category_id = COALESCE(category_id, $1), updated_at = $2
            WHERE id = $3
            RETURNING category_id
            "#,
        )
        .bind(category_id)
        .bind(chrono::Utc::now().timestamp())
        .bind(production_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(stored.flatten())
    }

    /// Category of a production (`None` when unset or the production is missing).
    pub async fn get_production_category(&self, production_id: &str) -> Result<Option<String>, sqlx::Error> {
        let stored: Option<Option<String>> = sqlx::query_scalar("SELECT category_id FROM productions WHERE id = $1")
            .bind(production_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(stored.flatten())
    }

    /// Enabled profiles with their daily quota and YouTube account, by id.
    pub async fn list_enabled_profiles(&self) -> Result<Vec<ProfileQuota>, sqlx::Error> {
        sqlx::query_as::<_, ProfileQuota>(
            r#"
            SELECT id, productions_per_day::BIGINT AS productions_per_day, youtube_account
            FROM profiles
            WHERE enabled
            ORDER BY id
            "#,
        )
        .fetch_all(&self.pool)
        .await
    }

    /// Productions created today (local day), per profile, any status.
    pub async fn count_productions_today_by_profile(&self) -> Result<HashMap<String, i64>, sqlx::Error> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT profile, COUNT(*) FROM productions WHERE created_at >= $1 GROUP BY profile",
        )
        .bind(self.start_of_today_ts())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// Creation time of the latest production of each profile, any status.
    pub async fn last_production_at_by_profile(&self) -> Result<HashMap<String, i64>, sqlx::Error> {
        let rows: Vec<(String, i64)> = sqlx::query_as("SELECT profile, MAX(created_at) FROM productions GROUP BY profile")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().collect())
    }

    /// All character rows of a profile, enabled or not.
    pub async fn count_characters(&self, profile_id: &str) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT COUNT(*) FROM characters WHERE profile_id = $1")
            .bind(profile_id)
            .fetch_one(&self.pool)
            .await
    }

    /// Store a designed cast when the profile has no character row at all.
    /// Returns whether this call stored it.
    pub async fn insert_cast_if_empty(&self, profile_id: &str, cast: &[Character]) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        // Serialize concurrent callers on the profile row, so only one sees it empty.
        sqlx::query("SELECT id FROM profiles WHERE id = $1 FOR UPDATE")
            .bind(profile_id)
            .fetch_optional(&mut *tx)
            .await?;
        let existing: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM characters WHERE profile_id = $1")
            .bind(profile_id)
            .fetch_one(&mut *tx)
            .await?;
        if existing > 0 {
            tx.commit().await?;
            return Ok(false);
        }
        let now = chrono::Utc::now().timestamp();
        for c in cast {
            sqlx::query(
                r#"
                INSERT INTO characters (profile_id, enabled, spotlight, sort_order, name, nickname,
                    voice_id, birth_year, role, family_role, story_function, profession, topic_domain,
                    catchphrase, speaking_style, visual_template, strengths, weaknesses, core_values,
                    relationship_prompt, personality_prompt, created_at, updated_at)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17,
                    $18, $19, $20, $21, $22, $22)
                "#,
            )
            .bind(profile_id)
            .bind(c.enabled)
            .bind(c.spotlight)
            .bind(c.sort_order)
            .bind(&c.name)
            .bind(&c.nickname)
            .bind(&c.voice_id)
            .bind(c.birth_year)
            .bind(&c.role)
            .bind(&c.family_role)
            .bind(&c.story_function)
            .bind(&c.profession)
            .bind(&c.topic_domain)
            .bind(&c.catchphrase)
            .bind(&c.speaking_style)
            .bind(&c.visual_template)
            .bind(&c.strengths)
            .bind(&c.weaknesses)
            .bind(&c.core_values)
            .bind(&c.relationship_prompt)
            .bind(&c.personality_prompt)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    pub async fn agent_is_busy(
        &self,
        agent: agent::AgentType,
    ) -> Result<bool, sqlx::Error> {
        let exists: bool = sqlx::query_scalar(
            r#"
            SELECT EXISTS(
                SELECT 1
                FROM jobs
                WHERE version = $1 AND agent = $2
                AND status IN ($3, $4)
            )
            "#,
        )
        .bind(APP_VERSION)
        .bind(agent.to_string())
        .bind(JobStatus::Pending.to_string())
        .bind(JobStatus::Processing.to_string())
        .fetch_one(&self.pool)
        .await?;

        Ok(exists)
    }

    /// Local midnight today. "Per day" limits use the machine's local day,
    /// the same day used to name output folders.
    fn start_of_today_ts(&self) -> i64 {
        self.start_of_recent_ts(1)
    }

    /// Local midnight `days - 1` days ago (1 = today).
    fn start_of_recent_ts(&self, days: u8) -> i64 {
        let days_back = days.saturating_sub(1) as u64;
        let date = chrono::Local::now()
            .date_naive()
            .checked_sub_days(chrono::Days::new(days_back))
            .unwrap_or_else(|| chrono::Local::now().date_naive());
        date.and_hms_opt(0, 0, 0)
            .and_then(|t| t.and_local_timezone(chrono::Local).earliest())
            .map(|t| t.timestamp())
            .unwrap_or(0)
    }

    /// Output folder of a production, dated by the production's creation (local date),
    /// so every agent and retry of that production uses the same folder.
    pub async fn production_output_path(&self, production_id: &str) -> Result<String, sqlx::Error> {
        let created: i64 = sqlx::query_scalar("SELECT created_at FROM productions WHERE id = $1")
            .bind(production_id)
            .fetch_one(&self.pool)
            .await?;
        Ok(production_path(created, production_id))
    }
}

/// PostgreSQL databases for tests, each in its own schema of `TEST_DATABASE_URL`.
#[cfg(test)]
pub mod test_support {
    use sqlx::postgres::PgConnectOptions;
    use sqlx::{AssertSqlSafe, Connection, PgConnection};

    use super::DbManager;

    pub struct TestDb {
        pub db: DbManager,
        /// Connect options with `search_path` set to the test schema.
        pub options: PgConnectOptions,
        server: PgConnectOptions,
        schema: String,
    }

    /// Connect options of the test server.
    pub fn server_options() -> PgConnectOptions {
        let url = std::env::var("TEST_DATABASE_URL")
            .expect("set TEST_DATABASE_URL to run the PostgreSQL tests");
        url.parse().expect("invalid TEST_DATABASE_URL")
    }

    impl TestDb {
        pub async fn new() -> Self {
            let server = server_options();
            let schema = format!("video_studio_test_{}", uuid::Uuid::new_v4().simple());

            run(&server, format!("CREATE SCHEMA {}", schema)).await;
            let options = server.clone().options([("search_path", schema.as_str())]);
            let db = DbManager::with_options(options.clone()).await.unwrap();

            Self { db, options, server, schema }
        }

        pub async fn drop_schema(self) {
            self.db.pool.close().await;
            run(&self.server, format!("DROP SCHEMA {} CASCADE", self.schema)).await;
        }
    }

    pub async fn run(server: &PgConnectOptions, sql: String) {
        let mut conn = PgConnection::connect_with(server).await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut conn).await.unwrap();
        conn.close().await.unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::test_support::{run, server_options, TestDb};
    use crate::agent::AgentType;

    const ALL_AGENTS: [AgentType; 7] = [
        AgentType::Producer,
        AgentType::Planner,
        AgentType::Writer,
        AgentType::Builder,
        AgentType::Renderer,
        AgentType::Publisher,
        AgentType::Cleaner,
    ];

    async fn job_column(db: &DbManager, id: &str, column: &str) -> String {
        sqlx::query_scalar(AssertSqlSafe(format!("SELECT {column}::TEXT FROM jobs WHERE id = $1")))
            .bind(id)
            .fetch_one(&db.pool)
            .await
            .unwrap()
    }

    async fn count_jobs(db: &DbManager, agent: &str) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE agent = $1")
            .bind(agent)
            .fetch_one(&db.pool)
            .await
            .unwrap()
    }

    async fn production_status(db: &DbManager, id: &str) -> String {
        sqlx::query_scalar("SELECT status FROM productions WHERE id = $1")
            .bind(id)
            .fetch_one(&db.pool)
            .await
            .unwrap()
    }

    /// A claimed job of `agent`, in a fresh production.
    async fn claimed(db: &DbManager, agent: AgentType) -> Job {
        let production = db.create_production("kids_life_skills", "t".into()).await.unwrap();
        db.create_job(production, AgentType::Producer, agent.clone(), "{}".into()).await.unwrap();
        db.claim_job(&[agent]).await.unwrap().expect("job claimable")
    }

    /// Options for a database that does not exist yet. The quote and the
    /// uppercase letter in its name only survive correct quoting.
    fn missing_database() -> (PgConnectOptions, String) {
        let name = format!("video_studio_T\"{}", uuid::Uuid::new_v4().simple());
        (server_options().database(&name), name)
    }

    async fn drop_database(name: &str) {
        let sql = format!("DROP DATABASE \"{}\" WITH (FORCE)", name.replace('"', "\"\""));
        run(&server_options(), sql).await;
    }

    async fn applied_migrations(db: &DbManager) -> usize {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        count as usize
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_queue_topics_backoff_and_recovery() {
        let test = TestDb::new().await;
        let db = &test.db;

        // Topic history is per profile and skips failed productions.
        let kids = db.create_production("kids_life_skills", "t".into()).await.unwrap();
        db.save_topic(&kids, "Why stars twinkle".into()).await.unwrap();
        let failed = db.create_production("kids_life_skills", "t".into()).await.unwrap();
        db.save_topic(&failed, "Broken".into()).await.unwrap();
        db.set_production_status(&failed, ProductionStatus::Failed).await.unwrap();
        let other = db.create_production("whodunit", "t".into()).await.unwrap();
        db.save_topic(&other, "How batteries work".into()).await.unwrap();

        assert_eq!(db.get_recent_topics("kids_life_skills", 30, 10).await.unwrap(), vec!["Why stars twinkle"]);
        assert_eq!(db.get_production_profile(&other).await.unwrap().as_deref(), Some("whodunit"));

        // A retried job waits for its backoff before it can be claimed again.
        db.create_job(kids.clone(), agent::AgentType::Producer, agent::AgentType::Planner, "{}".into()).await.unwrap();
        let job = db.claim_job(&ALL_AGENTS).await.unwrap().expect("job claimable");
        db.retry_job(&job.id, job.retry_count, "boom".into()).await.unwrap();
        assert!(db.claim_job(&ALL_AGENTS).await.unwrap().is_none(), "retry must wait for its backoff");

        // A job left in `processing` by a crash is requeued at startup.
        sqlx::query("UPDATE jobs SET run_after = NULL WHERE id = $1").bind(&job.id).execute(&db.pool).await.unwrap();
        let job = db.claim_job(&ALL_AGENTS).await.unwrap().expect("claimable after backoff");
        assert_eq!(job.retry_count, 1);
        assert_eq!(db.recover_interrupted_jobs().await.unwrap(), 1);
        let job = db.claim_job(&ALL_AGENTS).await.unwrap().expect("claimable after recovery");

        // Releasing (agent pool full) keeps the retry count; failing marks the production failed.
        db.release_job(&job.id).await.unwrap();
        let job = db.claim_job(&ALL_AGENTS).await.unwrap().unwrap();
        assert_eq!(job.retry_count, 1);
        db.fail_job(&job, "gave up".into()).await.unwrap();
        let status: String = sqlx::query_scalar("SELECT status FROM productions WHERE id = $1")
            .bind(&kids).fetch_one(&db.pool).await.unwrap();
        assert_eq!(status, "failed");

        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_concurrent_claims_are_distinct() {
        let test = TestDb::new().await;
        let db = &test.db;

        let production = db.create_production("kids_life_skills", "t".into()).await.unwrap();
        for _ in 0..20 {
            db.create_job(production.clone(), agent::AgentType::Producer, agent::AgentType::Planner, "{}".into()).await.unwrap();
        }

        // A claim may find every remaining row locked and return nothing, so retry in rounds.
        let mut claimed = Vec::new();
        for _ in 0..20 {
            let results = futures::future::join_all((0..30).map(|_| db.claim_job(&ALL_AGENTS))).await;
            claimed.extend(results.into_iter().filter_map(|job| job.unwrap()).map(|job| job.id));
            if claimed.len() >= 20 {
                break;
            }
        }

        assert_eq!(claimed.len(), 20);
        let distinct: std::collections::HashSet<_> = claimed.iter().collect();
        assert_eq!(distinct.len(), 20);

        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_schema_applies_twice() {
        let test = TestDb::new().await;
        let production = test.db.create_production("kids_life_skills", "t".into()).await.unwrap();

        let again = DbManager::with_options(test.options.clone()).await.unwrap();
        assert_eq!(again.get_production_profile(&production).await.unwrap().as_deref(), Some("kids_life_skills"));
        assert_eq!(applied_migrations(&again).await, MIGRATOR.iter().count());

        again.pool.close().await;
        test.drop_schema().await;
    }

    #[test]
    fn migrations_are_numbered_and_lf() {
        let migrations: Vec<_> = MIGRATOR.iter().collect();
        assert!(!migrations.is_empty());
        assert!(migrations.windows(2).all(|pair| pair[0].version < pair[1].version));
        for migration in migrations {
            assert!(!migration.sql.as_str().contains('\r'), "CRLF in migration {}", migration.version);
        }
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_creates_missing_database() {
        let (options, name) = missing_database();

        let db = DbManager::with_options(options.clone()).await.unwrap();
        let encoding: String = sqlx::query_scalar("SELECT current_setting('server_encoding')")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(encoding, "UTF8");
        let production = db.create_production("kids_life_skills", "t".into()).await.unwrap();

        let again = DbManager::with_options(options).await.unwrap();
        assert_eq!(again.get_production_profile(&production).await.unwrap().as_deref(), Some("kids_life_skills"));

        again.pool.close().await;
        db.pool.close().await;
        drop_database(&name).await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_concurrent_first_start() {
        let (options, name) = missing_database();

        let results = futures::future::join_all((0..5).map(|_| DbManager::with_options(options.clone()))).await;
        for result in results {
            let db = result.unwrap();
            assert_eq!(applied_migrations(&db).await, MIGRATOR.iter().count());
            db.pool.close().await;
        }

        drop_database(&name).await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_adopts_untracked_database() {
        let test = TestDb::new().await;
        let production = test.db.create_production("kids_life_skills", "t".into()).await.unwrap();
        sqlx::query("DROP TABLE _sqlx_migrations").execute(&test.db.pool).await.unwrap();

        let again = DbManager::with_options(test.options.clone()).await.unwrap();
        assert_eq!(again.get_production_profile(&production).await.unwrap().as_deref(), Some("kids_life_skills"));
        assert_eq!(applied_migrations(&again).await, MIGRATOR.iter().count());

        again.pool.close().await;
        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_changed_migration_is_refused() {
        let test = TestDb::new().await;
        sqlx::query("UPDATE _sqlx_migrations SET checksum = decode('00', 'hex') WHERE version = 1")
            .execute(&test.db.pool)
            .await
            .unwrap();

        let error = DbManager::with_options(test.options.clone()).await.err().expect("startup must fail");
        assert!(
            matches!(&error, sqlx::Error::Migrate(e) if matches!(**e, sqlx::migrate::MigrateError::VersionMismatch(1))),
            "{error}"
        );

        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_agent_is_busy_until_job_completes() {
        let test = TestDb::new().await;
        let db = &test.db;
        assert!(!db.agent_is_busy(agent::AgentType::Planner).await.unwrap());

        let production = db.create_production("kids_life_skills", "t".into()).await.unwrap();
        db.create_job(production, agent::AgentType::Producer, agent::AgentType::Planner, "{}".into()).await.unwrap();
        assert!(db.agent_is_busy(agent::AgentType::Planner).await.unwrap());

        let job = db.claim_job(&ALL_AGENTS).await.unwrap().expect("job claimable");
        db.complete_job(&job.id, "done".into()).await.unwrap();
        assert!(!db.agent_is_busy(agent::AgentType::Planner).await.unwrap());

        test.drop_schema().await;
    }

    #[test]
    fn retry_delay_grows_and_caps() {
        assert_eq!(retry_delay_secs(0), 60);
        assert_eq!(retry_delay_secs(1), 120);
        assert_eq!(retry_delay_secs(10), 3600);
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_handoff_completes_once() {
        let test = TestDb::new().await;
        let db = &test.db;
        let job = claimed(db, AgentType::Builder).await;

        db.handoff_job(&job, AgentType::Renderer, "next".into()).await.unwrap();
        assert_eq!(count_jobs(db, "renderer").await, 1);
        assert_eq!(job_column(db, &job.id, "status").await, "completed");

        assert!(db.handoff_job(&job, AgentType::Renderer, "again".into()).await.is_err());
        assert_eq!(count_jobs(db, "renderer").await, 1);

        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_handoff_is_atomic() {
        let test = TestDb::new().await;
        let db = &test.db;
        let job = claimed(db, AgentType::Builder).await;

        sqlx::raw_sql(AssertSqlSafe(
            "CREATE FUNCTION refuse_renderer() RETURNS trigger AS $$ BEGIN RAISE EXCEPTION 'refused'; END $$ LANGUAGE plpgsql;
             CREATE TRIGGER refuse_renderer BEFORE INSERT ON jobs FOR EACH ROW WHEN (NEW.agent = 'renderer') EXECUTE FUNCTION refuse_renderer();"
                .to_string(),
        ))
        .execute(&db.pool)
        .await
        .unwrap();

        assert!(db.handoff_job(&job, AgentType::Renderer, "next".into()).await.is_err());
        assert_eq!(job_column(db, &job.id, "status").await, "processing");
        assert_eq!(count_jobs(db, "renderer").await, 0);

        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_finished_jobs_are_not_retried_or_failed() {
        let test = TestDb::new().await;
        let db = &test.db;
        let job = claimed(db, AgentType::Builder).await;
        db.handoff_job(&job, AgentType::Renderer, "next".into()).await.unwrap();

        db.retry_job(&job.id, job.retry_count, "late error".into()).await.unwrap();
        db.fail_job(&job, "late error".into()).await.unwrap();

        assert_eq!(job_column(db, &job.id, "status").await, "completed");
        assert_eq!(job_column(db, &job.id, "retry_count").await, "0");
        assert_eq!(production_status(db, &job.production_id).await, "running");

        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_claim_only_agents_with_capacity() {
        let test = TestDb::new().await;
        let db = &test.db;
        let production = db.create_production("kids_life_skills", "t".into()).await.unwrap();
        db.create_job(production.clone(), AgentType::Planner, AgentType::Builder, "{}".into()).await.unwrap();
        db.create_job(production, AgentType::Planner, AgentType::Writer, "{}".into()).await.unwrap();

        let writer = db.claim_job(&[AgentType::Writer]).await.unwrap().expect("writer job");
        assert_eq!(writer.agent, AgentType::Writer);
        assert!(db.claim_job(&[]).await.unwrap().is_none());
        assert!(db.claim_job(&[AgentType::Writer]).await.unwrap().is_none());

        let builder = db.claim_job(&[AgentType::Builder]).await.unwrap().expect("builder job still pending");
        assert_eq!(builder.agent, AgentType::Builder);

        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_complete_production_once() {
        let test = TestDb::new().await;
        let db = &test.db;
        let job = claimed(db, AgentType::Cleaner).await;

        db.complete_production(&job, "DONE".into()).await.unwrap();
        assert_eq!(job_column(db, &job.id, "status").await, "completed");
        assert_eq!(production_status(db, &job.production_id).await, "completed");

        assert!(db.complete_production(&job, "DONE".into()).await.is_err());

        test.drop_schema().await;
    }
    /// Make a production of `profile` with a category, a status and a creation time.
    async fn production_with(db: &DbManager, profile: &str, category: Option<&str>, status: &str, created_at: i64) -> String {
        let id = db.create_production(profile, "t".into()).await.unwrap();
        sqlx::query("UPDATE productions SET category_id = $1, status = $2, created_at = $3 WHERE id = $4")
            .bind(category)
            .bind(status)
            .bind(created_at)
            .bind(&id)
            .execute(&db.pool)
            .await
            .unwrap();
        id
    }

    async fn count(db: &DbManager, table: &str) -> i64 {
        sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
            .fetch_one(&db.pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_seeded_catalog_loads() {
        let test = TestDb::new().await;
        let db = &test.db;

        assert_eq!(
            db.list_profile_ids().await.unwrap(),
            ["cultivation_saga", "kids_english", "kids_life_skills", "whodunit"]
        );
        assert!(db.load_profile("kids_edu").await.unwrap().is_none());
        assert!(db.load_profile("explainer").await.unwrap().is_none());

        let mut loaded = Vec::new();
        for id in ["kids_life_skills", "kids_english", "whodunit", "cultivation_saga"] {
            let profile = db.load_profile(id).await.unwrap().unwrap_or_else(|| panic!("{id} is seeded"));
            profile.validate().unwrap();
            loaded.push(profile);
        }
        let [life, english, whodunit, saga] = <[StudioProfile; 4]>::try_from(loaded).unwrap();

        assert_eq!(
            [life.enabled, english.enabled, whodunit.enabled, saga.enabled],
            [true, false, true, false]
        );
        assert_eq!(
            [&life.publish.youtube_account, &english.publish.youtube_account, &whodunit.publish.youtube_account, &saga.publish.youtube_account],
            ["youtube", "youtube_english", "youtube_mystery", "youtube_cultivation"]
        );
        assert!(!whodunit.publish.made_for_kids && whodunit.publish.youtube_category == "24");
        assert!(life.publish.made_for_kids && life.publish.youtube_category == "27");
        assert_eq!(life.productions_per_day, 3);
        assert_eq!(saga.productions_per_day, 1);
        assert_eq!(saga.duration_secs, (480, 600));
        assert_eq!(whodunit.shot_count, (8, 14));
        assert!(life.content_rules.contains(&"No Chinese elements.".to_string()));

        for profile in [&life, &english, &whodunit, &saga] {
            assert!(profile.cast.is_empty(), "{} has no seeded character", profile.id);
        }
        assert_eq!([life.cast_size, english.cast_size, whodunit.cast_size, saga.cast_size], [4, 3, 0, 0]);
        assert!(life.cast_brief.starts_with("A small, warm family"));
        assert!(english.cast_brief.starts_with("A cheerful child of about 6"));
        assert!(whodunit.cast_brief.is_empty() && saga.cast_brief.is_empty());

        let counts = |profile: &'static str| async move { db.list_enabled_categories(profile).await.unwrap() };
        let life_categories = counts("kids_life_skills").await;
        assert_eq!(life_categories.len(), 6);
        assert_eq!(life_categories[0].id, "life_healthy_habits");
        assert!(life_categories.windows(2).all(|p| p[0].sort_order < p[1].sort_order));
        assert!(life_categories.iter().all(|c| !c.structure.is_empty() && !c.example_topics.is_empty()));
        assert_eq!(counts("kids_english").await.len(), 6);
        assert_eq!(counts("whodunit").await.len(), 6);
        assert_eq!(counts("cultivation_saga").await.len(), 3);

        assert_eq!(db.load_category("life_staying_safe").await.unwrap().unwrap().profile_id, "kids_life_skills");

        // A disabled category is still loadable, but no longer offered.
        sqlx::query("UPDATE categories SET enabled = FALSE WHERE id = 'life_staying_safe'").execute(&db.pool).await.unwrap();
        assert!(!db.load_category("life_staying_safe").await.unwrap().unwrap().enabled);
        assert_eq!(counts("kids_life_skills").await.len(), 5);

        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_seed_is_idempotent() {
        let test = TestDb::new().await;
        let db = &test.db;
        let before = (count(db, "profiles").await, count(db, "categories").await, count(db, "characters").await);
        assert_eq!(before, (4, 21, 0));

        let seed = MIGRATOR.iter().find(|m| m.version == 4).expect("migration 0004");
        sqlx::raw_sql(AssertSqlSafe(seed.sql.as_str().to_string())).execute(&db.pool).await.unwrap();

        assert_eq!((count(db, "profiles").await, count(db, "categories").await, count(db, "characters").await), before);
        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_unknown_profile_is_none() {
        let test = TestDb::new().await;
        assert!(test.db.load_profile("nope").await.unwrap().is_none());
        assert!(test.db.load_category("nope").await.unwrap().is_none());
        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_category_last_used_ignores_failed_and_other_profiles() {
        let test = TestDb::new().await;
        let db = &test.db;

        production_with(db, "kids_life_skills", Some("life_healthy_habits"), "completed", 100).await;
        production_with(db, "kids_life_skills", Some("life_feelings_kindness"), "running", 200).await;
        production_with(db, "kids_life_skills", Some("life_staying_safe"), "failed", 300).await;
        production_with(db, "whodunit", Some("whodunit_home"), "completed", 400).await;
        production_with(db, "kids_life_skills", None, "completed", 500).await;
        // The latest use of a category counts.
        production_with(db, "kids_life_skills", Some("life_healthy_habits"), "completed", 50).await;

        let used = db.category_last_used("kids_life_skills").await.unwrap();
        assert_eq!(used, HashMap::from([("life_healthy_habits".to_string(), 100), ("life_feelings_kindness".to_string(), 200)]));
        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_category_assignment_first_wins() {
        let test = TestDb::new().await;
        let db = &test.db;
        let id = db.create_production("kids_life_skills", "t".into()).await.unwrap();
        assert_eq!(db.get_production_category(&id).await.unwrap(), None);

        assert_eq!(db.assign_production_category(&id, "life_healthy_habits").await.unwrap().as_deref(), Some("life_healthy_habits"));
        assert_eq!(db.assign_production_category(&id, "life_staying_safe").await.unwrap().as_deref(), Some("life_healthy_habits"));
        assert_eq!(db.get_production_category(&id).await.unwrap().as_deref(), Some("life_healthy_habits"));

        assert_eq!(db.assign_production_category("missing", "life_staying_safe").await.unwrap(), None);
        assert_eq!(db.get_production_category("missing").await.unwrap(), None);
        test.drop_schema().await;
    }
    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_concurrent_category_assignment_single_winner() {
        let test = TestDb::new().await;
        let db = &test.db;
        for i in 0..20 {
            sqlx::query("INSERT INTO categories (id, profile_id, name, description, created_at, updated_at) VALUES ($1, 'kids_life_skills', 'n', 'd', 0, 0)")
                .bind(format!("extra_{i}"))
                .execute(&db.pool)
                .await
                .unwrap();
        }
        let id = db.create_production("kids_life_skills", "t".into()).await.unwrap();

        let wanted: Vec<String> = (0..20).map(|i| format!("extra_{i}")).collect();
        let results = futures::future::join_all(
            wanted.iter().map(|category| db.assign_production_category(&id, category)),
        ).await;
        let winners: std::collections::HashSet<_> = results.into_iter().map(|r| r.unwrap().unwrap()).collect();

        assert_eq!(winners.len(), 1, "every caller sees the same category: {winners:?}");
        let stored = db.get_production_category(&id).await.unwrap().unwrap();
        assert!(winners.contains(&stored));
        test.drop_schema().await;
    }
    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_enabled_profiles_and_counts_by_profile() {
        let test = TestDb::new().await;
        let db = &test.db;

        let enabled = db.list_enabled_profiles().await.unwrap();
        let summary: Vec<_> = enabled.iter().map(|p| (p.id.as_str(), p.productions_per_day, p.youtube_account.as_str())).collect();
        assert_eq!(summary, [("kids_life_skills", 3, "youtube"), ("whodunit", 3, "youtube_mystery")]);

        let now = chrono::Utc::now().timestamp();
        let yesterday = now - 2 * 24 * 60 * 60;
        production_with(db, "kids_life_skills", None, "completed", now).await;
        production_with(db, "kids_life_skills", None, "failed", now - 5).await;
        production_with(db, "kids_life_skills", None, "completed", yesterday).await;
        production_with(db, "whodunit", None, "completed", yesterday).await;

        let today = db.count_productions_today_by_profile().await.unwrap();
        assert_eq!(today, HashMap::from([("kids_life_skills".to_string(), 2)]));

        let last = db.last_production_at_by_profile().await.unwrap();
        assert_eq!(last, HashMap::from([("kids_life_skills".to_string(), now), ("whodunit".to_string(), yesterday)]));

        test.drop_schema().await;
    }
    fn designed_cast(names: &[&str]) -> Vec<Character> {
        names
            .iter()
            .enumerate()
            .map(|(i, name)| Character {
                sort_order: i as i32 + 1,
                spotlight: i == 0,
                birth_year: Some(2021),
                visual_template: format!("{name}, age {{age}}"),
                ..crate::entities::character::minimal(name, i == 0)
            })
            .collect()
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_concurrent_cast_insert_single_winner() {
        let test = TestDb::new().await;
        let db = &test.db;

        // 20 callers, each with a different cast of 3: exactly one may store its cast.
        let results = futures::future::join_all((0..20).map(|i| {
            let names = [format!("A{i}"), format!("B{i}"), format!("C{i}")];
            async move {
                let cast = designed_cast(&[names[0].as_str(), names[1].as_str(), names[2].as_str()]);
                db.insert_cast_if_empty("kids_life_skills", &cast).await.unwrap()
            }
        }))
        .await;

        assert_eq!(results.iter().filter(|stored| **stored).count(), 1);
        assert_eq!(db.count_characters("kids_life_skills").await.unwrap(), 3);
        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_insert_cast_if_empty_once() {
        let test = TestDb::new().await;
        let db = &test.db;
        assert_eq!(db.count_characters("kids_life_skills").await.unwrap(), 0);

        assert!(db.insert_cast_if_empty("kids_life_skills", &designed_cast(&["Mia", "Lan", "Ben"])).await.unwrap());
        assert_eq!(db.count_characters("kids_life_skills").await.unwrap(), 3);
        let profile = db.load_profile("kids_life_skills").await.unwrap().unwrap();
        assert_eq!(profile.cast.iter().map(|c| (c.name.as_str(), c.sort_order, c.spotlight)).collect::<Vec<_>>(),
            [("Mia", 1, true), ("Lan", 2, false), ("Ben", 3, false)]);
        assert_eq!(profile.cast[0].birth_year, Some(2021));
        assert_eq!(profile.cast[1].visual_template, "Lan, age {age}");

        // A second cast changes nothing, even when the stored characters are disabled.
        sqlx::query("UPDATE characters SET enabled = FALSE").execute(&db.pool).await.unwrap();
        assert!(!db.insert_cast_if_empty("kids_life_skills", &designed_cast(&["Tom", "Uyen"])).await.unwrap());
        assert_eq!(db.count_characters("kids_life_skills").await.unwrap(), 3);

        // Other profiles are independent.
        assert!(db.insert_cast_if_empty("kids_english", &designed_cast(&["Tom"])).await.unwrap());
        test.drop_schema().await;
    }
}
