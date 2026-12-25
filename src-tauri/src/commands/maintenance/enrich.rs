//! Enriches non-e621 items via e621 MD5 & IQDB reverse image lookup (and optional file upgrade).

use crate::commands::*;

#[tauri::command]
pub fn maintenance_cancel_fa_upgrade(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    state.fa_upgrade_cancel.store(true, Ordering::SeqCst);
    state.cancel_queued_by_kind(Some(&app), "fa_upgrade");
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
    let job_id = {
        let mut st = state.fa_upgrade.lock().map_err(|_| "Lock poisoned")?;
        if st.running { return Err("Already running".into()); }
        state.fa_upgrade_cancel.store(false, Ordering::SeqCst);
        let (job_id, waiting_for) = state.enqueue_job(&app, "fa_upgrade", "Enrich from e621")?;
        let msg = match waiting_for {
            Some(active) => format!("Queued (waiting for {})...", active),
            None => "Starting...".into(),
        };
        *st = MaintenanceProgress { running: true, current: 0, total: 0, message: msg, started_at: Some(Utc::now().to_rfc3339()) };
        job_id
    };

    let state2 = state.inner().clone();
    let app2 = app.clone();
    let cancel_flag = state.fa_upgrade_cancel.clone();

    std::thread::spawn(move || {
        let Some(_turn_guard) = state2.acquire_turn(&app2, job_id) else {
            if let Ok(mut st) = state2.fa_upgrade.lock() {
                st.running = false;
                st.message = "Cancelled while queued.".into();
            }
            return;
        };
        if let Ok(mut st) = state2.fa_upgrade.lock() {
            st.started_at = Some(Utc::now().to_rfc3339());
        }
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
                if cancel_flag.load(Ordering::Relaxed) {
                    return Err("Cancelled by user.".into());
                }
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
                        if cancel_flag.load(Ordering::Relaxed) {
                            return Err("Cancelled by user.".into());
                        }
                        // ── Strategy 2: IQDB visual search (slower, catches edits/recompression) ──
                        let local_path = root.join(file_rel);
                        match find_e621_by_iqdb(&client, &username, &api_key, &local_path, Some(&cancel_flag)) {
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
                        if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                            return Err("Cancelled by user.".into());
                        }
                        continue;
                    }
                };

                if cancel_flag.load(Ordering::Relaxed) {
                    return Err("Cancelled by user.".into());
                }

                let e621_post = match e621_post {
                    Some(p) => p,
                    None => {
                        skipped += 1;
                        update_enrich_progress(&state2, checked, total, enriched, skipped);
                        if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                            return Err("Cancelled by user.".into());
                        }
                        continue;
                    }
                };

                let e6_id = e621_post.get("id")
                    .and_then(|i| i.as_i64())
                    .unwrap_or(0);

                if e6_id == 0 {
                    skipped += 1;
                    update_enrich_progress(&state2, checked, total, enriched, skipped);
                    if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                        return Err("Cancelled by user.".into());
                    }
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
                let same_md5 = e6_file_md5.as_deref() == Some(md5.as_str());

                // Only replace the local file if we actually measured its image resolution (> 0),
                // the e621 version is strictly higher resolution, and it's not already the identical MD5.
                let should_replace_file = file_url.is_some()
                    && !same_md5
                    && local_resolution > 0
                    && e6_resolution > local_resolution;

                if should_replace_file {
                    // ── Download higher-res e621 file & replace ──
                    let file_url_str = file_url.as_ref().unwrap();
                    let now = chrono::Local::now().to_rfc3339();
                    let e6_pools: Vec<i64> = e621_post
                        .get("pools")
                        .and_then(|p| p.as_array())
                        .map(|arr| arr.iter().filter_map(|v| v.as_i64()).collect())
                        .unwrap_or_default();

                    // Trash current item first so MD5 dedup doesn't block
                    conn.execute(
                        "UPDATE items SET trashed_at = ? WHERE item_id = ?",
                        params![now, item_id],
                    ).ok();

                    let (parent_id, children) = crate::e621::extract_relationships(&e621_post);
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
                        pools: e6_pools,
                        parent_id,
                        children,
                    };

                    match download_and_insert_e621_post(&app2, &client, &post_input, Some(&cancel_flag)) {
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
                if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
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
pub(super) fn find_e621_by_md5(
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
pub(super) fn find_e621_by_iqdb(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    file_path: &std::path::Path,
    cancel_flag: Option<&AtomicBool>,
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

    // Rate limit before IQDB request (interruptible on cancel)
    if let Some(cf) = cancel_flag {
        if sleep_interruptible(std::time::Duration::from_millis(1500), cf) {
            return Ok(None);
        }
    } else {
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }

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
            if let Some(cf) = cancel_flag {
                if sleep_interruptible(std::time::Duration::from_millis(500), cf) {
                    return Ok(None);
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }

            let full_post = find_e621_by_id(client, username, api_key, post_id)?;
            if let Some(fp) = full_post {
                return Ok(Some(fp));
            }
        }
    }

    Ok(None)
}

/// Fetch a single e621 post by ID. Returns the full post JSON.
pub(super) fn find_e621_by_id(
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

