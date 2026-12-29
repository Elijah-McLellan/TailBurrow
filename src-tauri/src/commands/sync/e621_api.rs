//! e621 credentials, verification, feed fetching, favorite/unfavorite, and single-post download.

use crate::commands::*;
use super::SYNC_CANCELLED_ERR;

#[tauri::command]
pub fn e621_unavailable_list(
  app: AppHandle,
  limit: u32,
  safe_mode: Option<bool>,
) -> Result<Vec<UnavailableDto>, String> {
  if safe_mode.unwrap_or(false) {
    // Unavailable entries have no rating metadata and may expose explicit URLs/IDs in Safe Mode.
    return Ok(vec![]);
  }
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
    let pools_to_sync = post.pools.clone();
    let app_for_job = app.clone();
    let status = tauri::async_runtime::spawn_blocking(move || -> Result<Status, String> {
        let root = get_root(&app_for_job)?;
        library::ensure_layout(&root)?;

        // Restore from trash if the item is currently trashed and still on disk;
        // otherwise delegate to the shared streaming download_and_insert_e621_post helper.
        {
            let conn = db::open(&library::db_path(&root))?;
            db::init_schema(&conn)?;
            let existing_row: Option<(i64, Option<String>, String)> = conn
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
                if root.join(existing_rel.replace('\\', "/")).is_file() {
                    conn.execute("UPDATE items SET trashed_at = NULL WHERE item_id = ?1", params![existing_id])
                        .map_err(|e| e.to_string())?;
                    return Ok(Status { ok: true, message: "Restored from trash into library".into() });
                }
                conn.execute("DELETE FROM items WHERE item_id = ?1", params![existing_id])
                    .map_err(|e| e.to_string())?;
            }

            if let Some(md5) = &post.file_md5 {
                let md5_exists: i64 = conn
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
        }

        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .connect_timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        download_and_insert_e621_post(&app_for_job, &client, &post, None, true)?;
        Ok(Status { ok: true, message: "Downloaded into library".into() })
    })
    .await
    .map_err(|e| e.to_string())??;

    // Automatically sync any newly discovered comic pools in the background
    if !pools_to_sync.is_empty() && status.message == "Downloaded into library" {
        let app_clone = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = sync_new_pools_to_cache(&app_clone, &pools_to_sync).await;
        });
    }

    Ok(status)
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
pub async fn e621_fetch_posts(
  tags: String,
  limit: u32,
  page: Option<String>,
  safe_mode: Option<bool>,
) -> Result<serde_json::Value, String> {
  let (username, api_key) = load_e621_creds()?;
  let safe_only = safe_mode.unwrap_or(false);

  let effective_tags = if safe_only {
    let mut parts: Vec<String> = tags
      .split_whitespace()
      .filter(|t| {
        let lower = t.to_lowercase();
        let stripped = lower.trim_start_matches('-').trim_start_matches('~');
        !stripped.starts_with("rating:")
      })
      .map(|s| s.to_string())
      .collect();
    parts.push("rating:s".to_string());
    parts.join(" ")
  } else {
    tags
  };

  let client = reqwest::Client::builder()
    .timeout(std::time::Duration::from_secs(30))
    .connect_timeout(std::time::Duration::from_secs(15))
    .build()
    .unwrap_or_else(|_| reqwest::Client::new());
  let mut req = client
    .get("https://e621.net/posts.json")
    .basic_auth(username, Some(api_key))
    .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (feeds)"))
    .query(&[("tags", effective_tags), ("limit", limit.to_string()), ("mode", "extended".to_string())]);

  if let Some(p) = page {
    req = req.query(&[("page", p)]);
  }

  let resp = req.send().await.map_err(|e| e.to_string())?;
  if !resp.status().is_success() {
    return Err(format!("e621 error: HTTP {}", resp.status()));
  }

  let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
  let mut posts = crate::e621::normalized_posts(&json);
  if safe_only {
    posts.retain(|p| p.get("rating").and_then(|r| r.as_str()) == Some("s"));
  }
  Ok(serde_json::json!({ "posts": posts }))
}


