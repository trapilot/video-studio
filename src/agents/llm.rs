//! The one Gemini call shared by the Planner and the Writer.

use std::sync::Arc;

use crate::AppState;
use crate::provider;

/// Ask Gemini for a JSON answer (JSON mode, default token limit).
pub async fn generate_json(
    state: &Arc<AppState>,
    system: &str,
    prompt: &str,
    temperature: Option<f32>,
) -> Result<String, String> {
    let provider = &provider::Provider::Gemini;
    let guard = state
        .services
        .providers
        .acquire(provider)
        .await
        .ok_or_else(|| "gemini unavailable: no usable GEMINI_KEY (or all keys are blocked)".to_string())?;

    let req = provider::ProviderRequest::Script(provider::ScriptRequest {
        system: system.to_string(),
        prompt: prompt.to_string(),
        json_mode: true,
        temperature,
        max_tokens: None,
    });

    guard
        .call(req)
        .await
        .map_err(|e| e.to_string())?
        .into_text()
        .map_err(|e| e.to_string())
}
