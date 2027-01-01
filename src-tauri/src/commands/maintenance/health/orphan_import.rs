//! Orphaned media file reconciliation and e621 MD5/IQDB import.

use crate::commands::*;
use super::super::enrich::{find_e621_by_iqdb, find_e621_by_md5};

#[derive(Debug, PartialEq, Eq)]
enum OrphanDuplicateAction {
    Removed,
    Relinked,
    SkippedVariant,
}

/// Resolves an untracked file in `media/` that matches an existing DB item (by exact MD5 or `source_id`).
/// - If the tracked item's file is missing on disk, re-links the DB row to this orphan file and updates `md5`/`ext`.
/// - If the tracked item's file exists AND `allow_delete_if_exists` is true (exact byte-identical MD5 match), removes the duplicate copy.
/// - If `allow_delete_if_exists` is false (approximate IQDB match with different MD5), never deletes the distinct file.
#[allow(clippy::too_many_arguments)]
fn reconcile_duplicate_orphan(
    conn: &Connection,
    root: &std::path::Path,
    existing_item_id: i64,
    existing_file_rel: &str,
    orphan_rel: &str,
    md5_hex: &str,
    ext: &str,
    allow_delete_if_exists: bool,
) -> Result<OrphanDuplicateAction, String> {
    let existing_norm = existing_file_rel.replace('\\', "/");
    let existing_abs = root.join(&existing_norm);
    let orphan_abs = root.join(orphan_rel);

    if existing_abs != orphan_abs && existing_abs.is_file() {
        if allow_delete_if_exists {
            fs::remove_file(&orphan_abs)
                .map_err(|e| format!("Failed to remove duplicate orphan {}: {e}", orphan_rel))?;
            Ok(OrphanDuplicateAction::Removed)
        } else {
            Ok(OrphanDuplicateAction::SkippedVariant)
        }
    } else {
        conn.execute(
            "UPDATE items SET file_rel = ?1, md5 = ?2, ext = CASE WHEN ?3 != '' THEN ?3 ELSE ext END WHERE item_id = ?4",
            params![orphan_rel, md5_hex, ext, existing_item_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(OrphanDuplicateAction::Relinked)
    }
}

#[tauri::command]
pub fn maintenance_start_orphan_import(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    let job_id = {
        let mut prog = state.health_repair.lock().map_err(|_| "Lock poisoned")?;
        if prog.running {
            return Err("A library repair task is already running.".into());
        }
        state.health_repair_cancel.store(false, Ordering::SeqCst);
        let (job_id, waiting_for) = state.enqueue_job(&app, "orphan_import", "Match & Import Orphans")?;
        let msg = match waiting_for {
            Some(active) => format!("Queued (waiting for {})...", active),
            None => "Scanning media/ for orphaned files...".into(),
        };
        *prog = MaintenanceProgress {
            running: true,
            current: 0,
            total: 0,
            message: msg,
            started_at: Some(Utc::now().to_rfc3339()),
        };
        job_id
    };

    let app2 = app.clone();
    let state2 = state.inner().clone();
    let cancel_flag = state.health_repair_cancel.clone();

    std::thread::spawn(move || {
        let emit_progress = |p: &MaintenanceProgress| {
            let _ = app2.emit("health-repair-progress", p);
        };

        let Some(_turn_guard) = state2.acquire_turn(&app2, job_id) else {
            if let Ok(mut p) = state2.health_repair.lock() {
                p.running = false;
                p.message = "Cancelled while queued.".into();
                emit_progress(&p);
            }
            return;
        };
        if let Ok(mut p) = state2.health_repair.lock() {
            p.started_at = Some(Utc::now().to_rfc3339());
            p.message = "Scanning media/ for orphaned files...".into();
            emit_progress(&p);
        }

        let run_result: Result<String, String> = (|| {
            let (root, conn) = open_reader_for_app(&app2)?;
            let tracked_rels: std::collections::HashSet<String> = {
                let mut stmt = conn
                    .prepare("SELECT file_rel FROM items")
                    .map_err(|e| e.to_string())?;
                let set = stmt
                    .query_map([], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?
                    .filter_map(Result::ok)
                    .map(|s| s.replace('\\', "/"))
                    .collect();
                set
            };
            drop(conn);

            let media_dir = root.join("media");
            let mut orphans: Vec<(String, PathBuf)> = Vec::new();
            if let Ok(entries) = fs::read_dir(&media_dir) {
                for entry in entries.flatten() {
                    if let Ok(meta) = entry.metadata() {
                        if meta.is_file() {
                            let name = entry.file_name().to_string_lossy().to_string();
                            let rel = format!("media/{}", name);
                            if !tracked_rels.contains(&rel) {
                                orphans.push((rel, entry.path()));
                            }
                        }
                    }
                }
            }

            let total = orphans.len() as u32;
            if total == 0 {
                return Ok("No orphaned files found.".to_string());
            }

            let creds = load_e621_creds().ok();
            let client = reqwest::blocking::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(45))
                .build()
                .map_err(|e| e.to_string())?;

            let mut matched_e621 = 0u32;
            let mut imported_local = 0u32;
            let mut removed_dups = 0u32;
            let mut relinked_existing = 0u32;
            let mut skipped_variants = 0u32;
            let mut errors = 0u32;
            let mut cancelled = false;
            let mut discovered_pools: std::collections::HashSet<i64> = std::collections::HashSet::new();

            for (idx, (rel, abs_path)) in orphans.into_iter().enumerate() {
                if cancel_flag.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }

                let cur = (idx + 1) as u32;
                let fname = abs_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&rel)
                    .to_string();
                if let Ok(mut p) = state2.health_repair.lock() {
                    p.current = cur;
                    p.total = total;
                    p.message = format!("Matching orphan {}/{}: {}", cur, total, fname);
                    emit_progress(&p);
                }

                let bytes = match fs::read(&abs_path) {
                    Ok(b) => b,
                    Err(_) => {
                        errors += 1;
                        continue;
                    }
                };
                let md5_hex = format!("{:x}", md5::compute(&bytes));
                let ext = abs_path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase();

                // Check if MD5 already exists in DB (prefer active rows over trashed)
                let mut conn = db::open(&library::db_path(&root))?;
                let existing_md5: Option<(i64, String)> = conn
                    .query_row(
                        "SELECT item_id, file_rel FROM items WHERE md5 = ?1 ORDER BY (trashed_at IS NULL) DESC, item_id ASC LIMIT 1",
                        params![&md5_hex],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .ok();
                if let Some((existing_id, existing_rel)) = existing_md5 {
                    match reconcile_duplicate_orphan(
                        &conn,
                        &root,
                        existing_id,
                        &existing_rel,
                        &rel,
                        &md5_hex,
                        &ext,
                        true,
                    ) {
                        Ok(OrphanDuplicateAction::Removed) => removed_dups += 1,
                        Ok(OrphanDuplicateAction::Relinked) => {
                            let _ = generate_thumbnail_sync(&root, &rel);
                            relinked_existing += 1;
                        }
                        Ok(OrphanDuplicateAction::SkippedVariant) => skipped_variants += 1,
                        Err(_) => errors += 1,
                    }
                    continue;
                }

                // Try matching on e621: 1) exact MD5 lookup, 2) IQDB reverse image search
                let mut matched_post: Option<serde_json::Value> = None;
                let mut matched_by_md5 = false;
                if let Some((ref username, ref api_key)) = creds {
                    if let Ok(Some(p)) = find_e621_by_md5(&client, username, api_key, &md5_hex) {
                        matched_post = Some(p);
                        matched_by_md5 = true;
                    } else if !cancel_flag.load(Ordering::Relaxed) {
                        if let Ok(Some(p)) = find_e621_by_iqdb(&client, username, api_key, &abs_path, Some(&cancel_flag)) {
                            matched_post = Some(p);
                        }
                    }
                    if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                        cancelled = true;
                        break;
                    }
                }

                let added_at = Utc::now().to_rfc3339();

                if let Some(post) = matched_post {
                    let post_id = post.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                    let existing_by_id: Option<(i64, String)> = if post_id > 0 {
                        conn.query_row(
                            "SELECT item_id, file_rel FROM items WHERE source = 'e621' AND source_id = ?1 LIMIT 1",
                            params![post_id.to_string()],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .ok()
                    } else {
                        None
                    };

                    if let Some((existing_id, existing_rel)) = existing_by_id {
                        // Only delete if exact MD5 matched; approximate IQDB hits with a different MD5
                        // may be higher-res/alt variants and must never be silently deleted.
                        match reconcile_duplicate_orphan(
                            &conn,
                            &root,
                            existing_id,
                            &existing_rel,
                            &rel,
                            &md5_hex,
                            &ext,
                            matched_by_md5,
                        ) {
                            Ok(OrphanDuplicateAction::Removed) => removed_dups += 1,
                            Ok(OrphanDuplicateAction::Relinked) => {
                                let _ = generate_thumbnail_sync(&root, &rel);
                                relinked_existing += 1;
                            }
                            Ok(OrphanDuplicateAction::SkippedVariant) => skipped_variants += 1,
                            Err(_) => errors += 1,
                        }
                        continue;
                    }

                    if post_id > 0 {
                        let tags = parse_e621_tags(&post);
                        let primary_artist = sanitize_slug(&pick_primary_artist(&tags.artist));
                        let rating = post.get("rating").and_then(|v| v.as_str()).map(String::from);
                        let fav_count = post.get("fav_count").and_then(|v| v.as_i64());
                        let score_total = post
                            .get("score")
                            .and_then(|s| s.get("total"))
                            .and_then(|v| v.as_i64());
                        let created_at = post.get("created_at").and_then(|v| v.as_str()).map(String::from);
                        let remote_url = post
                            .get("file")
                            .and_then(|f| f.get("url"))
                            .and_then(|u| u.as_str())
                            .map(String::from);
                        let sources: Vec<String> = post
                            .get("sources")
                            .and_then(|s| s.as_array())
                            .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                            .unwrap_or_default();
                        let (parent_id, children) = crate::e621::extract_relationships(&post);
                        let children_json = serde_json::to_string(&children).unwrap_or_else(|_| "[]".into());

                        let tx = conn.transaction().map_err(|e| e.to_string())?;
                        tx.execute(
                            "INSERT INTO items(source, source_id, md5, remote_url, file_rel, ext, rating, fav_count, score_total, created_at, added_at, primary_artist, parent_id, children_json)
                             VALUES('e621', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                            params![
                                post_id.to_string(),
                                &md5_hex,
                                remote_url,
                                &rel,
                                &ext,
                                rating,
                                fav_count,
                                score_total,
                                created_at,
                                &added_at,
                                primary_artist,
                                parent_id,
                                children_json,
                            ],
                        )
                        .map_err(|e| e.to_string())?;
                        let item_id = tx.last_insert_rowid();
                        insert_tags_for_item(&tx, item_id, &tags)?;
                        for u in &sources {
                            let sid = upsert_source(&tx, u)?;
                            tx.execute(
                                "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?1, ?2)",
                                params![item_id, sid],
                            )
                            .map_err(|e| e.to_string())?;
                        }
                        if let Some(pools_arr) = post.get("pools").and_then(|v| v.as_array()) {
                            for pv in pools_arr {
                                if let Some(pid) = pv.as_i64() {
                                    discovered_pools.insert(pid);
                                    tx.execute(
                                        "INSERT OR IGNORE INTO post_pools(source_id, pool_id) VALUES(?1, ?2)",
                                        params![post_id.to_string(), pid],
                                    )
                                    .ok();
                                }
                            }
                        }
                        tx.execute(
                            "INSERT OR IGNORE INTO pool_scan_log(source_id) VALUES(?1)",
                            params![post_id.to_string()],
                        )
                        .ok();
                        tx.commit().map_err(|e| e.to_string())?;
                        let _ = generate_thumbnail_sync(&root, &rel);
                        matched_e621 += 1;
                        continue;
                    }
                }

                // Fallback: import unmatched orphan cleanly as a local library item
                let local_sid = format!("orphan_{}_{}", Utc::now().timestamp_millis(), idx);
                if conn
                    .execute(
                        "INSERT INTO items(source, source_id, md5, file_rel, ext, rating, added_at, primary_artist)
                         VALUES('local', ?1, ?2, ?3, ?4, 's', ?5, 'unknown_artist')",
                        params![local_sid, &md5_hex, &rel, &ext, &added_at],
                    )
                    .is_ok()
                {
                    let _ = generate_thumbnail_sync(&root, &rel);
                    imported_local += 1;
                } else {
                    errors += 1;
                }
            }

            if !cancelled && !discovered_pools.is_empty() {
                let mut pids: Vec<i64> = discovered_pools.into_iter().collect();
                pids.sort_unstable();
                let _ = tauri::async_runtime::block_on(sync_new_pools_to_cache(&app2, &pids));
            }

            let mut parts = vec![format!(
                "Processed {} {}: {} matched on e621, {} imported locally",
                total,
                if total == 1 { "orphan" } else { "orphans" },
                matched_e621,
                imported_local
            )];
            if relinked_existing > 0 {
                parts.push(format!("{} relinked to existing item", relinked_existing));
            }
            if removed_dups > 0 {
                parts.push(format!(
                    "{} duplicate {} removed",
                    removed_dups,
                    if removed_dups == 1 { "file" } else { "files" }
                ));
            }
            if skipped_variants > 0 {
                parts.push(format!("{} kept (visual match with different MD5)", skipped_variants));
            }
            if errors > 0 {
                parts.push(format!("{} errors", errors));
            }
            if cancelled {
                parts.push("cancelled".into());
            }
            Ok(format!("{}.", parts.join(" • ")))
        })();

        if let Ok(mut p) = state2.health_repair.lock() {
            p.running = false;
            match run_result {
                Ok(msg) => p.message = msg,
                Err(e) => p.message = format!("Orphan import failed: {}", e),
            }
            emit_progress(&p);
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_duplicate_orphan_removes_dup_or_relinks_missing() {
        let base = std::env::temp_dir().join(format!(
            "tailburrow-orphan-reconcile-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("media")).unwrap();

        let conn = Connection::open_in_memory().unwrap();
        db::init_schema(&conn).unwrap();

        // Case 1: tracked file exists on disk -> orphan duplicate is deleted
        let tracked = base.join("media").join("existing.png");
        let dup_orphan = base.join("media").join("orphan_dup.png");
        fs::write(&tracked, b"same-bytes").unwrap();
        fs::write(&dup_orphan, b"same-bytes").unwrap();

        conn.execute(
            "INSERT INTO items(source, source_id, md5, file_rel, ext, rating, added_at)
             VALUES('e621', '100', 'abc123', 'media/existing.png', 'png', 's', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let id1 = conn.last_insert_rowid();

        let action1 = reconcile_duplicate_orphan(
            &conn,
            &base,
            id1,
            "media/existing.png",
            "media/orphan_dup.png",
            "abc123",
            "png",
            true,
        )
        .unwrap();
        assert_eq!(action1, OrphanDuplicateAction::Removed);
        assert!(tracked.is_file());
        assert!(!dup_orphan.exists());

        // Case 1b: IQDB visual match with different MD5 -> never delete distinct file
        let variant_orphan = base.join("media").join("variant.png");
        fs::write(&variant_orphan, b"different-variant-bytes").unwrap();
        let action_var = reconcile_duplicate_orphan(
            &conn,
            &base,
            id1,
            "media/existing.png",
            "media/variant.png",
            "zzz999",
            "png",
            false,
        )
        .unwrap();
        assert_eq!(action_var, OrphanDuplicateAction::SkippedVariant);
        assert!(variant_orphan.is_file());

        // Case 2: tracked file is missing on disk -> DB row is relinked and md5/ext updated
        let relink_orphan = base.join("media").join("recovered.png");
        fs::write(&relink_orphan, b"recovered-bytes").unwrap();

        conn.execute(
            "INSERT INTO items(source, source_id, md5, file_rel, ext, rating, added_at)
             VALUES('e621', '200', 'oldmd5', 'media/missing.jpg', 'jpg', 's', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let id2 = conn.last_insert_rowid();

        let action2 = reconcile_duplicate_orphan(
            &conn,
            &base,
            id2,
            "media/missing.jpg",
            "media/recovered.png",
            "def456",
            "png",
            false,
        )
        .unwrap();
        assert_eq!(action2, OrphanDuplicateAction::Relinked);
        assert!(relink_orphan.is_file());
        let (new_rel, new_md5, new_ext): (String, String, String) = conn
            .query_row("SELECT file_rel, md5, ext FROM items WHERE item_id = ?1", params![id2], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(new_rel, "media/recovered.png");
        assert_eq!(new_md5, "def456");
        assert_eq!(new_ext, "png");

        let _ = fs::remove_dir_all(&base);
    }
}