/// Synchronous version of post download + DB insert for use in background threads.
/// Streams the download in chunks so cancellation interrupts large files immediately.
/// When `restore_trashed` is true (interactive download / enrich), a trashed matching row is
/// restored if its file exists on disk or purged and re-downloaded instead of silently skipping.
pub(in crate::commands) fn download_and_insert_e621_post(
    app: &AppHandle,
    client: &reqwest::blocking::Client,
    post: &E621PostInput,
    cancel_flag: Option<&AtomicBool>,
    restore_trashed: bool,
) -> Result<(), String> {
    let is_cancelled = || cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed));
    if is_cancelled() {
        return Err(SYNC_CANCELLED_ERR.into());
    }

    let root = get_root(app)?;
    library::ensure_layout(&root)?;

    // ── Dedup check (including trashed rows so UNIQUE(source, source_id) is never violated) ──
    {
        let conn = db::open(&library::db_path(&root))?;
        let existing_row: Option<(i64, Option<String>, String)> = conn
            .query_row(
                "SELECT item_id, trashed_at, file_rel FROM items WHERE source='e621' AND source_id=?",
                params![post.id.to_string()],
                |r: &Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();

        if let Some((existing_id, trashed_at, existing_rel)) = existing_row {
            if trashed_at.is_none() || !restore_trashed {
                return Ok(());
            }
            if root.join(existing_rel.replace('\\', "/")).is_file() {
                conn.execute("UPDATE items SET trashed_at = NULL WHERE item_id = ?1", params![existing_id])
                    .map_err(|e| e.to_string())?;
                return Ok(());
            }
            conn.execute("DELETE FROM items WHERE item_id = ?1", params![existing_id])
                .map_err(|e| e.to_string())?;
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
    }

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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct E621TagSubscription {
    pub id: i64,
    pub tag_id: i64,
    pub tag_name: String,
    #[serde(default)]
    pub category: i64,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct E621FollowResult {
    pub subscription: Option<E621TagSubscription>,
    pub already_followed: bool,
    pub resolved_tag: String,
    pub message: String,
}

#[derive(Debug, Deserialize)]
struct TagSubSkipped {
    #[serde(default)]
    name: String,
    #[serde(default)]
    reason: String,
}

#[derive(Debug, Deserialize)]
struct TagSubCreateResponse {
    #[serde(default)]
    added: Vec<E621TagSubscription>,
    #[serde(default)]
    skipped: Vec<TagSubSkipped>,
}

const FOLLOW_ARTIST_DENY_LIST: &[&str] = &[
    "conditional_dnp",
    "avoid_posting",
    "sound_warning",
    "unknown_artist",
    "epilepsy_warning",
    "third-party_edit",
    "anonymous_artist",
];

fn normalize_artist_tag_for_follow(raw: &str) -> Result<String, String> {
    let normalized = raw
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_");
    if normalized.is_empty() {
        return Err("Artist tag cannot be empty.".into());
    }
    if FOLLOW_ARTIST_DENY_LIST.contains(&normalized.as_str()) {
        return Err(format!("'{}' is not a followable artist tag.", normalized));
    }
    Ok(normalized)
}

fn parse_tag_sub_create_json(
    requested: &str,
    body: &str,
) -> Result<E621FollowResult, String> {
    let parsed: TagSubCreateResponse = serde_json::from_str(body)
        .map_err(|e| format!("Unexpected response from e621 tag subscriptions: {e}"))?;

    if let Some(sub) = parsed.added.into_iter().next() {
        let resolved = sub.tag_name.clone();
        let message = if resolved.eq_ignore_ascii_case(requested) {
            format!("Following {}", resolved)
        } else {
            format!("Following {} (resolved from {})", resolved, requested)
        };
        return Ok(E621FollowResult {
            subscription: Some(sub),
            already_followed: false,
            resolved_tag: resolved,
            message,
        });
    }

    if let Some(skip) = parsed.skipped.into_iter().next() {
        let reason_lower = skip.reason.to_lowercase();
        let name = if skip.name.is_empty() { requested.to_string() } else { skip.name };
        if reason_lower.contains("already") {
            return Ok(E621FollowResult {
                subscription: None,
                already_followed: true,
                resolved_tag: name.clone(),
                message: format!("Already following {}", name),
            });
        }
        return Err(format!("Could not follow '{}': {}", name, skip.reason));
    }

    Err(format!("e621 did not add subscription for '{}'.", requested))
}

#[tauri::command]
pub async fn e621_list_tag_subscriptions() -> Result<Vec<E621TagSubscription>, String> {
    let (username, api_key) = load_e621_creds()?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .get("https://e621.net/tag_subscriptions.json")
        .basic_auth(username, Some(api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (subscriptions)"))
        .send()
        .await
        .map_err(|e| format!("Failed to fetch e621 subscriptions: {e}"))?;

    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err("e621 credentials required to load followed artists.".into());
    }
    if !status.is_success() {
        return Err(format!("Failed to load e621 subscriptions: HTTP {}", status));
    }

    let subs: Vec<E621TagSubscription> = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse e621 subscriptions: {e}"))?;
    Ok(subs)
}

#[tauri::command]
pub async fn e621_follow_artist(tag_name: String) -> Result<E621FollowResult, String> {
    let normalized = normalize_artist_tag_for_follow(&tag_name)?;
    let (username, api_key) = load_e621_creds()?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .post("https://e621.net/tag_subscriptions.json")
        .basic_auth(username, Some(api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (subscriptions)"))
        .form(&[("tag_name", normalized.as_str())])
        .send()
        .await
        .map_err(|e| format!("Network error while following artist: {e}"))?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err("Rate limited by e621. Please wait a moment and try again.".into());
    }
    if !status.is_success() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
            if let Some(msg) = v.get("message").or_else(|| v.get("reason")).and_then(|m| m.as_str()) {
                return Err(format!("Follow failed: {}", msg));
            }
        }
        return Err(format!("Follow failed: HTTP {}", status));
    }

    parse_tag_sub_create_json(&normalized, &body)
}

#[tauri::command]
pub async fn e621_unfollow_artist(subscription_id: i64) -> Result<Status, String> {
    let (username, api_key) = load_e621_creds()?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .delete(format!("https://e621.net/tag_subscriptions/{}.json", subscription_id))
        .basic_auth(username, Some(api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (subscriptions)"))
        .send()
        .await
        .map_err(|e| format!("Network error while unfollowing artist: {e}"))?;

    // 204 = success, 404 = already unfollowed
    if !resp.status().is_success() && resp.status().as_u16() != 404 {
        return Err(format!("Unfollow failed: HTTP {}", resp.status()));
    }

    Ok(Status { ok: true, message: "Unfollowed artist".into() })
}

#[cfg(test)]
mod tag_subscription_tests {
    use super::*;

    #[test]
    fn normalizes_and_filters_artist_tags() {
        assert_eq!(normalize_artist_tag_for_follow("  Some Artist  ").unwrap(), "some_artist");
        assert!(normalize_artist_tag_for_follow("").is_err());
        assert!(normalize_artist_tag_for_follow("conditional_dnp").is_err());
        assert!(normalize_artist_tag_for_follow("unknown_artist").is_err());
    }

    #[test]
    fn parses_create_response_added_alias_and_skipped() {
        let added_json = r#"{"added":[{"id":42,"tag_id":99,"tag_name":"canonical_artist","category":1,"created_at":"2026-12-29T00:00:00Z"}],"skipped":[]}"#;
        let res = parse_tag_sub_create_json("old_alias", added_json).unwrap();
        assert!(!res.already_followed);
        assert_eq!(res.resolved_tag, "canonical_artist");
        assert_eq!(res.subscription.unwrap().id, 42);
        assert!(res.message.contains("resolved from old_alias"));

        let dup_json = r#"{"added":[],"skipped":[{"name":"canonical_artist","reason":"already subscribed"}]}"#;
        let res2 = parse_tag_sub_create_json("canonical_artist", dup_json).unwrap();
        assert!(res2.already_followed);
        assert!(res2.subscription.is_none());

        let missing_json = r#"{"added":[],"skipped":[{"name":"ghost_artist","reason":"does not exist"}]}"#;
        let err = parse_tag_sub_create_json("ghost_artist", missing_json).unwrap_err();
        assert!(err.contains("does not exist"));
    }
}

