use super::*;

const SYNC_CANCELLED_ERR: &str = "__TAILBURROW_SYNC_CANCELLED__";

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
  #[serde(default)]
  pub parent_id: Option<i64>,
  #[serde(default)]
  pub children: Vec<i64>,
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
pub async fn add_e621_post(app: AppHandle, post: E621PostInput) -> Result<Status, String> {
    let root = get_root(&app)?;
    library::ensure_layout(&root)?;

    // ── Dedup check including trashed rows to avoid UNIQUE(source, source_id) failure ──
    let dedup_conn = db::open(&library::db_path(&root))?;
    db::init_schema(&dedup_conn)?;

    let existing_row: Option<(i64, Option<String>, String)> = dedup_conn
        .query_row(
            "SELECT item_id, trashed_at, file_rel FROM items WHERE source='e621' AND source_id=?",
            params![post.id.to_string()],
            |r: &Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();

    if let Some((existing_id, trashed_at, existing_rel)) = existing_row {
        if trashed_at.is_none() {
            return Ok(Status { ok: true, message: "Already downloaded".into() });
        }
        // Restore trashed item if its file is still on disk; otherwise remove stale row and re-download
        if root.join(existing_rel.replace('\\', "/")).is_file() {
            dedup_conn
                .execute("UPDATE items SET trashed_at = NULL WHERE item_id = ?1", params![existing_id])
                .map_err(|e| e.to_string())?;
            return Ok(Status { ok: true, message: "Restored from trash into library".into() });
        } else {
            dedup_conn
                .execute("DELETE FROM items WHERE item_id = ?1", params![existing_id])
                .map_err(|e| e.to_string())?;
        }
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

        let children_json = serde_json::to_string(&post.children).unwrap_or_else(|_| "[]".into());
        tx.execute(
            r#"
            INSERT INTO items(source, source_id, md5, remote_url, file_rel, ext, rating, fav_count, score_total, created_at, added_at, primary_artist, parent_id, children_json)
            VALUES('e621', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
                primary_artist,
                post.parent_id,
                children_json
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

pub(super) fn load_e621_creds() -> Result<(String, String), String> {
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
pub(super) fn download_and_insert_e621_post(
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

    // ── Dedup check (including trashed rows so UNIQUE(source, source_id) is never violated) ──
    let conn = db::open_reader(&library::db_path(&root))?;

    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM items WHERE source='e621' AND source_id=?",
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

        let children_json = serde_json::to_string(&post.children).unwrap_or_else(|_| "[]".into());
        tx.execute(
            r#"
            INSERT INTO items(source, source_id, md5, remote_url, file_rel, ext, rating, fav_count, score_total, created_at, added_at, primary_artist, parent_id, children_json)
            VALUES('e621', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
                primary_artist,
                post.parent_id,
                children_json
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
                "INSERT OR IGNORE INTO post_pools(source_id, pool_id) VALUES(?, ?)",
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

        // e621 API rules: max 2 requests/second (interruptible on cancel)
        if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
          break;
        }

        let mut page_pool_links: Vec<(i64, Vec<i64>)> = Vec::new();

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

          // Check (source, source_id) INCLUDING trashed rows so trashed favorites are not
          // re-downloaded into a UNIQUE(source, source_id) failure on every sync.
          let existing_row: Option<Option<String>> = conn
            .query_row(
              "SELECT trashed_at FROM items WHERE source='e621' AND source_id=?",
              params![post_id.to_string()],
              |r: &Row| r.get(0),
            )
            .ok();

          if let Some(trashed_at) = existing_row {
            if trashed_at.is_none() {
              for &pid in &post_pools_vec {
                discovered_pool_ids.insert(pid);
              }
              page_pool_links.push((post_id, post_pools_vec));
            }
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

          let (parent_id, children) = crate::e621::extract_relationships(&p);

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
            parent_id,
            children,
          };

          consecutive_existing = 0; // Reset — we found a new post

          {
            let mut st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
            st.status.new_attempted += 1;
          }
          match download_and_insert_e621_post(&app2, &download_client, &post_input, Some(&cancel_flag)) {
            Ok(_) => {
              for &pid in &post_input.pools {
                discovered_pool_ids.insert(pid);
              }
              let mut st = state2.lock().map_err(|_| "Sync state lock poisoned")?;
              st.status.downloaded_ok += 1;
            }
            Err(err) if err == SYNC_CANCELLED_ERR => {
              break;
            }
            Err(err) => {
              upsert_unavailable(&conn, "e621", &post_id.to_string(), "download_failed", post_input.sources)?;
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

        // Persist pool links & scan logs for existing active posts on this page in one batch transaction
        if !page_pool_links.is_empty() {
          if let Ok(tx) = conn.transaction() {
            for (pid_post, plist) in &page_pool_links {
              for &pid in plist {
                tx.execute(
                  "INSERT OR IGNORE INTO post_pools(source_id, pool_id) VALUES(?,?)",
                  params![pid_post.to_string(), pid],
                ).ok();
              }
              tx.execute(
                "INSERT OR IGNORE INTO pool_scan_log(source_id) VALUES(?)",
                params![pid_post.to_string()],
              ).ok();
            }
            let _ = tx.commit();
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
  if app.state::<FAState>().status.lock().running {
    return Err("FurAffinity sync is already running.".into());
  }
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
    if app.state::<crate::twitter::TwitterState>().status.lock().running {
        return Err("Twitter sync is already running.".into());
    }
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
pub fn e621_clear_credentials() -> Result<(), String> {
  crate::secrets::delete_secret("e621_username")?;
  crate::secrets::delete_secret("e621_api_key")?;
  Ok(())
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

