use std::sync::Arc;

use crate::db::DbManager;
use crate::uploader::*;
use crate::oauth;

pub struct YoutubeUploader;

impl YoutubeUploader {
    pub fn new() -> Self {
        Self { }
    }
}

#[async_trait::async_trait]
impl Uploader for YoutubeUploader {
    fn channel(&self) -> Channel {
        Channel::Youtube
    }
    
    async fn upload(
        &self,
        db: &Arc<DbManager>,
        video_path: &str,
        title: &str,
        config: ChannelConfig,
    ) -> Result<Option<String>, UploadError> {
        println!("Uploading Youtube");

        let ChannelConfig::Youtube { account, .. } = &config else {
            return Err(UploadError::Rejected("not a YouTube config".to_string()));
        };
        let oauth_token = oauth::get_youtube_token(&db, account)
            .await
            .map_err(|e| UploadError::Rejected(e.to_string()))?;

        let access_token = oauth_token
            .access_token
            .ok_or_else(|| UploadError::Rejected("Missing youtube access token".to_string()))?;

        self.upload_internal(
            video_path,
            title,
            &config,
            &access_token,
        )
        .await
    }
}

impl YoutubeUploader {
    async fn upload_internal(
        &self,
        video_path: &str,
        title: &str,
        config: &ChannelConfig,
        access_token: &str,
    ) -> Result<Option<String>, UploadError> {
        let metadata = match config {
            ChannelConfig::Youtube {
                account: _,
                category_id,
                description,
                tags,
                made_for_kids,
            } => serde_json::json!({
                "snippet": {
                    "title": youtube_title(title),
                    "description": description,
                    "tags": tags,
                    "categoryId": category_id,
                },
                "status": {
                    "privacyStatus": "public",
                    "madeForKids": made_for_kids,
                    "selfDeclaredMadeForKids": made_for_kids
                }
            }),
            _ => return Err(UploadError::Rejected("Youtube config incorrect".to_string())),
        };

        let video_bytes = tokio::fs::read(video_path)
            .await
            .map_err(|e| UploadError::Rejected(format!("read {}: {}", video_path, e)))?;
        if video_bytes.is_empty() {
            return Err(UploadError::Rejected(format!("{} is empty", video_path)));
        }

        let boundary = "foo_bar_baz";

        let mut full_body = Vec::new();

        full_body.extend(format!(
            "--{b}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n",
            b = boundary
        ).as_bytes());

        full_body.extend(metadata.to_string().as_bytes());
        full_body.extend(b"\r\n");

        full_body.extend(format!(
            "--{b}\r\nContent-Type: video/mp4\r\n\r\n",
            b = boundary
        ).as_bytes());

        full_body.extend(&video_bytes);

        full_body.extend(format!("\r\n--{b}--\r\n", b = boundary).as_bytes());

        let res = crate::helper::http_client()
            .post("https://www.googleapis.com/upload/youtube/v3/videos?uploadType=multipart&part=snippet,status")
            .timeout(YOUTUBE_UPLOAD_TIMEOUT)
            .bearer_auth(access_token)
            .header("Content-Type", format!("multipart/related; boundary={}", boundary))
            .body(full_body)
            .send()
            .await
            .map_err(|e| {
                let connect_failed = e.is_connect();
                let message = format!("YouTube upload failed: {}", e.without_url());
                // Not connected: nothing was sent. Anything else may have reached YouTube.
                if connect_failed { UploadError::Rejected(message) } else { UploadError::Uncertain(message) }
            })?;

        let status = res.status().as_u16();
        // The video is stored once the status is 2xx; an unreadable body only loses the id.
        let body = res.text().await.unwrap_or_default();

        let id = read_upload_answer(status, &body)?;
        if let Some(id) = &id {
            println!("Youtube Upload OK! https://youtube.com/shorts/{}", id);
        } else {
            println!("Youtube Upload OK!");
        }
        Ok(id)
    }
}

/// Whole-request limit for the video upload (large body, slow links).
const YOUTUBE_UPLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(900);

/// Classify YouTube's answer to the upload request.
fn read_upload_answer(status: u16, body: &str) -> Result<Option<String>, UploadError> {
    if (200..300).contains(&status) {
        let id = serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v["id"].as_str().map(str::to_string));
        Ok(id)
    } else {
        Err(UploadError::Rejected(format!("upload failed: {}, body: {}", status, body)))
    }
}

/// YouTube rejects titles over 100 characters or containing angle brackets.
fn youtube_title(title: &str) -> String {
    let clean: String = title.chars().filter(|c| *c != '<' && *c != '>').collect();
    let clean = clean.trim();
    if clean.is_empty() {
        "Untitled".to_string()
    } else {
        crate::helper::truncate_chars(clean, 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn youtube_answer_is_classified() {
        assert!(matches!(read_upload_answer(200, r#"{"id":"abc"}"#), Ok(Some(id)) if id == "abc"));
        assert!(matches!(read_upload_answer(200, "x"), Ok(None)));
        assert!(matches!(read_upload_answer(403, r#"{"error":"quota"}"#), Err(UploadError::Rejected(_))));
    }

    #[test]
    fn youtube_title_is_sanitized() {
        assert_eq!(youtube_title(" <Why> stars twinkle "), "Why stars twinkle");
        assert_eq!(youtube_title(&"é".repeat(150)).chars().count(), 100);
        assert_eq!(youtube_title("<>"), "Untitled");
    }
}
