use crate::{config, db, library};
use sha2::{Sha256, Digest};
use chrono::Utc;
use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_fs::FsExt;
use std::io::{Read, Write};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use crate::fa::{FAState, FASyncStatus};

const SYNC_CANCELLED_ERR: &str = "__TAILBURROW_SYNC_CANCELLED__";

static ACTIVE_ZIP_EXPORTS: AtomicUsize = AtomicUsize::new(0);
static ZIP_CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);
static ACTIVE_POOL_SYNCS: AtomicUsize = AtomicUsize::new(0);
static POOL_SYNC_CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);
pub static ALLOW_APP_CLOSE: AtomicBool = AtomicBool::new(false);

struct AtomicCounterGuard(&'static AtomicUsize);

impl AtomicCounterGuard {
    fn new(counter: &'static AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self(counter)
    }
}

impl Drop for AtomicCounterGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn active_background_tasks(app: &tauri::AppHandle) -> Vec<String> {
    let mut active = Vec::new();

    if let Some(sync_state) = app.try_state::<Arc<Mutex<SyncState>>>() {
        if let Ok(st) = sync_state.lock() {
            if st.status.running {
                active.push("e621 Sync".to_string());
            }
        }
    }

    if let Some(fa_state) = app.try_state::<FAState>() {
        if fa_state.status.lock().running {
            active.push("FurAffinity Sync".to_string());
        }
    }

    if let Some(twitter_state) = app.try_state::<crate::twitter::TwitterState>() {
        if twitter_state.status.lock().running {
            active.push("Twitter Sync".to_string());
        }
    }

    if let Some(maint_state) = app.try_state::<Arc<MaintenanceState>>() {
        if maint_state.deleted_check.lock().map(|s| s.running).unwrap_or(false) {
            active.push("Deleted Posts Check".to_string());
        }
        if maint_state.metadata_update.lock().map(|s| s.running).unwrap_or(false) {
            active.push("Metadata Update".to_string());
        }
        if maint_state.fa_upgrade.lock().map(|s| s.running).unwrap_or(false) {
            active.push("FurAffinity Upgrade".to_string());
        }
    }

    if ACTIVE_ZIP_EXPORTS.load(Ordering::SeqCst) > 0 {
        active.push("ZIP Export".to_string());
    }

    if ACTIVE_POOL_SYNCS.load(Ordering::SeqCst) > 0 {
        active.push("Comic Sync".to_string());
    }

    active
}

pub fn request_cancel_all_background_tasks(app: &tauri::AppHandle) {
    ZIP_CANCEL_REQUESTED.store(true, Ordering::SeqCst);
    POOL_SYNC_CANCEL_REQUESTED.store(true, Ordering::SeqCst);

    if let Some(sync_state) = app.try_state::<Arc<Mutex<SyncState>>>() {
        if let Ok(mut st) = sync_state.lock() {
            st.cancel_requested = true;
            st.status.cancelled = true;
            st.cancel_flag.store(true, Ordering::SeqCst);
        }
    }

    if let Some(fa_state) = app.try_state::<FAState>() {
        *fa_state.should_cancel.lock() = true;
    }

    if let Some(twitter_state) = app.try_state::<crate::twitter::TwitterState>() {
        *twitter_state.should_cancel.lock() = true;
    }

    if let Some(maint_state) = app.try_state::<Arc<MaintenanceState>>() {
        if let Ok(mut cancel) = maint_state.cancel_requested.lock() {
            *cancel = true;
        }
    }
}

#[tauri::command]
pub async fn confirm_safe_shutdown(app: AppHandle) -> Result<(), String> {
    request_cancel_all_background_tasks(&app);
    let wait_app = app.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while std::time::Instant::now() < deadline {
            if active_background_tasks(&wait_app).is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    })
    .await;

    ALLOW_APP_CLOSE.store(true, Ordering::SeqCst);
    app.exit(0);
    Ok(())
}

fn open_reader_for_app(app: &tauri::AppHandle) -> Result<(PathBuf, Connection), String> {
    let root = get_root(app)?;
    let db_path = library::db_path(&root);
    if !db_path.exists() {
        return Err("Database not loaded".to_string());
    }
    let conn = db::open_reader(&db_path)?;
    Ok((root, conn))
}

fn sleep_interruptible(duration: std::time::Duration, cancel: &AtomicBool) -> bool {
    let start = std::time::Instant::now();
    let step = std::time::Duration::from_millis(50);
    while start.elapsed() < duration {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        let remaining = duration.saturating_sub(start.elapsed());
        std::thread::sleep(remaining.min(step));
    }
    cancel.load(Ordering::Relaxed)
}


pub fn get_root(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
  let cfg = config::load_config(app)?;
  let root = cfg.library_root.ok_or("Library root not set yet")?;
  Ok(PathBuf::from(root))
}

fn with_db<F, T>(app: &tauri::AppHandle, f: F) -> Result<T, String>
where
    F: FnOnce(&Connection) -> Result<T, String>,
{
    let pool = app.state::<db::DbPool>();
    let guard = pool.get()?;
    let conn = guard.as_ref().unwrap(); // safe because get() checks for None
    f(conn)
}

fn sanitize_slug(s: &str) -> String {
  let mut out = s.trim().to_lowercase().replace(' ', "_");
  for ch in ['<', '>', ';', ':', '"', '/', '\\', '|', '?', '*'] {
    out = out.replace(ch, "");
  }
  if out.is_empty() {
    out = "unknown_artist".into();
  }
  out
}

fn pick_primary_artist(artists: &[String]) -> String {
  let deny = ["sound_warning", "conditional_dnp"];
  artists
    .iter()
    .find(|a| !deny.contains(&a.as_str()))
    .cloned()
    .unwrap_or_else(|| "unknown_artist".into())
}

#[derive(Serialize)]
pub struct Status {
  pub ok: bool,
  pub message: String,
}


#[derive(Serialize)]
pub struct ItemDto {
  pub item_id: i64,
  pub source: String,
  pub source_id: String,
  pub remote_url: Option<String>,
  pub file_rel: String,
  pub file_abs: String,
  pub thumb_abs: Option<String>,
  pub media_url: Option<String>,
  pub ext: Option<String>,
  pub sources: Vec<String>,
  pub rating: Option<String>,
  pub fav_count: Option<i64>,
  pub score_total: Option<i64>,
  pub timestamp: Option<String>,
  pub added_at: String,
  pub tags_general: Vec<String>,
  pub tags_artist: Vec<String>,
  pub tags_copyright: Vec<String>,
  pub tags_character: Vec<String>,
  pub tags_species: Vec<String>,
  pub tags_meta: Vec<String>,
  pub tags_lore: Vec<String>,
}

#[derive(Deserialize)]
pub struct E621Tags {
  pub general: Vec<String>,
  pub species: Vec<String>,
  pub character: Vec<String>,
  pub artist: Vec<String>,
  pub meta: Vec<String>,
  pub lore: Vec<String>,
  pub copyright: Vec<String>,
}

