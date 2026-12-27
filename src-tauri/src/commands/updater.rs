//! GitHub release update check, SHA-256 verified installer download, and platform asset matching.
use super::*;
use tauri_plugin_opener::OpenerExt;

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/Elijah-McLellan/TailBurrow/releases/latest";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateAssetInfo {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub release_notes: String,
    pub published_at: Option<String>,
    pub recommended_asset: Option<UpdateAssetInfo>,
    pub checksums_url: Option<String>,
    pub all_assets: Vec<UpdateAssetInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateDownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub filename: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateDownloadResult {
    pub saved_path: String,
    pub sha256: String,
    pub verified: bool,
}

pub(super) fn parse_semver(raw: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next()?;
    let (core, is_prerelease) = match without_build.split_once('-') {
        Some((c, pre)) => (c, !pre.is_empty()),
        None => (without_build, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch, is_prerelease))
}

pub(super) fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some((c_maj, c_min, c_pat, c_pre)), Some((l_maj, l_min, l_pat, l_pre))) => {
            // Semver: 0.6.0-beta.1 < 0.6.0 (stable beats prerelease of the same core version)
            (l_maj, l_min, l_pat, !l_pre) > (c_maj, c_min, c_pat, !c_pre)
        }
        _ => false,
    }
}

pub(super) fn pick_recommended_asset(
    assets: &[UpdateAssetInfo],
    platform: &str,
) -> Option<UpdateAssetInfo> {
    let arch = std::env::consts::ARCH;
    let arch_matches = |name: &str| -> bool {
        match arch {
            "x86_64" => !name.contains("arm64") && !name.contains("aarch64"),
            "aarch64" => name.contains("arm64") || name.contains("aarch64"),
            _ => true,
        }
    };
    let find_matching = |predicate: fn(&str) -> bool| {
        assets
            .iter()
            .find(|a| {
                let lower = a.name.to_ascii_lowercase();
                arch_matches(&lower) && predicate(&lower)
            })
            .cloned()
    };

    match platform {
        "windows" => find_matching(|n| n.ends_with(".exe") && n.contains("portable"))
            .or_else(|| find_matching(|n| n.ends_with(".exe")))
            .or_else(|| find_matching(|n| n.ends_with(".msi"))),
        "linux" => find_matching(|n| n.ends_with(".appimage"))
            .or_else(|| find_matching(|n| n.ends_with(".deb")))
            .or_else(|| find_matching(|n| n.ends_with(".rpm"))),
        "macos" => find_matching(|n| n.ends_with(".dmg")),
        _ => None,
    }
}

pub(super) fn parse_sha256sums(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let hash_lower = hash.to_ascii_lowercase();
        if hash_lower.len() == 64 && hash_lower.chars().all(|c| c.is_ascii_hexdigit()) {
            let clean_name = name_raw.trim_start_matches('*');
            let base_name = std::path::Path::new(clean_name)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(clean_name);
            map.insert(base_name.to_string(), hash_lower);
        }
    }
    map
}

pub(super) fn is_trusted_release_url(url: &str) -> bool {
    url.starts_with("https://github.com/Elijah-McLellan/TailBurrow/releases/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

#[tauri::command]
pub async fn check_for_updates() -> Result<UpdateCheckResult, String> {
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let resp = client
        .get(GITHUB_LATEST_RELEASE_URL)
        .header(
            "User-Agent",
            concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (updater)"),
        )
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "Timed out checking for updates.".to_string()
            } else if e.is_connect() {
                "Could not reach GitHub to check for updates.".to_string()
            } else {
                format!("Update check failed: {e}")
            }
        })?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API error: HTTP {}", resp.status()));
    }

    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid GitHub release payload: {e}"))?;

    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let tag_name = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or("Release response missing tag_name")?;
    let latest_version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let release_url = json
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/Elijah-McLellan/TailBurrow/releases")
        .to_string();
    let release_notes = json
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let published_at = json
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let mut all_assets = Vec::new();
    let mut checksums_url = None;

    if let Some(arr) = json.get("assets").and_then(|v| v.as_array()) {
        for asset in arr {
            let Some(name) = asset.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(url) = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            let size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            if name.eq_ignore_ascii_case("SHA256SUMS.txt") {
                checksums_url = Some(url.to_string());
                continue;
            }
            all_assets.push(UpdateAssetInfo {
                name: name.to_string(),
                download_url: url.to_string(),
                size,
            });
        }
    }

    let recommended_asset = pick_recommended_asset(&all_assets, std::env::consts::OS);
    let update_available = is_newer_version(&current_version, &latest_version);

    Ok(UpdateCheckResult {
        current_version,
        latest_version,
        update_available,
        release_url,
        release_notes,
        published_at,
        recommended_asset,
        checksums_url,
        all_assets,
    })
}

