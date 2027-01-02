use serde::{Deserialize, Serialize};
use strum_macros::{Display, EnumString};

use crate::agent;


#[derive(Debug, Clone, Display, EnumString, Serialize, Deserialize, sqlx::Type)]
#[strum(serialize_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase", type_name = "text")]
pub enum ProductionStatus {
    Pending,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Display, EnumString, Serialize, Deserialize, sqlx::Type)]
#[strum(serialize_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase", type_name = "text")]
pub enum JobStatus {
    Pending,
    Processing,
    Completed,
    Failed,
}
impl Default for JobStatus {
    fn default() -> Self {
        JobStatus::Pending
    }
}

/// An enabled profile with what the scheduler needs to balance productions.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ProfileQuota {
    pub id: String,
    pub productions_per_day: i64,
    pub youtube_account: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Production {
    pub id: String,
    pub task: String,
    pub topic: Option<String>,
    pub category_id: Option<String>,
    pub status: ProductionStatus,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Job {
    pub id: String,
    pub production_id: String,
    pub parent: agent::AgentType,
    pub agent: agent::AgentType,
    pub version: i32,
    pub status: JobStatus,
    pub payload: String,
    pub result: Option<String>,
    pub retry_count: i64,
    pub max_retry: i64,
    pub locked_at: i64,
    pub created_at: i64,
    pub updated_at: i64,
}
/// `./output/{YYYYMMDD}/{production_id}`, with the local date of `created_at`.
pub fn production_path(created_at: i64, production_id: &str) -> String {
    let date = chrono::DateTime::from_timestamp(created_at, 0)
        .map(|t| t.with_timezone(&chrono::Local).format("%Y%m%d").to_string())
        .unwrap_or_else(|| "undated".to_string());

    format!("./output/{}/{}", date, production_id)
}
