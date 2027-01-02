
use std::sync::Arc;
use std::collections::HashMap;
use async_trait::async_trait;

use crate::AppState;
use crate::agent::*;
use crate::models::*;
use crate::entities::*;
use crate::helper;
use crate::uploader;


pub struct PublisherAgent;

#[async_trait]
impl Agent for PublisherAgent {
    async fn run(&self, state: &Arc<AppState>, job: &Job) -> Result<(), AgentError> {
        println!("📤 [Publisher] Publishing video...");
        let profile = job_profile(state, job).await?;
        
        let final_cut: FinalCut =
            serde_json::from_str(&job.payload)
            .map_err(|e| AgentError::Decode(e.to_string()))?;

        let mut configs = HashMap::new();
        configs.insert(uploader::Channel::Youtube, uploader::ChannelConfig::Youtube {
            category_id: profile.publish.youtube_category.clone(),
            tags: profile.publish.tags.clone(),
            description: profile.publish.description.clone(),
            made_for_kids: profile.publish.made_for_kids,
        });
        configs.insert(uploader::Channel::Tiktok, uploader::ChannelConfig::Tiktok {
            privacy_level: "PUBLIC_TO_EVERYONE".into(),
            disable_comment: true,
        });

        let results = state.services.uploaders
            .upload_all(
                &state.services.db,
                &job.production_id,
                &final_cut.video_path,
                &final_cut.title,
                configs
            )
            .await;

        let mut publish_errors = uploader::UploaderError::default();
        let mut success_count = 0;

        for (channel, res) in &results {
            match res {
                Ok(_) => success_count += 1,
                Err(e) => {
                    println!("Error when uploading {:?}: {}", channel, e);

                    match channel {
                        uploader::Channel::Youtube => publish_errors.youtube = Some(e.clone()),
                        uploader::Channel::Tiktok => publish_errors.tiktok = Some(e.clone()),
                    }
                }
            }
        }
        
        let report = uploader::DistributionReport {
            all_uploaded: success_count == results.len() && results.len() > 0,
            any_uploaded: success_count > 0,
            errors: publish_errors,
            output_dir: std::path::Path::new(&final_cut.video_path)
                .parent()
                .map(|p| p.to_string_lossy().to_string()),
        };
        
        if !report.any_uploaded {
            return Err(AgentError::Execute("Upload error....".to_string()));
        }

        let payload =
            serde_json::to_string(&report)
            .map_err(|e| AgentError::Encode(e.to_string()))?;

        state.services.db
            .handoff_job(job, AgentType::Cleaner, payload)
            .await
            .map_err(|e| AgentError::Handoff(e.to_string()))?;

        Ok(())
    }
}
/// Description and tags of a video: its own (from the Writer) merged with the
/// channel's (from the profile).
pub fn publish_metadata(_profile: &StudioProfile, _cut: &FinalCut) -> (String, Vec<String>) {
    (String::new(), vec![])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::profile::fixtures::kids_profile;

    fn cut(description: &str, hashtags: &[&str]) -> FinalCut {
        FinalCut {
            title: "t".into(),
            video_path: "v.mp4".into(),
            description: description.into(),
            hashtags: hashtags.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn publish_metadata_merges_profile_and_video() {
        let kids = kids_profile();
        let (description, tags) = publish_metadata(&kids, &cut("Learn <why> the sky is blue.", &["Science", "education"]));
        assert_eq!(
            description,
            format!("Learn why the sky is blue.\n\n{}\n\n#Science #education", kids.publish.description)
        );
        let mut expected = kids.publish.tags.clone();
        expected.push("Science".into());
        assert_eq!(tags, expected, "`education` is already a profile tag");

        let (description, tags) = publish_metadata(&kids, &cut("", &[]));
        assert_eq!(description, kids.publish.description);
        assert_eq!(tags, kids.publish.tags);

        let mut many = kids_profile();
        many.publish.tags = (0..100).map(|i| format!("tag{:016}", i)).collect();
        let (_, tags) = publish_metadata(&many, &cut("", &[]));
        assert!(!tags.is_empty() && tags.len() < 100);
        assert!(tags.iter().map(|t| t.chars().count() + 1).sum::<usize>() <= 450);

        let (description, _) = publish_metadata(&kids, &cut(&"é".repeat(6000), &[]));
        assert_eq!(description.chars().count(), 4900);
    }
}
