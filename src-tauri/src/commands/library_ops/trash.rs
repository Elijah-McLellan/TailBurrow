//! Trash listing, soft-delete, restore, empty, and 30-day automatic expiration pruning.

use crate::commands::*;

#[tauri::command]
pub async fn get_trash_count(app: tauri::AppHandle, safe_mode: Option<bool>) -> Result<u32, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        let sql = if safe_only {
            "SELECT COUNT(*) FROM items WHERE trashed_at IS NOT NULL AND rating = 's'"
        } else {
            "SELECT COUNT(*) FROM items WHERE trashed_at IS NOT NULL"
        };
        let count: u32 = conn.query_row(sql, [], |row| row.get(0)).unwrap_or(0);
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
              file_rel,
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
pub async fn empty_trash(app: tauri::AppHandle, safe_mode: Option<bool>) -> Result<(), String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let root = get_root(&app)?;

        // Collect target rows and delete them inside a transaction first, then release DB before file I/O
        let files_to_delete: Vec<String> = {
            let mut conn = db::open(&library::db_path(&root))?;
            let select_sql = if safe_only {
                "SELECT item_id, file_rel FROM items WHERE trashed_at IS NOT NULL AND rating = 's'"
            } else {
                "SELECT item_id, file_rel FROM items WHERE trashed_at IS NOT NULL"
            };
            let rows: Vec<(i64, String)> = {
                let mut stmt = conn.prepare(select_sql).map_err(|e| e.to_string())?;
                let collected: Vec<(i64, String)> = stmt
                    .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
                    .map_err(|e| e.to_string())?
                    .filter_map(Result::ok)
                    .collect();
                collected
            };

            if !rows.is_empty() {
                let tx = conn.transaction().map_err(|e| e.to_string())?;
                for (item_id, _) in &rows {
                    tx.execute("DELETE FROM items WHERE item_id = ?1", params![item_id])
                        .map_err(|e| e.to_string())?;
                }
                tx.commit().map_err(|e| e.to_string())?;
            }

            rows.into_iter().map(|(_, rel)| rel).collect()
        };

        let cache_dir = root.join(".cache").join("thumbs");
        for rel_path in &files_to_delete {
            let abs_path = root.join(rel_path);
            if abs_path.exists() {
                let _ = std::fs::remove_file(abs_path);
            }
            let name_hash = format!("{:x}", md5::compute(rel_path.as_bytes()));
            let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));
            if thumb_path.exists() {
                let _ = std::fs::remove_file(thumb_path);
            }
        }

        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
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
pub async fn auto_clean_trash(app: tauri::AppHandle) {
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let _ = prune_expired_trash(&app);
    })
    .await;
}


pub fn prune_expired_trash(app: &tauri::AppHandle) -> Result<(), String> {
    let root = match get_root(app) {
        Ok(r) => r,
        Err(_) => return Ok(()), // No library loaded yet
    };

    let mut conn = db::open(&library::db_path(&root)).map_err(|e| e.to_string())?;

    // Normalize RFC3339 local timestamps via SQLite datetime(...) before comparing with UTC cutoff
    let expired: Vec<(i64, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT item_id, file_rel FROM items WHERE trashed_at IS NOT NULL AND datetime(trashed_at) < datetime('now', '-30 days')",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        rows
    };

    if expired.is_empty() {
        return Ok(());
    }

    let cache_dir = root.join(".cache").join("thumbs");
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for (item_id, _) in &expired {
        tx.execute("DELETE FROM items WHERE item_id = ?1", params![item_id])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;

    // Remove files and thumbnails for the exact rows deleted above
    for (_, rel_path) in &expired {
        let abs_path = root.join(rel_path.replace('\\', "/"));
        if abs_path.is_file() {
            let _ = std::fs::remove_file(abs_path);
        }
        let name_hash = format!("{:x}", md5::compute(rel_path.as_bytes()));
        let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));
        if thumb_path.is_file() {
            let _ = std::fs::remove_file(thumb_path);
        }
    }

    Ok(())
}

