use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use strum_macros::{Display, EnumString};

use crate::db::{DbManager, UploadClaim};


#[derive(Debug, Clone, Display, EnumString, Serialize, Deserialize, Eq, PartialEq, Hash)]
#[strum(serialize_all = "lowercase")]
#[serde(rename_all = "lowercase")]

pub enum Channel {
    Youtube,
    Tiktok,
}

#[derive(Debug, Default, Serialize, Deserialize, Clone)]
pub struct UploaderError {
    pub youtube: Option<String>,
    pub tiktok: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DistributionReport {
    pub all_uploaded: bool,
    pub any_uploaded: bool,
    pub errors: UploaderError,
    /// The production's output folder, for the Cleaner.
    #[serde(default)]
    pub output_dir: Option<String>,
}

#[derive(Clone)]
pub enum ChannelConfig {
    Youtube {
        /// `oauth_tokens.provider` of the login to upload with.
        account: String,
        category_id: String,
        description: String,
        tags: Vec<String>,
        /// COPPA "made for kids" flag, from the production's profile.
        made_for_kids: bool,
    },
    Tiktok {
        privacy_level: String,
        disable_comment: bool,
    },
    Facebook {
        is_scheduled: bool,
    },
}

#[derive(Debug)]
pub enum UploadError {
    /// The channel certainly did not store the video (nothing sent, or an HTTP error answer). Safe to retry.
    Rejected(String),
    /// The video may have been stored (timeout or connection lost after sending). Never retried automatically.
    Uncertain(String),
}

#[async_trait]
pub trait Uploader: Send + Sync {
    fn channel(&self) -> Channel;

    /// Ok = published, with the channel's id for the video if it returned one.
    async fn upload(
        &self,
        db: &Arc<DbManager>,
        video_path: &str,
        title: &str,
        config: ChannelConfig
    ) -> Result<Option<String>, UploadError>;
}
pub struct UploaderManager {
    inner: Arc<Mutex<HashMap<Channel, Arc<dyn Uploader>>>>,
}

impl UploaderManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn register(&self, uploader: Arc<dyn Uploader>) {
        let mut map = self.inner.lock().await;
        map.insert(uploader.channel(), uploader);
    }

    /// Upload to every registered channel in `configs`, at most once per
    /// production and channel (see the `uploads` table).
    pub async fn upload_all(
        &self,
        db: &Arc<DbManager>,
        production_id: &str,
        path: &str,
        title: &str,
        configs: HashMap<Channel, ChannelConfig>
    ) -> Vec<(Channel, Result<(), String>)> {
        let map = self.inner.lock().await;
        let mut tasks = Vec::new();

        for (channel, config) in configs {
            if let Some(uploader) = map.get(&channel) {
                let up = uploader.clone();
                let db = db.clone();
                let id = production_id.to_string();
                let p = path.to_string();
                let t = title.to_string();

                tasks.push(tokio::spawn(async move {
                    let result = upload_once(up.as_ref(), &db, &id, &p, &t, config).await;
                    (channel, result)
                }));
            }
        }

        futures::future::join_all(tasks)
            .await
            .into_iter()
            .filter_map(Result::ok) // a panicked task has no result to report
            .collect()
    }
}

