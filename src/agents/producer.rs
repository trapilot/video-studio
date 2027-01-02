use std::sync::Arc;
use async_trait::async_trait;

use crate::AppState;
use crate::agent::*;
use crate::db::DbManager;
use crate::models::*;


pub struct ProducerAgent;

#[async_trait]
impl Agent for ProducerAgent {
    async fn run(&self, _state: &Arc<AppState>, _job: &Job) -> Result<(), AgentError> {
        println!("🎬 [Producer] nothing to do");
        Ok(())
    }
}

/// The category of the production: the one already stored (a retry keeps it),
/// else the least recently used enabled category of the profile, stored now.
/// `None` when the profile has no enabled category.
pub async fn resolve_category(
    _db: &DbManager,
    _production_id: &str,
    _profile_id: &str,
) -> Result<Option<String>, String> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::TestDb;

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_producer_keeps_assigned_category() {
        let test = TestDb::new().await;
        let db = &test.db;
        let id = db.create_production("kids_life_skills", "t".into()).await.unwrap();
        db.assign_production_category(&id, "life_feelings_kindness").await.unwrap();

        // `life_healthy_habits` is the least recently used, but the stored one wins on a retry.
        let chosen = resolve_category(db, &id, "kids_life_skills").await.unwrap();
        assert_eq!(chosen.as_deref(), Some("life_feelings_kindness"));
        assert_eq!(db.get_production_category(&id).await.unwrap().as_deref(), Some("life_feelings_kindness"));

        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_producer_picks_least_recent_category() {
        let test = TestDb::new().await;
        let db = &test.db;

        let first = db.create_production("kids_life_skills", "t".into()).await.unwrap();
        assert_eq!(resolve_category(db, &first, "kids_life_skills").await.unwrap().as_deref(), Some("life_healthy_habits"));
        assert_eq!(db.get_production_category(&first).await.unwrap().as_deref(), Some("life_healthy_habits"));

        // The next production rotates to the next category.
        let second = db.create_production("kids_life_skills", "t".into()).await.unwrap();
        assert_eq!(resolve_category(db, &second, "kids_life_skills").await.unwrap().as_deref(), Some("life_feelings_kindness"));

        // No enabled category: none is stored.
        sqlx::query("UPDATE categories SET enabled = FALSE WHERE profile_id = 'whodunit'").execute(&db.pool).await.unwrap();
        let plain = db.create_production("whodunit", "t".into()).await.unwrap();
        assert_eq!(resolve_category(db, &plain, "whodunit").await.unwrap(), None);
        assert_eq!(db.get_production_category(&plain).await.unwrap(), None);

        test.drop_schema().await;
    }
}
