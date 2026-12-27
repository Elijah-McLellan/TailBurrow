//! e621 pool/comic metadata sync, local pools cache, and per-post pool lookup commands.
use super::*;

#[derive(Debug, Clone, Serialize)]
pub struct PoolSyncProgress {
  pub running: bool,
  pub current: usize,
  pub total: usize,
  pub message: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct PoolInfo {
    pub pool_id: i64,
    pub name: String,
    pub post_count: i32,
    #[serde(default)]
    pub post_count_exact: bool,
    pub cover_url: String,
    pub cover_ext: String,
}

#[derive(Serialize)]
pub struct PoolPost {
    pub item_id: i64,
    pub source_id: String,
    pub file_abs: String,
    pub ext: String,
    pub position: i32,
}

#[derive(Serialize)]
pub struct PoolPostsPage {
    pub posts: Vec<PoolPost>,
    pub total: usize,
}

#[derive(Clone)]
struct PoolPostMeta {
    source_id: String,
    file_url: String,
    cover_url: String,
    ext: String,
    rating: String,
}

async fn sleep_pool_interruptible(total_ms: u64) -> bool {
    let mut elapsed = 0u64;
    while elapsed < total_ms {
        if POOL_SYNC_CANCEL_REQUESTED.load(Ordering::Relaxed) {
            return false;
        }
        let step = (total_ms - elapsed).min(50);
        tokio::time::sleep(tokio::time::Duration::from_millis(step)).await;
        elapsed += step;
    }
    !POOL_SYNC_CANCEL_REQUESTED.load(Ordering::Relaxed)
}

fn safe_pool_ids_in_db(conn: &Connection) -> std::collections::HashSet<i64> {
    let mut stmt = match conn.prepare(
        "SELECT DISTINCT pp.pool_id \
         FROM post_pools pp \
         JOIN items i ON i.source = 'e621' AND i.source_id = pp.source_id \
         WHERE i.trashed_at IS NULL AND i.rating = 's' \
           AND pp.pool_id NOT IN ( \
               SELECT DISTINCT pp2.pool_id \
               FROM post_pools pp2 \
               JOIN items i2 ON i2.source = 'e621' AND i2.source_id = pp2.source_id \
               WHERE i2.trashed_at IS NULL AND COALESCE(i2.rating, 'e') != 's' \
           )"
    ) {
        Ok(s) => s,
        Err(_) => return std::collections::HashSet::new(),
    };
    stmt.query_map([], |row| row.get::<_, i64>(0))
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
}

static POOL_POST_CACHE: LazyLock<Mutex<HashMap<i64, Vec<PoolPostMeta>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static POOLS_CACHE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn pool_post_meta(post: &serde_json::Value) -> Option<PoolPostMeta> {
    let id = post.get("id").and_then(|v| v.as_i64())?;
    if id <= 0 {
        return None;
    }
    let ext = post.get("file").and_then(|f| f.get("ext")).and_then(|e| e.as_str()).unwrap_or("jpg").to_string();
    let is_video = ext == "mp4" || ext == "webm";

    let url = |kind: &str, field: &str| {
        post.get(kind).and_then(|v| v.get(field)).and_then(|u| u.as_str()).unwrap_or("")
    };

    let file_url = if is_video {
        let file = url("file", "url");
        if file.is_empty() { url("sample", "url") } else { file }
    } else {
        let sample = url("sample", "url");
        if sample.is_empty() { url("file", "url") } else { sample }
    };
    if file_url.is_empty() {
        return None;
    }

    let cover_url = {
        let preview = url("preview", "url");
        let sample = url("sample", "url");
        if !preview.is_empty() { preview } else if !sample.is_empty() { sample } else { url("file", "url") }
    };

    let rating = post
        .get("rating")
        .and_then(|r| r.as_str())
        .unwrap_or("e")
        .to_lowercase();

    Some(PoolPostMeta {
        source_id: id.to_string(),
        file_url: file_url.to_string(),
        cover_url: if cover_url.is_empty() { file_url.to_string() } else { cover_url.to_string() },
        ext,
        rating,
    })
}

fn collect_pool_entries(post_ids: &[serde_json::Value], existing: &HashMap<i64, serde_json::Value>) -> Vec<PoolPostMeta> {
    post_ids.iter()
        .filter_map(|v| v.as_i64())
        .filter_map(|id| existing.get(&id))
        .filter_map(pool_post_meta)
        .collect()
}

async fn fetch_posts_by_ids(
    client: &reqwest::Client,
    username: &str,
    api_key: &str,
    ids: &[i64],
) -> Result<HashMap<i64, serde_json::Value>, String> {
    let mut existing = HashMap::new();

    for (index, chunk) in ids.chunks(100).enumerate() {
        if index > 0 {
            tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
        }
        let ids_param = chunk.iter().map(|id| id.to_string()).collect::<Vec<_>>().join(",");
        let resp = client
            .get("https://e621.net/posts.json")
            .basic_auth(username, Some(api_key))
            .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (pools)"))
            .query(&[("tags", format!("id:{}", ids_param)), ("limit", "100".to_string())])
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
            return Err(format!("e621 posts API error: HTTP {}", resp.status()));
        }

        let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        for post in crate::e621::normalized_posts(&json) {
            if let Some(id) = post.get("id").and_then(|v| v.as_i64()) {
                existing.insert(id, post);
            }
        }
    }

