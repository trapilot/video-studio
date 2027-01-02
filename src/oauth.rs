use std::{collections::HashMap, sync::Arc};
use serde::{Deserialize, Serialize};
use warp::Filter;

use crate::db::DbManager;
use crate::models::*;


/// True once the YouTube login `account` (an `oauth_tokens.provider`) has
/// completed (a refresh token is stored). A row alone is not enough: it is saved before the user authorizes,
/// so an interrupted first run must start the OAuth flow again.
pub async fn has_auth_token(db: &Arc<DbManager>, account: &str) -> bool {
    matches!(
        db.get_oauth_token(account).await,
        Ok(Some(token)) if is_authorized(&token)
    )
}

/// If the refresh token variable of `account` (`refresh_token_var`) is set and
/// no authorized token is stored yet, store it so the browser login is skipped
/// (useful on headless machines). The access token is fetched with it on the
/// first upload.
pub async fn seed_from_env(db: &Arc<DbManager>, account: &str) -> Result<bool, String> {
    let var = refresh_token_var(account);
    let refresh_token = std::env::var(&var).unwrap_or_default();
    if refresh_token.trim().is_empty() || has_auth_token(db, account).await {
        return Ok(false);
    }

    let client_id = std::env::var("YOUTUBE_CLIENT_ID").unwrap_or_default();
    let client_secret = std::env::var("YOUTUBE_CLIENT_SECRET").unwrap_or_default();
    if client_id.trim().is_empty() || client_secret.trim().is_empty() {
        return Err(format!("{} needs YOUTUBE_CLIENT_ID and YOUTUBE_CLIENT_SECRET", var));
    }

    db.save_oauth_token(&OAuthToken {
        provider: account.to_string(),
        client_id,
        client_secret,
        access_token: None,
        refresh_token: Some(refresh_token.trim().to_string()),
        auth_code: None,
        expires_at: None,
        updated_at: chrono::Utc::now().timestamp(),
    })
    .await
    .map_err(|e| format!("Store YouTube token error: {}", e))?;

    Ok(true)
}

/// Environment variable that holds the refresh token of a YouTube account.
///
/// `youtube` reads `YOUTUBE_REFRESH_TOKEN`; `youtube_<suffix>` reads
/// `YOUTUBE_REFRESH_TOKEN_<SUFFIX>`.
pub fn refresh_token_var(account: &str) -> String {
    match account.strip_prefix("youtube_") {
        Some(suffix) => format!("YOUTUBE_REFRESH_TOKEN_{}", suffix.to_uppercase()),
        None => "YOUTUBE_REFRESH_TOKEN".to_string(),
    }
}

/// A YouTube login to complete at startup, and the profiles that publish with it.
#[derive(Debug, Clone)]
pub struct YoutubeLogin {
    pub account: String,
    pub profiles: Vec<String>,
}

/// Where Google sends the browser after the login.
const REDIRECT_URI: &str = "http://localhost:8080/auth/callback";

/// `YOUTUBE_CLIENT_ID` and `YOUTUBE_CLIENT_SECRET`, trimmed.
fn client_credentials() -> Result<(String, String), String> {
    check_client_credentials(
        &std::env::var("YOUTUBE_CLIENT_ID").unwrap_or_default(),
        &std::env::var("YOUTUBE_CLIENT_SECRET").unwrap_or_default(),
    )
}

fn check_client_credentials(id: &str, secret: &str) -> Result<(String, String), String> {
    let (id, secret) = (id.trim(), secret.trim());
    if id.is_empty() || secret.is_empty() {
        return Err("set YOUTUBE_CLIENT_ID and YOUTUBE_CLIENT_SECRET, or YOUTUBE_REFRESH_TOKEN".to_string());
    }
    Ok((id.to_string(), secret.to_string()))
}

