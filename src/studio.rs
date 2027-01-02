
use std::sync::Arc;
use std::collections::HashMap;

use crate::AppState;
use crate::agent;
use crate::agents;
use crate::models;


struct AgentEntry {
    pool: agent::AgentPool,
    agent: Arc<dyn agent::Agent>,
}

pub struct Studio {
    state: Arc<AppState>,
    registry: HashMap<agent::AgentType, AgentEntry>,
}

impl AgentEntry {
    pub fn try_spawn(
        &self,
        state: Arc<AppState>,
        job: models::Job,
    ) -> bool {
        self.pool
            .try_spawn(self.agent.clone(), state, job)
    }
}

impl Studio {
    pub fn new(state: Arc<AppState>) -> Self {
        let mut registry = HashMap::new();

        registry.insert(
            agent::AgentType::Producer,
            AgentEntry {
                pool: agent::AgentPool::new(1),
                agent: Arc::new(agents::ProducerAgent),
            },
        );
        registry.insert(
            agent::AgentType::Planner,
            AgentEntry {
                pool: agent::AgentPool::new(10),
                agent: Arc::new(agents::PlannerAgent),
            },
        );
        registry.insert(
            agent::AgentType::Writer,
            AgentEntry {
                pool: agent::AgentPool::new(2),
                agent: Arc::new(agents::WriterAgent),
            },
        );
        registry.insert(
            agent::AgentType::Builder,
            AgentEntry {
                pool: agent::AgentPool::new(1),
                agent: Arc::new(agents::BuilderAgent),
            },
        );
        registry.insert(
            agent::AgentType::Renderer,
            AgentEntry {
                pool: agent::AgentPool::new(1),
                agent: Arc::new(agents::RendererAgent),
            },
        );
        registry.insert(
            agent::AgentType::Publisher,
            AgentEntry {
                pool: agent::AgentPool::new(2),
                agent: Arc::new(agents::PublisherAgent),
            },
        );
        registry.insert(
            agent::AgentType::Cleaner,
            AgentEntry {
                pool: agent::AgentPool::new(1),
                agent: Arc::new(agents::CleanerAgent),
            },
        );
        
        Self { state, registry }
    }

    pub async fn start(&self) {
        self.start_scheduler();

        self.dispatch().await;
    }

    /// Claim only jobs of agents with a free slot, so a full pool (for example
    /// the single Builder slot) never holds back the jobs of other agents.
    async fn dispatch(&self) {
        loop {
            let free: Vec<agent::AgentType> = self.registry
                .iter()
                .filter(|(_, entry)| entry.pool.has_capacity())
                .map(|(agent, _)| agent.clone())
                .collect();

            if free.is_empty() {
                tokio::time::sleep(tokio::time::Duration::from_secs(1)).await;
                continue;
            }

            let job = match self.state.services.db.claim_job(&free).await {
                Ok(Some(job)) => job,
                result => {
                    if let Err(e) = result {
                        println!("🔴 Claim job ERR: {}", e);
                    }
                    tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;
                    continue;
                }
            };

            // Only claimed for registered agents, so the entry exists.
            if let Some(entry) = self.registry.get(&job.agent) {
                // Only this loop spawns, so capacity can only have grown since the
                // check; release anyway if the pool is somehow full.
                if !entry.try_spawn(self.state.clone(), job.clone()) {
                    let _ = self.state.services.db.release_job(&job.id).await;
                }
            }

            tokio::time::sleep(tokio::time::Duration::from_secs(1)).await;
        }
    }

    fn start_scheduler(&self) {
        let state = self.state.clone();

        // 🔥 scheduler spawn
        tokio::spawn(async move {
            loop {
                let db = &state.services.db;
                let productions_per_day = state.config.productions_per_day;

                let planner_busy =
                    db.agent_is_busy(agent::AgentType::Planner)
                    .await
                    .unwrap_or(true);
                
                // On a DB error assume the daily limit is reached.
                let today_count = db.count_productions_today()
                    .await
                    .unwrap_or(i64::MAX);

                if !planner_busy && today_count < productions_per_day {
                    match db.create_production(&state.profile_id, format!("Create a video of profile {}", state.profile_id)).await {
                        Ok(production_id) => {

                            let job = db.create_job(
                                production_id,
                                agent::AgentType::Producer,
                                agent::AgentType::Planner,
                                "Create new production".to_string(),
                            ).await;

                            match job {
                                Ok(_) => {},
                                Err(e) => println!("🔴 Job ERR: {}", e)
                            }
                        }
                        Err(e) => println!("🔴 Production ERR: {}", e)
                    }
                }
                
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            }
        });
    }
}