    Ok(existing)
}

static MEDIA_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
});
static MEDIA_DOWNLOAD_LIMIT: LazyLock<tokio::sync::Semaphore> = LazyLock::new(|| tokio::sync::Semaphore::new(16));
pub(super) static MEDIA_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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

#[tauri::command]
pub fn get_unscanned_e621_ids(app: AppHandle) -> Result<Vec<i64>, String> {
    with_db(&app, |conn| {
        let mut stmt = conn.prepare(
            "SELECT i.source_id FROM items i
             WHERE i.source = 'e621' AND i.trashed_at IS NULL
               AND i.source_id NOT IN (SELECT source_id FROM pool_scan_log)"
        ).map_err(|e| e.to_string())?;

        let rows = stmt.query_map([], |row| {
            let s: String = row.get(0)?;
            Ok(s.parse::<i64>().unwrap_or(0))
        }).map_err(|e| e.to_string())?;

        Ok(rows.filter_map(|r| r.ok()).filter(|id| *id > 0).collect())
    })
}

#[tauri::command]
pub fn get_known_pool_ids(app: AppHandle) -> Result<Vec<i64>, String> {
    with_db(&app, |conn| {
        let mut stmt = conn.prepare("SELECT DISTINCT pool_id FROM post_pools")
            .map_err(|e| e.to_string())?;

        let rows = stmt.query_map([], |row| row.get::<_, i64>(0))
            .map_err(|e| e.to_string())?;

        Ok(rows.filter_map(|r| r.ok()).collect())
    })
}

