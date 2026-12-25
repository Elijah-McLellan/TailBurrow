//! Streaming local file/folder import with MD5 deduplication and trashed-row restoration.

use crate::commands::*;
use super::thumbnails::THUMB_TMP_COUNTER;

fn collect_importable_files(paths: &[String]) -> Vec<PathBuf> {
    fn walk(p: &std::path::Path, out: &mut Vec<PathBuf>) {
        if p.is_file() {
            out.push(p.to_path_buf());
        } else if p.is_dir() {
            if let Ok(entries) = fs::read_dir(p) {
                for entry in entries.flatten() {
                    walk(&entry.path(), out);
                }
            }
        }
    }
    let mut out = Vec::new();
    for raw in paths {
        walk(std::path::Path::new(raw), &mut out);
    }
    out
}

fn stream_md5_and_copy(src: &std::path::Path, dest: &std::path::Path) -> Result<String, String> {
    let mut reader = fs::File::open(src)
        .map_err(|e| format!("Failed to open {}: {}", src.display(), e))?;
    let mut writer = fs::File::create(dest)
        .map_err(|e| format!("Failed to create {}: {}", dest.display(), e))?;
    let mut ctx = md5::Context::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Failed to read {}: {}", src.display(), e))?;
        if n == 0 {
            break;
        }
        ctx.consume(&buf[..n]);
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("Failed to write {}: {}", dest.display(), e))?;
    }
    writer.flush().map_err(|e| e.to_string())?;
    Ok(format!("{:x}", ctx.compute()))
}

#[tauri::command]
pub async fn import_local_files(
    app: AppHandle,
    file_paths: Vec<String>,
    tags: Vec<String>,
    rating: String,
    sources: Vec<String>,
) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = get_root(&app)?;
        library::ensure_layout(&root)?;

        let media_dir = root.join("media");
        let tmp_dir = root.join(".cache").join("tmp");
        let cache_thumbs = root.join(".cache").join("thumbs");
        fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;

        let r = match rating.to_lowercase().as_str() {
            "s" | "q" | "e" => rating.to_lowercase(),
            _ => "s".to_string(),
        };

        let expanded = collect_importable_files(&file_paths);
        let mut imported: usize = 0;

        for src_path in expanded {
            if !src_path.is_file() {
                continue;
            }
            let ext = src_path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_lowercase())
                .unwrap_or_else(|| "bin".to_string());

            // Stream file to tmp while computing MD5 (never loads multi-GB videos into RAM)
            let seq = THUMB_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let tmp_path = tmp_dir.join(format!("import_{}_{}.part", std::process::id(), seq));
            let md5_hash = match stream_md5_and_copy(&src_path, &tmp_path) {
                Ok(h) => h,
                Err(e) => {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(e);
                }
            };
            let source_id = md5_hash.clone();

            // Check existing rows INCLUDING trashed rows to avoid UNIQUE(source, source_id) failure
            let mut conn = db::open(&library::db_path(&root))?;
            let existing: Option<(i64, Option<String>, String)> = conn
                .query_row(
                    "SELECT item_id, trashed_at, file_rel FROM items WHERE (source = 'local' AND source_id = ?1) OR md5 = ?2 LIMIT 1",
                    params![&source_id, &md5_hash],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .ok();

            if let Some((existing_id, trashed_at, existing_rel)) = existing {
                if trashed_at.is_none() {
                    let _ = fs::remove_file(&tmp_path);
                    continue;
                }
                // Restore trashed item and ensure its file exists on disk
                let existing_abs = root.join(existing_rel.replace('\\', "/"));
                if !existing_abs.is_file() {
                    if let Some(parent) = existing_abs.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = fs::rename(&tmp_path, &existing_abs);
                } else {
                    let _ = fs::remove_file(&tmp_path);
                }
                let _ = conn.execute(
                    "UPDATE items SET trashed_at = NULL WHERE item_id = ?1",
                    params![existing_id],
                );
                generate_and_save_thumb(&root, &existing_rel);
                imported += 1;
                continue;
            }

            // Build destination path
            let base_filename = format!("local_{}.{}", &source_id[..12], ext);
            let mut filename = base_filename.clone();
            let mut dest_path = media_dir.join(&filename);
            let mut n = 1u32;
            while dest_path.exists() {
                filename = format!("local_{}_dup{}.{}", &source_id[..12], n, ext);
                dest_path = media_dir.join(&filename);
                n += 1;
            }

            if let Err(e) = fs::rename(&tmp_path, &dest_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("Failed to move {}: {}", dest_path.display(), e));
            }

            let file_rel = format!("media/{}", filename);
            let cleanup_path = dest_path.clone();
            let db_result = (|| -> Result<(), String> {
                let added_at = Utc::now().to_rfc3339();
                let tx = conn.transaction().map_err(|e| e.to_string())?;

                tx.execute(
                    r#"
                    INSERT INTO items(
                        source, source_id, md5, remote_url, file_rel, ext,
                        rating, fav_count, score_total, created_at, added_at, primary_artist
                    )
                    VALUES('local', ?, ?, NULL, ?, ?, ?, NULL, NULL, ?, ?, 'local')
                    "#,
                    params![
                        source_id,
                        md5_hash,
                        file_rel,
                        ext,
                        r,
                        added_at,
                        added_at,
                    ],
                )
                .map_err(|e| e.to_string())?;

                let item_id = tx.last_insert_rowid();
                let import_tags = E621Tags {
                    general: tags.iter().map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).collect(),
                    species: vec![],
                    character: vec![],
                    artist: vec![],
                    meta: vec![],
                    lore: vec![],
                    copyright: vec![],
                };
                insert_tags_for_item(&tx, item_id, &import_tags)?;

                for url in &sources {
                    let trimmed = url.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let sid = upsert_source(&tx, trimmed)?;
                    tx.execute(
                        "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?, ?)",
                        params![item_id, sid],
                    )
                    .map_err(|e| e.to_string())?;
                }

                tx.commit().map_err(|e| e.to_string())?;
                Ok(())
            })();

            if let Err(e) = db_result {
                let _ = fs::remove_file(&cleanup_path);
                let name_hash = format!("{:x}", md5::compute(file_rel.as_bytes()));
                let _ = fs::remove_file(cache_thumbs.join(format!("{}.jpg", name_hash)));
                return Err(format!("Failed to import {}: {}", src_path.display(), e));
            }

            // Generate thumbnail AFTER DB commit succeeds so failed inserts never leak thumbnails
            generate_and_save_thumb(&root, &file_rel);
            imported += 1;
        }

        Ok(imported)
    })
    .await
    .map_err(|e| e.to_string())?
}

