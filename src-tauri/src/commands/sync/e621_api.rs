//! e621 credentials, verification, feed fetching, favorite/unfavorite, and single-post download.

use crate::commands::*;
use super::SYNC_CANCELLED_ERR;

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

pub(in crate::commands) fn load_e621_creds() -> Result<(String, String), String> {
  let username = crate::secrets::get_secret("e621_username")?
    .ok_or("e621 username not set")?;
  let api_key = crate::secrets::get_secret("e621_api_key")?
    .ok_or("e621 api key not set")?;
  Ok((username, api_key))
}

pub(super) fn upsert_unavailable(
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


/// Synchronous version of post download + DB insert for use in background threads.
/// Streams the download in chunks so cancellation interrupts large files immediately.
pub(in crate::commands) fn download_and_insert_e621_post(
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