/// One channel: claim the upload, call the channel, record the outcome.
async fn upload_once(
    uploader: &dyn Uploader,
    db: &Arc<DbManager>,
    production_id: &str,
    path: &str,
    title: &str,
    config: ChannelConfig,
) -> Result<(), String> {
    let channel = uploader.channel().to_string();

    match db.begin_upload(production_id, &channel).await {
        Err(e) => Err(format!("{}: upload ledger error: {}", channel, e)),
        Ok(UploadClaim::Uploaded(_)) => {
            println!("📤 [Publisher] {}: already published", channel);
            Ok(())
        }
        Ok(UploadClaim::Unknown) => Err(format!(
            "{}: an earlier upload of production {} may have been published; check the channel, then delete its row in uploads to upload again",
            channel, production_id
        )),
        Ok(UploadClaim::Fresh) => match uploader.upload(db, path, title, config).await {
            Ok(external_id) => {
                db.finish_upload(production_id, &channel, external_id.as_deref())
                    .await
                    .map_err(|e| format!("{}: published but the ledger was not updated: {}", channel, e))?;
                println!("📤 [Publisher] {}: published {}", channel, external_id.as_deref().unwrap_or("(no id)"));
                Ok(())
            }
            Err(UploadError::Rejected(e)) => {
                if let Err(db_error) = db.abandon_upload(production_id, &channel).await {
                    // The row stays `started`: a retry will not upload again.
                    eprintln!("🔴 [Publisher] {}: cannot clear the ledger row: {}", channel, db_error);
                }
                Err(e)
            }
            Err(UploadError::Uncertain(e)) => {
                if let Err(db_error) = db.mark_upload_unknown(production_id, &channel, &e).await {
                    eprintln!("🔴 [Publisher] {}: cannot note the error in the ledger: {}", channel, db_error);
                }
                Err(format!(
                    "{}: upload outcome unknown ({}); the video may have been published, so it is not retried automatically",
                    channel, e
                ))
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::TestDb;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Fake channel: answers from `script`, then with `Ok(Some("v1"))`.
    struct Fake {
        calls: AtomicU32,
        script: std::sync::Mutex<VecDeque<Result<Option<String>, UploadError>>>,
        delay_ms: u64,
    }

    impl Fake {
        fn new(script: Vec<Result<Option<String>, UploadError>>, delay_ms: u64) -> Arc<Self> {
            Arc::new(Self { calls: AtomicU32::new(0), script: std::sync::Mutex::new(script.into()), delay_ms })
        }
        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl Uploader for Fake {
        fn channel(&self) -> Channel { Channel::Youtube }
        async fn upload(&self, _: &Arc<DbManager>, _: &str, _: &str, _: ChannelConfig) -> Result<Option<String>, UploadError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.delay_ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(self.delay_ms)).await;
            }
            self.script.lock().unwrap().pop_front().unwrap_or_else(|| Ok(Some("v1".to_string())))
        }
    }

    fn configs() -> HashMap<Channel, ChannelConfig> {
        let mut map = HashMap::new();
        map.insert(Channel::Youtube, ChannelConfig::Youtube {
            account: "youtube".into(), category_id: "27".into(), description: String::new(), tags: vec![], made_for_kids: true,
        });
        map
    }

    async fn manager(fake: &Arc<Fake>) -> UploaderManager {
        let manager = UploaderManager::new();
        manager.register(fake.clone()).await;
        manager
    }

    async fn upload_row(db: &DbManager, production: &str) -> Option<(String, Option<String>)> {
        sqlx::query_as("SELECT status, external_id FROM uploads WHERE production_id = $1 AND channel = 'youtube'")
            .bind(production)
            .fetch_optional(&db.pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_published_video_is_not_uploaded_again() {
        let test = TestDb::new().await;
        let db = Arc::new(test.db.clone());
        let fake = Fake::new(vec![Ok(Some("v1".into()))], 0);
        let manager = manager(&fake).await;

        for _ in 0..2 {
            let results = manager.upload_all(&db, "p1", "v.mp4", "T", configs()).await;
            assert_eq!(results.len(), 1);
            assert!(results[0].1.is_ok(), "{:?}", results[0].1);
        }

        assert_eq!(fake.calls(), 1);
        assert_eq!(upload_row(&db, "p1").await, Some(("uploaded".to_string(), Some("v1".to_string()))));
        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_rejected_upload_can_be_retried() {
        let test = TestDb::new().await;
        let db = Arc::new(test.db.clone());
        let fake = Fake::new(vec![Err(UploadError::Rejected("HTTP 403".into())), Ok(Some("v2".into()))], 0);
        let manager = manager(&fake).await;

        let first = manager.upload_all(&db, "p1", "v.mp4", "T", configs()).await;
        assert!(first[0].1.is_err());
        assert_eq!(upload_row(&db, "p1").await, None);

        let second = manager.upload_all(&db, "p1", "v.mp4", "T", configs()).await;
        assert!(second[0].1.is_ok());
        assert_eq!(fake.calls(), 2);
        test.drop_schema().await;
    }

    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_uncertain_upload_is_never_repeated() {
        let test = TestDb::new().await;
        let db = Arc::new(test.db.clone());
        let fake = Fake::new(vec![Err(UploadError::Uncertain("timed out".into()))], 0);
        let manager = manager(&fake).await;

        let first = manager.upload_all(&db, "p1", "v.mp4", "T", configs()).await;
        assert!(first[0].1.is_err());
        let second = manager.upload_all(&db, "p1", "v.mp4", "T", configs()).await;
        let message = second[0].1.clone().unwrap_err();
        assert!(message.contains("may have been published"), "{message}");

        assert_eq!(fake.calls(), 1);
        test.drop_schema().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn postgres_concurrent_publishers_upload_once() {
        let test = TestDb::new().await;
        let db = Arc::new(test.db.clone());
        let fake = Fake::new(vec![], 20);
        let manager = Arc::new(manager(&fake).await);

        let tasks: Vec<_> = (0..10)
            .map(|_| {
                let (manager, db) = (manager.clone(), db.clone());
                tokio::spawn(async move { manager.upload_all(&db, "p1", "v.mp4", "T", configs()).await })
            })
            .collect();
        for task in tasks {
            task.await.unwrap();
        }

        assert_eq!(fake.calls(), 1);
        test.drop_schema().await;
    }
}