#[tauri::command]
pub async fn check_posts_for_pools(app: AppHandle, ids: Vec<i64>) -> Result<Vec<i64>, String> {
    if ids.is_empty() {
        return Ok(vec![]);
    }

    let (username, api_key) = load_e621_creds()?;
    let client = reqwest::Client::new();
    let ids_param = ids.iter().map(|id| id.to_string()).collect::<Vec<_>>().join(",");

    let resp = client
        .get("https://e621.net/posts.json")
        .basic_auth(&username, Some(&api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (pools)"))
        .query(&[("tags", format!("id:{}", ids_param)), ("limit", "320".to_string())])
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Ok(vec![]);
    }

    let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let posts = crate::e621::posts(&json);

    // ── Persist results in DB inside a single transaction on a blocking thread ──
    let mut pool_ids = std::collections::HashSet::new();
    let mut pairs: Vec<(String, i64)> = Vec::new();
    let mut scanned_ids: Vec<String> = Vec::new();

    for post in &posts {
        let post_id = post.get("id").and_then(|i| i.as_i64()).unwrap_or(0);
        if post_id == 0 { continue; }
        let pid_str = post_id.to_string();
        if let Some(pools) = post.get("pools").and_then(|p| p.as_array()) {
            for pv in pools {
                if let Some(pid) = pv.as_i64() {
                    pool_ids.insert(pid);
                    pairs.push((pid_str.clone(), pid));
                }
            }
        }
        scanned_ids.push(pid_str);
    }
    for req_id in &ids {
        scanned_ids.push(req_id.to_string());
    }

    let app_for_db = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let root = get_root(&app_for_db)?;
        let mut conn = db::open(&library::db_path(&root))?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for (source_id, pid) in &pairs {
            tx.execute(
                "INSERT OR IGNORE INTO post_pools(source_id, pool_id) VALUES(?,?)",
                params![source_id, pid],
            ).map_err(|e| e.to_string())?;
        }
        for sid in &scanned_ids {
            tx.execute(
                "INSERT OR IGNORE INTO pool_scan_log(source_id) VALUES(?)",
                params![sid],
            ).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;

    let _ = sleep_pool_interruptible(500).await;

    Ok(pool_ids.into_iter().collect())
}

#[tauri::command]
pub async fn fetch_pool_infos_batch(_app: AppHandle, pool_ids: Vec<i64>) -> Result<Vec<PoolInfo>, String> {
    if pool_ids.is_empty() {
        return Ok(vec![]);
    }

    let (username, api_key) = load_e621_creds()?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let mut result: Vec<PoolInfo> = vec![];

    for chunk in pool_ids.chunks(20) {
        if POOL_SYNC_CANCEL_REQUESTED.load(Ordering::Relaxed) {
            break;
        }
        let ids_str = chunk.iter().map(|id| id.to_string()).collect::<Vec<_>>().join(",");

        // 1. Fetch pool metadata
        let resp = client
            .get("https://e621.net/pools.json")
            .basic_auth(&username, Some(&api_key))
            .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (pools)"))
            .query(&[("search[id]", ids_str.as_str()), ("limit", "20")])
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
            if !sleep_pool_interruptible(500).await {
                break;
            }
            continue;
        }

        let pools_json: Vec<serde_json::Value> = resp.json().await.unwrap_or_default();

        let mut batch_pools: Vec<PoolInfo> = Vec::new();
        let mut batch_candidates: Vec<Vec<i64>> = Vec::new();
        let mut resolved_covers: Vec<Option<PoolPostMeta>> = Vec::new();

        for pj in &pools_json {
            let pool_id = pj.get("id").and_then(|i| i.as_i64()).unwrap_or(0);
            let name = pj.get("name").and_then(|n| n.as_str()).unwrap_or("Unknown").replace('_', " ");
            let post_ids = pj.get("post_ids").and_then(|p| p.as_array()).cloned().unwrap_or_default();
            let candidates: Vec<i64> = post_ids.iter().filter_map(|v| v.as_i64()).filter(|id| *id > 0).collect();

            let cached = POOL_POST_CACHE.lock().ok().and_then(|cache| cache.get(&pool_id).cloned());
            let exact = cached.is_some();
            let first_cached = cached.as_ref().and_then(|entries| entries.first()).cloned();

            batch_pools.push(PoolInfo {
                pool_id,
                name,
                post_count: cached.as_ref().map_or(candidates.len() as i32, |entries| entries.len() as i32),
                post_count_exact: exact,
                cover_url: first_cached.as_ref().map(|meta| meta.cover_url.clone()).unwrap_or_default(),
                cover_ext: first_cached.as_ref().map(|meta| meta.ext.clone()).unwrap_or_default(),
            });
            batch_candidates.push(candidates);
            resolved_covers.push(first_cached);
        }

        // 2. Find the first live post per pool. Deleted posts are absent from this response.
        let mut needs_exact_count = vec![false; batch_pools.len()];
        if !sleep_pool_interruptible(500).await {
            break;
        }
        for offset in (0..200).step_by(20) {
            if offset > 0 && !sleep_pool_interruptible(500).await {
                break;
            }
            let mut ids = Vec::new();
            for (index, candidates) in batch_candidates.iter().enumerate() {
                if resolved_covers[index].is_none() {
                    ids.extend(candidates.iter().skip(offset).take(20));
                }
            }
            if ids.is_empty() {
                break;
            }
            ids.sort_unstable();
            ids.dedup();

            let existing = match fetch_posts_by_ids(&client, &username, &api_key, &ids).await {
                Ok(existing) => existing,
                Err(_) => break,
            };
            for (index, candidates) in batch_candidates.iter().enumerate() {
                if resolved_covers[index].is_none() {
                    if offset == 0 {
                        needs_exact_count[index] = candidates.iter()
                            .take(20)
                            .any(|id| !existing.contains_key(id));
                    }
                    resolved_covers[index] = candidates.iter()
                        .skip(offset)
                        .take(20)
                        .filter_map(|id| existing.get(id))
                        .filter_map(pool_post_meta)
                        .next();
                }
            }
        }

        // Pools with deleted leading entries get an exact count while the scan is already running.
        for (index, candidates) in batch_candidates.iter().enumerate() {
            if POOL_SYNC_CANCEL_REQUESTED.load(Ordering::Relaxed) {
                break;
            }
            if !needs_exact_count[index] || batch_pools[index].post_count_exact || candidates.is_empty() || candidates.len() > 300 {
                continue;
            }
            if !sleep_pool_interruptible(500).await {
                break;
            }
            if let Ok(existing) = fetch_posts_by_ids(&client, &username, &api_key, candidates).await {
                let entries: Vec<PoolPostMeta> = candidates.iter()
                    .filter_map(|id| existing.get(id))
                    .filter_map(pool_post_meta)
                    .collect();
                batch_pools[index].post_count = entries.len() as i32;
                batch_pools[index].post_count_exact = true;
                if let Some(first) = entries.first() {
                    resolved_covers[index] = Some(first.clone());
                }
                if let Ok(mut cache) = POOL_POST_CACHE.lock() {
                    cache.insert(batch_pools[index].pool_id, entries);
                }
            }
        }

        for (index, cover) in resolved_covers.iter().enumerate() {
            if let Some(meta) = cover {
                batch_pools[index].cover_url = meta.cover_url.clone();
                batch_pools[index].cover_ext = meta.ext.clone();
            }
        }

        result.extend(batch_pools);
        if !sleep_pool_interruptible(500).await {
            break;
        }
    }

    Ok(result)
}

#[tauri::command]
pub async fn get_pool_posts(
    app: AppHandle,
    pool_id: i64,
    limit: Option<usize>,
    offset: Option<usize>,
    safe_mode: Option<bool>,
) -> Result<PoolPostsPage, String> {
    let safe_only = safe_mode.unwrap_or(false);

    let entries = {
        let cached = POOL_POST_CACHE.lock().ok().and_then(|cache| cache.get(&pool_id).cloned());
        match cached {
            Some(entries) => entries,
            None => {
                let (username, api_key) = load_e621_creds()?;
                let client = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(30))
                    .build()
                    .unwrap_or_else(|_| reqwest::Client::new());

                let resp = client
                    .get(format!("https://e621.net/pools/{}.json", pool_id))
                    .basic_auth(&username, Some(&api_key))
                    .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (pools)"))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;

                if !resp.status().is_success() {
                    return Err(format!("Failed to fetch pool: HTTP {}", resp.status()));
                }

                let pool_json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
                let post_ids = pool_json.get("post_ids").and_then(|p| p.as_array()).cloned().unwrap_or_default();
                let ids: Vec<i64> = post_ids.iter().filter_map(|v| v.as_i64()).filter(|id| *id > 0).collect();

                let existing = if ids.is_empty() {
                    HashMap::new()
                } else {
                    fetch_posts_by_ids(&client, &username, &api_key, &ids).await?
                };
                let entries = collect_pool_entries(&post_ids, &existing);

                if let Ok(mut cache) = POOL_POST_CACHE.lock() {
                    cache.insert(pool_id, entries.clone());
                }
                entries
            }
        }
    };

    tauri::async_runtime::spawn_blocking(move || -> Result<PoolPostsPage, String> {
        let (root, conn) = open_reader_for_app(&app)?;

        // If Safe Mode is active, restrict to safe-rated entries and never surface non-safe local overrides
        let mut filtered: Vec<PoolPostMeta> = Vec::with_capacity(entries.len());
        for meta in entries {
            if safe_only && meta.rating != "s" {
                continue;
            }
            if safe_only {
                let local_rating: Option<String> = conn
                    .query_row(
                        "SELECT COALESCE(rating, 'e') FROM items WHERE source = 'e621' AND source_id = ? AND trashed_at IS NULL",
                        params![meta.source_id],
                        |row| row.get(0),
                    )
                    .ok();
                if let Some(r) = local_rating {
                    if r != "s" {
                        continue;
                    }
                }
            }
            filtered.push(meta);
        }

        let total = filtered.len();
        let offset = offset.unwrap_or(0).min(total);
        let limit = limit.unwrap_or(total);
        let mut posts: Vec<PoolPost> = vec![];

        for (index, meta) in filtered.iter().skip(offset).take(limit).enumerate() {
            let local_sql = if safe_only {
                "SELECT item_id, file_rel, COALESCE(ext, '') FROM items WHERE source = 'e621' AND source_id = ? AND trashed_at IS NULL AND rating = 's'"
            } else {
                "SELECT item_id, file_rel, COALESCE(ext, '') FROM items WHERE source = 'e621' AND source_id = ? AND trashed_at IS NULL"
            };
            let local: Option<(i64, String, String)> = conn
                .query_row(local_sql, params![meta.source_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .ok();

            let (item_id, file_abs, ext) = match local {
                Some((item_id, file_rel, ext)) => (item_id, root.join(&file_rel).to_string_lossy().to_string(), ext),
                None => (0, meta.file_url.clone(), meta.ext.clone()),
            };

            posts.push(PoolPost {
                item_id,
                source_id: meta.source_id.clone(),
                file_abs,
                ext,
                position: (offset + index) as i32,
            });
        }

        Ok(PoolPostsPage { posts, total })
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(super) fn merge_pools_preserving_exact_counts(
    existing: Vec<PoolInfo>,
    incoming: Vec<PoolInfo>,
) -> Vec<PoolInfo> {
    let mut map: HashMap<i64, PoolInfo> = existing.into_iter().map(|p| (p.pool_id, p)).collect();
    for info in incoming {
        if let Some(prev) = map.get(&info.pool_id) {
            if prev.post_count_exact && !info.post_count_exact {
                map.insert(
                    info.pool_id,
                    PoolInfo {
                        post_count: prev.post_count,
                        post_count_exact: true,
                        ..info
                    },
                );
                continue;
            }
        }
        map.insert(info.pool_id, info);
    }
    let mut out: Vec<PoolInfo> = map.into_values().collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.pool_id.cmp(&b.pool_id)));
    out
}

pub(super) async fn sync_new_pools_to_cache(app: &AppHandle, candidate_pool_ids: &[i64]) -> Result<usize, String> {
    if candidate_pool_ids.is_empty() {
        return Ok(0);
    }
    let _guard = AtomicCounterGuard::new(&ACTIVE_POOL_SYNCS);
    if !is_shutdown_requested() {
        POOL_SYNC_CANCEL_REQUESTED.store(false, Ordering::SeqCst);
    }

    let existing = load_pools_cache(app.clone(), None).await.unwrap_or_default();
    let existing_ids: std::collections::HashSet<i64> = existing.iter().map(|p| p.pool_id).collect();
    let mut missing: Vec<i64> = candidate_pool_ids
        .iter()
        .copied()
        .filter(|id| *id > 0 && !existing_ids.contains(id))
        .collect();
    missing.sort_unstable();
    missing.dedup();

    if missing.is_empty() {
        return Ok(0);
    }

    let total = missing.len();
    let _ = app.emit(
        "pool-sync-progress",
        PoolSyncProgress {
            running: true,
            current: 0,
            total,
            message: format!("Syncing {} new comic{}...", total, if total == 1 { "" } else { "s" }),
        },
    );

    let mut fetched_all: Vec<PoolInfo> = Vec::new();
    for (idx, chunk) in missing.chunks(20).enumerate() {
        if POOL_SYNC_CANCEL_REQUESTED.load(Ordering::Relaxed) {
            break;
        }
        match fetch_pool_infos_batch(app.clone(), chunk.to_vec()).await {
            Ok(mut batch) => fetched_all.append(&mut batch),
            Err(e) => eprintln!("[warn] auto pool sync chunk failed: {}", e),
        }
        let done = ((idx + 1) * 20).min(total);
        let _ = app.emit(
            "pool-sync-progress",
            PoolSyncProgress {
                running: true,
                current: done,
                total,
                message: format!("Synced {}/{} new comic{}", done, total, if total == 1 { "" } else { "s" }),
            },
        );
    }

    let added_count = fetched_all.len();
    if added_count > 0 {
        // Reload pools_cache.json right before merging under POOLS_CACHE_LOCK so concurrent updates are never clobbered
        let merged = {
            let _cache_guard = POOLS_CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let latest_existing = read_pools_cache_raw(app).unwrap_or(existing);
            let merged = merge_pools_preserving_exact_counts(latest_existing, fetched_all);
            let _ = save_pools_cache(app.clone(), merged.clone());
            merged
        };
        let _ = app.emit("pools-updated", &merged);
    }

    let _ = app.emit(
        "pool-sync-progress",
        PoolSyncProgress {
            running: false,
            current: total,
            total,
            message: String::new(),
        },
    );

    Ok(added_count)
}

#[tauri::command]
pub fn save_pools_cache(app: AppHandle, pools: Vec<PoolInfo>) -> Result<(), String> {
    let root = get_root(&app)?;
    let cache_dir = root.join(".cache");
    if !cache_dir.exists() {
        std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    }
    
    let cache_file = cache_dir.join("pools_cache.json");
    let json = serde_json::to_string(&pools).map_err(|e| e.to_string())?;
    std::fs::write(cache_file, json).map_err(|e| e.to_string())?;
    
    Ok(())
}

fn read_pools_cache_raw(app: &AppHandle) -> Result<Vec<PoolInfo>, String> {
    let root = get_root(app)?;
    let cache_file = root.join(".cache").join("pools_cache.json");
    if !cache_file.exists() {
        return Ok(vec![]);
    }
    let json = std::fs::read_to_string(cache_file).map_err(|e| e.to_string())?;
    let pools: Vec<PoolInfo> = serde_json::from_str(&json).unwrap_or_default();
    Ok(pools)
}

#[tauri::command]
pub async fn load_pools_cache(app: AppHandle, safe_mode: Option<bool>) -> Result<Vec<PoolInfo>, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let mut pools = read_pools_cache_raw(&app)?;
        if safe_only {
            let (_root, conn) = open_reader_for_app(&app)?;
            let allowed = safe_pool_ids_in_db(&conn);
            pools.retain(|p| allowed.contains(&p.pool_id));
        }
        Ok(pools)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn clear_pools_cache(app: AppHandle) -> Result<(), String> {
    let root = get_root(&app)?;
    for name in ["pools_cache.json", "pools_cache_v2.json"] {
        let cache_file = root.join(".cache").join(name);
        if cache_file.exists() {
            std::fs::remove_file(cache_file).map_err(|e| e.to_string())?;
        }
    }
    if let Ok(mut cache) = POOL_POST_CACHE.lock() {
        cache.clear();
    }

    Ok(())
}

#[tauri::command]
pub async fn get_post_pools(
    app: AppHandle,
    source_id: String,
    safe_mode: Option<bool>,
) -> Result<Vec<PoolInfo>, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let (root, conn) = open_reader_for_app(&app)?;

        if safe_only {
            let is_safe: bool = conn
                .query_row(
                    "SELECT COUNT(*) > 0 FROM items WHERE source = 'e621' AND source_id = ? AND trashed_at IS NULL AND rating = 's'",
                    params![source_id],
                    |row| row.get(0),
                )
                .unwrap_or(false);
            if !is_safe {
                return Ok(vec![]);
            }
        }

        let mut stmt = conn.prepare(
            "SELECT DISTINCT pool_id FROM post_pools WHERE source_id = ?"
        ).map_err(|e| e.to_string())?;

        let mut pool_ids: Vec<i64> = stmt
            .query_map(params![source_id], |row| row.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();

        if safe_only {
            let allowed = safe_pool_ids_in_db(&conn);
            pool_ids.retain(|pid| allowed.contains(pid));
        }

        if pool_ids.is_empty() {
            return Ok(vec![]);
        }

        // Drop DB connection before reading cache file
        drop(stmt);
        drop(conn);

        // Try to load from pools cache
        let cache_file = root.join(".cache").join("pools_cache.json");
        let cached: Vec<PoolInfo> = if cache_file.exists() {
            let json = fs::read_to_string(&cache_file).unwrap_or_default();
            serde_json::from_str(&json).unwrap_or_default()
        } else {
            vec![]
        };

        let result: Vec<PoolInfo> = pool_ids.iter()
            .filter_map(|pid| cached.iter().find(|p| p.pool_id == *pid).cloned())
            .collect();

        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ComicProgressDto {
    pub last_page: i64,
    pub total_pages: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bookmarked_page: Option<i64>,
    pub updated_at: i64,
}

pub(crate) fn load_comic_progress_db(conn: &Connection) -> Result<HashMap<i64, ComicProgressDto>, String> {
    let mut stmt = conn
        .prepare("SELECT pool_id, last_page, total_pages, bookmarked_page, updated_at FROM comic_progress")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                ComicProgressDto {
                    last_page: row.get(1)?,
                    total_pages: row.get(2)?,
                    bookmarked_page: row.get(3)?,
                    updated_at: row.get(4)?,
                },
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut out = HashMap::new();
    for entry in rows {
        let (pid, dto) = entry.map_err(|e| e.to_string())?;
        out.insert(pid, dto);
    }
    Ok(out)
}

pub(crate) fn save_comic_progress_db(
    conn: &Connection,
    pool_id: i64,
    entry: &ComicProgressDto,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO comic_progress (pool_id, last_page, total_pages, bookmarked_page, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(pool_id) DO UPDATE SET
           last_page = excluded.last_page,
           total_pages = excluded.total_pages,
           bookmarked_page = excluded.bookmarked_page,
           updated_at = excluded.updated_at",
        params![
            pool_id,
            entry.last_page,
            entry.total_pages,
            entry.bookmarked_page,
            entry.updated_at,
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn load_comic_progress(app: AppHandle) -> Result<HashMap<i64, ComicProgressDto>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        load_comic_progress_db(&conn)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn save_comic_progress_entry(
    app: AppHandle,
    pool_id: i64,
    last_page: i64,
    total_pages: i64,
    bookmarked_page: Option<i64>,
    updated_at: i64,
) -> Result<(), String> {
    let entry = ComicProgressDto {
        last_page,
        total_pages,
        bookmarked_page,
        updated_at,
    };
    with_db(&app, |conn| save_comic_progress_db(conn, pool_id, &entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comic_progress_bookmarks_persist_and_update_in_sqlite() {
        let conn = Connection::open_in_memory().unwrap();
        db::init_schema(&conn).unwrap();

        let entry = ComicProgressDto {
            last_page: 5,
            total_pages: 42,
            bookmarked_page: Some(5),
            updated_at: 1_700_000_000_000,
        };
        save_comic_progress_db(&conn, 12345, &entry).unwrap();

        let loaded = load_comic_progress_db(&conn).unwrap();
        assert_eq!(loaded.get(&12345), Some(&entry));

        // Clear bookmark while preserving reading progress
        let cleared = ComicProgressDto {
            last_page: 9,
            total_pages: 42,
            bookmarked_page: None,
            updated_at: 1_700_000_005_000,
        };
        save_comic_progress_db(&conn, 12345, &cleared).unwrap();
        let reloaded = load_comic_progress_db(&conn).unwrap();
        assert_eq!(reloaded.get(&12345), Some(&cleared));
    }
}

