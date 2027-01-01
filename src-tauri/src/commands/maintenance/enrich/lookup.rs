//! e621 MD5, IQDB, and post-ID lookup helpers with HTTP 429 exponential backoff.

use crate::commands::*;

const IQDB_BASE_DELAY_MS: u64 = 2600;
const MAX_429_RETRIES: u32 = 3;

#[derive(Debug)]
pub(super) enum LookupError {
    RateLimited { endpoint: &'static str, retry_after_secs: Option<u64> },
    Cancelled,
    Other(String),
}

impl LookupError {
    pub(super) fn to_message(&self) -> String {
        match self {
            LookupError::RateLimited { endpoint, .. } => {
                format!("{} rate limited (HTTP 429)", endpoint)
            }
            LookupError::Cancelled => "Cancelled by user.".to_string(),
            LookupError::Other(msg) => msg.clone(),
        }
    }
}

pub(crate) fn parse_retry_after_secs(header_val: Option<&str>) -> Option<u64> {
    let raw = header_val?.trim();
    raw.parse::<u64>().ok().map(|s| s.clamp(1, 300))
}

pub(crate) fn compute_backoff_secs(attempt: u32, retry_after_secs: Option<u64>) -> u64 {
    let base = match attempt {
        0 => 12,
        1 => 25,
        _ => 50,
    };
    retry_after_secs.unwrap_or(base).max(base).min(120)
}

/// Runs a lookup closure with visible, interruptible exponential backoff on HTTP 429 responses.
pub(super) fn call_with_429_backoff<T, F>(
    state: &Arc<MaintenanceState>,
    cancel_flag: &AtomicBool,
    label: &str,
    mut f: F,
) -> Result<T, LookupError>
where
    F: FnMut() -> Result<T, LookupError>,
{
    for attempt in 0..=MAX_429_RETRIES {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(LookupError::Cancelled);
        }
        match f() {
            Ok(v) => return Ok(v),
            Err(LookupError::RateLimited {
                endpoint,
                retry_after_secs,
            }) => {
                if attempt >= MAX_429_RETRIES {
                    return Err(LookupError::RateLimited {
                        endpoint,
                        retry_after_secs,
                    });
                }
                let wait_secs = compute_backoff_secs(attempt, retry_after_secs);
                for rem in (1..=wait_secs).rev() {
                    if let Ok(mut st) = state.fa_upgrade.lock() {
                        st.message = format!(
                            "Rate limited by {} (HTTP 429) — retrying in {}s ({}/{})...",
                            label,
                            rem,
                            attempt + 1,
                            MAX_429_RETRIES
                        );
                    }
                    if sleep_interruptible(std::time::Duration::from_secs(1), cancel_flag) {
                        return Err(LookupError::Cancelled);
                    }
                }
            }
            Err(other) => return Err(other),
        }
    }
    Err(LookupError::RateLimited {
        endpoint: "e621",
        retry_after_secs: None,
    })
}

pub(super) fn find_e621_by_md5_batch_raw(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    md5s: &[String],
) -> Result<Vec<serde_json::Value>, LookupError> {
    if md5s.is_empty() {
        return Ok(vec![]);
    }
    let resp = client
        .get("https://e621.net/posts.json")
        .basic_auth(username, Some(api_key))
        .header(
            "User-Agent",
            concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"),
        )
        .query(&[
            ("tags", format!("md5:{}", md5s.join(","))),
            ("limit", md5s.len().to_string()),
            ("mode", "extended".to_string()),
        ])
        .send()
        .map_err(|e| LookupError::Other(e.to_string()))?;

    if resp.status().as_u16() == 429 {
        let ra = parse_retry_after_secs(
            resp.headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()),
        );
        return Err(LookupError::RateLimited {
            endpoint: "e621 MD5",
            retry_after_secs: ra,
        });
    }
    if !resp.status().is_success() {
        return Err(LookupError::Other(format!(
            "e621 MD5 batch HTTP {}",
            resp.status()
        )));
    }

    let json: serde_json::Value = resp.json().map_err(|e| LookupError::Other(e.to_string()))?;
    Ok(crate::e621::normalized_posts(&json))
}

/// Look up an e621 post by MD5 hash. Returns the post JSON if found.
pub(in crate::commands::maintenance) fn find_e621_by_md5(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    md5: &str,
) -> Result<Option<serde_json::Value>, String> {
    let resp = client
        .get("https://e621.net/posts.json")
        .basic_auth(username, Some(api_key))
        .header(
            "User-Agent",
            concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"),
        )
        .query(&[
            ("tags", format!("md5:{}", md5)),
            ("limit", "1".to_string()),
            ("mode", "extended".to_string()),
        ])
        .send()
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("e621 MD5 lookup HTTP {}", resp.status()));
    }

    let json: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
    Ok(crate::e621::normalized_posts(&json).into_iter().next())
}