#[derive(Deserialize)]
pub struct E621PostInput {
  pub id: i64,
  pub file_url: String,
  pub file_ext: String,
  pub file_md5: Option<String>,
  pub rating: Option<String>,
  pub fav_count: Option<i64>,
  pub score_total: Option<i64>,
  pub created_at: Option<String>,
  pub sources: Vec<String>,
  pub tags: E621Tags,
  #[serde(default)]
  pub pools: Vec<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ZipExportProgress {
  pub current: u32,
  pub total: u32,
  pub filename: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PoolSyncProgress {
  pub running: bool,
  pub current: usize,
  pub total: usize,
  pub message: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct SyncStatus {
  pub running: bool,
  pub cancelled: bool,
  pub max_new_downloads: Option<u32>,

  pub scanned_pages: u32,
  pub scanned_posts: u32,
  pub skipped_existing: u32,

  pub new_attempted: u32,
  pub downloaded_ok: u32,
  pub failed_downloads: u32,
  pub unavailable: u32,

  pub last_error: Option<String>,
  pub started_at: Option<String>,
}

#[derive(Serialize)]
pub struct UnavailableDto {
  pub source: String,
  pub source_id: String,
  pub seen_at: String,
  pub reason: String,
  pub sources: Vec<String>,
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
}

static POOL_POST_CACHE: LazyLock<Mutex<HashMap<i64, Vec<PoolPostMeta>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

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

    Some(PoolPostMeta {
        source_id: id.to_string(),
        file_url: file_url.to_string(),
        cover_url: if cover_url.is_empty() { file_url.to_string() } else { cover_url.to_string() },
        ext,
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

#[derive(Serialize, Clone, Default)]
pub struct MaintenanceProgress {
    pub running: bool,
    pub current: u32,
    pub total: u32,
    pub message: String,
    pub started_at: Option<String>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct DeletedPostInfo {
    pub post_id: i64,
    pub item_id: i64,
    pub reason: String,
    pub tag_applied: String,
}

pub struct MaintenanceState {
    pub deleted_check: Mutex<MaintenanceProgress>,
    pub deleted_results: Mutex<Vec<DeletedPostInfo>>,
    pub metadata_update: Mutex<MaintenanceProgress>,
    pub fa_upgrade: Mutex<MaintenanceProgress>,
    pub cancel_requested: Mutex<bool>,
}

impl Default for MaintenanceState {
    fn default() -> Self {
        Self {
            deleted_check: Mutex::new(MaintenanceProgress::default()),
            deleted_results: Mutex::new(Vec::new()),
            metadata_update: Mutex::new(MaintenanceProgress::default()),
            fa_upgrade: Mutex::new(MaintenanceProgress::default()),
            cancel_requested: Mutex::new(false),
        }
    }
}

fn strip_html_tags(input: &str) -> String {
    let mut result = String::new();
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => { in_tag = false; result.push(' '); }
            _ if !in_tag => result.push(ch),
            _ => {}
        }
    }
    // Collapse whitespace and trim
    result.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_deletion_reason(html: &str) -> String {
    let lower = html.to_lowercase();

    // ── Strategy 1: Find bottom-notices section ──
    let section_start = lower.find("bottom-notices")
        .or_else(|| lower.find("this post was deleted"))
        .or_else(|| lower.find("notice-warning"));

    if let Some(start) = section_start {
        let chunk_end = (start + 3000).min(html.len());
        let chunk = &html[start..chunk_end];
        let chunk_lower = chunk.to_lowercase();

        // Look for "Reason:" (may be inside tags like <b>Reason:</b> or plain text)
        if let Some(reason_idx) = chunk_lower.find("reason:") {
            let after_reason = &chunk[reason_idx + 7..];
            let after_lower = after_reason.to_lowercase();

            let end = after_lower.find("</p>")
                .or_else(|| after_lower.find("<br"))
                .or_else(|| after_lower.find("</div>"))
                .or_else(|| after_lower.find("</span>"))
                .or_else(|| after_lower.find("</li>"))
                .unwrap_or(after_reason.len().min(500));

            let text = strip_html_tags(&after_reason[..end]);
            if !text.is_empty() {
                // Remove trailing "- Username - X days ago" if present
                return clean_reason_suffix(&text);
            }
        }
    }

    // ── Strategy 2: Look for [DELETION] marker ──
    if let Some(idx) = lower.find("[deletion]") {
        let after = &html[idx + 10..];
        let after_lower = after.to_lowercase();
        let end = after_lower.find("</p>")
            .or_else(|| after_lower.find("<br"))
            .or_else(|| after_lower.find("</div>"))
            .or_else(|| after_lower.find("\n"))
            .unwrap_or(after.len().min(500));

        let text = strip_html_tags(&after[..end]);
        if !text.is_empty() {
            return clean_reason_suffix(&text);
        }
    }

    // ── Strategy 3: Broad search for "Reason:" anywhere ──
    if let Some(reason_idx) = lower.find("reason:") {
        // Make sure this isn't in a script/style tag
        let before = &lower[..reason_idx];
        let in_script = before.rfind("<script").unwrap_or(0) > before.rfind("</script").unwrap_or(0);
        let in_style = before.rfind("<style").unwrap_or(0) > before.rfind("</style").unwrap_or(0);

        if !in_script && !in_style {
            let after = &html[reason_idx + 7..];
            let after_lower = after.to_lowercase();
            let end = after_lower.find("</p>")
                .or_else(|| after_lower.find("<br"))
                .or_else(|| after_lower.find("</div>"))
                .or_else(|| after_lower.find("\n"))
                .unwrap_or(after.len().min(500));

            let text = strip_html_tags(&after[..end]);
            if !text.is_empty() {
                return clean_reason_suffix(&text);
            }
        }
    }

    "Unknown reason".to_string()
}

fn clean_reason_suffix(text: &str) -> String {
    let trimmed = text.trim();
    // Remove trailing patterns like " - Username - 9 days ago"
    // Look for " - " followed by something containing "ago"
    if let Some(last_dash) = trimmed.rfind(" - ") {
        let after_last = &trimmed[last_dash + 3..];
        if after_last.contains("ago") || after_last.contains("day")
            || after_last.contains("hour") || after_last.contains("minute")
            || after_last.contains("second") || after_last.contains("month")
            || after_last.contains("year") || after_last.contains("week")
        {
            let before = &trimmed[..last_dash];
            // There might be another " - Username" before the timestamp
            if let Some(prev_dash) = before.rfind(" - ") {
                return before[..prev_dash].trim().to_string();
            }
            return before.trim().to_string();
        }
    }
    trimmed.to_string()
}

fn categorize_deletion_reason(reason: &str) -> &'static str {
    let lower = reason.to_lowercase();

    if lower.contains("ai assisted") || lower.contains("ai generated")
        || lower.contains("ai-assisted") || lower.contains("ai-generated")
        || lower.contains("artificial intelligence")
        || (lower.contains("irrelevant") && lower.contains("ai"))
    {
        "ai_generated"
    } else if lower.contains("artist request") || lower.contains("character owner")
        || lower.contains("takedown") || lower.contains("artist's request")
        || lower.contains("requested removal") || lower.contains("artists request")
        || lower.contains("owner request")
    {
        "artist_requested_deletion"
    } else if lower.contains("paysite") || lower.contains("commercial content")
        || lower.contains("paid content") || lower.contains("paywalled")
    {
        "paysite_content"
    } else if lower.contains("inferior") || lower.contains("duplicate")
        || lower.contains("better version") || lower.contains("replaced")
    {
        "inferior_version"
    } else {
        "deleted_on_e621"
    }
}


#[tauri::command]
pub fn e621_unavailable_list(app: AppHandle, limit: u32) -> Result<Vec<UnavailableDto>, String> {
  with_db(&app, |conn| {

    let mut stmt = conn.prepare(
      r#"
      SELECT source, source_id, seen_at, reason, sources_json
      FROM unavailable_posts
      ORDER BY seen_at DESC
      LIMIT ?
      "#
    ).map_err(|e| e.to_string())?;

    let rows = stmt.query_map([limit], |r| {
      let sources_json: String = r.get(4)?;
      let sources: Vec<String> = serde_json::from_str(&sources_json).unwrap_or_default();

      Ok(UnavailableDto {
        source: r.get(0)?,
        source_id: r.get(1)?,
        seen_at: r.get(2)?,
        reason: r.get(3)?,
        sources,
      })
    }).map_err(|e| e.to_string())?;

    let mut out = vec![];
    for row in rows {
      out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
  })
}

#[tauri::command]
pub fn e621_clear_unavailable(app: AppHandle) -> Result<(), String> {
  with_db(&app, |conn| {
    conn.execute("DELETE FROM unavailable_posts", [])
      .map_err(|e| e.to_string())?;
    Ok(())
  })
}

#[derive(Default)]
pub struct SyncState {
  pub status: SyncStatus,
  pub cancel_requested: bool,
  pub cancel_flag: Arc<AtomicBool>,
}

#[tauri::command]
pub fn get_config(app: AppHandle) -> Result<config::AppConfig, String> {
  config::load_config(&app)
}

#[tauri::command]
pub fn set_library_root(app: AppHandle, library_root: String) -> Result<Status, String> {
  let root = PathBuf::from(&library_root);

  if !root.exists() {
    return Err("Selected library root does not exist".into());
  }
  if !root.is_dir() {
    return Err("Selected library root is not a directory".into());
  }

  // Test write permission
  let test_file = root.join(".tailburrow_write_test");
  if let Err(e) = std::fs::write(&test_file, b"test") {
    return Err(format!("Cannot write to selected directory: {}", e));
  }
  let _ = std::fs::remove_file(&test_file);

  library::ensure_layout(&root)?;

  // Initialize secrets inside the library folder
  crate::secrets::init(root.clone());

  let pool = app.state::<db::DbPool>();
  pool.set_path(library::db_path(&root))?;

  // allow file access for chosen library root
  if let Err(e) = app.fs_scope().allow_directory(&root, true) {
    return Err(format!("Failed to allow directory in fs scope: {e}"));
  }
  // allow asset:// serving for convertFileSrc(...) including media cache subdirs
  if let Err(e) = library::allow_asset_dirs(&app, &root) {
    return Err(format!("Failed to allow directory in asset protocol scope: {e}"));
  }
  app.state::<crate::media_server::MediaServer>().set_root(Some(root.clone()));

  let mut cfg = config::load_config(&app)?;
  cfg.library_root = Some(library_root);
  config::save_config(&app, &cfg)?;

  Ok(Status {
    ok: true,
    message: "Library root set and DB initialized".into(),
  })
}

#[tauri::command]
pub async fn add_e621_post(app: AppHandle, post: E621PostInput) -> Result<Status, String> {
    let root = get_root(&app)?;
    library::ensure_layout(&root)?;

    // ── Dedup checks (need their own connection) ──
    let dedup_conn = db::open(&library::db_path(&root))?;
    db::init_schema(&dedup_conn)?;

    let exists: i64 = dedup_conn
        .query_row(
            "SELECT COUNT(*) FROM items WHERE source='e621' AND source_id=? AND trashed_at IS NULL",
            params![post.id.to_string()],
            |r: &Row| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    if exists > 0 {
        return Ok(Status { ok: true, message: "Already downloaded".into() });
    }

    if let Some(md5) = &post.file_md5 {
        let md5_exists: i64 = dedup_conn
            .query_row(
                "SELECT COUNT(*) FROM items WHERE md5=? AND trashed_at IS NULL",
                params![md5],
                |r: &Row| r.get(0),
            )
            .map_err(|e| e.to_string())?;

        if md5_exists > 0 {
            return Ok(Status { ok: true, message: "Already downloaded (md5 match)".into() });
        }
    }

    // Drop the dedup connection before downloading
    drop(dedup_conn);

    // ── Build filename ──
    let primary_artist = sanitize_slug(&pick_primary_artist(&post.tags.artist));
    let ext = post.file_ext.trim().to_lowercase();

    if ext.is_empty() {
        return Err("Missing file_ext from e621".into());
    }

    let base = format!("{primary_artist}_e621_{}.{}", post.id, ext);
    let media_dir = root.join("media");
    let mut filename = base.clone();
    let mut dest_path = media_dir.join(&filename);

    let mut n = 1;
    while dest_path.exists() {
        filename = format!("{primary_artist}_e621_{}_dup{}.{}", post.id, n, ext);
        dest_path = media_dir.join(&filename);
        n += 1;
    }

    // ── Download to temp file ──
    let tmp_dir = root.join(".cache").join("tmp");
    fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let tmp_path = tmp_dir.join(format!("{filename}.part"));

    let client = reqwest::Client::new();
    let resp = client
        .get(&post.file_url)
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (local archiver)"))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("Download failed: HTTP {}", resp.status()));
    }

    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    let mut file = fs::File::create(&tmp_path).map_err(|e| e.to_string())?;
    file.write_all(&bytes).map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;

    fs::rename(&tmp_path, &dest_path).map_err(|e| e.to_string())?;

    // ── DB insert (with cleanup on failure) ──
    let cleanup_path = dest_path.clone();
    let db_result = (|| -> Result<(), String> {
        let file_rel = format!("media/{}", filename.replace('\\', "/"));
        generate_and_save_thumb(&root, &file_rel);

        let added_at = Utc::now().to_rfc3339();

        let mut conn = db::open(&library::db_path(&root))?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        tx.execute(
            r#"
            INSERT INTO items(source, source_id, md5, remote_url, file_rel, ext, rating, fav_count, score_total, created_at, added_at, primary_artist)
            VALUES('e621', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
            params![
                post.id.to_string(),
                post.file_md5,
                post.file_url,
                file_rel,
                ext,
                post.rating,
                post.fav_count,
                post.score_total,
                post.created_at,
                added_at,
                primary_artist
            ],
        ).map_err(|e| e.to_string())?;

        let item_id = tx.last_insert_rowid();

        insert_tags_for_item(&tx, item_id, &post.tags)?;

        for u in &post.sources {
            let sid = upsert_source(&tx, u)?;
            tx.execute(
                "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?, ?)",
                params![item_id, sid],
            ).map_err(|e| e.to_string())?;
        }

        for pid in &post.pools {
            tx.execute(
                "INSERT OR IGNORE INTO post_pools(source_id, pool_id) VALUES(?,?)",
                params![post.id.to_string(), pid],
            ).ok();
        }
        tx.execute(
            "INSERT OR IGNORE INTO pool_scan_log(source_id) VALUES(?)",
            params![post.id.to_string()],
        ).ok();

        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    })();

    if let Err(e) = db_result {
        let _ = fs::remove_file(&cleanup_path);
        return Err(e);
    }

    // Automatically sync any newly discovered comic pools in the background
    if !post.pools.is_empty() {
        let app_clone = app.clone();
        let pool_ids = post.pools.clone();
        tauri::async_runtime::spawn(async move {
            let _ = sync_new_pools_to_cache(&app_clone, &pool_ids).await;
        });
    }

    Ok(Status { ok: true, message: "Downloaded into library".into() })
}

#[derive(Serialize)]
pub struct E621CredInfo {
  pub username: Option<String>,
  pub has_api_key: bool,
}

fn load_e621_creds() -> Result<(String, String), String> {
  let username = crate::secrets::get_secret("e621_username")?
    .ok_or("e621 username not set")?;
  let api_key = crate::secrets::get_secret("e621_api_key")?
    .ok_or("e621 api key not set")?;
  Ok((username, api_key))
}

fn upsert_unavailable(
  conn: &Connection,
  source: &str,
  source_id: &str,
  reason: &str,
  sources: Vec<String>,
) -> Result<(), String> {
  let seen_at = Utc::now().to_rfc3339();
  let sources_json = serde_json::to_string(&sources).map_err(|e| e.to_string())?;

  conn.execute(
    r#"
    INSERT INTO unavailable_posts(source, source_id, seen_at, reason, sources_json)
    VALUES(?, ?, ?, ?, ?)
    ON CONFLICT(source, source_id)
    DO UPDATE SET seen_at=excluded.seen_at, reason=excluded.reason, sources_json=excluded.sources_json
    "#,
    params![source, source_id, seen_at, reason, sources_json],
  ).map_err(|e| e.to_string())?;

  Ok(())
}

#[tauri::command]
pub fn e621_get_cred_info() -> Result<E621CredInfo, String> {
  let username = crate::secrets::get_secret("e621_username")?;
  let has_api_key = crate::secrets::get_secret("e621_api_key")?.is_some();
  Ok(E621CredInfo { username, has_api_key })
}

#[tauri::command]
pub fn e621_set_credentials(username: String, api_key: String) -> Result<Status, String> {
  let u = username.trim();
  if u.is_empty() {
    return Err("Username cannot be empty".into());
  }

  crate::secrets::set_secret("e621_username", u)?;

  if !api_key.trim().is_empty() {
    crate::secrets::set_secret("e621_api_key", api_key.trim())?;
  }

  Ok(Status { ok: true, message: "Saved e621 credentials".into() })
}

async fn verify_e621_credentials_impl(username: &str, api_key: &str) -> Result<Status, String> {
  let u = username.trim();
  let k = api_key.trim();
  if u.is_empty() || k.is_empty() {
    return Err("Username and API key are required.".into());
  }

  let client = reqwest::Client::builder()
    .timeout(std::time::Duration::from_secs(15))
    .connect_timeout(std::time::Duration::from_secs(10))
    .build()
    .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

  let resp = client
    .get("https://e621.net/favorites.json")
    .basic_auth(u, Some(k))
    .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (auth)"))
    .query(&[("limit", "1")])
    .send()
    .await
    .map_err(|e| {
      if e.is_timeout() {
        "Timed out trying to reach e621. Check your internet connection and try again.".to_string()
      } else if e.is_connect() {
        "Could not connect to e621. Check your internet connection.".to_string()
      } else {
        format!("Network error while verifying credentials: {e}")
      }
    })?;

  let status = resp.status();
  if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
    return Err("Invalid e621 username or API key. Double-check your credentials and try again.".into());
  }
  if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
    return Err("Rate limited by e621. Please wait a moment and try again.".into());
  }
  if !status.is_success() {
    return Err(format!("e621 verification failed: HTTP {}", status));
  }

  // Ensure we actually received valid JSON (not an HTML error/challenge page)
  let _: serde_json::Value = resp
    .json()
    .await
    .map_err(|_| "Unexpected response from e621 while verifying credentials.".to_string())?;

  Ok(Status { ok: true, message: "Connected to e621 successfully".into() })
}

#[tauri::command]
pub async fn e621_verify_credentials(username: String, api_key: String) -> Result<Status, String> {
  verify_e621_credentials_impl(&username, &api_key).await
}

#[tauri::command]
pub async fn e621_test_connection() -> Result<Status, String> {
  let (username, api_key) = load_e621_creds()?;
  verify_e621_credentials_impl(&username, &api_key).await
}

#[tauri::command]
pub async fn e621_fetch_posts(tags: String, limit: u32, page: Option<String>) -> Result<serde_json::Value, String> {
  let (username, api_key) = load_e621_creds()?;

  let client = reqwest::Client::new();
  let mut req = client
    .get("https://e621.net/posts.json")
    .basic_auth(username, Some(api_key))
    .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (feeds)"))
    .query(&[("tags", tags), ("limit", limit.to_string()), ("mode", "extended".to_string())]);

  if let Some(p) = page {
    req = req.query(&[("page", p)]);
  }

  let resp = req.send().await.map_err(|e| e.to_string())?;
  if !resp.status().is_success() {
    return Err(format!("e621 error: HTTP {}", resp.status()));
  }

  let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
  Ok(serde_json::json!({ "posts": crate::e621::normalized_posts(&json) }))
}

#[tauri::command]
pub fn e621_sync_status(state: tauri::State<'_, Arc<Mutex<SyncState>>>) -> Result<SyncStatus, String> {
  let st = state.lock().map_err(|_| "Sync state lock poisoned")?;
  Ok(st.status.clone())
}

#[tauri::command]
pub fn e621_sync_cancel(state: tauri::State<'_, Arc<Mutex<SyncState>>>) -> Result<Status, String> {
  let mut st = state.lock().map_err(|_| "Sync state lock poisoned")?;
  st.cancel_requested = true;
  st.status.cancelled = true;
  st.cancel_flag.store(true, Ordering::SeqCst);
  Ok(Status { ok: true, message: "Cancel requested".into() })
}

/// Synchronous version of post download + DB insert for use in background threads.
/// Streams the download in chunks so cancellation interrupts large files immediately.
fn download_and_insert_e621_post(
    app: &AppHandle,
    client: &reqwest::blocking::Client,
    post: &E621PostInput,
    cancel_flag: Option<&AtomicBool>,
) -> Result<(), String> {
    let is_cancelled = || cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed));
    if is_cancelled() {
        return Err(SYNC_CANCELLED_ERR.into());
    }

    let root = get_root(app)?;
    library::ensure_layout(&root)?;

    // ── Dedup check (read-only connection) ──
    let conn = db::open_reader(&library::db_path(&root))?;

    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM items WHERE source='e621' AND source_id=? AND trashed_at IS NULL",
            params![post.id.to_string()],
            |r: &Row| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    if exists > 0 {
        return Ok(());
    }

    if let Some(ref md5) = post.file_md5 {
        let md5_exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM items WHERE md5=? AND trashed_at IS NULL",
                params![md5],
                |r: &Row| r.get(0),
            )
            .map_err(|e| e.to_string())?;

        if md5_exists > 0 {
            return Ok(());
        }
    }

    drop(conn);

    // ── Build filename ──
    let primary_artist = sanitize_slug(&pick_primary_artist(&post.tags.artist));
    let ext = post.file_ext.trim().to_lowercase();

    if ext.is_empty() {
        return Err("Missing file_ext".into());
    }

    let base = format!("{primary_artist}_e621_{}.{}", post.id, ext);
    let media_dir = root.join("media");
    let mut filename = base.clone();
    let mut dest_path = media_dir.join(&filename);

    let mut n = 1;
    while dest_path.exists() {
        filename = format!("{primary_artist}_e621_{}_dup{}.{}", post.id, n, ext);
        dest_path = media_dir.join(&filename);
        n += 1;
    }

    // ── Download (streamed in 64KB chunks with immediate cancel checks) ──
    let tmp_dir = root.join(".cache").join("tmp");
    fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let tmp_path = tmp_dir.join(format!("{filename}.part"));

    let mut resp = client
        .get(&post.file_url)
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (local archiver)"))
        .send()
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("Download failed: HTTP {}", resp.status()));
    }

    let write_res: Result<(), String> = (|| {
        let mut file = fs::File::create(&tmp_path).map_err(|e| e.to_string())?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            if is_cancelled() {
                return Err(SYNC_CANCELLED_ERR.into());
            }
            let read_n = resp.read(&mut buf).map_err(|e| e.to_string())?;
            if read_n == 0 {
                break;
            }
            file.write_all(&buf[..read_n]).map_err(|e| e.to_string())?;
        }
        file.flush().map_err(|e| e.to_string())?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    if is_cancelled() {
        let _ = fs::remove_file(&tmp_path);
        return Err(SYNC_CANCELLED_ERR.into());
    }

    fs::rename(&tmp_path, &dest_path).map_err(|e| e.to_string())?;

    // ── DB insert ──
    let cleanup_path = dest_path.clone();
    let db_result = (|| -> Result<(), String> {
        let file_rel = format!("media/{}", filename.replace('\\', "/"));
        if !is_cancelled() {
            generate_and_save_thumb(&root, &file_rel);
        }

        let added_at = Utc::now().to_rfc3339();

        let mut conn = db::open(&library::db_path(&root))?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        tx.execute(
            r#"
            INSERT INTO items(source, source_id, md5, remote_url, file_rel, ext, rating, fav_count, score_total, created_at, added_at, primary_artist)
            VALUES('e621', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
            params![
                post.id.to_string(),
                post.file_md5,
                post.file_url,
                file_rel,
                ext,
                post.rating,
                post.fav_count,
                post.score_total,
                post.created_at,
                added_at,
                primary_artist
            ],
        ).map_err(|e| e.to_string())?;

        let item_id = tx.last_insert_rowid();

        insert_tags_for_item(&tx, item_id, &post.tags)?;

        for u in &post.sources {
            let sid = upsert_source(&tx, u)?;
            tx.execute(
                "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?, ?)",
                params![item_id, sid],
            ).map_err(|e| e.to_string())?;
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    })();

    if let Err(e) = db_result {
        let _ = fs::remove_file(&cleanup_path);
        return Err(e);
    }

    Ok(())
}

#[tauri::command]
pub fn e621_sync_start(
  app: AppHandle,
  state: tauri::State<'_, Arc<Mutex<SyncState>>>,
  max_new_downloads: Option<u32>,
  force_full_sync: Option<bool>,
) -> Result<Status, String> {
  let cancel_flag = {
    let mut st = state.lock().map_err(|_| "Sync state lock poisoned")?;
    if st.status.running {
      return Err("Sync already running".into());
    }
    st.cancel_requested = false;
    st.cancel_flag.store(false, Ordering::SeqCst);
    st.status = SyncStatus {
      running: true,
      cancelled: false,
      max_new_downloads,
      started_at: Some(Utc::now().to_rfc3339()),
      ..Default::default()
    };
    st.cancel_flag.clone()
  };

  let app2 = app.clone();
  let state2 = state.inner().clone();

  std::thread::spawn(move || {
    let result: Result<(), String> = (|| {
      let root = get_root(&app2)?;
      let mut conn = db::open(&library::db_path(&root))?;
      db::init_schema(&conn)?;

      // Load creds from secrets store
      let (username, api_key) = load_e621_creds()?;

      let client = reqwest::blocking::Client::builder()
          .connect_timeout(std::time::Duration::from_secs(10))
          .timeout(std::time::Duration::from_secs(30))
          .build()
          .unwrap_or_else(|_| reqwest::blocking::Client::new());
      let download_client = reqwest::blocking::Client::builder()
          .connect_timeout(std::time::Duration::from_secs(10))
          .timeout(std::time::Duration::from_secs(60))
          .build()
          .unwrap_or_else(|_| reqwest::blocking::Client::new());

      let mut page: u32 = 1;
      let mut consecutive_existing: u32 = 0;
      const EARLY_STOP_THRESHOLD: u32 = 320; // Stop after 4 full pages of existing items
      let mut discovered_pool_ids: std::collections::HashSet<i64> = std::collections::HashSet::new();

      loop {
        if cancel_flag.load(Ordering::Relaxed) {
          break;
        }

        // stop if hit max
        {
          let st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
          if let Some(maxn) = st.status.max_new_downloads {
            if st.status.new_attempted >= maxn {
              break;
            }
          }
        }

        // fetch favorites page (uses /favorites.json — ordered by favorite date, newest first)
        let resp = client
          .get("https://e621.net/favorites.json")
          .basic_auth(&username, Some(&api_key))
          .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (sync)"))
          .query(&[
            ("limit", "80"),
            ("page", &page.to_string()),
            ("mode", "extended"),
          ])
          .send()
          .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
          return Err(format!("e621 sync API error: HTTP {}", resp.status()));
        }

        let json: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
        let posts = crate::e621::normalized_posts(&json);

        {
          let mut st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
          st.status.scanned_pages += 1;
        }

        if cancel_flag.load(Ordering::Relaxed) || posts.is_empty() {
          break;
        }

        // Batch all pool associations & scan log writes for this page in a single transaction
        // instead of 160 individual auto-commit transactions per page.
        {
          if let Ok(tx) = conn.transaction() {
            for p in &posts {
              let post_id = p.get("id").and_then(|x| x.as_i64()).unwrap_or(0);
              if post_id == 0 {
                continue;
              }
              if let Some(pools_arr) = p.get("pools").and_then(|v| v.as_array()) {
                for pv in pools_arr {
                  if let Some(pid) = pv.as_i64() {
                    discovered_pool_ids.insert(pid);
                    tx.execute(
                      "INSERT OR IGNORE INTO post_pools(source_id, pool_id) VALUES(?,?)",
                      params![post_id.to_string(), pid],
                    ).ok();
                  }
                }
              }
              tx.execute(
                "INSERT OR IGNORE INTO pool_scan_log(source_id) VALUES(?)",
                params![post_id.to_string()],
              ).ok();
            }
            let _ = tx.commit();
          }
        }

        // e621 API rules: max 2 requests/second (interruptible on cancel)
        if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
          break;
        }

        for p in posts {
          if cancel_flag.load(Ordering::Relaxed) {
            break;
          }

          {
            let mut st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
            st.status.scanned_posts += 1;
          }

          let post_id = p.get("id").and_then(|x| x.as_i64()).unwrap_or(0);
          if post_id == 0 {
            continue;
          }

          let post_pools_vec: Vec<i64> = p
            .get("pools")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|pv| pv.as_i64()).collect())
            .unwrap_or_default();

          // already downloaded check by (source,id)
          let exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM items WHERE source='e621' AND source_id=? AND trashed_at IS NULL",
            params![post_id.to_string()],
            |r: &Row| r.get(0),
          ).map_err(|e| e.to_string())?;

          if exists > 0 {
            let mut st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
            st.status.skipped_existing += 1;
            consecutive_existing += 1;
            continue;
          }

          // md5 check (optional)
          let md5 = p.get("file").and_then(|f| f.get("md5")).and_then(|m| m.as_str()).map(|s| s.to_string());
          if let Some(ref m) = md5 {
            let md5_exists: i64 = conn.query_row(
              "SELECT COUNT(*) FROM items WHERE md5=? AND trashed_at IS NULL",
              params![m],
              |r: &Row| r.get(0),
            ).map_err(|e| e.to_string())?;
            if md5_exists > 0 {
              let mut st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
              st.status.skipped_existing += 1;
              consecutive_existing += 1;
              continue;
            }
          }

          // stop after N new downloads (attempted)
          {
            let st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
            if let Some(maxn) = st.status.max_new_downloads {
              if st.status.new_attempted >= maxn {
                break;
              }
            }
          }

          // file.url might be missing for deleted/blocked
          let file_url = p.get("file").and_then(|f| f.get("url")).and_then(|u| u.as_str()).map(|s| s.to_string());
          let file_ext = p.get("file").and_then(|f| f.get("ext")).and_then(|u| u.as_str()).unwrap_or("").to_string();

          let sources: Vec<String> = p.get("sources")
            .and_then(|s| s.as_array())
            .map(|arr| arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();

          if file_url.is_none() {
            upsert_unavailable(&conn, "e621", &post_id.to_string(), "missing_file_url", sources)?;
            let mut st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
            st.status.unavailable += 1;
            continue;
          }

          // convert to your existing E621PostInput and reuse download_and_insert_e621_post
          let tags_obj = p.get("tags").cloned().unwrap_or(serde_json::Value::Null);

          let vec_from = |k: &str| -> Vec<String> {
            tags_obj.get(k)
              .and_then(|v| v.as_array())
              .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
              .unwrap_or_default()
          };

          let post_input = E621PostInput {
            id: post_id,
            file_url: file_url.clone().unwrap(),
            file_ext,
            file_md5: md5.clone(),
            rating: p.get("rating").and_then(|x| x.as_str()).map(|s| s.to_string()),
            fav_count: p.get("fav_count").and_then(|x| x.as_i64()),
            score_total: p.get("score").and_then(|s| s.get("total")).and_then(|x| x.as_i64()),
            created_at: p.get("created_at").and_then(|x| x.as_str()).map(|s| s.to_string()),
            sources,
            tags: E621Tags {
              general: vec_from("general"),
              species: vec_from("species"),
              character: vec_from("character"),
              artist: vec_from("artist"),
              meta: vec_from("meta"),
              lore: vec_from("lore"),
              copyright: vec_from("copyright"),
            },
            pools: post_pools_vec,
          };

          consecutive_existing = 0; // Reset — we found a new post

          {
            let mut st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
            st.status.new_attempted += 1;
          }
          match download_and_insert_e621_post(&app2, &download_client, &post_input, Some(&cancel_flag)) {
            Ok(_) => {
              let mut st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
              st.status.downloaded_ok += 1;
            }
            Err(err) if err == SYNC_CANCELLED_ERR => {
              break;
            }
            Err(err) => {
              upsert_unavailable(&conn, "e621", &post_id.to_string(), "download_failed", file_url.is_some().then(|| vec![]).unwrap_or_default())?;
              let mut st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
              st.status.failed_downloads += 1;
              st.status.last_error = Some(err);
            }
          }

          // e621 API rules: max 2 requests/second (interruptible on cancel)
          if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
            break;
          }
        }

        // Early stop: if 4 consecutive pages were all existing, we've caught up (unless force_full_sync)
        if !force_full_sync.unwrap_or(false) && consecutive_existing >= EARLY_STOP_THRESHOLD {
          break;
        }

        page += 1;
      }

      // Automatically fetch metadata for any newly discovered pools right after syncing posts
      if !cancel_flag.load(Ordering::Relaxed) && !discovered_pool_ids.is_empty() {
        let mut pool_ids: Vec<i64> = discovered_pool_ids.into_iter().collect();
        pool_ids.sort_unstable();
        let _ = tauri::async_runtime::block_on(sync_new_pools_to_cache(&app2, &pool_ids));
      }

      Ok(())
    })();

    // mark finished
    let mut st = state2.lock().ok();
    if let Some(ref mut st) = st {
      st.status.running = false;
      if let Err(e) = result {
        st.status.last_error = Some(e);
      }
    }
  });

  Ok(Status { ok: true, message: "Sync started".into() })
}