#[tauri::command]
pub async fn download_update_asset(
    app: AppHandle,
    download_url: String,
    filename: String,
    checksums_url: Option<String>,
) -> Result<UpdateDownloadResult, String> {
    if !is_trusted_release_url(&download_url) {
        return Err("Refusing to download update from an untrusted URL.".into());
    }
    if let Some(ref c_url) = checksums_url {
        if !is_trusted_release_url(c_url) {
            return Err("Refusing to read checksums from an untrusted URL.".into());
        }
    }

    let safe_name = std::path::Path::new(&filename)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty() && !s.contains(".."))
        .ok_or("Invalid update filename")?
        .to_string();

    if !is_shutdown_requested() {
        UPDATE_CANCEL_REQUESTED.store(false, Ordering::SeqCst);
    }

    let download_dir = app
        .path()
        .download_dir()
        .unwrap_or_else(|_| std::env::temp_dir());
    fs::create_dir_all(&download_dir)
        .map_err(|e| format!("Failed to prepare downloads folder: {e}"))?;

    let dest_path = download_dir.join(&safe_name);
    let emit_app = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = AtomicCounterGuard::new(&ACTIVE_UPDATE_DOWNLOADS);

        let client = reqwest::blocking::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .map_err(|e| format!("Failed to initialize download client: {e}"))?;

        let c_url = checksums_url.as_deref().ok_or_else(|| {
            "Release does not include SHA256SUMS.txt; refusing unverified download.".to_string()
        })?;
        let expected_sha256: Option<String> = {
            let resp = client
                .get(c_url)
                .header(
                    "User-Agent",
                    concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (updater)"),
                )
                .send()
                .map_err(|e| format!("Failed to download SHA256SUMS.txt: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!(
                    "Failed to fetch SHA256SUMS.txt for integrity verification: HTTP {}",
                    resp.status()
                ));
            }
            let text = resp
                .text()
                .map_err(|e| format!("Failed to read SHA256SUMS.txt: {e}"))?;
            let checksum = parse_sha256sums(&text).get(&safe_name).cloned().ok_or_else(|| {
                format!(
                    "SHA256SUMS.txt did not contain an entry for {}; refusing unverified download.",
                    safe_name
                )
            })?;
            Some(checksum)
        };

        let mut resp = client
            .get(&download_url)
            .header(
                "User-Agent",
                concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (updater)"),
            )
            .send()
            .map_err(|e| format!("Update download failed: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("Update download failed: HTTP {}", resp.status()));
        }

        let total_bytes = resp.content_length().unwrap_or(0);
        let seq = MEDIA_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = download_dir.join(format!(
            ".{}.{}.{}.part",
            safe_name,
            std::process::id(),
            seq
        ));

        let mut hasher = Sha256::new();
        let write_result: Result<(), String> = (|| {
            let mut out = fs::File::create(&tmp_path)
                .map_err(|e| format!("Failed to create temporary update file: {e}"))?;
            let mut buf = [0u8; 64 * 1024];
            let mut downloaded: u64 = 0;
            let mut last_emit = std::time::Instant::now();

            let _ = emit_app.emit(
                "update-download-progress",
                UpdateDownloadProgress {
                    downloaded_bytes: 0,
                    total_bytes,
                    filename: safe_name.clone(),
                },
            );

            loop {
                if UPDATE_CANCEL_REQUESTED.load(Ordering::Relaxed) {
                    return Err("Update download cancelled.".into());
                }
                let n = resp
                    .read(&mut buf)
                    .map_err(|e| format!("Error reading update stream: {e}"))?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])
                    .map_err(|e| format!("Error writing update file: {e}"))?;
                hasher.update(&buf[..n]);
                downloaded = downloaded.saturating_add(n as u64);

                if last_emit.elapsed() >= std::time::Duration::from_millis(120) {
                    last_emit = std::time::Instant::now();
                    let _ = emit_app.emit(
                        "update-download-progress",
                        UpdateDownloadProgress {
                            downloaded_bytes: downloaded,
                            total_bytes,
                            filename: safe_name.clone(),
                        },
                    );
                }
            }

            out.flush()
                .map_err(|e| format!("Error flushing update file: {e}"))?;
            let _ = emit_app.emit(
                "update-download-progress",
                UpdateDownloadProgress {
                    downloaded_bytes: downloaded,
                    total_bytes: total_bytes.max(downloaded),
                    filename: safe_name.clone(),
                },
            );
            Ok(())
        })();

        if let Err(e) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }

        let actual_sha256 = hex::encode(hasher.finalize());
        let verified = match expected_sha256 {
            Some(expected) => {
                if actual_sha256 != expected {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(format!(
                        "SHA-256 verification failed for {}. The downloaded file was deleted for safety.",
                        safe_name
                    ));
                }
                true
            }
            None => false,
        };

        if let Err(e) = fs::rename(&tmp_path, &dest_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Failed to save downloaded update: {e}"));
        }

        #[cfg(unix)]
        if safe_name.to_ascii_lowercase().ends_with(".appimage") {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dest_path, fs::Permissions::from_mode(0o755));
        }

        Ok(UpdateDownloadResult {
            saved_path: dest_path.to_string_lossy().to_string(),
            sha256: actual_sha256,
            verified,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn reveal_downloaded_update(app: AppHandle, path: String) -> Result<(), String> {
    let download_dir = app
        .path()
        .download_dir()
        .unwrap_or_else(|_| std::env::temp_dir());
    let canon_dir = download_dir
        .canonicalize()
        .map_err(|e| format!("Invalid downloads directory: {e}"))?;
    let p = PathBuf::from(&path);
    let canon_target = p
        .canonicalize()
        .map_err(|_| "Downloaded update file no longer exists.".to_string())?;
    if !canon_target.starts_with(&canon_dir) || !canon_target.is_file() {
        return Err("Refusing to reveal file outside the downloads directory.".into());
    }
    app.opener()
        .reveal_item_in_dir(&canon_target)
        .map_err(|e| format!("Failed to reveal update file: {e}"))
}