/// The Google consent URL, with every parameter encoded.
pub fn authorize_url(client_id: &str, state: &str) -> String {
    reqwest::Url::parse_with_params(
        "https://accounts.google.com/o/oauth2/v2/auth",
        &[
            ("client_id", client_id),
            ("redirect_uri", REDIRECT_URI),
            ("response_type", "code"),
            ("scope", "https://www.googleapis.com/auth/youtube.upload"),
            ("access_type", "offline"),
            ("prompt", "select_account consent"),
            ("state", state),
        ],
    )
    .map(|url| url.to_string())
    .unwrap_or_default()
}

/// True if the callback carries the `state` we issued.
fn state_matches(params: &HashMap<String, String>, expected: &str) -> bool {
    params.get("state").is_some_and(|s| s == expected)
}

fn is_authorized(token: &OAuthToken) -> bool {
    token.refresh_token.as_deref().is_some_and(|t| !t.trim().is_empty())
}

/// Log the YouTube accounts in, one after the other: the callback port is
/// shared, so each login owns it until it succeeds.
pub async fn start_oauth_server(db: &Arc<DbManager>, logins: Vec<YoutubeLogin>) {
    if logins.is_empty() {
        return;
    }
    let (client_id, client_secret) = match client_credentials() {
        Ok(credentials) => credentials,
        Err(e) => {
            eprintln!("🔴 YouTube: {}", e);
            return;
        }
    };

    let dbc = db.clone();

    tokio::spawn(async move {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], 8080));

        for login in logins {
            // Proves the callback comes from the login we started.
            let state = uuid::Uuid::new_v4().simple().to_string();

            println!(
                "Authorize YouTube account '{}' for profile(s) {}. In the Google screen, choose the channel these videos belong to:",
                login.account,
                login.profiles.join(", ")
            );
            if let Err(e) = init_youtube_oauth(&dbc, &login.account, &client_id, &client_secret, &state).await {
                eprintln!("OAuth init failed: {}", e);
                continue;
            }

            if let Err(e) = serve_callback(dbc.clone(), login.account.clone(), state, addr).await {
                eprintln!("🔴 YouTube: {}", e);
                return;
            }
        }
    });
}

/// Listen for Google's redirect on `addr` until the login succeeds.
async fn serve_callback(
    db: Arc<DbManager>,
    account: String,
    state: String,
    addr: std::net::SocketAddr,
) -> Result<(), String> {
    let done = Arc::new(tokio::sync::Notify::new());

    let callback = warp::path!("auth" / "callback")
        .and(warp::query::<HashMap<String, String>>())
        .and(warp::any().map(move || db.clone()))
        .and(warp::any().map(move || account.clone()))
        .and(warp::any().map(move || state.clone()))
        .and({
            let done = done.clone();
            warp::any().map(move || done.clone())
        })
        .and_then(handle_callback);

    let stopped = done.clone();
    let (bound, server) = warp::serve(callback)
        .try_bind_with_graceful_shutdown(addr, async move { stopped.notified().await })
        .map_err(|e| format!("cannot listen on {}: {}", addr, e))?;

    println!("OAuth callback listening on {}", bound);
    server.await;
    println!("🔑 YouTube: authorized, callback server stopped");
    Ok(())
}

async fn handle_callback(
    params: HashMap<String, String>,
    db: Arc<DbManager>,
    account: String,
    expected_state: String,
    done: Arc<tokio::sync::Notify>,
) -> Result<impl warp::Reply, warp::Rejection> {
    if !state_matches(&params, &expected_state) {
        eprintln!("🔴 YouTube: callback with a wrong state ignored");
        return Ok("Authorization failed: invalid state. Restart the studio to try again.");
    }

    let Some(code) = params.get("code") else {
        eprintln!("🔴 YouTube: authorization was not granted");
        return Ok("Authorization was not granted. Restart the studio to try again.");
    };

    let result = match pending_login(&db, &account, code).await {
        Ok(token) => exchange_youtube_auth_code(&db, token).await,
        Err(e) => Err(e),
    };

    match result {
        Ok(_) => {
            println!("🔑 YouTube: account '{}' authorized", account);
            // Login done: stop the callback server.
            done.notify_one();
            Ok("Authorization successful. You can close this tab.")
        }
        Err(e) => {
            eprintln!("🔴 YouTube: {}", e);
            Ok("Authorization failed. See the studio log, then restart the studio to try again.")
        }
    }
}

