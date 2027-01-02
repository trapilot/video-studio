//! Categories: the sub-topics of a profile (a row of `categories`). The
//! Producer picks one per production so topics rotate instead of drifting.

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
