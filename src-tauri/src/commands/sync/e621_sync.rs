//! Background e621 favorites sync loop with interruptible cancellation and automatic pool discovery.

use crate::commands::*;
use super::{SYNC_CANCELLED_ERR, e621_api::upsert_unavailable};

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