pub(super) fn find_e621_by_iqdb_raw(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    file_path: &std::path::Path,
    cancel_flag: Option<&AtomicBool>,
) -> Result<Option<serde_json::Value>, LookupError> {
    if !file_path.exists() {
        return Ok(None);
    }

    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    // IQDB only works with still images, not video/gif/swf
    if ["mp4", "webm", "gif", "mov", "swf"].contains(&ext.as_str()) {
        return Ok(None);
    }

    let file_bytes = fs::read(file_path).map_err(|e| LookupError::Other(e.to_string()))?;

    let mime_type = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    };

    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image.jpg")
        .to_string();

    let part = reqwest::blocking::multipart::Part::bytes(file_bytes)
        .file_name(file_name)
        .mime_str(mime_type)
        .map_err(|e| LookupError::Other(e.to_string()))?;

    let form = reqwest::blocking::multipart::Form::new().part("file", part);

    let resp = client
        .post("https://e621.net/iqdb_queries.json")
        .basic_auth(username, Some(api_key))
        .header(
            "User-Agent",
            concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"),
        )
        .multipart(form)
        .send()
        .map_err(|e| LookupError::Other(e.to_string()))?;

    let status_code = resp.status().as_u16();
    if status_code == 429 {
        let ra = parse_retry_after_secs(
            resp.headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()),
        );
        return Err(LookupError::RateLimited {
            endpoint: "e621 IQDB",
            retry_after_secs: ra,
        });
    }
    if !resp.status().is_success() {
        if status_code == 422 {
            return Ok(None);
        }
        return Err(LookupError::Other(format!("IQDB HTTP {}", resp.status())));
    }

    let json: serde_json::Value = resp.json().map_err(|e| LookupError::Other(e.to_string()))?;
    let matches = json.as_array().cloned().unwrap_or_default();

    for m in &matches {
        let score = m.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0);
        if score < 90.0 {
            continue;
        }

        if let Some(post) = m.get("post") {
            let post_id = post.get("id").and_then(|i| i.as_i64()).unwrap_or(0);
            if post_id == 0 {
                continue;
            }

            if let Some(cf) = cancel_flag {
                if sleep_interruptible(std::time::Duration::from_millis(1000), cf) {
                    return Err(LookupError::Cancelled);
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1000));
            }

            let full_post = find_e621_by_id_raw(client, username, api_key, post_id)?;
            if let Some(fp) = full_post {
                return Ok(Some(fp));
            }
        }
    }

    Ok(None)
}

/// Look up an e621 post by visual similarity using IQDB (used by orphan import).
pub(in crate::commands::maintenance) fn find_e621_by_iqdb(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    file_path: &std::path::Path,
    cancel_flag: Option<&AtomicBool>,
) -> Result<Option<serde_json::Value>, String> {
    if let Some(cf) = cancel_flag {
        if sleep_interruptible(std::time::Duration::from_millis(IQDB_BASE_DELAY_MS), cf) {
            return Ok(None);
        }
    } else {
        std::thread::sleep(std::time::Duration::from_millis(IQDB_BASE_DELAY_MS));
    }

    find_e621_by_iqdb_raw(client, username, api_key, file_path, cancel_flag)
        .map_err(|e| e.to_message())
}

fn find_e621_by_id_raw(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    post_id: i64,
) -> Result<Option<serde_json::Value>, LookupError> {
    let resp = client
        .get("https://e621.net/posts.json")
        .basic_auth(username, Some(api_key))
        .header(
            "User-Agent",
            concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"),
        )
        .query(&[
            ("tags", format!("id:{}", post_id)),
            ("limit", "1".to_string()),
            ("mode", "extended".to_string()),
        ])
        .send()
        .map_err(|e| LookupError::Other(e.to_string()))?;

    if resp.status().as_u16() == 429 {
        let ra = parse_retry_after_secs(
            resp.headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()),
        );
        return Err(LookupError::RateLimited {
            endpoint: "e621 API",
            retry_after_secs: ra,
        });
    }
    if !resp.status().is_success() {
        return Err(LookupError::Other(format!(
            "e621 post fetch HTTP {}",
            resp.status()
        )));
    }

    let json: serde_json::Value = resp.json().map_err(|e| LookupError::Other(e.to_string()))?;
    Ok(crate::e621::normalized_posts(&json).into_iter().next())
}

/// Fetch a single e621 post by ID. Returns the full post JSON.
pub(in crate::commands::maintenance) fn find_e621_by_id(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    post_id: i64,
) -> Result<Option<serde_json::Value>, String> {
    find_e621_by_id_raw(client, username, api_key, post_id).map_err(|e| e.to_message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_retry_after_and_computes_exponential_backoff() {
        assert_eq!(parse_retry_after_secs(Some("30")), Some(30));
        assert_eq!(parse_retry_after_secs(Some(" 0 ")), Some(1));
        assert_eq!(parse_retry_after_secs(Some("999")), Some(300));
        assert_eq!(parse_retry_after_secs(Some("not-a-number")), None);
        assert_eq!(parse_retry_after_secs(None), None);

        assert_eq!(compute_backoff_secs(0, None), 12);
        assert_eq!(compute_backoff_secs(1, None), 25);
        assert_eq!(compute_backoff_secs(2, None), 50);
        assert_eq!(compute_backoff_secs(0, Some(45)), 45);
        assert_eq!(compute_backoff_secs(0, Some(300)), 120);
    }
}
