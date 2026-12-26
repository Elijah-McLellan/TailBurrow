//! Re-fetches tags, scores, fav counts, ratings, sources, and relations from e621.

use crate::commands::*;

#[tauri::command]
pub fn maintenance_cancel_metadata_update(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    state.metadata_cancel.store(true, Ordering::SeqCst);
    state.cancel_queued_by_kind(Some(&app), "metadata_update");
    Ok(())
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
    let job_id = {
        let mut st = state.metadata_update.lock().map_err(|_| "Lock poisoned")?;
        if st.running { return Err("Already running".into()); }
        state.metadata_cancel.store(false, Ordering::SeqCst);
        let (job_id, waiting_for) = state.enqueue_job(&app, "metadata_update", "Update Metadata")?;
        let msg = match waiting_for {
            Some(active) => format!("Queued (waiting for {})...", active),
            None => "Starting...".into(),
        };
        *st = MaintenanceProgress { running: true, current: 0, total: 0, message: msg, started_at: Some(Utc::now().to_rfc3339()) };
        job_id
    };

    let state2 = state.inner().clone();
    let app2 = app.clone();
    let cancel_flag = state.metadata_cancel.clone();

    std::thread::spawn(move || {
        let Some(_turn_guard) = state2.acquire_turn(&app2, job_id) else {
            if let Ok(mut st) = state2.metadata_update.lock() {
                st.running = false;
                st.message = "Cancelled while queued.".into();
            }
            return;
        };
        if let Ok(mut st) = state2.metadata_update.lock() {
            st.started_at = Some(Utc::now().to_rfc3339());
        }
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
            let client = reqwest::blocking::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .map_err(|e| e.to_string())?;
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

                            let mut tx = conn.transaction().map_err(|e| e.to_string())?;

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
                                let (parent_id, children) = crate::e621::extract_relationships(post);
                                let children_json = serde_json::to_string(&children).unwrap_or_else(|_| "[]".into());

                                let mut sp = match tx.savepoint() {
                                    Ok(sp) => sp,
                                    Err(e) => {
                                        eprintln!("[maintenance] savepoint error for {}: {}", post_id, e);
                                        errors += 1;
                                        continue;
                                    }
                                };

                                // Update item fields (COALESCE rating so missing rating never nulls existing value)
                                sp.execute(
                                    "UPDATE items SET score_total=?, fav_count=?, rating=COALESCE(?, rating), parent_id=?, children_json=? WHERE item_id=?",
                                    params![score_total, fav_count, rating, parent_id, children_json, item_id],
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

                                // Replace tags atomically inside this post's savepoint
                                if let Err(e) = sp
                                    .execute("DELETE FROM item_tags WHERE item_id=?", [item_id])
                                    .map_err(|e| e.to_string())
                                    .and_then(|_| insert_tags_for_item(&sp, item_id, &tags))
                                {
                                    eprintln!("[maintenance] tag insert error for {}: {}", post_id, e);
                                    let _ = sp.rollback();
                                    errors += 1;
                                    continue;
                                }

                                // Update primary artist
                                let primary_artist = sanitize_slug(&pick_primary_artist(&tags.artist));
                                sp.execute(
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

                                sp.execute("DELETE FROM item_sources WHERE item_id=?", [item_id]).ok();
                                for url in &sources {
                                    if let Ok(sid) = upsert_source(&sp, url) {
                                        sp.execute(
                                            "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?,?)",
                                            params![item_id, sid],
                                        ).ok();
                                    }
                                }

                                if sp.commit().is_ok() {
                                    updated += 1;
                                } else {
                                    errors += 1;
                                }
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

                if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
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
                if e == "Cancelled by user." || cancel_flag.load(Ordering::Relaxed) {
                    st.message = "Cancelled by user.".into();
                } else {
                    st.message = format!("Error: {}", e);
                }
            }
        }
    });

    Ok(())
}

