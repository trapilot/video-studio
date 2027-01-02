mod db;
mod agent;
mod oauth;
mod config;
mod provider;
mod uploader;
mod studio;
mod helper;

mod agents;
mod models;
mod entities;
mod providers;
mod uploaders;

use std::sync::Arc;


#[derive(Clone)]
pub struct AppState {
    pub services: Arc<Services>,
    pub config: Arc<config::Config>,
}

pub struct Services {
    pub db: Arc<db::DbManager>,
    pub providers: Arc<provider::ProviderManager>,
    pub uploaders: Arc<uploader::UploaderManager>,
}

impl AppState {
    pub async fn build() -> Result<Self, Box<dyn std::error::Error>> {
        // The URL holds the password: never print it.
        let db_url = std::env::var("DATABASE_URL")
            .ok()
            .filter(|url| !url.trim().is_empty())
            .ok_or("DATABASE_URL is not set (see .env.example)")?;
        let db = Arc::new(db::DbManager::new(db_url.trim()).await?);

        let providers = Arc::new(provider::ProviderManager::new());
        providers.register_with_keys(
            Arc::new(providers::GeminiClient),
            2,
            "GEMINI",
        ).await;
        providers.register_with_keys(
            Arc::new(providers::CFWorkerClient),
            10,
            "CF_WORKER",
        ).await;
        providers.register_with_keys(
            Arc::new(providers::ElevenLabsClient),
            2,
            "ELEVEN_LABS",
        ).await;


        let uploaders = Arc::new(uploader::UploaderManager::new());
        uploaders.register(
            Arc::new(uploaders::YoutubeUploader::new())
        ).await;

        let services = Arc::new(Services {
            db,
            providers,
            uploaders,
        });

        Ok(Self {
            services,
            config: Arc::new(config::build_config()),
        })
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {   
    dotenvy::dotenv().ok(); 
    if std::env::var("STUDIO_PROFILE").is_ok_and(|v| !v.trim().is_empty()) {
        println!("⚠️  STUDIO_PROFILE is no longer used: enable profiles in the profiles table (docs/catalog.md)");
    }

    let state = Arc::new(AppState::build().await?);

    // Every enabled profile produces videos: each must load and be valid, or
    // startup stops instead of failing later, job by job.
    let db = &state.services.db;
    let enabled = db.list_enabled_profiles().await?;
    if enabled.is_empty() {
        return Err("No enabled profile: set enabled = TRUE on a row of the profiles table (see docs/catalog.md)".into());
    }

    println!("🚀 Video Studio v{}", env!("CARGO_PKG_VERSION"));
    for quota in &enabled {
        let profile = db
            .load_profile(&quota.id)
            .await?
            .ok_or_else(|| format!("Profile '{}' disappeared while starting", quota.id))?;
        profile.validate()?;

        let categories = db.list_enabled_categories(&profile.id).await?.len();
        let cast = profile.enabled_cast().map(|c| c.name.as_str()).collect::<Vec<_>>();
        println!(
            "   🎬 {} ({}) | {}/day | YouTube: {} | categories: {} | cast: {}",
            profile.id,
            profile.name,
            profile.productions_per_day,
            profile.publish.youtube_account,
            categories,
            if cast.is_empty() { "narrator only".to_string() } else { cast.join(", ") },
        );
    }

    // One YouTube login per account, shared by the profiles that publish with it.
    let mut profiles_of: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for quota in &enabled {
        profiles_of.entry(quota.youtube_account.clone()).or_default().push(quota.id.clone());
    }
    let mut logins = Vec::new();
    for (account, profiles) in profiles_of {
        match oauth::seed_from_env(&state.services.db, &account).await {
            Ok(true) => println!("🔑 YouTube: account '{}' uses {}", account, oauth::refresh_token_var(&account)),
            Ok(false) => {}
            Err(e) => eprintln!("🔴 YouTube: {}", e),
        }
        if !oauth::has_auth_token(&state.services.db, &account).await {
            logins.push(oauth::YoutubeLogin { account, profiles });
        }
    }
    if logins.len() > 1 {
        println!("🔑 YouTube: {} accounts need a login. Choose a DIFFERENT Google account and channel for each one.", logins.len());
    }
    oauth::start_oauth_server(&state.services.db, logins).await;

    let recovered = state.services.db.recover_interrupted_jobs().await?;
    if recovered > 0 {
        println!("🔁 Requeued {} job(s) interrupted by the last shutdown", recovered);
    }


    let studio = studio::Studio::new(state);

    studio.start().await;
    
    Ok(())
}