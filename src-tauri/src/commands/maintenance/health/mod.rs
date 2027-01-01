//! Library integrity check, DB optimization, cache clearing, missing-file repair, and orphan import.

mod orphan_import;
mod repair;

pub use orphan_import::*;
pub use repair::*;

use crate::commands::*;

// ── Library Health & Integrity Check ──────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct MissingFileInfo {
    pub item_id: i64,
    pub source_id: String,
    pub file_rel: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryHealthReport {
    pub db_integrity_ok: bool,
    pub db_integrity_message: String,
    pub total_items: u64,
    pub trashed_items: u64,
    pub missing_files_count: u64,
    pub missing_files_sample: Vec<MissingFileInfo>,
    pub orphaned_files_count: u64,
    pub orphaned_bytes: u64,
    pub missing_thumbs_count: u64,
    pub duplicate_md5_groups: u64,
    pub duplicate_extra_files: u64,
    pub thumb_cache_bytes: u64,
    pub remote_cache_bytes: u64,
}

struct HealthDbSnapshot {
    db_integrity_ok: bool,
    db_integrity_message: String,
    rows: Vec<(i64, String, String, Option<String>)>,
    duplicate_md5_groups: u64,
    duplicate_extra_files: u64,
}

fn query_health_db_snapshot(conn: &Connection, safe_only: bool) -> Result<HealthDbSnapshot, String> {
    let integrity_msg: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap_or_else(|e| format!("Integrity check error: {e}"));
    let db_integrity_ok = integrity_msg.eq_ignore_ascii_case("ok");

    let safe_where = if safe_only { " WHERE rating = 's'" } else { "" };
    let mut items_stmt = conn
        .prepare(&format!("SELECT item_id, source_id, file_rel, trashed_at FROM items{}", safe_where))
        .map_err(|e| e.to_string())?;
    let rows: Vec<(i64, String, String, Option<String>)> = items_stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    drop(items_stmt);

    let safe_and = if safe_only { " AND rating = 's'" } else { "" };
    let (duplicate_md5_groups, duplicate_extra_files): (u64, u64) = conn
        .query_row(
            &format!(
                "SELECT COUNT(*), COALESCE(SUM(c - 1), 0) FROM (SELECT COUNT(*) AS c FROM items WHERE trashed_at IS NULL AND md5 IS NOT NULL AND md5 != ''{} GROUP BY md5 HAVING c > 1)",
                safe_and
            ),
            [],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )
        .unwrap_or((0, 0));

    Ok(HealthDbSnapshot {
        db_integrity_ok,
        db_integrity_message: integrity_msg,
        rows,
        duplicate_md5_groups,
        duplicate_extra_files,
    })
}

fn finish_library_health_fs(
    snap: HealthDbSnapshot,
    root: &std::path::Path,
    safe_only: bool,
) -> Result<LibraryHealthReport, String> {
    let mut total_items = 0u64;
    let mut trashed_items = 0u64;
    let mut missing_files_count = 0u64;
    let mut missing_files_sample = Vec::new();
    let mut missing_thumbs_count = 0u64;
    let mut tracked_rels = std::collections::HashSet::with_capacity(snap.rows.len());

    let thumb_cache_dir = root.join(".cache").join("thumbs");
    for (item_id, source_id, file_rel, trashed_at) in snap.rows {
        let norm_rel = file_rel.replace('\\', "/");
        tracked_rels.insert(norm_rel.clone());

        let is_trashed = trashed_at.is_some();
        if is_trashed {
            trashed_items += 1;
        } else {
            total_items += 1;
        }

        let abs = root.join(&norm_rel);
        if !abs.is_file() {
            missing_files_count += 1;
            if missing_files_sample.len() < 30 {
                missing_files_sample.push(MissingFileInfo {
                    item_id,
                    source_id,
                    file_rel: norm_rel,
                });
            }
        } else if !is_trashed && existing_thumb_abs(&thumb_cache_dir, &norm_rel).is_none() {
            missing_thumbs_count += 1;
        }
    }

    // Walk media/ to detect orphaned files not referenced in db.sqlite.
    // In Safe Mode, skip reporting raw orphan counts so hidden non-safe files aren't misclassified as orphans.
    let mut orphaned_files_count = 0u64;
    let mut orphaned_bytes = 0u64;
    if !safe_only {
        let media_dir = root.join("media");
        if let Ok(entries) = fs::read_dir(&media_dir) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        let rel = format!("media/{}", name);
                        if !tracked_rels.contains(&rel) {
                            orphaned_files_count += 1;
                            orphaned_bytes = orphaned_bytes.saturating_add(meta.len());
                        }
                    }
                }
            }
        }
    }

    let thumb_cache_bytes = dir_size_bytes(&thumb_cache_dir);
    let remote_cache_bytes = dir_size_bytes(&root.join(".cache").join("remote_media"));

    Ok(LibraryHealthReport {
        db_integrity_ok: snap.db_integrity_ok,
        db_integrity_message: snap.db_integrity_message,
        total_items,
        trashed_items,
        missing_files_count,
        missing_files_sample,
        orphaned_files_count,
        orphaned_bytes,
        missing_thumbs_count,
        duplicate_md5_groups: snap.duplicate_md5_groups,
        duplicate_extra_files: snap.duplicate_extra_files,
        thumb_cache_bytes,
        remote_cache_bytes,
    })
}

#[cfg(test)]
pub(in crate::commands) fn compute_library_health(
    conn: &Connection,
    root: &std::path::Path,
) -> Result<LibraryHealthReport, String> {
    let snap = query_health_db_snapshot(conn, false)?;
    finish_library_health_fs(snap, root, false)
}

#[tauri::command]
pub async fn run_library_health_check(
    app: AppHandle,
    safe_mode: Option<bool>,
) -> Result<LibraryHealthReport, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let (root, conn) = open_reader_for_app(&app)?;
        let snap = query_health_db_snapshot(&conn, safe_only)?;
        // Drop the SQLite connection BEFORE walking the filesystem
        drop(conn);
        finish_library_health_fs(snap, &root, safe_only)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn optimize_library_database(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = get_root(&app)?;
        let conn = db::open(&library::db_path(&root))?;
        conn.execute_batch("PRAGMA optimize; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| format!("Database optimization failed: {e}"))?;
        Ok("Database optimized and compacted.".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn clear_media_caches(
    app: AppHandle,
    clear_thumbs: bool,
    clear_remote: bool,
) -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = get_root(&app)?;
        let mut freed = 0u64;
        let targets: &[(&str, bool)] = &[("thumbs", clear_thumbs), ("remote_media", clear_remote)];
        for (sub, enabled) in targets {
            if !enabled {
                continue;
            }
            let dir = root.join(".cache").join(sub);
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    if let Ok(meta) = entry.metadata() {
                        if meta.is_file() && fs::remove_file(entry.path()).is_ok() {
                            freed = freed.saturating_add(meta.len());
                        }
                    }
                }
            }
        }
        Ok(freed)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ── Health Check Repair Actions (Missing Files & Orphaned Media) ──

#[tauri::command]
pub fn maintenance_health_repair_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceProgress, String> {
    Ok(state.health_repair.lock().map_err(|_| "Lock poisoned")?.clone())
}

#[tauri::command]
pub fn maintenance_cancel_health_repair(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    state.health_repair_cancel.store(true, Ordering::SeqCst);
    state.cancel_queued_by_kind(Some(&app), "repair_missing");
    state.cancel_queued_by_kind(Some(&app), "orphan_import");
    Ok(())
}