/// The row saved when the login started, with the code Google sent back.
/// Reads the row directly: `get_youtube_token` rejects it because it has no
/// refresh token yet.
async fn pending_login(db: &Arc<DbManager>, account: &str, code: &str) -> Result<OAuthToken, String> {
    let mut token = db
        .get_oauth_token(account)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("YouTube login '{}' not found", account))?;

    token.auth_code = Some(code.to_string());
    Ok(token)
}

async fn init_youtube_oauth(
    db: &Arc<DbManager>,
    account: &str,
    client_id: &str,
    client_secret: &str,
    state: &str,
) -> Result<(), String> {
    let auth_token = db.save_oauth_token(&OAuthToken {
        provider: account.to_string(),
        client_id: client_id.to_string(),
        client_secret: client_secret.to_string(),
        access_token: None,
        refresh_token: None,
        auth_code: None,
        expires_at: None,
        updated_at: chrono::Utc::now().timestamp(),
    })
    .await
    .map_err(|e| format!("Store YouTube token error: {}", e))?;

    match auth_token {
        Some(token) => {
            if token.auth_code.is_none() {
                let url = authorize_url(client_id, state);

                println!("{}", url);

                let _ = webbrowser::open(&url);
            }
        }
        None => {
            println!("YouTube does not created");
        }
    }

    Ok(())
}

/// Limit for the two token requests to Google.
const TOKEN_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

