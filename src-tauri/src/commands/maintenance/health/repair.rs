//! Missing-file re-download and unrecoverable DB row cleanup.

use crate::commands::*;
use super::super::enrich::find_e621_by_id;

#[tauri::command]
pub fn maintenance_start_repair_missing(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    let job_id = {
        let mut prog = state.health_repair.lock().map_err(|_| "Lock poisoned")?;
        if prog.running {
            return Err("A library repair task is already running.".into());
        }
        state.health_repair_cancel.store(false, Ordering::SeqCst);
        let (job_id, waiting_for) = state.enqueue_job(&app, "repair_missing", "Re-download Missing Files")?;
        let msg = match waiting_for {
            Some(active) => format!("Queued (waiting for {})...", active),
            None => "Scanning for missing files...".into(),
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
            p.message = "Scanning for missing files...".into();
            emit_progress(&p);
        }

        let run_result: Result<String, String> = (|| {
            let (root, conn) = open_reader_for_app(&app2)?;
            let mut stmt = conn
                .prepare("SELECT item_id, source, source_id, file_rel FROM items")
                .map_err(|e| e.to_string())?;
            let missing: Vec<(i64, String, String, String)> = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .filter(|(_, _, _, rel)| !root.join(rel.replace('\\', "/")).is_file())
                .collect();
            drop(stmt);
            drop(conn);

            let total = missing.len() as u32;
            if total == 0 {
                return Ok("No missing files found.".to_string());
            }

            let has_e621_missing = missing.iter().any(|(_, src, _, _)| src == "e621");
            let creds = if has_e621_missing {
                Some(load_e621_creds()?)
            } else {
                None
            };

            let client = reqwest::blocking::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(60))
                .build()
                .map_err(|e| e.to_string())?;

            let tmp_dir = root.join(".cache").join("tmp");
            fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;

            let mut restored = 0u32;
            let mut deleted_online = 0u32;
            let mut local_unrecoverable = 0u32;
            let mut failed = 0u32;
            let mut cancelled = false;

            for (idx, (item_id, source, source_id, file_rel)) in missing.into_iter().enumerate() {
                if cancel_flag.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }

                let cur = (idx + 1) as u32;
                if let Ok(mut p) = state2.health_repair.lock() {
                    p.current = cur;
                    p.total = total;
                    p.message = format!("Repairing {}/{} (#{})...", cur, total, source_id);
                    emit_progress(&p);
                }

                if source != "e621" {
                    local_unrecoverable += 1;
                    continue;
                }
                let Ok(post_id) = source_id.parse::<i64>() else {
                    local_unrecoverable += 1;
                    continue;
                };
                let Some((ref username, ref api_key)) = creds else {
                    failed += 1;
                    continue;
                };

                let post_opt = match find_e621_by_id(&client, username, api_key, post_id) {
                    Ok(v) => v,
                    Err(_) => {
                        failed += 1;
                        if sleep_interruptible(std::time::Duration::from_millis(750), &cancel_flag) {
                            cancelled = true;
                            break;
                        }
                        continue;
                    }
                };

                let Some(post) = post_opt else {
                    deleted_online += 1;
                    if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                        cancelled = true;
                        break;
                    }
                    continue;
                };

                let file_url = post
                    .get("file")
                    .and_then(|f| f.get("url"))
                    .and_then(|u| u.as_str())
                    .map(|s| s.to_string());
                let Some(url) = file_url else {
                    deleted_online += 1;
                    if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                        cancelled = true;
                        break;
                    }
                    continue;
                };

                let norm_rel = file_rel.replace('\\', "/");
                let dest_path = root.join(&norm_rel);
                if let Some(parent) = dest_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let tmp_path = tmp_dir.join(format!("repair_{}_{}.part", item_id, std::process::id()));

                let dl_ok: Result<(), String> = (|| {
                    let mut resp = client
                        .get(&url)
                        .header(
                            "User-Agent",
                            concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (health-repair)"),
                        )
                        .send()
                        .map_err(|e| e.to_string())?;
                    if !resp.status().is_success() {
                        return Err(format!("HTTP {}", resp.status()));
                    }
                    let mut out = fs::File::create(&tmp_path).map_err(|e| e.to_string())?;
                    let mut buf = [0u8; 64 * 1024];
                    loop {
                        if cancel_flag.load(Ordering::Relaxed) {
                            return Err("cancelled".into());
                        }
                        let n = resp.read(&mut buf).map_err(|e| e.to_string())?;
                        if n == 0 {
                            break;
                        }
                        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                    }
                    out.flush().map_err(|e| e.to_string())?;
                    fs::rename(&tmp_path, &dest_path).map_err(|e| e.to_string())?;
                    Ok(())
                })();

                match dl_ok {
                    Ok(()) => {
                        let _ = generate_thumbnail_sync(&root, &norm_rel);
                        restored += 1;
                    }
                    Err(e) if e == "cancelled" => {
                        let _ = fs::remove_file(&tmp_path);
                        cancelled = true;
                        break;
                    }
                    Err(_) => {
                        let _ = fs::remove_file(&tmp_path);
                        failed += 1;
                    }
                }

                if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                    cancelled = true;
                    break;
                }
            }

            let mut parts = vec![format!("Restored {} of {} missing files", restored, total)];
            if deleted_online > 0 {
                parts.push(format!("{} deleted/blocked on e621", deleted_online));
            }
            if local_unrecoverable > 0 {
                parts.push(format!("{} missing local files", local_unrecoverable));
            }
            if failed > 0 {
                parts.push(format!("{} download errors", failed));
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
                Err(e) => p.message = format!("Repair failed: {}", e),
            }
            emit_progress(&p);
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn remove_missing_db_entries(app: AppHandle) -> Result<u32, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (root, reader) = open_reader_for_app(&app)?;
        let rows: Vec<(i64, String)> = {
            let mut stmt = reader
                .prepare("SELECT item_id, file_rel FROM items")
                .map_err(|e| e.to_string())?;
            let collected: Vec<(i64, String)> = stmt
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .collect();
            collected
        };
        drop(reader);

        let missing_ids: Vec<i64> = rows
            .into_iter()
            .filter(|(_, rel)| !root.join(rel.replace('\\', "/")).is_file())
            .map(|(id, _)| id)
            .collect();

        if missing_ids.is_empty() {
            return Ok(0);
        }

        let mut conn = db::open(&library::db_path(&root))?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for id in &missing_ids {
            tx.execute("DELETE FROM items WHERE item_id = ?1", params![id])
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(missing_ids.len() as u32)
    })
    .await
    .map_err(|e| e.to_string())?
}