#[tauri::command]
pub async fn e621_favorite(post_id: i64) -> Result<Status, String> {
  let (username, api_key) = load_e621_creds()?;

  let client = reqwest::Client::new();
  let resp = client
    .post("https://e621.net/favorites.json")
    .basic_auth(username, Some(api_key))
    .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (favorite)"))
    .header("Content-Type", "application/x-www-form-urlencoded")
    .body(format!("post_id={}", post_id))
    .send()
    .await
    .map_err(|e| e.to_string())?;

  if !resp.status().is_success() && resp.status().as_u16() != 422 {
    return Err(format!("Favorite failed: HTTP {}", resp.status()));
  }

  Ok(Status { ok: true, message: "Favorited on e621".into() })
}

#[tauri::command]
pub fn fa_set_credentials(a: String, b: String) -> Result<(), String> {
  crate::secrets::set_secret("fa_cookie_a", &a)?;
  crate::secrets::set_secret("fa_cookie_b", &b)?;
  Ok(())
}

#[derive(serde::Serialize)]
pub struct FaCredInfo {
    pub has_creds: bool,
}

#[tauri::command]
pub fn fa_get_cred_info() -> Result<FaCredInfo, String> {
  let has_a = crate::secrets::get_secret("fa_cookie_a")?.is_some();
  let has_b = crate::secrets::get_secret("fa_cookie_b")?.is_some();
  Ok(FaCredInfo { has_creds: has_a && has_b })
}

#[tauri::command]
pub fn fa_start_sync(app: tauri::AppHandle, limit: Option<u32>) -> Result<(), String> {
  let a = crate::secrets::get_secret("fa_cookie_a")?
    .ok_or("FA cookie A not set")?;
  let b = crate::secrets::get_secret("fa_cookie_b")?
    .ok_or("FA cookie B not set")?;

  let stop_after = limit.unwrap_or(0);

  tauri::async_runtime::spawn(async move {
    crate::fa::run_sync(app, a, b, stop_after).await;
  });

  Ok(())
}

#[tauri::command]
pub async fn get_trash_count(app: tauri::AppHandle) -> Result<u32, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        let count: u32 = conn.query_row(
            "SELECT COUNT(*) FROM items WHERE trashed_at IS NOT NULL",
            [],
            |row| row.get(0),
        ).unwrap_or(0);
        Ok(count)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_trashed_items(app: tauri::AppHandle, safe_mode: Option<bool>) -> Result<Vec<ItemDto>, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
      let (root, conn) = open_reader_for_app(&app)?;
      let sql = if safe_only {
          r#"
          SELECT
            i.item_id, i.source, i.source_id, i.remote_url, i.file_rel, i.ext,
            i.rating, i.fav_count, i.score_total, i.created_at, i.added_at,
            '', '', '' -- We don't need tags/sources for the trash view usually
          FROM items i
          WHERE i.trashed_at IS NOT NULL AND i.rating = 's'
          ORDER BY i.trashed_at DESC
          "#
      } else {
          r#"
          SELECT
            i.item_id, i.source, i.source_id, i.remote_url, i.file_rel, i.ext,
            i.rating, i.fav_count, i.score_total, i.created_at, i.added_at,
            '', '', '' -- We don't need tags/sources for the trash view usually
          FROM items i
          WHERE i.trashed_at IS NOT NULL
          ORDER BY i.trashed_at DESC
          "#
      };
      let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;

      let media_server = app.state::<crate::media_server::MediaServer>().inner().clone();
      let thumb_cache_dir = root.join(".cache").join("thumbs");
      let rows = stmt.query_map([], |r| {
          let file_rel: String = r.get(4)?;
          let file_abs = root.join(&file_rel);
          let ext: Option<String> = r.get(5)?;
          let thumb_abs = existing_thumb_abs(&thumb_cache_dir, &file_rel);
          let media_url = video_url_for(&media_server, &root, &file_abs, ext.as_deref());
          
          Ok(ItemDto {
              item_id: r.get(0)?,
              source: r.get(1)?,
              source_id: r.get(2)?,
              remote_url: r.get(3)?,
              file_rel: file_rel,
              file_abs: file_abs.to_string_lossy().to_string(),
              thumb_abs,
              media_url,
              ext,
              rating: r.get(6)?,
              fav_count: r.get(7)?,
              score_total: r.get(8)?,
              timestamp: r.get(9)?,
              added_at: r.get(10)?,
              tags_general: vec![],
              tags_artist: vec![],
              tags_copyright: vec![],
              tags_character: vec![],
              tags_species: vec![],
              tags_meta: vec![],
              tags_lore: vec![],
              sources: vec![],
          })
      }).map_err(|e| e.to_string())?;

      let mut out = vec![];
      for row in rows {
          out.push(row.map_err(|e| e.to_string())?);
      }
      Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn restore_item(app: tauri::AppHandle, item_id: i64) -> Result<(), String> {
    let root = get_root(&app)?;
    with_db(&app, |conn| {
        // Check the file still exists on disk before restoring
        let file_rel: String = conn.query_row(
            "SELECT file_rel FROM items WHERE item_id = ?",
            [item_id],
            |row| row.get(0),
        ).map_err(|e| e.to_string())?;

        let file_path = root.join(&file_rel);
        if !file_path.exists() {
            return Err(format!("File no longer exists on disk: {}", file_rel));
        }

        conn.execute(
            "UPDATE items SET trashed_at = NULL WHERE item_id = ?",
            [item_id]
        ).map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[tauri::command]
pub fn empty_trash(app: tauri::AppHandle) -> Result<(), String> {
    let root = get_root(&app)?;

    with_db(&app, |conn| {
        let mut stmt = conn.prepare("SELECT file_rel FROM items WHERE trashed_at IS NOT NULL")
            .map_err(|e| e.to_string())?;
        
        let files_to_delete: Vec<String> = stmt.query_map([], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();

        let cache_dir = root.join(".cache").join("thumbs");

        for rel_path in &files_to_delete {
            // Delete the actual file
            let abs_path = root.join(rel_path);
            if abs_path.exists() {
                let _ = std::fs::remove_file(abs_path);
            }

            // Delete the thumbnail (using the same hash method as ensure_thumbnail)
            let name_hash = format!("{:x}", md5::compute(rel_path.as_bytes()));
            let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));
            
            if thumb_path.exists() {
                let _ = std::fs::remove_file(thumb_path);
            }
        }

        conn.execute("DELETE FROM items WHERE trashed_at IS NOT NULL", [])
            .map_err(|e| e.to_string())?;

        Ok(())
    })
}

#[tauri::command]
pub fn fa_sync_status(state: tauri::State<FAState>) -> FASyncStatus {
    state.status.lock().clone()
}

#[tauri::command]
pub fn fa_cancel_sync(state: tauri::State<FAState>) {
    *state.should_cancel.lock() = true;
}

#[tauri::command]
pub fn fa_clear_credentials() -> Result<(), String> {
  crate::secrets::delete_secret("fa_cookie_a")?;
  crate::secrets::delete_secret("fa_cookie_b")?;
  Ok(())
}

// ── Twitter Bookmark Sync ──

#[derive(Serialize)]
pub struct TwitterCredInfo {
    pub has_creds: bool,
}

#[tauri::command]
pub fn twitter_set_credentials(username: String, password: String) -> Result<(), String> {
    crate::secrets::set_secret("twitter_username", &username)?;
    crate::secrets::set_secret("twitter_password", &password)?;
    Ok(())
}

#[tauri::command]
pub fn twitter_get_cred_info() -> Result<TwitterCredInfo, String> {
    let has_u = crate::secrets::get_secret("twitter_username")?.is_some();
    let has_p = crate::secrets::get_secret("twitter_password")?.is_some();
    Ok(TwitterCredInfo { has_creds: has_u && has_p })
}

#[tauri::command]
pub fn twitter_clear_credentials() -> Result<(), String> {
    crate::secrets::delete_secret("twitter_username")?;
    crate::secrets::delete_secret("twitter_password")?;
    Ok(())
}

#[tauri::command]
pub fn twitter_start_sync(app: tauri::AppHandle, limit: Option<u32>) -> Result<(), String> {
    let username = crate::secrets::get_secret("twitter_username")?
        .ok_or("Twitter username not set")?;
    let password = crate::secrets::get_secret("twitter_password")?
        .ok_or("Twitter password not set")?;

    let stop_after = limit.unwrap_or(0);

    tauri::async_runtime::spawn(async move {
        crate::twitter::run_sync(app, username, password, stop_after).await;
    });

    Ok(())
}

#[tauri::command]
pub fn twitter_sync_status(state: tauri::State<'_, crate::twitter::TwitterState>) -> crate::twitter::TwitterSyncStatus {
    state.status.lock().clone()
}

#[tauri::command]
pub fn twitter_cancel_sync(state: tauri::State<'_, crate::twitter::TwitterState>) {
    *state.should_cancel.lock() = true;
}

#[tauri::command]
pub fn clear_library_root(app: tauri::AppHandle) -> Result<(), String> {
    config::save_config(&app, &config::AppConfig { library_root: None })?;

    if let Ok(config_dir) = app.path().app_config_dir() {
        let legacy_path = config_dir.join("config.json");
        if legacy_path.exists() {
            let _ = std::fs::remove_file(&legacy_path);
        }
    }

    let pool = app.state::<db::DbPool>();
    pool.clear();
    app.state::<crate::media_server::MediaServer>().set_root(None);

    Ok(())
}

#[tauri::command]
pub fn update_item_tags(app: tauri::AppHandle, item_id: i64, tags: Vec<String>) -> Result<(), String> {
    with_db(&app, |conn| {
        conn.execute("DELETE FROM item_tags WHERE item_id = ?", [item_id])
            .map_err(|e| e.to_string())?;

        for tag in &tags {
            let clean_tag = tag.trim().to_lowercase();
            if clean_tag.is_empty() { continue; }

            conn.execute(
                "INSERT OR IGNORE INTO tags (name, type) VALUES (?, 'general')",
                [&clean_tag]
            ).map_err(|e| e.to_string())?;

            let tag_id: i64 = conn.query_row(
                "SELECT tag_id FROM tags WHERE name = ?",
                [&clean_tag],
                |row| row.get(0)
            ).map_err(|e| e.to_string())?;

            conn.execute(
                "INSERT INTO item_tags (item_id, tag_id) VALUES (?, ?)",
                [item_id, tag_id]
            ).map_err(|e| e.to_string())?;
        }

        Ok(())
    })
}

#[tauri::command]
pub fn e621_clear_credentials() -> Result<(), String> {
  crate::secrets::delete_secret("e621_username")?;
  crate::secrets::delete_secret("e621_api_key")?;
  Ok(())
}

#[tauri::command]
pub fn copy_library_image(app: tauri::AppHandle, item_id: i64) -> Result<(), String> {
  let root = get_root(&app)?;
  let file_rel: String = with_db(&app, |conn| {
    conn.query_row(
      "SELECT file_rel FROM items WHERE item_id = ? AND trashed_at IS NULL",
      params![item_id],
      |row| row.get(0),
    )
    .map_err(|e| format!("Item not found: {}", e))
  })?;

  let path = root.join(&file_rel);
  let bytes = fs::read(&path)
    .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
  let rgba = image::load_from_memory(&bytes)
    .map_err(|e| format!("Failed to decode image: {}", e))?
    .to_rgba8();
  let (width, height) = (rgba.width() as usize, rgba.height() as usize);

  let mut clipboard = arboard::Clipboard::new()
    .map_err(|e| format!("Clipboard unavailable: {}", e))?;
  clipboard
    .set_image(arboard::ImageData {
      width,
      height,
      bytes: std::borrow::Cow::Owned(rgba.into_raw()),
    })
    .map_err(|e| format!("Failed to copy image: {}", e))
}

#[derive(Debug, Clone, Serialize)]
pub struct NamedCount {
    pub name: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct UnusualTagStat {
    pub name: String,
    pub tag_type: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonthBucket {
    pub label: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HighlightPost {
    pub item_id: i64,
    pub source_id: String,
    pub artist: String,
    pub value: i64,
    pub ext: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryDetailedStats {
    pub total_items: u64,
    pub total_images: u64,
    pub total_gifs: u64,
    pub total_videos: u64,
    pub trashed_items: u64,
    pub total_pools: u64,
    pub unique_artists: u64,
    pub unique_tags: u64,
    pub avg_tags_per_item: f64,
    pub avg_score: f64,
    pub media_bytes: u64,
    pub thumb_cache_bytes: u64,
    pub remote_cache_bytes: u64,
    pub rating_safe: u64,
    pub rating_questionable: u64,
    pub rating_explicit: u64,
    pub by_format: Vec<NamedCount>,
    pub by_source: Vec<NamedCount>,
    pub added_by_month: Vec<MonthBucket>,
    pub created_by_year: Vec<MonthBucket>,
    pub top_artists: Vec<NamedCount>,
    pub top_species: Vec<NamedCount>,
    pub top_characters: Vec<NamedCount>,
    pub top_general_tags: Vec<NamedCount>,
    pub unusual_tags: Vec<UnusualTagStat>,
    pub one_off_tags: Vec<UnusualTagStat>,
    pub highest_scored: Option<HighlightPost>,
    pub most_favorited: Option<HighlightPost>,
    pub most_tagged: Option<HighlightPost>,
}

fn dir_size_bytes(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                total = total.saturating_add(dir_size_bytes(&entry.path()));
            }
        }
    }
    total
}

const STATS_BOILERPLATE_TAGS: &[&str] = &[
    "anthro", "mammal", "solo", "fur", "biped", "male", "female", "clothed",
    "clothing", "standing", "looking_at_viewer", "simple_background", "detailed_background",
    "white_background", "smile", "open_mouth", "blush", "hair", "eyes", "tail",
    "tuft", "ears", "paws", "hands", "fingers", "claws", "teeth", "tongue",
    "duo", "group", "ambiguous_gender", "intersex", "humanoid", "feral", "nude",
    "hi_res", "absurd_res", "digital_media_(artwork)", "digital_drawing_(artwork)",
    "2020", "2021", "2022", "2023", "2024", "2025", "2026", "english_text",
    "dialogue", "text", "sound_effects", "animated", "short_playtime", "loop",
];

const STATS_ARTIST_DENY: &[&str] = &[
    "unknown_artist", "conditional_dnp", "sound_warning", "epilepsy_warning", "avoid_posting",
];

fn compute_library_detailed_stats(
    conn: &Connection,
    root: Option<&std::path::Path>,
    safe_mode: bool,
) -> Result<LibraryDetailedStats, String> {
    let safe_filter = if safe_mode { " AND i.rating = 's'" } else { "" };

    let total_items: u64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM items i WHERE i.trashed_at IS NULL{}", safe_filter),
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())? as u64;

    let trashed_items: u64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM items i WHERE i.trashed_at IS NOT NULL{}", safe_filter),
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())? as u64;

    let total_pools: u64 = conn
        .query_row("SELECT COUNT(DISTINCT pool_id) FROM post_pools", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as u64;

    // Ratings
    let mut rating_safe = 0u64;
    let mut rating_questionable = 0u64;
    let mut rating_explicit = 0u64;
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT LOWER(COALESCE(i.rating, 's')), COUNT(*) FROM items i WHERE i.trashed_at IS NULL{} GROUP BY LOWER(COALESCE(i.rating, 's'))",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            match row.0.as_str() {
                "s" | "safe" => rating_safe += row.1,
                "q" | "questionable" => rating_questionable += row.1,
                "e" | "explicit" => rating_explicit += row.1,
                _ => rating_safe += row.1,
            }
        }
    }

    // Formats & media type counts
    let mut total_images = 0u64;
    let mut total_gifs = 0u64;
    let mut total_videos = 0u64;
    let mut by_format = Vec::new();
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT LOWER(COALESCE(i.ext, 'unknown')), COUNT(*) FROM items i WHERE i.trashed_at IS NULL{} GROUP BY LOWER(COALESCE(i.ext, 'unknown')) ORDER BY COUNT(*) DESC",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))
            .map_err(|e| e.to_string())?;
        for (ext, count) in rows.flatten() {
            match ext.as_str() {
                "mp4" | "webm" | "mov" => total_videos += count,
                "gif" => total_gifs += count,
                _ => total_images += count,
            }
            by_format.push(NamedCount {
                name: ext.to_uppercase(),
                count,
            });
        }
    }

    // Sources
    let mut by_source = Vec::new();
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT LOWER(COALESCE(i.source, 'local')), COUNT(*) FROM items i WHERE i.trashed_at IS NULL{} GROUP BY LOWER(COALESCE(i.source, 'local')) ORDER BY COUNT(*) DESC",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))
            .map_err(|e| e.to_string())?;
        for (src, count) in rows.flatten() {
            let label = match src.as_str() {
                "e621" => "e621".to_string(),
                "local" => "Local Import".to_string(),
                "furaffinity" => "FurAffinity".to_string(),
                other => other.to_string(),
            };
            by_source.push(NamedCount { name: label, count });
        }
    }

    // Avg score
    let avg_score: f64 = conn
        .query_row(
            &format!(
                "SELECT COALESCE(AVG(CAST(i.score_total AS REAL)), 0.0) FROM items i WHERE i.trashed_at IS NULL AND i.score_total IS NOT NULL{}",
                safe_filter
            ),
            [],
            |r| r.get(0),
        )
        .unwrap_or(0.0);

    // Unique tags, unique artists, avg tags/item
    let (unique_tags, total_tag_links): (u64, u64) = conn
        .query_row(
            &format!(
                "SELECT COUNT(DISTINCT it.tag_id), COUNT(*) FROM item_tags it JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL{}",
                safe_filter
            ),
            [],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )
        .unwrap_or((0, 0));

    let avg_tags_per_item = if total_items > 0 {
        (total_tag_links as f64) / (total_items as f64)
    } else {
        0.0
    };

    // Added by month (last 12 months with activity)
    let mut added_by_month = Vec::new();
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT substr(i.added_at, 1, 7) AS ym, COUNT(*) FROM items i WHERE i.trashed_at IS NULL AND length(i.added_at) >= 7{} GROUP BY ym ORDER BY ym DESC LIMIT 12",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok(MonthBucket { label: r.get(0)?, count: r.get::<_, i64>(1)? as u64 }))
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            added_by_month.push(row);
        }
        added_by_month.reverse();
    }

    // Original artwork year distribution (created_at)
    let mut created_by_year = Vec::new();
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT substr(i.created_at, 1, 4) AS yr, COUNT(*) FROM items i WHERE i.trashed_at IS NULL AND i.created_at IS NOT NULL AND length(i.created_at) >= 4{} GROUP BY yr ORDER BY yr DESC LIMIT 12",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok(MonthBucket { label: r.get(0)?, count: r.get::<_, i64>(1)? as u64 }))
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            if row.label.chars().all(|c| c.is_ascii_digit()) {
                created_by_year.push(row);
            }
        }
        created_by_year.reverse();
    }

    // Helper for top tags by type — push LIMIT into SQL so 34k+ libraries don't stream every tag into Rust.
    let query_top_by_type = |tag_type: &str, limit: usize, deny: &[&str]| -> Result<Vec<NamedCount>, String> {
        let fetch_limit = (limit + deny.len() + 8) as i64;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT t.name, COUNT(*) AS c FROM item_tags it JOIN tags t ON t.tag_id = it.tag_id JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL AND t.type = ?1{} GROUP BY t.tag_id ORDER BY c DESC, t.name ASC LIMIT ?2",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![tag_type, fetch_limit], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))
            .map_err(|e| e.to_string())?;
        let mut list = Vec::new();
        for (name, count) in rows.flatten() {
            if deny.contains(&name.as_str()) {
                continue;
            }
            list.push(NamedCount { name, count });
            if list.len() >= limit {
                break;
            }
        }
        Ok(list)
    };

    let unique_artists: u64 = {
        let deny_sql = STATS_ARTIST_DENY
            .iter()
            .map(|s| format!("'{}'", s))
            .collect::<Vec<_>>()
            .join(",");
        conn.query_row(
            &format!(
                "SELECT COUNT(DISTINCT t.tag_id) FROM item_tags it JOIN tags t ON t.tag_id = it.tag_id JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL AND t.type = 'artist' AND t.name NOT IN ({}){}",
                deny_sql, safe_filter
            ),
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as u64
    };

    let top_artists = query_top_by_type("artist", 10, STATS_ARTIST_DENY)?;
    let top_species = query_top_by_type("species", 8, &["mammal", "mammal_(disambiguation)"])?;
    let top_characters = query_top_by_type("character", 8, &[])?;
    let top_general_tags = query_top_by_type("general", 10, STATS_BOILERPLATE_TAGS)?;

    // Unusual / niche recurring tags & 1-of-1 deep cuts — filter with HAVING + LIMIT in SQL
    // so large libraries never stream tens of thousands of rows into Rust.
    let max_niche = ((total_items as f64) * 0.06).ceil().max(3.0).min(12.0) as i64;
    let unusual_tags: Vec<UnusualTagStat> = {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT t.name, t.type, COUNT(*) AS c FROM item_tags it JOIN tags t ON t.tag_id = it.tag_id JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL AND length(t.name) >= 4 AND t.type IN ('general', 'lore', 'copyright', 'species'){} GROUP BY t.tag_id HAVING c BETWEEN 2 AND ?1 ORDER BY c DESC, CASE t.type WHEN 'lore' THEN 3 WHEN 'copyright' THEN 2 WHEN 'species' THEN 2 ELSE 1 END DESC, length(t.name) DESC, t.name ASC LIMIT 80",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![max_niche], |r| {
                Ok(UnusualTagStat {
                    name: r.get(0)?,
                    tag_type: r.get(1)?,
                    count: r.get::<_, i64>(2)? as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.flatten()
            .filter(|tag| {
                !STATS_BOILERPLATE_TAGS.contains(&tag.name.as_str())
                    && !tag.name.chars().all(|c| c.is_ascii_digit())
            })
            .take(14)
            .collect()
    };

    let one_off_tags: Vec<UnusualTagStat> = {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT t.name, t.type, COUNT(*) AS c FROM item_tags it JOIN tags t ON t.tag_id = it.tag_id JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL AND length(t.name) >= 4 AND t.type IN ('general', 'lore', 'copyright', 'species'){} GROUP BY t.tag_id HAVING c = 1 ORDER BY length(t.name) DESC, t.name ASC LIMIT 40",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(UnusualTagStat {
                    name: r.get(0)?,
                    tag_type: r.get(1)?,
                    count: r.get::<_, i64>(2)? as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.flatten()
            .filter(|tag| {
                !STATS_BOILERPLATE_TAGS.contains(&tag.name.as_str())
                    && !tag.name.chars().all(|c| c.is_ascii_digit())
            })
            .take(12)
            .collect()
    };

    // Highlights
    let pick_artist_for_item = |item_id: i64| -> String {
        let mut stmt = match conn.prepare(
            "SELECT t.name FROM item_tags it JOIN tags t ON t.tag_id = it.tag_id WHERE it.item_id = ?1 AND t.type = 'artist' ORDER BY t.name ASC",
        ) {
            Ok(s) => s,
            Err(_) => return "Unknown".to_string(),
        };
        let names: Vec<String> = stmt
            .query_map(params![item_id], |r| r.get::<_, String>(0))
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|n| !STATS_ARTIST_DENY.contains(&n.as_str()))
            .collect();
        if names.is_empty() {
            "Unknown".to_string()
        } else {
            names.join(", ")
        }
    };

    let highest_scored = conn
        .query_row(
            &format!(
                "SELECT i.item_id, i.source_id, COALESCE(i.score_total, 0), COALESCE(i.ext, '') FROM items i WHERE i.trashed_at IS NULL AND i.score_total IS NOT NULL{} ORDER BY i.score_total DESC, i.item_id DESC LIMIT 1",
                safe_filter
            ),
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)),
        )
        .ok()
        .map(|(item_id, source_id, value, ext)| HighlightPost {
            artist: pick_artist_for_item(item_id),
            item_id,
            source_id,
            value,
            ext,
        });

    let most_favorited = conn
        .query_row(
            &format!(
                "SELECT i.item_id, i.source_id, COALESCE(i.fav_count, 0), COALESCE(i.ext, '') FROM items i WHERE i.trashed_at IS NULL AND i.fav_count IS NOT NULL{} ORDER BY i.fav_count DESC, i.item_id DESC LIMIT 1",
                safe_filter
            ),
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)),
        )
        .ok()
        .map(|(item_id, source_id, value, ext)| HighlightPost {
            artist: pick_artist_for_item(item_id),
            item_id,
            source_id,
            value,
            ext,
        });

    let most_tagged = conn
        .query_row(
            &format!(
                "SELECT i.item_id, i.source_id, COUNT(it.tag_id) AS tc, COALESCE(i.ext, '') FROM items i JOIN item_tags it ON it.item_id = i.item_id WHERE i.trashed_at IS NULL{} GROUP BY i.item_id ORDER BY tc DESC, i.item_id DESC LIMIT 1",
                safe_filter
            ),
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)),
        )
        .ok()
        .map(|(item_id, source_id, value, ext)| HighlightPost {
            artist: pick_artist_for_item(item_id),
            item_id,
            source_id,
            value,
            ext,
        });

    let (media_bytes, thumb_cache_bytes, remote_cache_bytes) = match root {
        Some(r) => (
            dir_size_bytes(&r.join("media")),
            dir_size_bytes(&r.join(".cache").join("thumbs")),
            dir_size_bytes(&r.join(".cache").join("remote_media")),
        ),
        None => (0, 0, 0),
    };

    Ok(LibraryDetailedStats {
        total_items,
        total_images,
        total_gifs,
        total_videos,
        trashed_items,
        total_pools,
        unique_artists,
        unique_tags,
        avg_tags_per_item,
        avg_score,
        media_bytes,
        thumb_cache_bytes,
        remote_cache_bytes,
        rating_safe,
        rating_questionable,
        rating_explicit,
        by_format,
        by_source,
        added_by_month,
        created_by_year,
        top_artists,
        top_species,
        top_characters,
        top_general_tags,
        unusual_tags,
        one_off_tags,
        highest_scored,
        most_favorited,
        most_tagged,
    })
}