async fn exchange_youtube_auth_code(
    db: &Arc<DbManager>,
    oauth_token: OAuthToken,
) -> Result<OAuthToken, String> {
    let auth_code = oauth_token
        .auth_code
        .as_ref()
        .ok_or_else(|| "Missing auth_code".to_string())?;


    let response = crate::helper::http_client()
        .post("https://oauth2.googleapis.com/token")
        .timeout(TOKEN_REQUEST_TIMEOUT)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .form(&[
            ("client_id", oauth_token.client_id.as_str()),
            ("client_secret", oauth_token.client_secret.as_str()),
            ("code", auth_code.as_str()),
            ("grant_type", "authorization_code"),
            ("redirect_uri", REDIRECT_URI),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;

    let status = response.status();

    let body = response
        .text()
        .await
        .map_err(|e| e.to_string())?;

    if !status.is_success() {
        return Err(format!(
            "Exchange auth code failed: {}, body: {}",
            status,
            body
        ));
    }

    let json: serde_json::Value =
        serde_json::from_str(&body)
            .map_err(|e| e.to_string())?;


    let access_token = json["access_token"]
        .as_str()
        .ok_or("Missing access_token")?
        .to_string();


    let refresh_token = json["refresh_token"]
        .as_str()
        .ok_or("Missing refresh_token")?
        .to_string();


    let expires_in = json["expires_in"]
        .as_i64()
        .unwrap_or(3600);


    let now = chrono::Utc::now().timestamp();

    let new_token = OAuthToken {
        provider: oauth_token.provider,
        client_id: oauth_token.client_id,
        client_secret: oauth_token.client_secret,
        access_token: Some(access_token),
        refresh_token: Some(refresh_token),
        auth_code: None,
        expires_at: Some(now + expires_in),
        updated_at: now,
    };


    let saved = db
        .save_oauth_token(&new_token)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Store YouTube token error: no row returned".to_string())?;

    Ok(saved)
}

pub async fn get_youtube_token(
    db: &Arc<DbManager>,
    account: &str,
) -> Result<OAuthToken, String> {
    let token = db
        .get_oauth_token(account)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("YouTube login '{}' not found", account))?;

    if !is_authorized(&token) {
        return Err(format!("YouTube account '{}' is not authorized yet: restart the studio and complete the browser login", account));
    }

    // Refresh when expired, about to expire, or when no access token is stored.
    if token.access_token.is_none() || token.expires_at.is_none() {
        return refresh_youtube_token(db, token).await;
    }

    if let Some(expires) = token.expires_at {
        let now = chrono::Utc::now().timestamp();

        if expires <= now + 300 {
            return refresh_youtube_token(
                db,
                token,
            )
            .await;
        }

    }

    Ok(token)
}

pub async fn refresh_youtube_token(
    db: &Arc<DbManager>,
    oauth_token: OAuthToken,
) -> Result<OAuthToken, String> {
    let refresh_token = oauth_token
        .refresh_token
        .as_ref()
        .ok_or_else(|| "Missing refresh_token".to_string())?;

    let response = crate::helper::http_client()
        .post("https://oauth2.googleapis.com/token")
        .timeout(TOKEN_REQUEST_TIMEOUT)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .form(&[
            ("client_id", oauth_token.client_id.as_str()),
            ("client_secret",  oauth_token.client_secret.as_str()),
            ("refresh_token", refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;

    let status = response.status();

    let body = response
        .text()
        .await
        .map_err(|e| e.to_string())?;

    if !status.is_success() {
        return Err(format!(
            "Refresh token failed: {}, body: {}",
            status,
            body
        ));
    }
    
    let json: serde_json::Value =
        serde_json::from_str(&body)
            .map_err(|e| e.to_string())?;


    let access_token = json["access_token"]
        .as_str()
        .ok_or("Missing access_token")?
        .to_string();

    let expires_in = json["expires_in"]
        .as_i64()
        .unwrap_or(3600);

    // Google usually doesn't issue new refresh tokens, so keep your old refresh tokens.
    let new_refresh_token = json["refresh_token"]
        .as_str()
        .unwrap_or(refresh_token);

    let now = chrono::Utc::now().timestamp();

    let new_token = OAuthToken {
        provider: oauth_token.provider,
        client_id: oauth_token.client_id,
        client_secret: oauth_token.client_secret,
        access_token: Some(access_token),
        refresh_token: Some(new_refresh_token.to_string()),
        auth_code: oauth_token.auth_code,
        expires_at: Some(now + expires_in),
        updated_at: now,
    };

    let saved = db
        .save_oauth_token(&new_token)
        .await
        .map_err(|e| format!(
            "Store YouTube token error: {}",
            e
        ))?
        .ok_or_else(|| "Store YouTube token error: no row returned".to_string())?;

    Ok(saved)
    
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::TestDb;

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_half_finished_login_is_not_authorized() {
        let test = TestDb::new().await;
        let db = Arc::new(test.db.clone());
        let token = |refresh: Option<&str>| OAuthToken {
            provider: "youtube".into(),
            client_id: "id".into(),
            client_secret: "secret".into(),
            access_token: None,
            refresh_token: refresh.map(String::from),
            auth_code: None,
            expires_at: None,
            updated_at: 0,
        };

        assert!(!has_auth_token(&db, "youtube").await, "no row");

        // What the first run saves before the browser login completes.
        db.save_oauth_token(&token(None)).await.unwrap();
        assert!(!has_auth_token(&db, "youtube").await, "row without refresh token");
        assert!(get_youtube_token(&db, "youtube").await.unwrap_err().contains("not authorized"));

        // The browser callback can still load that row to exchange the code.
        let pending = pending_login(&db, "youtube", "code").await.unwrap();
        assert_eq!(pending.auth_code.as_deref(), Some("code"));
        assert_eq!(pending.client_id, "id");

        db.save_oauth_token(&token(Some("refresh"))).await.unwrap();
        assert!(has_auth_token(&db, "youtube").await);

        // An env refresh token never overwrites a completed login.
        std::env::set_var("YOUTUBE_REFRESH_TOKEN", "from-env");
        assert!(!seed_from_env(&db, "youtube").await.unwrap());
        std::env::remove_var("YOUTUBE_REFRESH_TOKEN");

        test.drop_schema().await;
    }

    #[test]
    fn refresh_token_var_per_account() {
        assert_eq!(refresh_token_var("youtube"), "YOUTUBE_REFRESH_TOKEN");
        assert_eq!(refresh_token_var("youtube_mystery"), "YOUTUBE_REFRESH_TOKEN_MYSTERY");
        assert_eq!(refresh_token_var("youtube_kids_2"), "YOUTUBE_REFRESH_TOKEN_KIDS_2");
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_youtube_accounts_are_separate() {
        let test = TestDb::new().await;
        let db = Arc::new(test.db.clone());

        db.save_oauth_token(&OAuthToken {
            provider: "youtube_mystery".into(),
            client_id: "id".into(),
            client_secret: "secret".into(),
            access_token: None,
            refresh_token: Some("refresh".into()),
            auth_code: None,
            expires_at: None,
            updated_at: 0,
        }).await.unwrap();
        assert!(has_auth_token(&db, "youtube_mystery").await);
        assert!(!has_auth_token(&db, "youtube").await, "one login never authorizes another account");
        assert!(get_youtube_token(&db, "youtube").await.is_err());

        // Each account reads its own refresh token variable.
        std::env::set_var("YOUTUBE_CLIENT_ID", "id");
        std::env::set_var("YOUTUBE_CLIENT_SECRET", "secret");
        std::env::set_var("YOUTUBE_REFRESH_TOKEN_KIDS", "kids-token");
        std::env::set_var("YOUTUBE_REFRESH_TOKEN", "base-token-of-another-account");
        assert!(seed_from_env(&db, "youtube_kids").await.unwrap());
        let stored = db.get_oauth_token("youtube_kids").await.unwrap().unwrap();
        assert_eq!(stored.refresh_token.as_deref(), Some("kids-token"));
        assert!(db.get_oauth_token("youtube").await.unwrap().is_none());
        std::env::remove_var("YOUTUBE_REFRESH_TOKEN_KIDS");
        std::env::remove_var("YOUTUBE_REFRESH_TOKEN");

        test.drop_schema().await;
    }

    #[test]
    fn authorize_url_encodes_every_parameter() {
        let url = reqwest::Url::parse(&authorize_url("id &x", "s1")).unwrap();
        let params: HashMap<String, String> = url.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        assert_eq!(params["client_id"], "id &x");
        assert_eq!(params["state"], "s1");
        assert_eq!(params["redirect_uri"], REDIRECT_URI);
        assert_eq!(params["scope"], "https://www.googleapis.com/auth/youtube.upload");
        assert_eq!(params["access_type"], "offline");
        assert_eq!(params["response_type"], "code");
        // Google must show the account picker, so each login can choose a different channel.
        assert_eq!(params["prompt"], "select_account consent");
    }

    #[test]
    fn callback_requires_matching_state() {
        let with = |state: Option<&str>| {
            let mut params = HashMap::new();
            if let Some(state) = state {
                params.insert("state".to_string(), state.to_string());
            }
            params
        };
        assert!(state_matches(&with(Some("s1")), "s1"));
        assert!(!state_matches(&with(Some("s2")), "s1"));
        assert!(!state_matches(&with(None), "s1"));
    }

    #[test]
    fn oauth_needs_client_credentials() {
        assert!(check_client_credentials("", "x").is_err());
        assert!(check_client_credentials("x", "  ").is_err());
        assert_eq!(check_client_credentials(" id ", " s ").unwrap(), ("id".to_string(), "s".to_string()));
    }

    #[tokio::test]
    async fn callback_server_bind_error_is_returned() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = taken.local_addr().unwrap();

        // A pool that never connects: the server must fail before using it.
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://nobody@127.0.0.1:1/none")
            .unwrap();
        let db = Arc::new(DbManager { pool });

        let error = serve_callback(db, "youtube".to_string(), "s1".to_string(), addr).await.unwrap_err();
        assert!(error.contains("cannot listen"), "{error}");
    }
}
