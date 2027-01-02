use std::sync::Arc;
use async_trait::async_trait;

use crate::AppState;
use crate::agent::*;
use crate::db::DbManager;
use crate::entities::*;
use crate::models::*;


/// First stage of a production: chooses its category (least recently used, so
/// categories rotate) and hands over to the Planner.
pub struct ProducerAgent;

#[async_trait]
impl Agent for ProducerAgent {
    async fn run(&self, state: &Arc<AppState>, job: &Job) -> Result<(), AgentError> {
        let profile = job_profile(state, job).await?;
        let db = &state.services.db;

        // The cast is designed once per profile, before the Planner needs it.
        super::casting::ensure_cast(db, &profile, |system, prompt| async move {
            super::llm::generate_json(state, &system, &prompt, Some(0.9)).await
        })
        .await
        .map_err(AgentError::Execute)?;

        let category_id = resolve_category(db, &job.production_id, &profile.id)
            .await
            .map_err(AgentError::Execute)?;

        match &category_id {
            Some(id) => {
                let name = db.load_category(id).await
                    .map_err(|e| AgentError::Execute(e.to_string()))?
                    .map(|c| c.name)
                    .unwrap_or_else(|| id.clone());
                println!("🎬 [Producer] Category: {}", name);
            }
            None => println!("🎬 [Producer] No category, using the profile's topic brief"),
        }

        let payload = serde_json::to_string(&ProductionOrder { category_id })
            .map_err(|e| AgentError::Encode(e.to_string()))?;

        db.handoff_job(job, AgentType::Planner, payload)
            .await
            .map_err(AgentError::Handoff)?;

        Ok(())
    }
}

/// The category of the production: the one already stored (a retry keeps it),
/// else the least recently used enabled category of the profile, stored now.
/// `None` when the profile has no enabled category.
pub async fn resolve_category(
    db: &DbManager,
    production_id: &str,
    profile_id: &str,
) -> Result<Option<String>, String> {
    let err = |e: sqlx::Error| e.to_string();

    if let Some(id) = db.get_production_category(production_id).await.map_err(err)? {
        return Ok(Some(id));
    }

    let categories = db.list_enabled_categories(profile_id).await.map_err(err)?;
    let last_used = db.category_last_used(profile_id).await.map_err(err)?;
    let Some(chosen) = choose_next(&categories, &last_used) else {
        return Ok(None);
    };

    match db.assign_production_category(production_id, &chosen.id).await.map_err(err)? {
        Some(stored) => Ok(Some(stored)),
        None => Err(format!("Production {} not found", production_id)),
    }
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
