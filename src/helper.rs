//! Small shared helpers: atomic file writes, media sniffing, text limits.

use std::sync::OnceLock;
use std::time::Duration;

pub const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Whole-request limit for provider calls (LLM, image, speech).
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(180);

/// Shared client with timeouts, reused by every HTTP call.
pub fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| build_http_client(HTTP_TIMEOUT))
}

/// Client builder used by `http_client`, exposed for tests.
pub fn build_http_client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .timeout(timeout)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// The JSON object inside an LLM answer: drops a Markdown code fence and any
/// prose around the outermost `{ ... }`. Returns the trimmed text when there is none.
pub fn extract_json(text: &str) -> &str {
    let mut text = text.trim();

    if text.starts_with("```") {
        // Drop the opening fence line (``` or ```json) and the closing fence.
        text = text.split_once('\n').map(|(_, rest)| rest).unwrap_or("");
        text = text.trim_end();
        text = text.strip_suffix("```").unwrap_or(text).trim();
    }

    if !text.starts_with('{') {
        if let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) {
            if start < end {
                return &text[start..=end];
            }
        }
    }
    text
}

/// Write a file atomically: write to `<path>.part`, then rename. A crash mid-write
/// never leaves a truncated file that later runs would skip as "already exists".
pub async fn write_atomic(path: &str, bytes: &[u8]) -> Result<(), String> {
    let tmp = part_path(path);
    tokio::fs::write(&tmp, bytes).await.map_err(|e| format!("write {}: {}", tmp, e))?;
    tokio::fs::rename(&tmp, path).await.map_err(|e| format!("rename {}: {}", path, e))
}

/// Temporary path used while `path` is being produced.
pub fn part_path(path: &str) -> String {
    format!("{}.part", path)
}

/// Move a finished `<path>.part` into place.
pub async fn commit_part(path: &str) -> Result<(), String> {
    tokio::fs::rename(part_path(path), path)
        .await
        .map_err(|e| format!("rename {}: {}", path, e))
}

/// True for PNG, JPEG or WebP data. Providers sometimes answer 200 with an
/// HTML or JSON error body; this keeps those from being saved as images.
pub fn is_image(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G'])
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || (bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP")
}

/// Short, printable preview of a response body for error messages.
pub fn preview(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_string()
}

/// Cut `s` to at most `max` characters (not bytes), so multi-byte text never splits.
pub fn truncate_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_image_rejects_short_and_error_bodies() {
        assert!(!is_image(&[]));
        assert!(!is_image(b"RIFF"));
        assert!(!is_image(br#"{"errors":[{"code":10000}]}"#));
        assert!(is_image(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A]));
        assert!(is_image(&[0xFF, 0xD8, 0xFF, 0xE0]));
    }

    #[tokio::test]
    async fn http_client_times_out_on_silent_server() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        // Accept connections and never answer.
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });

        let client = build_http_client(Duration::from_millis(200));
        let started = std::time::Instant::now();
        let outcome = tokio::time::timeout(
            Duration::from_secs(2),
            client.get(format!("http://{}/", addr)).send(),
        )
        .await;

        let result = outcome.expect("request must not hang");
        assert!(result.unwrap_err().is_timeout());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn extract_json_strips_fences_and_prose() {
        assert_eq!(extract_json("  {\"a\":1} "), "{\"a\":1}");
        assert_eq!(extract_json("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(extract_json("Here you go: {\"a\":{\"b\":2}} Enjoy!"), "{\"a\":{\"b\":2}}");
        assert_eq!(extract_json("nope"), "nope");
    }

    #[test]
    fn truncate_chars_respects_multibyte() {
        assert_eq!(truncate_chars("Diễm Sương", 4), "Diễm");
    }
}
