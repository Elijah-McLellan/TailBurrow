//! Local remote-media caching proxy for Discover and remote comic pages.

use crate::commands::*;

static MEDIA_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
});
static MEDIA_DOWNLOAD_LIMIT: LazyLock<tokio::sync::Semaphore> = LazyLock::new(|| tokio::sync::Semaphore::new(16));
pub(in crate::commands) static MEDIA_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[tauri::command]
pub async fn proxy_remote_media(app: AppHandle, url: String) -> Result<String, String> {
    let root = get_root(&app)?;
    let cache_dir = root.join(".cache").join("remote_media");
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

    let url_hash = format!("{:x}", md5::compute(url.as_bytes()));
    let ext = url.rsplit('.')
        .next()
        .filter(|&e| e.len() <= 5 && e.chars().all(|c| c.is_alphanumeric()))
        .unwrap_or("bin");
    let cached_path = cache_dir.join(format!("{}.{}", url_hash, ext));

    let _permit = MEDIA_DOWNLOAD_LIMIT.acquire().await.map_err(|e| e.to_string())?;

    if cached_path.exists() {
        let mut valid = false;
        if let Ok(meta) = fs::metadata(&cached_path) {
            if meta.len() > 0 {
                valid = true;
                if let Ok(mut file) = fs::File::open(&cached_path) {
                    let mut head = [0u8; 64];
                    if let Ok(count) = file.read(&mut head) {
                        let first = head[..count].iter().find(|b| !b.is_ascii_whitespace());
                        if matches!(first, Some(b'<')) {
                            valid = false;
                        }
                    }
                }
            }
        }
        if valid {
            return Ok(cached_path.to_string_lossy().to_string());
        }
        let _ = fs::remove_file(&cached_path);
    }

    let mut last_error = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(tokio::time::Duration::from_millis(300 * attempt as u64)).await;
        }
        let resp = match MEDIA_CLIENT
            .get(&url)
            .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (media proxy)"))
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(e) => {
                last_error = e.to_string();
                continue;
            }
        };

        if !resp.status().is_success() {
            last_error = format!("HTTP {}", resp.status());
            continue;
        }

        let content_type = resp.headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        if content_type.starts_with("text/html") {
            last_error = "unexpected HTML response".to_string();
            continue;
        }

        let bytes = match resp.bytes().await {
            Ok(bytes) => bytes,
            Err(e) => {
                last_error = e.to_string();
                continue;
            }
        };

        let tmp_path = cache_dir.join(format!(
            "{}.{}.tmp",
            url_hash,
            MEDIA_TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&tmp_path, &bytes).map_err(|e| e.to_string())?;
        if let Err(e) = fs::rename(&tmp_path, &cached_path) {
            let _ = fs::remove_file(&tmp_path);
            if !cached_path.exists() {
                return Err(e.to_string());
            }
        }
        return Ok(cached_path.to_string_lossy().to_string());
    }

    Err(format!("Failed to fetch media: {}", last_error))
}