#[tauri::command]
pub async fn get_library_detailed_stats(
    app: AppHandle,
    safe_mode: Option<bool>,
) -> Result<LibraryDetailedStats, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        // Use a dedicated read-only SQLite connection so Stats never locks the shared DbPool
        // and never blocks UI queries or background sync writers.
        let (root, conn) = open_reader_for_app(&app)?;
        let mut stats = compute_library_detailed_stats(&conn, None, safe_only)?;
        drop(conn);

        // Walk disk usage AFTER closing the SQLite connection.
        stats.media_bytes = dir_size_bytes(&root.join("media"));
        stats.thumb_cache_bytes = dir_size_bytes(&root.join(".cache").join("thumbs"));
        stats.remote_cache_bytes = dir_size_bytes(&root.join(".cache").join("remote_media"));
        Ok(stats)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_library_stats(app: tauri::AppHandle, safe_mode: Option<bool>) -> Result<u32, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        let sql = if safe_only {
            "SELECT COUNT(*) FROM items WHERE trashed_at IS NULL AND rating = 's'"
        } else {
            "SELECT COUNT(*) FROM items WHERE trashed_at IS NULL"
        };
        let count: u32 = conn.query_row(sql, [], |row| row.get(0)).map_err(|e| e.to_string())?;
        Ok(count)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn update_item_rating(app: tauri::AppHandle, item_id: i64, rating: String) -> Result<(), String> {
    let r = match rating.to_lowercase().as_str() {
        "s" | "safe" => "s",
        "q" | "questionable" => "q",
        "e" | "explicit" => "e",
        _ => return Err("Invalid rating".into()),
    };

    with_db(&app, |conn| {
        conn.execute(
            "UPDATE items SET rating = ? WHERE item_id = ?",
            rusqlite::params![r, item_id],
        ).map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[tauri::command]
pub fn update_item_sources(app: tauri::AppHandle, item_id: i64, sources: Vec<String>) -> Result<(), String> {
    with_db(&app, |conn| {
        conn.execute("DELETE FROM item_sources WHERE item_id = ?", [item_id])
            .map_err(|e| e.to_string())?;

        for url in &sources {
            let clean_url = url.trim();
            if clean_url.is_empty() { continue; }

            conn.execute("INSERT OR IGNORE INTO sources (url) VALUES (?)", [clean_url])
                .map_err(|e| e.to_string())?;
            
            let source_row_id: i64 = conn.query_row(
                "SELECT source_row_id FROM sources WHERE url = ?", 
                [clean_url], 
                |r| r.get(0)
            ).map_err(|e| e.to_string())?;

            conn.execute(
                "INSERT INTO item_sources (item_id, source_row_id) VALUES (?, ?)", 
                [item_id, source_row_id]
            ).map_err(|e| e.to_string())?;
        }

        Ok(())
    })
}

fn build_list_items_where_clauses(
    rating_filter: &str,
    source_filter: &str,
    search_query: &str,
    safe_mode: bool,
) -> (Vec<String>, Vec<String>) {
    let mut params_store: Vec<String> = vec![];
    let mut where_clauses: Vec<String> = vec![];

    // --- 1. RATING / SAFE MODE FILTER ---
    if safe_mode {
        where_clauses.push("i.rating = 's'".to_string());
    } else if rating_filter != "all" {
        if rating_filter == "nsfw" {
            where_clauses.push("(i.rating = 'q' OR i.rating = 'e')".to_string());
        } else {
            params_store.push(rating_filter.to_string());
            where_clauses.push(format!("i.rating = ?{}", params_store.len()));
        }
    }

    // --- 2. SOURCE FILTER ---
    if source_filter != "all" {
        params_store.push(source_filter.to_string());
        where_clauses.push(format!("i.source = ?{}", params_store.len()));
    }

    // --- 3. TAG SEARCH ---
    for term in search_query.split_whitespace() {
        if term.starts_with("-type:") {
            let val = term.replace("-type:", "").to_lowercase();
            match val.as_str() {
                "image" | "img" => where_clauses.push("NOT (i.ext IN ('jpg', 'jpeg', 'png', 'webp'))".to_string()),
                "video" | "vid" => where_clauses.push("NOT (i.ext IN ('mp4', 'webm'))".to_string()),
                "gif" => where_clauses.push("i.ext != 'gif'".to_string()),
                _ => {}
            }
        } else if term.starts_with("type:") {
            let val = term.replace("type:", "").to_lowercase();
            match val.as_str() {
                "image" | "img" => where_clauses.push("(i.ext IN ('jpg', 'jpeg', 'png', 'webp'))".to_string()),
                "video" | "vid" => where_clauses.push("(i.ext IN ('mp4', 'webm'))".to_string()),
                "gif" => where_clauses.push("(i.ext = 'gif')".to_string()),
                _ => {}
            }
        } else if term.starts_with("-ext:") {
            let val = term.replace("-ext:", "").to_lowercase();
            params_store.push(val);
            where_clauses.push(format!("i.ext != ?{}", params_store.len()));
        } else if term.starts_with("ext:") {
            let val = term.replace("ext:", "").to_lowercase();
            params_store.push(val);
            where_clauses.push(format!("i.ext = ?{}", params_store.len()));
        } else if term.starts_with("rating:") {
            if safe_mode {
                continue;
            }
            let val = term.replace("rating:", "").to_lowercase();
            let r = match val.as_str() {
                "safe" | "s" => "s",
                "questionable" | "q" => "q",
                "explicit" | "e" => "e",
                _ => "s",
            };
            params_store.push(r.to_string());
            where_clauses.push(format!("i.rating = ?{}", params_store.len()));
        } else if term.starts_with("-rating:") {
            if safe_mode {
                continue;
            }
            let val = term.replace("-rating:", "").to_lowercase();
            let r = match val.as_str() {
                "safe" | "s" => "s",
                "questionable" | "q" => "q",
                "explicit" | "e" => "e",
                _ => "s",
            };
            params_store.push(r.to_string());
            where_clauses.push(format!("i.rating != ?{}", params_store.len()));
        } else if term.starts_with("source:") || term.starts_with("order:") {
            continue;
        } else if term.starts_with('-') {
            let tag = term.trim_start_matches('-').to_lowercase();
            params_store.push(tag);
            where_clauses.push(format!(
                "NOT EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON it.tag_id = t.tag_id WHERE it.item_id = i.item_id AND t.name = ?{})",
                params_store.len()
            ));
        } else {
            let tag = term.to_lowercase();
            if tag.contains('*') {
                let like_tag = tag.replace('*', "%");
                params_store.push(like_tag);
                where_clauses.push(format!(
                    "EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON it.tag_id = t.tag_id WHERE it.item_id = i.item_id AND t.name LIKE ?{})",
                    params_store.len()
                ));
            } else {
                params_store.push(tag);
                where_clauses.push(format!(
                    "EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON it.tag_id = t.tag_id WHERE it.item_id = i.item_id AND t.name = ?{})",
                    params_store.len()
                ));
            }
        }
    }

    (where_clauses, params_store)
}

#[tauri::command]
pub async fn list_items(
    app: tauri::AppHandle,
    limit: Option<u32>,
    offset: Option<u32>,
    search: Option<String>,
    rating: Option<String>,
    source: Option<String>,
    order: Option<String>,
    safe_mode: Option<bool>,
) -> Result<Vec<ItemDto>, String> {
    let limit = limit.unwrap_or(100);
    let offset = offset.unwrap_or(0);
    let search_query = search.unwrap_or_default();
    let rating_filter = rating.unwrap_or("all".to_string());
    let source_filter = source.unwrap_or("all".to_string());
    let sort_order = order.unwrap_or("newest".to_string());
    let safe_only = safe_mode.unwrap_or(false);

    tauri::async_runtime::spawn_blocking(move || {
      let (root, conn) = open_reader_for_app(&app)?;
      let mut sql = String::from(
          r#"
          SELECT
            i.item_id, i.source, i.source_id, i.remote_url, i.file_rel, i.ext,
            i.rating, i.fav_count, i.score_total, i.created_at, i.added_at,
            -- Fetch ALL tags with their types concatenated by '$$'
            (SELECT GROUP_CONCAT(t.name || '$$' || t.type, char(9)) 
            FROM item_tags it 
            JOIN tags t ON it.tag_id = t.tag_id 
            WHERE it.item_id = i.item_id),
            (SELECT GROUP_CONCAT(s.url, char(9)) FROM item_sources isrc JOIN sources s ON isrc.source_row_id = s.source_row_id WHERE isrc.item_id = i.item_id)
          FROM items i
          WHERE i.trashed_at IS NULL
          "#
      );

      let (where_clauses, params_store) =
          build_list_items_where_clauses(&rating_filter, &source_filter, &search_query, safe_only);

      // --- APPLY WHERE ---
      if !where_clauses.is_empty() {
          sql.push_str(" AND ");
          sql.push_str(&where_clauses.join(" AND "));
      }

      // --- 4. ORDERING ---
      let order_clause = match sort_order.as_str() {
          "score" => "ORDER BY i.score_total DESC, i.item_id DESC".to_string(),
          "favs" | "favcount" => "ORDER BY i.fav_count DESC, i.item_id DESC".to_string(),
          "random" => {
              let (mul, add) = random_shuffle_seed(offset == 0);
              format!("ORDER BY ((i.item_id * {} + {}) % 2147483647), i.item_id ASC", mul, add)
          }
          "oldest" => "ORDER BY i.added_at ASC, i.item_id ASC".to_string(),
          _ => "ORDER BY i.added_at DESC, i.item_id DESC".to_string(), // Default 'newest'
      };

      sql.push_str(&format!(" {} LIMIT {} OFFSET {}", order_clause, limit, offset));

      // Prepare & Execute
      let db_params: Vec<&dyn rusqlite::ToSql> = params_store.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
      let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;

      let media_server = app.state::<crate::media_server::MediaServer>().inner().clone();
      let thumb_cache_dir = root.join(".cache").join("thumbs");
      let rows = stmt.query_map(&*db_params, |r| {
          let file_rel: String = r.get(4)?;
          let file_abs = root.join(&file_rel);
          let ext: Option<String> = r.get(5)?;
          let thumb_abs = existing_thumb_abs(&thumb_cache_dir, &file_rel);
          let media_url = video_url_for(&media_server, &root, &file_abs, ext.as_deref());
          
          // Parse the raw tag string "name$$type\tname2$$type2"
          let raw_tags: Option<String> = r.get(11)?;
          let mut t_gen = vec![];
          let mut t_art = vec![];
          let mut t_cop = vec![];
          let mut t_cha = vec![];
          let mut t_spe = vec![];
          let mut t_met = vec![];
          let mut t_lor = vec![];

          if let Some(s) = raw_tags {
              for entry in s.split('\t') {
                  if let Some((name, type_)) = entry.split_once("$$") {
                      let n = name.to_string();
                      match type_ {
                          "artist" => t_art.push(n),
                          "copyright" => t_cop.push(n),
                          "character" => t_cha.push(n),
                          "species" => t_spe.push(n),
                          "meta" => t_met.push(n),
                          "lore" => t_lor.push(n),
                          _ => t_gen.push(n),
                      }
                  }
              }
          }

          let split_tab = |s: String| -> Vec<String> {
              if s.is_empty() { vec![] } else { s.split('\t').map(|x| x.to_string()).collect() }
          };

          Ok(ItemDto {
              item_id: r.get(0)?,
              source: r.get(1)?,
              source_id: r.get(2)?,
              remote_url: r.get(3)?,
              file_rel: file_rel,
              file_abs: file_abs.to_string_lossy().to_string(),
              thumb_abs,
              media_url,
              ext,
              rating: r.get(6)?,
              fav_count: r.get(7)?,
              score_total: r.get(8)?,
              timestamp: r.get(9)?,
              added_at: r.get(10)?,
              tags_general: t_gen,
              tags_artist: t_art,
              tags_copyright: t_cop,
              tags_character: t_cha,
              tags_species: t_spe,
              tags_meta: t_met,
              tags_lore: t_lor,
              sources: split_tab(r.get(12).unwrap_or_default()),
          })
      }).map_err(|e| e.to_string())?;

        let mut out = vec![];
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

// Add this helper function
pub fn generate_and_save_thumb(root: &std::path::Path, file_rel: &str) {
    let path = root.join(file_rel);
    let cache_dir = root.join(".cache").join("thumbs");
    
    // Create cache dir if missing
    if !cache_dir.exists() {
        let _ = std::fs::create_dir_all(&cache_dir);
    }

    let name_hash = format!("{:x}", md5::compute(file_rel.as_bytes()));
    let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));

    if thumb_path.exists() { return; }

    // Try to open and resize
    if let Ok(img) = image::open(&path) {
        let thumb = img.resize(400, u32::MAX, image::imageops::FilterType::Lanczos3);
        let mut bytes: Vec<u8> = Vec::new();
        if thumb.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageOutputFormat::Jpeg(70)).is_ok() {
            let _ = std::fs::write(thumb_path, &bytes);
        }
    }
}

static RANDOM_SHUFFLE_SEED: LazyLock<Mutex<(i64, i64)>> = LazyLock::new(|| {
    let mut rng = rand::thread_rng();
    let mul: i64 = (rand::Rng::gen_range(&mut rng, 50_000..500_000_000) * 2) + 1;
    let add: i64 = rand::Rng::gen_range(&mut rng, 0..2_147_483_647);
    Mutex::new((mul, add))
});

fn random_shuffle_seed(refresh: bool) -> (i64, i64) {
    let mut guard = RANDOM_SHUFFLE_SEED.lock().unwrap_or_else(|e| e.into_inner());
    if refresh {
        let mut rng = rand::thread_rng();
        let mul: i64 = (rand::Rng::gen_range(&mut rng, 50_000..500_000_000) * 2) + 1;
        let add: i64 = rand::Rng::gen_range(&mut rng, 0..2_147_483_647);
        *guard = (mul, add);
    }
    *guard
}

static THUMB_GEN_LIMIT: LazyLock<tokio::sync::Semaphore> =
    LazyLock::new(|| tokio::sync::Semaphore::new(4));
static THUMB_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn existing_thumb_abs(cache_dir: &std::path::Path, file_rel: &str) -> Option<String> {
    let name_hash = format!("{:x}", md5::compute(file_rel.as_bytes()));
    let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));
    if thumb_path.is_file() {
        Some(thumb_path.to_string_lossy().to_string())
    } else {
        None
    }
}

fn generate_video_thumbnail(
    src_path: &std::path::Path,
    thumb_path: &std::path::Path,
    tmp_path: &std::path::Path,
) -> Result<bool, String> {
    // First pass: pick a representative non-black frame from the first 30 frames (avoids black fade-in intros).
    // Fallback passes: direct single-frame seeks for ultra-short or unusual clips.
    let attempts: &[&[&str]] = &[
        &["-vf", "thumbnail=30,scale='min(400,iw)':-2"],
        &["-ss", "0.1", "-vf", "scale='min(400,iw)':-2"],
        &["-ss", "0", "-vf", "scale='min(400,iw)':-2"],
    ];

    for extra_args in attempts {
        let mut cmd = std::process::Command::new("ffmpeg");
        cmd.args(["-nostdin", "-loglevel", "error", "-y"]);
        if extra_args.first() == Some(&"-ss") {
            cmd.args(&extra_args[..2]);
        }
        cmd.arg("-i").arg(src_path);
        if extra_args.first() == Some(&"-ss") {
            cmd.args(&extra_args[2..]);
        } else {
            cmd.args(*extra_args);
        }
        cmd.args([
            "-frames:v",
            "1",
            "-q:v",
            "5",
            "-f",
            "image2",
        ])
        .arg(tmp_path);

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }

        match cmd.status() {
            Ok(status) if status.success() => {
                if let Ok(meta) = std::fs::metadata(tmp_path) {
                    if meta.len() > 0 {
                        if let Err(e) = std::fs::rename(tmp_path, thumb_path) {
                            let _ = std::fs::remove_file(tmp_path);
                            return Err(e.to_string());
                        }
                        return Ok(true);
                    }
                }
                let _ = std::fs::remove_file(tmp_path);
            }
            Ok(_) => {
                let _ = std::fs::remove_file(tmp_path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let _ = std::fs::remove_file(tmp_path);
                return Ok(false);
            }
            Err(_) => {
                let _ = std::fs::remove_file(tmp_path);
            }
        }
    }
    Ok(false)
}

#[tauri::command]
pub async fn ensure_thumbnail(app: tauri::AppHandle, file_rel: String) -> Result<String, String> {
    let root = get_root(&app)?;
    let cache_dir = root.join(".cache").join("thumbs");
    let name_hash = format!("{:x}", md5::compute(file_rel.as_bytes()));
    let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));

    // Fast path: already cached on disk
    if thumb_path.is_file() {
        return Ok(thumb_path.to_string_lossy().to_string());
    }

    // Throttle concurrent thumbnail generation so loading a grid never saturates CPU/RAM
    let _permit = THUMB_GEN_LIMIT.acquire().await.map_err(|e| e.to_string())?;

    // Re-check after acquiring permit in case another task generated it
    if thumb_path.is_file() {
        return Ok(thumb_path.to_string_lossy().to_string());
    }

    let path = root.join(&file_rel);
    tauri::async_runtime::spawn_blocking(move || {
        if !cache_dir.exists() {
            std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
        }

        if thumb_path.is_file() {
            return Ok(thumb_path.to_string_lossy().to_string());
        }

        if !path.exists() {
            return Err(format!("Source file not found: {:?}", path));
        }

        let seq = THUMB_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = cache_dir.join(format!("{}.{}.tmp.jpg", name_hash, seq));
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();

        // Video poster frame via ffmpeg (falls back gracefully if ffmpeg is unavailable)
        if ["mp4", "webm"].contains(&ext.as_str()) {
            return match generate_video_thumbnail(&path, &thumb_path, &tmp_path)? {
                true => Ok(thumb_path.to_string_lossy().to_string()),
                false => Ok(String::new()),
            };
        }

        // Static images & GIFs (first frame) via image crate
        let img = image::open(&path).map_err(|e| format!("Failed to open image: {}", e))?;
        let thumb = img.resize(400, u32::MAX, image::imageops::FilterType::Triangle);
        let rgb = image::DynamicImage::ImageRgb8(thumb.to_rgb8());

        let mut bytes: Vec<u8> = Vec::new();
        rgb.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageOutputFormat::Jpeg(75))
            .map_err(|e| e.to_string())?;

        std::fs::write(&tmp_path, &bytes).map_err(|e| e.to_string())?;
        if let Err(e) = std::fs::rename(&tmp_path, &thumb_path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e.to_string());
        }

        Ok(thumb_path.to_string_lossy().to_string())
    }).await.map_err(|e| e.to_string())?
}

static MEDIA_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
});
static MEDIA_DOWNLOAD_LIMIT: LazyLock<tokio::sync::Semaphore> = LazyLock::new(|| tokio::sync::Semaphore::new(6));
static MEDIA_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[tauri::command]
pub async fn proxy_remote_media(app: AppHandle, url: String) -> Result<String, String> {
    let root = get_root(&app)?;
    let cache_dir = root.join(".cache").join("remote_media");
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

    let url_hash = format!("{:x}", md5::compute(url.as_bytes()));
    let ext = url.rsplit('.')
        .next()
        .and_then(|e| if e.len() <= 5 && e.chars().all(|c| c.is_alphanumeric()) { Some(e) } else { None })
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

fn insert_tags_for_item(conn: &Connection, item_id: i64, tags: &E621Tags) -> Result<(), String> {
    let categories: &[(&[String], &str)] = &[
        (&tags.general, "general"),
        (&tags.species, "species"),
        (&tags.character, "character"),
        (&tags.artist, "artist"),
        (&tags.meta, "meta"),
        (&tags.lore, "lore"),
        (&tags.copyright, "copyright"),
    ];

    for (tag_list, tag_type) in categories {
        for t in *tag_list {
            let id = upsert_tag(conn, t, tag_type)?;
            conn.execute(
                "INSERT OR IGNORE INTO item_tags(item_id, tag_id) VALUES(?,?)",
                params![item_id, id],
            ).map_err(|e| e.to_string())?;
        }
    }

    Ok(())
}

fn upsert_tag(conn: &Connection, name: &str, tag_type: &str) -> Result<i64, String> {
  conn.execute(
    "INSERT INTO tags(name, type) VALUES(?, ?) ON CONFLICT(name) DO UPDATE SET type=excluded.type",
    params![name, tag_type],
  ).map_err(|e| e.to_string())?;

  let id: i64 = conn.query_row(
    "SELECT tag_id FROM tags WHERE name=?",
    params![name],
    |r: &Row| r.get(0),
  ).map_err(|e| e.to_string())?;

  Ok(id)
}

fn upsert_source(conn: &Connection, url: &str) -> Result<i64, String> {
  conn
    .execute(
      "INSERT INTO sources(url) VALUES(?) ON CONFLICT(url) DO NOTHING",
      params![url],
    )
    .map_err(|e| e.to_string())?;

  let id: i64 = conn
    .query_row(
      "SELECT source_row_id FROM sources WHERE url=?",
      params![url],
      |r: &Row| r.get(0),
    )
    .map_err(|e| e.to_string())?;

  Ok(id)
}


#[tauri::command]
pub fn trash_item(app: tauri::AppHandle, item_id: i64) -> Result<(), String> {
    let now = chrono::Local::now().to_rfc3339();
    with_db(&app, |conn| {
        conn.execute(
            "UPDATE items SET trashed_at = ? WHERE item_id = ?",
            rusqlite::params![now, item_id],
        ).map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[tauri::command]
pub fn auto_clean_trash(app: tauri::AppHandle) {
    let _ = prune_expired_trash(&app);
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

    let mut pool_ids = std::collections::HashSet::new();

    // ── Persist results in DB ──
    let root = get_root(&app)?;
    let conn = db::open(&library::db_path(&root))?;

    for post in &posts {
        let post_id = post.get("id").and_then(|i| i.as_i64()).unwrap_or(0);
        if post_id == 0 { continue; }

        if let Some(pools) = post.get("pools").and_then(|p| p.as_array()) {
            for pv in pools {
                if let Some(pid) = pv.as_i64() {
                    pool_ids.insert(pid);
                    if let Err(e) = conn.execute(
                        "INSERT OR IGNORE INTO post_pools(source_id, pool_id) VALUES(?,?)",
                        params![post_id.to_string(), pid],
                    ) {
                        eprintln!("[warn] failed to insert post_pool ({}, {}): {}", post_id, pid, e);
                    }
                }
            }
        }
        if let Err(e) = conn.execute(
            "INSERT OR IGNORE INTO pool_scan_log(source_id) VALUES(?)",
            params![post_id.to_string()],
        ) {
            eprintln!("[warn] failed to insert pool_scan_log ({}): {}", post_id, e);
        }
    }

    // Mark ALL requested IDs as scanned (even those not returned / with no pools)
    tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;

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
            tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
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
        tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
        for offset in (0..200).step_by(20) {
            if offset > 0 {
                tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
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
            if !needs_exact_count[index] || batch_pools[index].post_count_exact || candidates.is_empty() || candidates.len() > 300 {
                continue;
            }
            tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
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
        tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
    }

    Ok(result)
}

#[tauri::command]
pub async fn get_pool_posts(app: AppHandle, pool_id: i64, limit: Option<usize>, offset: Option<usize>) -> Result<PoolPostsPage, String> {
    let root = get_root(&app)?;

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

    let total = entries.len();
    let offset = offset.unwrap_or(0).min(total);
    let limit = limit.unwrap_or(total);
    let conn = db::open(&library::db_path(&root))?;
    let mut posts: Vec<PoolPost> = vec![];

    for (index, meta) in entries.iter().skip(offset).take(limit).enumerate() {
        let local: Option<(i64, String, String)> = conn.query_row(
            "SELECT item_id, file_rel, COALESCE(ext, '') FROM items WHERE source = 'e621' AND source_id = ? AND trashed_at IS NULL",
            params![meta.source_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        ).ok();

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
}

fn merge_pools_preserving_exact_counts(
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

async fn sync_new_pools_to_cache(app: &AppHandle, candidate_pool_ids: &[i64]) -> Result<usize, String> {
    if candidate_pool_ids.is_empty() {
        return Ok(0);
    }
    let _guard = AtomicCounterGuard::new(&ACTIVE_POOL_SYNCS);
    if !ALLOW_APP_CLOSE.load(Ordering::Relaxed) {
        POOL_SYNC_CANCEL_REQUESTED.store(false, Ordering::SeqCst);
    }

    let existing = load_pools_cache(app.clone()).unwrap_or_default();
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
        let merged = merge_pools_preserving_exact_counts(existing, fetched_all);
        let _ = save_pools_cache(app.clone(), merged.clone());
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

#[tauri::command]
pub fn load_pools_cache(app: AppHandle) -> Result<Vec<PoolInfo>, String> {
    let root = get_root(&app)?;
    let cache_file = root.join(".cache").join("pools_cache.json");
    
    if !cache_file.exists() {
        return Ok(vec![]);
    }
    
    let json = std::fs::read_to_string(cache_file).map_err(|e| e.to_string())?;
    let pools: Vec<PoolInfo> = serde_json::from_str(&json).unwrap_or_default();
    
    Ok(pools)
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

fn hash_pin(pin: &str, prefix: &str) -> String {
    use argon2::{
        password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
        Argon2,
    };
    let salt = SaltString::generate(&mut OsRng);
    let domain_input = format!("{}:{}", prefix, pin);
    Argon2::default()
        .hash_password(domain_input.as_bytes(), &salt)
        .map(|h| h.to_string())
        .unwrap_or_else(|_| {
            // Unreachable with default Argon2 params; fall back to salted SHA-256
            let raw_salt: [u8; 16] = rand::random();
            let salted = format!("{}:{}:{}", prefix, hex::encode(raw_salt), pin);
            let hash = Sha256::digest(salted.as_bytes());
            format!("{}${}", hex::encode(raw_salt), hex::encode(hash))
        })
}

fn verify_pin_hash(pin: &str, prefix: &str, stored: &str) -> bool {
    // Current Argon2id PHC format ($argon2id$...)
    if stored.starts_with("$argon2") {
        use argon2::{
            password_hash::{PasswordHash, PasswordVerifier},
            Argon2,
        };
        let Ok(parsed) = PasswordHash::new(stored) else {
            return false;
        };
        let domain_input = format!("{}:{}", prefix, pin);
        return Argon2::default()
            .verify_password(domain_input.as_bytes(), &parsed)
            .is_ok();
    }

    // Legacy MD5 hashes during migration
    if !stored.contains('$') {
        let legacy_salted = format!("{}_{}", prefix, pin);
        let legacy_hash = format!("{:x}", md5::compute(legacy_salted.as_bytes()));
        return legacy_hash == stored;
    }

    // Legacy salted SHA-256 hashes during migration
    let parts: Vec<&str> = stored.splitn(2, '$').collect();
    if parts.len() != 2 { return false; }
    let salted = format!("{}:{}:{}", prefix, parts[0], pin);
    let hash = Sha256::digest(salted.as_bytes());
    format!("{}${}", parts[0], hex::encode(hash)) == stored
}

fn verify_and_upgrade_pin(secret_key: &str, pin: &str, prefix: &str, stored: &str) -> bool {
    let ok = verify_pin_hash(pin, prefix, stored);
    if ok && !stored.starts_with("$argon2") {
        let upgraded = hash_pin(pin, prefix);
        let _ = crate::secrets::set_secret(secret_key, &upgraded);
    }
    ok
}

#[tauri::command]
pub fn has_app_lock() -> Result<bool, String> {
    Ok(crate::secrets::get_secret("app_lock_hash")?.is_some())
}

#[tauri::command]
pub fn set_app_lock(pin: String) -> Result<(), String> {
    let pin = pin.trim();
    if pin.len() < 4 {
        return Err("PIN must be at least 4 characters".into());
    }
    let hash = hash_pin(pin, "tailburrow_lock");
    crate::secrets::set_secret("app_lock_hash", &hash)?;
    Ok(())
}

#[tauri::command]
pub fn verify_app_lock(pin: String) -> Result<bool, String> {
    let stored = match crate::secrets::get_secret("app_lock_hash")? {
        Some(h) => h,
        None => return Ok(true),
    };
    Ok(verify_and_upgrade_pin("app_lock_hash", pin.trim(), "tailburrow_lock", &stored))
}

#[tauri::command]
pub fn clear_app_lock(pin: String) -> Result<(), String> {
    let stored = crate::secrets::get_secret("app_lock_hash")?
        .ok_or("No lock configured")?;
    if !verify_pin_hash(pin.trim(), "tailburrow_lock", &stored) {
        return Err("Incorrect PIN".into());
    }
    crate::secrets::delete_secret("app_lock_hash")?;
    Ok(())
}

#[tauri::command]
pub fn set_safe_pin(pin: String) -> Result<(), String> {
    let pin = pin.trim();
    if pin.len() < 4 {
        return Err("PIN must be at least 4 characters".into());
    }
    let hash = hash_pin(pin, "tailburrow_safe");
    crate::secrets::set_secret("app_safe_hash", &hash)?;
    Ok(())
}

#[tauri::command]
pub fn has_safe_pin() -> Result<bool, String> {
    Ok(crate::secrets::get_secret("app_safe_hash")?.is_some())
}

#[tauri::command]
pub fn verify_safe_pin(pin: String) -> Result<bool, String> {
    let stored = match crate::secrets::get_secret("app_safe_hash")? {
        Some(h) => h,
        None => return Ok(false),
    };
    Ok(verify_and_upgrade_pin("app_safe_hash", pin.trim(), "tailburrow_safe", &stored))
}

#[tauri::command]
pub fn clear_safe_pin(pin: String) -> Result<(), String> {
    let stored = crate::secrets::get_secret("app_safe_hash")?
        .ok_or("No safe PIN configured")?;
    if !verify_pin_hash(pin.trim(), "tailburrow_safe", &stored) {
        return Err("Incorrect PIN".into());
    }
    crate::secrets::delete_secret("app_safe_hash")?;
    Ok(())
}

#[tauri::command]
pub async fn import_local_files(
    app: AppHandle,
    file_paths: Vec<String>,
    tags: Vec<String>,
    rating: String,
    sources: Vec<String>,
) -> Result<usize, String> {
    let root = get_root(&app)?;
    library::ensure_layout(&root)?;

    let media_dir = root.join("media");
    let r = match rating.to_lowercase().as_str() {
        "s" | "q" | "e" => rating.to_lowercase(),
        _ => "s".to_string(),
    };

    let mut imported: usize = 0;

    for file_path in &file_paths {
        let src_path = PathBuf::from(file_path);
        if !src_path.exists() {
            continue;
        }

        // ── Read file bytes & compute MD5 ──
        let file_bytes = fs::read(&src_path)
            .map_err(|e| format!("Failed to read {}: {}", file_path, e))?;
        let md5_hash = format!("{:x}", md5::compute(&file_bytes));

        // ── Extension ──
        let ext = src_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_else(|| "bin".to_string());

        // ── Dedup by MD5 ──
        {
            let dedup_conn = db::open(&library::db_path(&root))?;
            db::init_schema(&dedup_conn)?;

            let md5_exists: i64 = dedup_conn
                .query_row(
                    "SELECT COUNT(*) FROM items WHERE md5 = ? AND trashed_at IS NULL",
                    params![md5_hash],
                    |row| row.get(0),
                )
                .map_err(|e| e.to_string())?;

            if md5_exists > 0 {
                continue;
            }
        }

        // ── Use MD5 as source_id (content-addressed) ──
        let source_id = md5_hash.clone();

        // ── Build destination path ──
        let base_filename = format!("local_{}.{}", &source_id[..12], ext);
        let mut filename = base_filename.clone();
        let mut dest_path = media_dir.join(&filename);

        let mut n = 1u32;
        while dest_path.exists() {
            filename = format!("local_{}_dup{}.{}", &source_id[..12], n, ext);
            dest_path = media_dir.join(&filename);
            n += 1;
        }

        // ── Copy file into library ──
        fs::write(&dest_path, &file_bytes)
            .map_err(|e| format!("Failed to write {}: {}", dest_path.display(), e))?;

        // ── Generate thumbnail ──
        let file_rel = format!("media/{}", filename);
        generate_and_save_thumb(&root, &file_rel);

        // ── DB insert (with cleanup on failure) ──
        let cleanup_path = dest_path.clone();
        let db_result = (|| -> Result<(), String> {
            let added_at = Utc::now().to_rfc3339();

            let mut conn = db::open(&library::db_path(&root))?;
            let tx = conn.transaction().map_err(|e| e.to_string())?;

            tx.execute(
                r#"
                INSERT INTO items(
                    source, source_id, md5, remote_url, file_rel, ext,
                    rating, fav_count, score_total, created_at, added_at, primary_artist
                )
                VALUES('local', ?, ?, NULL, ?, ?, ?, NULL, NULL, ?, ?, 'local')
                "#,
                params![
                    source_id,
                    md5_hash,
                    file_rel,
                    ext,
                    r,
                    added_at,
                    added_at,
                ],
            )
            .map_err(|e| e.to_string())?;

            let item_id = tx.last_insert_rowid();

            // Insert tags (all as "general" type)
            let import_tags = E621Tags {
                general: tags.iter().map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).collect(),
                species: vec![],
                character: vec![],
                artist: vec![],
                meta: vec![],
                lore: vec![],
                copyright: vec![],
            };
            insert_tags_for_item(&tx, item_id, &import_tags)?;

            // Insert sources
            for url in &sources {
                let trimmed = url.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let sid = upsert_source(&tx, trimmed)?;
                tx.execute(
                    "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?, ?)",
                    params![item_id, sid],
                )
                .map_err(|e| e.to_string())?;
            }

            tx.commit().map_err(|e| e.to_string())?;
            Ok(())
        })();

        if let Err(e) = db_result {
            let _ = fs::remove_file(&cleanup_path);
            return Err(format!("Failed to import {}: {}", file_path, e));
        }

        imported += 1;
    }

    Ok(imported)
}

pub fn prune_expired_trash(app: &tauri::AppHandle) -> Result<(), String> {
    let root = match get_root(app) {
        Ok(r) => r,
        Err(_) => return Ok(()), // No library loaded yet
    };
    
    let conn = db::open(&library::db_path(&root)).map_err(|e| e.to_string())?;

    // 1. Find expired files
    let mut stmt = conn.prepare(
        "SELECT file_rel FROM items WHERE trashed_at < datetime('now', '-30 days') AND trashed_at IS NOT NULL"
    ).map_err(|e| e.to_string())?;

    let files_to_delete: Vec<String> = stmt.query_map([], |row| row.get(0))
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();

    let cache_dir = root.join(".cache").join("thumbs");

    // 2. Delete files AND thumbnails from disk
    for rel_path in &files_to_delete {
        // Delete the actual file
        let abs_path = root.join(rel_path);
        if abs_path.exists() {
            let _ = std::fs::remove_file(abs_path);
        }

        // Delete the thumbnail
        let name_hash = format!("{:x}", md5::compute(rel_path.as_bytes()));
        let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));
        
        if thumb_path.exists() {
            let _ = std::fs::remove_file(thumb_path);
        }
    }

    // 3. Delete rows from DB
    conn.execute(
        "DELETE FROM items WHERE trashed_at < datetime('now', '-30 days') AND trashed_at IS NOT NULL",
        []
    ).map_err(|e| e.to_string())?;

    Ok(())
}

// ── Find Duplicates (synchronous) ─────────────────────────────


// ── Deleted Check ─────────────────────────────────────────────

#[tauri::command]
pub fn maintenance_deleted_check_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceProgress, String> {
    Ok(state.deleted_check.lock().map_err(|_| "Lock poisoned")?.clone())
}

#[tauri::command]
pub fn maintenance_start_deleted_check(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    {
        let mut st = state.deleted_check.lock().map_err(|_| "Lock poisoned")?;
        if st.running { return Err("Already running".into()); }
        *st = MaintenanceProgress { running: true, current: 0, total: 0, message: "Starting...".into(), started_at: Some(Utc::now().to_rfc3339()) };
    }
    {
        let mut res = state.deleted_results.lock().map_err(|_| "Lock poisoned")?;
        res.clear();
    }

    let state2 = state.inner().clone();
    let app2 = app.clone();

    std::thread::spawn(move || {
        let result: Result<(), String> = (|| {
            let root = get_root(&app2)?;
            let conn = db::open(&library::db_path(&root))?;
            let (username, api_key) = load_e621_creds()?;
            let client = reqwest::blocking::Client::new();

            // ── Phase 1: Collect all deleted favorites from e621 ──
            let tags = format!("fav:{} status:deleted", username);
            let mut page = 1u32;
            let mut deleted_e621_ids: Vec<i64> = Vec::new();

            {
                let mut st = state2.deleted_check.lock().map_err(|_| "Lock poisoned")?;
                st.message = "Fetching deleted favorites from e621...".into();
            }

            loop {
                let resp = client
                    .get("https://e621.net/posts.json")
                    .basic_auth(&username, Some(&api_key))
                    .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
                    .query(&[
                        ("tags", tags.as_str()),
                        ("limit", "320"),
                        ("page", &page.to_string()),
                    ])
                    .send()
                    .map_err(|e| e.to_string())?;

                if !resp.status().is_success() {
                    return Err(format!("e621 API error: HTTP {}", resp.status()));
                }

                let json: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
                let posts = crate::e621::posts(&json);

                if posts.is_empty() { break; }

                for post in &posts {
                    if let Some(id) = post.get("id").and_then(|i| i.as_i64()) {
                        deleted_e621_ids.push(id);
                    }
                }

                {
                    let mut st = state2.deleted_check.lock().map_err(|_| "Lock poisoned")?;
                    st.message = format!("Scanned {} pages, {} deleted favorites so far...", page, deleted_e621_ids.len());
                }

                if posts.len() < 320 { break; }
                page += 1;
                std::thread::sleep(std::time::Duration::from_millis(500));
                if *state2.cancel_requested.lock().map_err(|_| "Lock poisoned")? {
                    return Err("Cancelled by user.".into());
                }
            }

            // ── Phase 2: Cross-reference with local library ──
            let mut in_library: Vec<(i64, i64)> = Vec::new(); // (post_id, item_id)

            for &post_id in &deleted_e621_ids {
                let item_id: Option<i64> = conn.query_row(
                    "SELECT item_id FROM items WHERE source='e621' AND source_id=? AND trashed_at IS NULL",
                    params![post_id.to_string()],
                    |r| r.get(0),
                ).ok();

                if let Some(id) = item_id {
                    in_library.push((post_id, id));
                }
            }

            let total = in_library.len() as u32;
            {
                let mut st = state2.deleted_check.lock().map_err(|_| "Lock poisoned")?;
                st.total = total;
                st.message = format!(
                    "Found {} deleted favorites, {} in library. Fetching reasons...",
                    deleted_e621_ids.len(), total
                );
            }

            // ── Phase 3: Fetch deletion reasons via HTML & auto-tag ──
            let deleted_tag_id = upsert_tag(&conn, "deleted_on_e621", "meta")?;
            let mut results: Vec<DeletedPostInfo> = Vec::new();
            let mut checked = 0u32;
            let mut category_counts: std::collections::HashMap<String, u32> = std::collections::HashMap::new();

            for (post_id, item_id) in &in_library {
                checked += 1;

                // Fetch HTML page — explicitly request HTML, no auth (avoids JSON redirect)
                let reason = match client
                    .get(format!("https://e621.net/posts/{}", post_id))
                    .header("User-Agent", concat!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) TailBurrow/", env!("CARGO_PKG_VERSION")))
                    .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
                    .send()
                {
                    Ok(resp) => {
                        let content_type = resp.headers()
                            .get("content-type")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_lowercase();

                        if resp.status().is_success() {
                            match resp.text() {
                                Ok(body) => {
                                    if content_type.contains("json") {
                                        // Got JSON instead of HTML — try to parse
                                        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) {
                                            json.get("post")
                                                .and_then(|p| p.get("flags"))
                                                .and_then(|f| f.get("reason"))
                                                .and_then(|r| r.as_str())
                                                .map(|s| s.to_string())
                                                .unwrap_or_else(|| "Unknown reason (JSON response)".to_string())
                                        } else {
                                            "Unknown reason (parse error)".to_string()
                                        }
                                    } else {
                                        extract_deletion_reason(&body)
                                    }
                                }
                                Err(_) => "Unknown reason (read error)".to_string(),
                            }
                        } else {
                            format!("Unknown reason (HTTP {})", resp.status())
                        }
                    }
                    Err(e) => format!("Unknown reason ({})", e),
                };

                let category = categorize_deletion_reason(&reason);

                // Always apply deleted_on_e621
                conn.execute(
                    "INSERT OR IGNORE INTO item_tags(item_id, tag_id) VALUES(?,?)",
                    params![item_id, deleted_tag_id],
                ).ok();

                // Apply category-specific tag if different
                if category != "deleted_on_e621" {
                    let cat_tag_id = upsert_tag(&conn, category, "meta")?;
                    conn.execute(
                        "INSERT OR IGNORE INTO item_tags(item_id, tag_id) VALUES(?,?)",
                        params![item_id, cat_tag_id],
                    ).ok();
                }

                *category_counts.entry(category.to_string()).or_insert(0) += 1;

                results.push(DeletedPostInfo {
                    post_id: *post_id,
                    item_id: *item_id,
                    reason: reason.clone(),
                    tag_applied: category.to_string(),
                });

                {
                    let mut st = state2.deleted_check.lock().map_err(|_| "Lock poisoned")?;
                    st.current = checked;
                    st.message = format!("Fetching reasons: {}/{} — {}", checked, total, reason.chars().take(60).collect::<String>());
                }

                // Rate limit — be gentle with HTML pages
                std::thread::sleep(std::time::Duration::from_millis(700));
                if *state2.cancel_requested.lock().map_err(|_| "Lock poisoned")? {
                    return Err("Cancelled by user.".into());
                }
            }

            // Store results
            {
                let mut res = state2.deleted_results.lock().map_err(|_| "Lock poisoned")?;
                *res = results;
            }

            // Build summary
            let ai = category_counts.get("ai_generated").copied().unwrap_or(0);
            let artist = category_counts.get("artist_requested_deletion").copied().unwrap_or(0);
            let paysite = category_counts.get("paysite_content").copied().unwrap_or(0);
            let inferior = category_counts.get("inferior_version").copied().unwrap_or(0);
            let other = category_counts.get("deleted_on_e621").copied().unwrap_or(0);

            {
                let mut st = state2.deleted_check.lock().map_err(|_| "Lock poisoned")?;
                st.running = false;
                st.current = total;
                st.total = total;

                let mut parts = vec![
                    format!("{} deleted on e621, {} in library", deleted_e621_ids.len(), in_library.len()),
                ];
                if ai > 0 { parts.push(format!("AI: {}", ai)); }
                if artist > 0 { parts.push(format!("Artist request: {}", artist)); }
                if paysite > 0 { parts.push(format!("Paysite: {}", paysite)); }
                if inferior > 0 { parts.push(format!("Inferior/duplicate: {}", inferior)); }
                if other > 0 { parts.push(format!("Other: {}", other)); }

                st.message = parts.join(" • ");
            }

            Ok(())
        })();

        if let Err(e) = result {
            if let Ok(mut st) = state2.deleted_check.lock() {
                st.running = false;
                st.message = format!("Error: {}", e);
            }
        }
    });

    Ok(())
}

#[tauri::command]
pub fn maintenance_cancel_deleted_check(state: tauri::State<'_, Arc<MaintenanceState>>) -> Result<(), String> {
    let mut cancel = state.cancel_requested.lock().map_err(|_| "Lock poisoned")?;
    *cancel = true;
    Ok(())
}

#[tauri::command]
pub fn maintenance_cancel_metadata_update(state: tauri::State<'_, Arc<MaintenanceState>>) -> Result<(), String> {
    let mut cancel = state.cancel_requested.lock().map_err(|_| "Lock poisoned")?;
    *cancel = true;
    Ok(())
}

#[tauri::command]
pub fn maintenance_cancel_fa_upgrade(state: tauri::State<'_, Arc<MaintenanceState>>) -> Result<(), String> {
    let mut cancel = state.cancel_requested.lock().map_err(|_| "Lock poisoned")?;
    *cancel = true;
    Ok(())
}

#[tauri::command]
pub fn maintenance_get_deleted_results(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<Vec<DeletedPostInfo>, String> {
    let res = state.deleted_results.lock().map_err(|_| "Lock poisoned")?;
    Ok(res.clone())
}

#[tauri::command]
pub async fn e621_unfavorite(post_id: i64) -> Result<Status, String> {
    let (username, api_key) = load_e621_creds()?;

    let client = reqwest::Client::new();
    let resp = client
        .delete(format!("https://e621.net/favorites/{}.json", post_id))
        .basic_auth(username, Some(api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    // 204 = success, 404 = already not favorited
    if !resp.status().is_success() && resp.status().as_u16() != 404 {
        return Err(format!("Unfavorite failed: HTTP {}", resp.status()));
    }

    Ok(Status { ok: true, message: "Unfavorited".into() })
}

// ── Metadata Update ───────────────────────────────────────────

#[tauri::command]
pub fn maintenance_metadata_update_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceProgress, String> {
    Ok(state.metadata_update.lock().map_err(|_| "Lock poisoned")?.clone())
}

#[tauri::command]
pub fn maintenance_start_metadata_update(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    {
        let mut st = state.metadata_update.lock().map_err(|_| "Lock poisoned")?;
        if st.running { return Err("Already running".into()); }
        *st = MaintenanceProgress { running: true, current: 0, total: 0, message: "Starting...".into(), started_at: Some(Utc::now().to_rfc3339()) };
    }

    let state2 = state.inner().clone();
    let app2 = app.clone();

    std::thread::spawn(move || {
        let result: Result<(), String> = (|| {
            let root = get_root(&app2)?;
            let mut conn = db::open(&library::db_path(&root))?;
            conn.busy_timeout(std::time::Duration::from_secs(30)).map_err(|e| e.to_string())?;

            // Collect (item_id, source_id) pairs — scope the statement borrow
            let all_items: Vec<(i64, i64)> = {
                let mut stmt = conn.prepare(
                    "SELECT item_id, source_id FROM items WHERE source = 'e621' AND trashed_at IS NULL"
                ).map_err(|e| e.to_string())?;

                let result = stmt.query_map([], |row| {
                        let item_id: i64 = row.get(0)?;
                        let sid: String = row.get(1)?;
                        Ok((item_id, sid.parse::<i64>().unwrap_or(0)))
                    })
                    .map_err(|e| e.to_string())?
                    .filter_map(|r| r.ok())
                    .filter(|(_, sid)| *sid > 0)
                    .collect();
                result
            };

            let total = all_items.len() as u32;
            {
                let mut st = state2.metadata_update.lock().map_err(|_| "Lock poisoned")?;
                st.total = total;
                st.message = format!("Updating {} posts...", total);
            }

            if total == 0 {
                let mut st = state2.metadata_update.lock().map_err(|_| "Lock poisoned")?;
                st.running = false;
                st.message = "No e621 posts to update.".into();
                return Ok(());
            }

            let (username, api_key) = load_e621_creds()?;
            let client = reqwest::blocking::Client::new();
            let mut updated = 0u32;
            let mut checked = 0u32;
            let mut errors = 0u32;

            // Build a lookup: e621_source_id → item_id
            let id_map: std::collections::HashMap<i64, i64> = all_items.iter()
                .map(|(item_id, sid)| (*sid, *item_id))
                .collect();

            let source_ids: Vec<i64> = all_items.iter().map(|(_, sid)| *sid).collect();

            for chunk in source_ids.chunks(100) {
                let ids_str = chunk.iter()
                    .map(|id| id.to_string())
                    .collect::<Vec<_>>()
                    .join(",");

                let resp = client
                    .get("https://e621.net/posts.json")
                    .basic_auth(&username, Some(&api_key))
                    .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
                    .query(&[
                        ("tags", format!("id:{}", ids_str)),
                        ("limit", "320".to_string()),
                        ("mode", "extended".to_string()),
                    ])
                    .send();

                match resp {
                    Ok(r) if r.status().is_success() => {
                        if let Ok(json) = r.json::<serde_json::Value>() {
                            let posts = crate::e621::normalized_posts(&json);

                            let tx = conn.transaction().map_err(|e| e.to_string())?;

                            for post in &posts {
                                let post_id = post.get("id").and_then(|i| i.as_i64()).unwrap_or(0);
                                let item_id = match id_map.get(&post_id) {
                                    Some(id) => *id,
                                    None => continue,
                                };

                                let score_total = post.get("score")
                                    .and_then(|s| s.get("total"))
                                    .and_then(|t| t.as_i64());
                                let fav_count = post.get("fav_count").and_then(|f| f.as_i64());
                                let rating = post.get("rating")
                                    .and_then(|r| r.as_str())
                                    .map(|s| s.to_string());

                                // Update item fields
                                tx.execute(
                                    "UPDATE items SET score_total=?, fav_count=?, rating=? WHERE item_id=?",
                                    params![score_total, fav_count, rating, item_id],
                                ).ok();

                                // Parse tags
                                let tags_obj = post.get("tags").cloned()
                                    .unwrap_or(serde_json::Value::Null);

                                let vec_from = |k: &str| -> Vec<String> {
                                    tags_obj.get(k)
                                        .and_then(|v| v.as_array())
                                        .map(|a| a.iter()
                                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                            .collect())
                                        .unwrap_or_default()
                                };

                                let tags = E621Tags {
                                    general: vec_from("general"),
                                    species: vec_from("species"),
                                    character: vec_from("character"),
                                    artist: vec_from("artist"),
                                    meta: vec_from("meta"),
                                    lore: vec_from("lore"),
                                    copyright: vec_from("copyright"),
                                };

                                // Replace tags
                                tx.execute("DELETE FROM item_tags WHERE item_id=?", [item_id]).ok();
                                if let Err(e) = insert_tags_for_item(&tx, item_id, &tags) {
                                    eprintln!("[maintenance] tag insert error for {}: {}", post_id, e);
                                    errors += 1;
                                    continue;
                                }

                                // Update primary artist
                                let primary_artist = sanitize_slug(&pick_primary_artist(&tags.artist));
                                tx.execute(
                                    "UPDATE items SET primary_artist=? WHERE item_id=?",
                                    params![primary_artist, item_id],
                                ).ok();

                                // Update sources
                                let sources: Vec<String> = post.get("sources")
                                    .and_then(|s| s.as_array())
                                    .map(|arr| arr.iter()
                                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                        .collect())
                                    .unwrap_or_default();

                                tx.execute("DELETE FROM item_sources WHERE item_id=?", [item_id]).ok();
                                for url in &sources {
                                    if let Ok(sid) = upsert_source(&tx, url) {
                                        tx.execute(
                                            "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?,?)",
                                            params![item_id, sid],
                                        ).ok();
                                    }
                                }

                                updated += 1;
                            }

                            tx.commit().map_err(|e| e.to_string())?;
                        }
                    }
                    _ => {
                        errors += chunk.len() as u32;
                    }
                }

                checked += chunk.len() as u32;
                {
                    let mut st = state2.metadata_update.lock().map_err(|_| "Lock poisoned")?;
                    st.current = checked;
                    st.message = format!("Updated {}/{}...", updated, total);
                }

                std::thread::sleep(std::time::Duration::from_millis(500));
                if *state2.cancel_requested.lock().map_err(|_| "Lock poisoned")? {
                    return Err("Cancelled by user.".into());
                }
            }

            {
                let mut st = state2.metadata_update.lock().map_err(|_| "Lock poisoned")?;
                st.running = false;
                st.current = total;
                st.message = format!(
                    "Done. Updated {} of {} posts.{}",
                    updated, total,
                    if errors > 0 { format!(" {} errors.", errors) } else { String::new() }
                );
            }

            Ok(())
        })();

        if let Err(e) = result {
            if let Ok(mut st) = state2.metadata_update.lock() {
                st.running = false;
                st.message = format!("Error: {}", e);
            }
        }
    });

    Ok(())
}

// ── FA → e621 Upgrade ─────────────────────────────────────────

#[tauri::command]
pub fn maintenance_fa_upgrade_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceProgress, String> {
    Ok(state.fa_upgrade.lock().map_err(|_| "Lock poisoned")?.clone())
}

#[tauri::command]
pub fn maintenance_start_fa_upgrade(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    {
        let mut st = state.fa_upgrade.lock().map_err(|_| "Lock poisoned")?;
        if st.running { return Err("Already running".into()); }
        *st = MaintenanceProgress { running: true, current: 0, total: 0, message: "Starting...".into(), started_at: Some(Utc::now().to_rfc3339()) };
    }

    let state2 = state.inner().clone();
    let app2 = app.clone();

    std::thread::spawn(move || {
        let result: Result<(), String> = (|| {
            let root = get_root(&app2)?;
            let conn = db::open(&library::db_path(&root))?;

            // 1. Collect all non-e621 items with MD5 (FA + local)
            let mut stmt = conn.prepare(
                "SELECT item_id, source, source_id, md5, file_rel FROM items \
                 WHERE source != 'e621' AND md5 IS NOT NULL AND md5 != '' \
                 AND trashed_at IS NULL"
            ).map_err(|e| e.to_string())?;

            let candidates: Vec<(i64, String, String, String, String)> = stmt
                .query_map([], |row| Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                )))
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();

            let total = candidates.len() as u32;
            {
                let mut st = state2.fa_upgrade.lock().map_err(|_| "Lock poisoned")?;
                st.total = total;
                st.message = format!("Checking {} non-e621 posts...", total);
            }

            if total == 0 {
                let mut st = state2.fa_upgrade.lock().map_err(|_| "Lock poisoned")?;
                st.running = false;
                st.message = "No non-e621 posts to check.".into();
                return Ok(());
            }

            // 2. Collect known e621 MD5s for local fast-path dedup
            let mut e621_stmt = conn.prepare(
                "SELECT md5 FROM items WHERE source = 'e621' AND md5 IS NOT NULL AND md5 != '' AND trashed_at IS NULL"
            ).map_err(|e| e.to_string())?;

            let known_e621_md5s: std::collections::HashSet<String> = e621_stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();

            let (username, api_key) = load_e621_creds()?;
            let client = reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .map_err(|e| e.to_string())?;

            let mut enriched = 0u32;
            let mut upgraded_file = 0u32;
            let mut metadata_only = 0u32;
            let mut skipped = 0u32;
            let mut errors = 0u32;
            let mut checked = 0u32;

            for (item_id, _item_source, _source_id, md5, file_rel) in &candidates {
                checked += 1;

                // Fast path: already have this MD5 as e621 item locally — skip
                if known_e621_md5s.contains(md5) {
                    skipped += 1;
                    update_enrich_progress(&state2, checked, total, enriched, skipped);
                    continue;
                }

                // ── Strategy 1: MD5 lookup (fast, exact match) ──
                let e621_post = match find_e621_by_md5(&client, &username, &api_key, md5) {
                    Ok(Some(post)) => Some(post),
                    Ok(None) => {
                        // ── Strategy 2: IQDB visual search (slower, catches edits/recompression) ──
                        let local_path = root.join(file_rel);
                        match find_e621_by_iqdb(&client, &username, &api_key, &local_path) {
                            Ok(Some(post)) => Some(post),
                            Ok(None) => None,
                            Err(e) => {
                                eprintln!("[enrich] IQDB error for item {}: {}", item_id, e);
                                None
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("[enrich] MD5 lookup error for item {}: {}", item_id, e);
                        errors += 1;
                        update_enrich_progress(&state2, checked, total, enriched, skipped);
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        continue;
                    }
                };

                let e621_post = match e621_post {
                    Some(p) => p,
                    None => {
                        skipped += 1;
                        update_enrich_progress(&state2, checked, total, enriched, skipped);
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        continue;
                    }
                };

                let e6_id = e621_post.get("id")
                    .and_then(|i| i.as_i64())
                    .unwrap_or(0);

                if e6_id == 0 {
                    skipped += 1;
                    update_enrich_progress(&state2, checked, total, enriched, skipped);
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    continue;
                }

                // ── Extract e621 metadata ──
                let tags_obj = e621_post.get("tags").cloned()
                    .unwrap_or(serde_json::Value::Null);
                let vec_from = |k: &str| -> Vec<String> {
                    tags_obj.get(k)
                        .and_then(|v| v.as_array())
                        .map(|a| a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect())
                        .unwrap_or_default()
                };

                let e6_tags = E621Tags {
                    general: vec_from("general"),
                    species: vec_from("species"),
                    character: vec_from("character"),
                    artist: vec_from("artist"),
                    meta: vec_from("meta"),
                    lore: vec_from("lore"),
                    copyright: vec_from("copyright"),
                };

                let e6_rating = e621_post.get("rating")
                    .and_then(|r| r.as_str())
                    .map(|s| s.to_string());
                let e6_fav_count = e621_post.get("fav_count").and_then(|f| f.as_i64());
                let e6_score = e621_post.get("score")
                    .and_then(|s| s.get("total"))
                    .and_then(|t| t.as_i64());
                let e6_created = e621_post.get("created_at")
                    .and_then(|c| c.as_str())
                    .map(|s| s.to_string());

                let e6_sources: Vec<String> = e621_post.get("sources")
                    .and_then(|s| s.as_array())
                    .map(|arr| arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect())
                    .unwrap_or_default();

                let primary_artist = sanitize_slug(&pick_primary_artist(&e6_tags.artist));

                // ── Check if e621 has a file (not deleted) ──
                let file_url = e621_post.get("file")
                    .and_then(|f| f.get("url"))
                    .and_then(|u| u.as_str())
                    .filter(|u| !u.is_empty())
                    .map(|s| s.to_string());
                let e6_width = e621_post.get("file")
                    .and_then(|f| f.get("width"))
                    .and_then(|w| w.as_i64())
                    .unwrap_or(0);
                let e6_height = e621_post.get("file")
                    .and_then(|f| f.get("height"))
                    .and_then(|h| h.as_i64())
                    .unwrap_or(0);
                let e6_ext = e621_post.get("file")
                    .and_then(|f| f.get("ext"))
                    .and_then(|e| e.as_str())
                    .unwrap_or("jpg")
                    .to_string();
                let e6_file_md5 = e621_post.get("file")
                    .and_then(|f| f.get("md5"))
                    .and_then(|m| m.as_str())
                    .map(|s| s.to_string());
                let e6_resolution = e6_width * e6_height;

                // ── Get local file resolution ──
                let local_path = root.join(file_rel);
                let local_resolution = get_image_resolution(&local_path);

                let should_replace_file = file_url.is_some()
                    && e6_resolution > 0
                    && e6_resolution > local_resolution;

                if should_replace_file {
                    // ── Download higher-res e621 file & replace ──
                    let file_url_str = file_url.as_ref().unwrap();
                    let now = chrono::Local::now().to_rfc3339();

                    // Trash current item first so MD5 dedup doesn't block
                    conn.execute(
                        "UPDATE items SET trashed_at = ? WHERE item_id = ?",
                        params![now, item_id],
                    ).ok();

                    let post_input = E621PostInput {
                        id: e6_id,
                        file_url: file_url_str.clone(),
                        file_ext: e6_ext,
                        file_md5: e6_file_md5,
                        rating: e6_rating,
                        fav_count: e6_fav_count,
                        score_total: e6_score,
                        created_at: e6_created,
                        sources: e6_sources,
                        tags: e6_tags,
                        pools: vec![],
                    };

                    match download_and_insert_e621_post(&app2, &client, &post_input, None) {
                        Ok(_) => {
                            upgraded_file += 1;
                            enriched += 1;
                        }
                        Err(e) => {
                            // Download failed — restore original item
                            conn.execute(
                                "UPDATE items SET trashed_at = NULL WHERE item_id = ?",
                                params![item_id],
                            ).ok();
                            eprintln!("[enrich] file upgrade failed for e621#{}: {}", e6_id, e);
                            errors += 1;
                        }
                    }
                } else {
                    // ── Metadata-only enrichment (keep local file) ──
                    let enrich_result: Result<(), String> = (|| {
                        // Update item metadata fields
                        conn.execute(
                            "UPDATE items SET rating = COALESCE(?, rating), \
                             fav_count = COALESCE(?, fav_count), \
                             score_total = COALESCE(?, score_total), \
                             primary_artist = ? \
                             WHERE item_id = ?",
                            params![
                                e6_rating,
                                e6_fav_count,
                                e6_score,
                                primary_artist,
                                item_id
                            ],
                        ).map_err(|e| e.to_string())?;

                        // Replace tags with e621's categorized tags
                        conn.execute(
                            "DELETE FROM item_tags WHERE item_id = ?",
                            [item_id],
                        ).map_err(|e| e.to_string())?;
                        insert_tags_for_item(&conn, *item_id, &e6_tags)?;

                        // Add e621 post link as source
                        let e6_post_url = format!("https://e621.net/posts/{}", e6_id);
                        let sid = upsert_source(&conn, &e6_post_url)?;
                        conn.execute(
                            "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?,?)",
                            params![item_id, sid],
                        ).map_err(|e| e.to_string())?;

                        // Add e621's source links
                        for url in &e6_sources {
                            let sid = upsert_source(&conn, url)?;
                            conn.execute(
                                "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?,?)",
                                params![item_id, sid],
                            ).map_err(|e| e.to_string())?;
                        }

                        Ok(())
                    })();

                    match enrich_result {
                        Ok(_) => {
                            metadata_only += 1;
                            enriched += 1;
                        }
                        Err(e) => {
                            eprintln!("[enrich] metadata update failed for item {}: {}", item_id, e);
                            errors += 1;
                        }
                    }
                }

                update_enrich_progress(&state2, checked, total, enriched, skipped);
                std::thread::sleep(std::time::Duration::from_millis(500));
                if *state2.cancel_requested.lock().map_err(|_| "Lock poisoned")? {
                    return Err("Cancelled by user.".into());
                }
            }

            {
                let mut st = state2.fa_upgrade.lock().map_err(|_| "Lock poisoned")?;
                st.running = false;
                st.current = total;
                st.message = format!(
                    "Done. {} enriched ({} file upgrades, {} metadata-only), {} not on e621, {} errors.",
                    enriched, upgraded_file, metadata_only, skipped, errors
                );
            }

            Ok(())
        })();

        if let Err(e) = result {
            if let Ok(mut st) = state2.fa_upgrade.lock() {
                st.running = false;
                st.message = format!("Error: {}", e);
            }
        }
    });

    Ok(())
}

/// Look up an e621 post by MD5 hash. Returns the post JSON if found.
fn find_e621_by_md5(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    md5: &str,
) -> Result<Option<serde_json::Value>, String> {
    let resp = client
        .get("https://e621.net/posts.json")
        .basic_auth(username, Some(api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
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

/// Look up an e621 post by visual similarity using IQDB.
/// Uploads the local file and returns the best match if similarity is high enough.
fn find_e621_by_iqdb(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    file_path: &std::path::Path,
) -> Result<Option<serde_json::Value>, String> {
    if !file_path.exists() {
        return Ok(None);
    }

    let ext = file_path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    // IQDB only works with images, not video
    if ["mp4", "webm", "gif"].contains(&ext.as_str()) {
        return Ok(None);
    }

    // Read the file
    let file_bytes = fs::read(file_path).map_err(|e| e.to_string())?;

    // Determine MIME type
    let mime_type = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    };

    let file_name = file_path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image.jpg")
        .to_string();

    // Build multipart form
    let part = reqwest::blocking::multipart::Part::bytes(file_bytes)
        .file_name(file_name)
        .mime_str(mime_type)
        .map_err(|e| e.to_string())?;

    let form = reqwest::blocking::multipart::Form::new()
        .part("file", part);

    // Rate limit before IQDB request
    std::thread::sleep(std::time::Duration::from_millis(1500));

    let resp = client
        .post("https://e621.net/iqdb_queries.json")
        .basic_auth(username, Some(api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
        .multipart(form)
        .send()
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        // IQDB can return 422 for unsupported formats or too-small images
        if resp.status().as_u16() == 422 {
            return Ok(None);
        }
        return Err(format!("IQDB HTTP {}", resp.status()));
    }

    let json: serde_json::Value = resp.json().map_err(|e| e.to_string())?;

    // The IQDB response is an array of matches.
    // Each match has: { "post": { ... }, "score": float }
    // Higher score = more similar. We want score >= ~90% for a confident match.
    let matches = json.as_array().cloned().unwrap_or_default();

    for m in &matches {
        let score = m.get("score")
            .and_then(|s| s.as_f64())
            .unwrap_or(0.0);

        // Only accept high-confidence matches (90%+)
        if score < 90.0 {
            continue;
        }

        if let Some(post) = m.get("post") {
            let post_id = post.get("id").and_then(|i| i.as_i64()).unwrap_or(0);
            if post_id == 0 {
                continue;
            }

            // IQDB returns a minimal post object — we need the full post data.
            // Fetch the complete post from the API.
            std::thread::sleep(std::time::Duration::from_millis(500));

            let full_post = find_e621_by_id(client, username, api_key, post_id)?;
            if let Some(fp) = full_post {
                return Ok(Some(fp));
            }
        }
    }

    Ok(None)
}

/// Fetch a single e621 post by ID. Returns the full post JSON.
fn find_e621_by_id(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    post_id: i64,
) -> Result<Option<serde_json::Value>, String> {
    let resp = client
        .get("https://e621.net/posts.json")
        .basic_auth(username, Some(api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
        .query(&[
            ("tags", format!("id:{}", post_id)),
            ("limit", "1".to_string()),
            ("mode", "extended".to_string()),
        ])
        .send()
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("e621 post fetch HTTP {}", resp.status()));
    }

    let json: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
    Ok(crate::e621::normalized_posts(&json).into_iter().next())
}

fn update_enrich_progress(
    state: &Arc<MaintenanceState>,
    checked: u32,
    total: u32,
    enriched: u32,
    skipped: u32,
) {
    if let Ok(mut st) = state.fa_upgrade.lock() {
        st.current = checked;
        st.message = format!(
            "Checked {}/{}... {} enriched, {} skipped",
            checked, total, enriched, skipped
        );
    }
}

fn get_image_resolution(path: &std::path::Path) -> i64 {
    if !path.exists() {
        return 0;
    }
    let ext = path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    // Skip videos — can't easily compare resolution
    if ["mp4", "webm"].contains(&ext.as_str()) {
        return 0;
    }

    match image::image_dimensions(path) {
        Ok((w, h)) => (w as i64) * (h as i64),
        Err(_) => 0,
    }
}

#[derive(Serialize)]
pub struct TagSuggestion {
    pub name: String,
    pub tag_type: String,
}

#[tauri::command]
pub async fn search_tags(app: AppHandle, prefix: String, limit: Option<u32>) -> Result<Vec<TagSuggestion>, String> {
    let limit = limit.unwrap_or(10);
    let prefix = prefix.trim().to_lowercase();
    if prefix.is_empty() {
        return Ok(vec![]);
    }

    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        let pattern = format!("{}%", prefix);
        let mut stmt = conn.prepare(
            "SELECT t.name, t.type \
             FROM tags t \
             WHERE t.name LIKE ?1 \
             LIMIT ?2"
        ).map_err(|e| e.to_string())?;

        let rows = stmt.query_map(params![pattern, limit], |row| {
            Ok(TagSuggestion {
                name: row.get(0)?,
                tag_type: row.get(1)?,
            })
        }).map_err(|e| e.to_string())?;

        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_post_pools(app: AppHandle, source_id: String) -> Result<Vec<PoolInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (root, conn) = open_reader_for_app(&app)?;

        let mut stmt = conn.prepare(
            "SELECT DISTINCT pool_id FROM post_pools WHERE source_id = ?"
        ).map_err(|e| e.to_string())?;

        let pool_ids: Vec<i64> = stmt
            .query_map(params![source_id], |row| row.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();

        if pool_ids.is_empty() {
            return Ok(vec![]);
        }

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

#[tauri::command]
pub fn load_app_settings(app: AppHandle) -> Result<String, String> {
    let root = get_root(&app)?;
    let path = root.join(".cache").join("settings.json");
    if !path.exists() {
        return Ok("{}".to_string());
    }
    std::fs::read_to_string(&path).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_app_settings(app: AppHandle, json: String) -> Result<(), String> {
    let root = get_root(&app)?;
    let dir = root.join(".cache");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("settings.json");
    std::fs::write(&path, json).map_err(|e| e.to_string())
}

fn video_url_for(
    media_server: &crate::media_server::MediaServer,
    root: &std::path::Path,
    file_abs: &std::path::Path,
    ext: Option<&str>,
) -> Option<String> {
    let ext = ext.unwrap_or("").to_ascii_lowercase();
    if ext == "mp4" || ext == "webm" {
        media_server.url_for_file(root, file_abs)
    } else {
        None
    }
}

#[tauri::command]
pub fn get_media_url(app: AppHandle, path: String) -> Result<Option<String>, String> {
    let root = get_root(&app)?;
    let media_server = app.state::<crate::media_server::MediaServer>();
    Ok(media_server.url_for_file(&root, std::path::Path::new(&path)))
}

fn resolve_library_item_path(app: &AppHandle, item_id: i64) -> Result<std::path::PathBuf, String> {
    let root = get_root(app)?;
    let file_rel: String = with_db(app, |conn| {
        conn.query_row(
            "SELECT file_rel FROM items WHERE item_id = ?1",
            rusqlite::params![item_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("Item not found: {e}"))
    })?;

    let canon_root = root.canonicalize().map_err(|e| format!("Invalid library root: {e}"))?;
    let candidate = root.join(&file_rel);
    let canon_target = candidate
        .canonicalize()
        .map_err(|e| format!("File not found on disk: {e}"))?;

    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return Err("Refusing to access file outside library root".into());
    }
    Ok(canon_target)
}

#[tauri::command]
pub fn open_library_file(app: AppHandle, item_id: i64) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = resolve_library_item_path(&app, item_id)?;
    app.opener()
        .open_path(path.to_string_lossy().to_string(), None::<String>)
        .map_err(|e| format!("Failed to open file: {e}"))
}

#[tauri::command]
pub fn reveal_library_file(app: AppHandle, item_id: i64) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = resolve_library_item_path(&app, item_id)?;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| format!("Failed to reveal file: {e}"))
}

fn unique_zip_entry_name(file_path: &std::path::Path, used: &mut std::collections::HashSet<String>) -> String {
    let base_name = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("file");

    if used.insert(base_name.to_lowercase()) {
        return base_name.to_string();
    }

    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("file");
    let ext = file_path
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty());

    let mut counter = 2u32;
    loop {
        let candidate = match ext {
            Some(e) => format!("{stem} ({counter}).{e}"),
            None => format!("{stem} ({counter})"),
        };
        if used.insert(candidate.to_lowercase()) {
            return candidate;
        }
        counter += 1;
    }
}

fn write_files_to_zip<F>(
    files: &[std::path::PathBuf],
    dest_path: &std::path::Path,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<u32, String>
where
    F: FnMut(u32, u32, &str),
{
    let is_cancelled = || cancel.is_some_and(|f| f.load(Ordering::Relaxed));
    if files.is_empty() {
        return Err("No files to export.".into());
    }
    if is_cancelled() {
        return Err("Export cancelled.".into());
    }

    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Failed to prepare export directory: {e}"))?;
        }
    }

    let seq = MEDIA_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.{}.{}.tmp",
        dest_path.file_name().and_then(|s| s.to_str()).unwrap_or("export.zip"),
        std::process::id(),
        seq
    );
    let tmp_path = match dest_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.join(tmp_name),
        _ => std::path::PathBuf::from(tmp_name),
    };

    let total = files.iter().filter(|p| p.is_file()).count() as u32;

    let result: Result<u32, String> = (|| {
        let out_file = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("Failed to create ZIP file: {e}"))?;
        let mut zip_writer = zip::ZipWriter::new(out_file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);

        let mut used_names = std::collections::HashSet::new();
        let mut exported = 0u32;
        let mut buf = [0u8; 64 * 1024];

        for src in files {
            if is_cancelled() {
                return Err("Export cancelled.".into());
            }
            if !src.is_file() {
                continue;
            }
            let entry_name = unique_zip_entry_name(src, &mut used_names);
            on_progress(exported, total, &entry_name);
            zip_writer
                .start_file(&entry_name, options)
                .map_err(|e| format!("Failed to start ZIP entry: {e}"))?;
            let mut input = std::fs::File::open(src)
                .map_err(|e| format!("Failed to read {}: {e}", src.display()))?;
            loop {
                if is_cancelled() {
                    return Err("Export cancelled.".into());
                }
                let n = input
                    .read(&mut buf)
                    .map_err(|e| format!("Failed to read {}: {e}", src.display()))?;
                if n == 0 {
                    break;
                }
                zip_writer
                    .write_all(&buf[..n])
                    .map_err(|e| format!("Failed to write {} to ZIP: {e}", entry_name))?;
            }
            exported += 1;
            on_progress(exported, total, &entry_name);
        }

        if exported == 0 {
            return Err("None of the selected files exist on disk.".into());
        }
        if is_cancelled() {
            return Err("Export cancelled.".into());
        }

        zip_writer
            .finish()
            .map_err(|e| format!("Failed to finalize ZIP archive: {e}"))?;
        Ok(exported)
    })();

    match result {
        Ok(count) => {
            if let Err(e) = std::fs::rename(&tmp_path, dest_path) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!("Failed to save ZIP file: {e}"));
            }
            Ok(count)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(e)
        }
    }
}

#[tauri::command]
pub async fn export_items_zip(
    app: AppHandle,
    item_ids: Vec<i64>,
    dest_path: String,
) -> Result<u32, String> {
    if item_ids.is_empty() {
        return Err("No items selected to export.".into());
    }

    if !ALLOW_APP_CLOSE.load(Ordering::Relaxed) {
        ZIP_CANCEL_REQUESTED.store(false, Ordering::SeqCst);
    }

    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::with_capacity(item_ids.len());
    for id in item_ids {
        if !seen.insert(id) {
            continue;
        }
        if let Ok(path) = resolve_library_item_path(&app, id) {
            files.push(path);
        }
    }

    if files.is_empty() {
        return Err("None of the selected files could be found in the library.".into());
    }

    let dest = std::path::PathBuf::from(dest_path);
    let emit_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = AtomicCounterGuard::new(&ACTIVE_ZIP_EXPORTS);
        write_files_to_zip(&files, &dest, Some(&ZIP_CANCEL_REQUESTED), |current, total, filename| {
            let _ = emit_app.emit(
                "zip-export-progress",
                ZipExportProgress {
                    current,
                    total,
                    filename: filename.to_string(),
                },
            );
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn seed_test_db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::init_schema(&conn).unwrap();

        let samples = [
            (1, "e621", "101", "media/1.png", "png", "s", "fox"),
            (2, "e621", "102", "media/2.png", "png", "q", "fox"),
            (3, "e621", "103", "media/3.mp4", "mp4", "e", "fox"),
            (4, "furaffinity", "104", "media/4.jpg", "jpg", "s", "wolf"),
            (5, "local", "105", "media/5.webm", "webm", "e", "wolf"),
        ];

        for (id, src, sid, rel, ext, rating, tag) in samples {
            conn.execute(
                "INSERT INTO items (item_id, source, source_id, file_rel, ext, rating, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '2026-01-01T00:00:00Z')",
                rusqlite::params![id, src, sid, rel, ext, rating],
            )
            .unwrap();
            conn.execute(
                "INSERT OR IGNORE INTO tags (name, type) VALUES (?1, 'species')",
                rusqlite::params![tag],
            )
            .unwrap();
            let tag_id: i64 = conn
                .query_row("SELECT tag_id FROM tags WHERE name = ?1", [tag], |r| r.get(0))
                .unwrap();
            conn.execute(
                "INSERT INTO item_tags (item_id, tag_id) VALUES (?1, ?2)",
                rusqlite::params![id, tag_id],
            )
            .unwrap();
        }
        conn
    }

    fn query_item_ids(
        conn: &rusqlite::Connection,
        rating_filter: &str,
        source_filter: &str,
        search_query: &str,
        safe_mode: bool,
    ) -> Vec<i64> {
        let (clauses, params) =
            build_list_items_where_clauses(rating_filter, source_filter, search_query, safe_mode);
        let mut sql = String::from("SELECT i.item_id FROM items i WHERE i.trashed_at IS NULL");
        if !clauses.is_empty() {
            sql.push_str(" AND ");
            sql.push_str(&clauses.join(" AND "));
        }
        sql.push_str(" ORDER BY i.item_id ASC");
        let db_params: Vec<&dyn rusqlite::ToSql> =
            params.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        let mut stmt = conn.prepare(&sql).unwrap();
        stmt.query_map(&*db_params, |r| r.get::<_, i64>(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    #[test]
    fn safe_mode_cannot_be_bypassed_by_rating_tokens() {
        let conn = seed_test_db();

        // Normal mode returns all items
        assert_eq!(query_item_ids(&conn, "all", "all", "", false), vec![1, 2, 3, 4, 5]);
        assert_eq!(query_item_ids(&conn, "all", "all", "rating:e", false), vec![3, 5]);

        // Safe mode returns only rating='s' items, even if rating:e / -rating:s / nsfw is requested
        assert_eq!(query_item_ids(&conn, "all", "all", "", true), vec![1, 4]);
        assert_eq!(query_item_ids(&conn, "nsfw", "all", "rating:e -rating:s", true), vec![1, 4]);
        assert_eq!(query_item_ids(&conn, "all", "all", "fox rating:e", true), vec![1]);
    }

    #[test]
    fn random_shuffle_pagination_has_no_duplicates_or_gaps() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::init_schema(&conn).unwrap();
        for id in 1..=25i64 {
            conn.execute(
                "INSERT INTO items (item_id, source, source_id, file_rel, ext, rating, added_at)
                 VALUES (?1, 'e621', ?2, ?3, 'png', 's', '2026-01-01T00:00:00Z')",
                rusqlite::params![id, id.to_string(), format!("media/{id}.png")],
            )
            .unwrap();
        }

        let mut expected_seed = None;
        let mut seen = HashSet::new();
        let mut total = 0;

        for page in 0..3 {
            let offset = page * 10;
            let seed = random_shuffle_seed(offset == 0);
            if page == 0 {
                expected_seed = Some(seed);
            } else {
                assert_eq!(Some(seed), expected_seed);
            }
            let (m, a) = seed;
            let sql = format!(
                "SELECT i.item_id FROM items i ORDER BY ((i.item_id * {} + {}) % 2147483647), i.item_id ASC LIMIT 10 OFFSET {}",
                m, a, offset
            );
            let mut stmt = conn.prepare(&sql).unwrap();
            let ids: Vec<i64> = stmt
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            for id in ids {
                assert!(seen.insert(id), "duplicate id {id} across random pages");
                total += 1;
            }
        }
        assert_eq!(total, 25);
        assert_eq!(seen.len(), 25);
    }

    #[test]
    fn argon2_pin_hashing_and_legacy_migration_work() {
        let hash = hash_pin("1234", "tailburrow_lock");
        assert!(hash.starts_with("$argon2id$"), "expected Argon2id PHC hash, got {hash}");
        assert!(verify_pin_hash("1234", "tailburrow_lock", &hash));
        assert!(!verify_pin_hash("9999", "tailburrow_lock", &hash));
        assert!(!verify_pin_hash("1234", "tailburrow_safe", &hash), "cross-prefix PIN must fail");

        // Legacy salted SHA-256 format still verifies
        let legacy_sha_salt = "00112233445566778899aabbccddeeff";
        let legacy_sha = format!(
            "{}${}",
            legacy_sha_salt,
            hex::encode(Sha256::digest(format!("tailburrow_lock:{legacy_sha_salt}:4321").as_bytes()))
        );
        assert!(verify_pin_hash("4321", "tailburrow_lock", &legacy_sha));
        assert!(!verify_pin_hash("0000", "tailburrow_lock", &legacy_sha));

        // Legacy MD5 format still verifies
        let legacy_md5 = format!("{:x}", md5::compute(b"tailburrow_lock_5678"));
        assert!(verify_pin_hash("5678", "tailburrow_lock", &legacy_md5));
        assert!(!verify_pin_hash("0000", "tailburrow_lock", &legacy_md5));
    }

    #[test]
    fn exports_files_to_zip_and_deduplicates_names() {
        let base = std::env::temp_dir().join(format!("tailburrow-zip-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir_a = base.join("a");
        let dir_b = base.join("b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let file1 = dir_a.join("art.png");
        let file2 = dir_b.join("art.png");
        let file3 = dir_a.join("clip.mp4");
        std::fs::write(&file1, b"PNG_BYTES_ONE").unwrap();
        std::fs::write(&file2, b"PNG_BYTES_TWO").unwrap();
        std::fs::write(&file3, b"MP4_BYTES").unwrap();

        let out_zip = base.join("out.zip");
        let mut progress_steps = Vec::new();
        let count = write_files_to_zip(&[file1, file2, file3], &out_zip, None, |cur, tot, name| {
            progress_steps.push((cur, tot, name.to_string()));
        }).unwrap();
        assert_eq!(count, 3);
        assert!(out_zip.is_file());
        assert_eq!(progress_steps.last(), Some(&(3, 3, "clip.mp4".to_string())));

        let reader = std::fs::File::open(&out_zip).unwrap();
        let mut archive = zip::ZipArchive::new(reader).unwrap();
        assert_eq!(archive.len(), 3);

        let mut entries = std::collections::HashMap::new();
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).unwrap();
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut data).unwrap();
            entries.insert(f.name().to_string(), data);
        }

        assert_eq!(entries.get("art.png").map(|v| v.as_slice()), Some(b"PNG_BYTES_ONE".as_slice()));
        assert_eq!(entries.get("art (2).png").map(|v| v.as_slice()), Some(b"PNG_BYTES_TWO".as_slice()));
        assert_eq!(entries.get("clip.mp4").map(|v| v.as_slice()), Some(b"MP4_BYTES".as_slice()));

        assert!(write_files_to_zip(&[], &out_zip, None, |_, _, _| {}).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn merges_pools_preserving_exact_counts() {
        let existing = vec![PoolInfo {
            pool_id: 10,
            name: "Zebra Comic".into(),
            post_count: 42,
            post_count_exact: true,
            cover_url: "old".into(),
            cover_ext: "jpg".into(),
        }];
        let incoming = vec![
            PoolInfo {
                pool_id: 10,
                name: "Zebra Comic".into(),
                post_count: 45,
                post_count_exact: false,
                cover_url: "new".into(),
                cover_ext: "jpg".into(),
            },
            PoolInfo {
                pool_id: 2,
                name: "Alpha Comic".into(),
                post_count: 12,
                post_count_exact: false,
                cover_url: "a".into(),
                cover_ext: "png".into(),
            },
        ];
        let merged = merge_pools_preserving_exact_counts(existing, incoming);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].pool_id, 2);
        assert_eq!(merged[1].pool_id, 10);
        assert_eq!(merged[1].post_count, 42);
        assert!(merged[1].post_count_exact);
        assert_eq!(merged[1].cover_url, "new");
    }

    #[test]
    fn computes_detailed_stats_and_respects_safe_mode() {
        let conn = seed_test_db();
        // Add extra tags and scores so top artists, highlights, and unusual tags populate
        conn.execute("UPDATE items SET score_total = 150, fav_count = 80, created_at = '2025-06-15T00:00:00Z' WHERE item_id = 1", []).unwrap();
        conn.execute("UPDATE items SET score_total = 500, fav_count = 300, created_at = '2026-01-10T00:00:00Z' WHERE item_id = 3", []).unwrap();
        conn.execute("INSERT OR IGNORE INTO tags (name, type) VALUES ('cool_painter', 'artist'), ('unknown_artist', 'artist'), ('cyberpunk_alley', 'general')", []).unwrap();
        let artist_id: i64 = conn.query_row("SELECT tag_id FROM tags WHERE name = 'cool_painter'", [], |r| r.get(0)).unwrap();
        let unk_id: i64 = conn.query_row("SELECT tag_id FROM tags WHERE name = 'unknown_artist'", [], |r| r.get(0)).unwrap();
        let niche_id: i64 = conn.query_row("SELECT tag_id FROM tags WHERE name = 'cyberpunk_alley'", [], |r| r.get(0)).unwrap();
        for iid in [1, 3, 4] {
            conn.execute("INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2)", params![iid, artist_id]).unwrap();
        }
        conn.execute("INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (1, ?1)", params![unk_id]).unwrap();
        conn.execute("INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (1, ?1), (4, ?1)", params![niche_id]).unwrap();

        let full = compute_library_detailed_stats(&conn, None, false).unwrap();
        assert_eq!(full.total_items, 5);
        assert_eq!(full.rating_safe, 2);
        assert_eq!(full.rating_questionable, 1);
        assert_eq!(full.rating_explicit, 2);
        assert_eq!(full.total_videos, 2);
        assert_eq!(full.top_artists[0].name, "cool_painter");
        assert_eq!(full.top_artists[0].count, 3);
        assert!(full.top_artists.iter().all(|a| a.name != "unknown_artist"));
        assert_eq!(full.highest_scored.as_ref().unwrap().value, 500);
        assert!(full.unusual_tags.iter().any(|t| t.name == "cyberpunk_alley"));

        // Safe mode hides q/e items completely
        let safe = compute_library_detailed_stats(&conn, None, true).unwrap();
        assert_eq!(safe.total_items, 2);
        assert_eq!(safe.rating_safe, 2);
        assert_eq!(safe.rating_questionable, 0);
        assert_eq!(safe.rating_explicit, 0);
        assert_eq!(safe.highest_scored.as_ref().unwrap().value, 150);
    }

    #[test]
    fn zip_export_respects_cancel_and_cleans_up_temp_file() {
        let base = std::env::temp_dir().join(format!("tailburrow-zip-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let file1 = base.join("sample.png");
        std::fs::write(&file1, vec![0xABu8; 256 * 1024]).unwrap();
        let out_zip = base.join("cancelled.zip");

        let cancel = AtomicBool::new(true);
        let res = write_files_to_zip(&[file1], &out_zip, Some(&cancel), |_, _, _| {});
        assert!(res.is_err());
        assert!(!out_zip.exists(), "cancelled export must not leave partial zip");

        let leftover_tmps: Vec<_> = std::fs::read_dir(&base)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftover_tmps.is_empty(), "cancelled export must remove temp files");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sleep_interruptible_wakes_immediately_on_cancel() {
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel2 = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            cancel2.store(true, Ordering::SeqCst);
        });

        let start = std::time::Instant::now();
        let cancelled = sleep_interruptible(std::time::Duration::from_secs(5), &cancel);
        assert!(cancelled);
        assert!(
            start.elapsed() < std::time::Duration::from_millis(500),
            "expected prompt wake-up on cancel, took {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn detailed_stats_scales_cleanly_on_large_library() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::init_schema(&conn).unwrap();

        let tx = conn.transaction().unwrap();
        for t in 1..=150i64 {
            let tag_type = if t <= 20 { "artist" } else { "general" };
            tx.execute(
                "INSERT INTO tags (tag_id, name, type) VALUES (?1, ?2, ?3)",
                params![t, format!("tag_item_{t:04}"), tag_type],
            )
            .unwrap();
        }
        for id in 1..=2_500i64 {
            let rating = match id % 3 {
                0 => "s",
                1 => "q",
                _ => "e",
            };
            tx.execute(
                "INSERT INTO items (item_id, source, source_id, file_rel, ext, rating, score_total, fav_count, created_at, added_at)
                 VALUES (?1, 'e621', ?2, ?3, 'png', ?4, ?5, ?6, '2025-05-01T00:00:00Z', '2026-01-15T00:00:00Z')",
                params![id, id.to_string(), format!("media/{id}.png"), rating, id % 500, id % 300],
            )
            .unwrap();
            let artist_tag = (id % 20) + 1;
            let common_tag = 21 + (id % 10);
            tx.execute(
                "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2), (?1, ?3)",
                params![id, artist_tag, common_tag],
            )
            .unwrap();
            if id <= 5 {
                // Rare recurring tag (count = 5)
                tx.execute(
                    "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, 140)",
                    params![id],
                )
                .unwrap();
            }
            if id == 1 {
                // 1-of-1 deep cut tag
                tx.execute(
                    "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (1, 150)",
                    [],
                )
                .unwrap();
            }
        }
        tx.commit().unwrap();

        let stats = compute_library_detailed_stats(&conn, None, false).unwrap();
        assert_eq!(stats.total_items, 2_500);
        assert_eq!(stats.unique_artists, 20);
        assert!(stats.top_artists.len() <= 10);
        assert!(stats.unusual_tags.len() <= 14);
        assert!(stats.unusual_tags.iter().any(|t| t.name == "tag_item_0140"));
        assert!(stats.one_off_tags.iter().any(|t| t.name == "tag_item_0150"));
    }
}
