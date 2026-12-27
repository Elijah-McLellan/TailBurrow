//! Clipboard image copy, OS open/reveal file commands, and streaming ZIP archive export.
use super::*;

#[tauri::command]
pub async fn copy_library_image(app: tauri::AppHandle, item_id: i64) -> Result<(), String> {
  tauri::async_runtime::spawn_blocking(move || {
    let path = resolve_library_item_path(&app, item_id)?;
    let bytes = fs::read(&path)
      .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    let rgba = image::load_from_memory(&bytes)
      .map_err(|e| format!("Failed to decode image: {}", e))?
      .to_rgba8();
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);

    let mut clipboard = arboard::Clipboard::new()
      .map_err(|e| format!("Clipboard unavailable: {}", e))?;
    clipboard
      .set_image(arboard::ImageData {
        width,
        height,
        bytes: std::borrow::Cow::Owned(rgba.into_raw()),
      })
      .map_err(|e| format!("Failed to copy image: {}", e))
  })
  .await
  .map_err(|e| e.to_string())?
}

fn resolve_library_item_path(app: &AppHandle, item_id: i64) -> Result<std::path::PathBuf, String> {
    let (root, conn) = open_reader_for_app(app)?;
    let file_rel: String = conn
        .query_row(
            "SELECT file_rel FROM items WHERE item_id = ?1",
            rusqlite::params![item_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("Item not found: {e}"))?;
    drop(conn);

    let canon_root = root.canonicalize().map_err(|e| format!("Invalid library root: {e}"))?;
    let candidate = root.join(&file_rel);
    let canon_target = candidate
        .canonicalize()
        .map_err(|e| format!("File not found on disk: {e}"))?;

    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return Err("Refusing to access file outside library root".into());
    }
    Ok(canon_target)
}

#[tauri::command]
pub fn open_library_file(app: AppHandle, item_id: i64) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = resolve_library_item_path(&app, item_id)?;
    app.opener()
        .open_path(path.to_string_lossy().to_string(), None::<String>)
        .map_err(|e| format!("Failed to open file: {e}"))
}

#[tauri::command]
pub fn reveal_library_file(app: AppHandle, item_id: i64) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = resolve_library_item_path(&app, item_id)?;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| format!("Failed to reveal file: {e}"))
}

fn unique_zip_entry_name(file_path: &std::path::Path, used: &mut std::collections::HashSet<String>) -> String {
    let base_name = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("file");

    if used.insert(base_name.to_lowercase()) {
        return base_name.to_string();
    }

    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("file");
    let ext = file_path
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty());

    let mut counter = 2u32;
    loop {
        let candidate = match ext {
            Some(e) => format!("{stem} ({counter}).{e}"),
            None => format!("{stem} ({counter})"),
        };
        if used.insert(candidate.to_lowercase()) {
            return candidate;
        }
        counter += 1;
    }
}

pub(super) fn write_files_to_zip<F>(
    files: &[std::path::PathBuf],
    dest_path: &std::path::Path,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<u32, String>
where
    F: FnMut(u32, u32, &str),
{
    let is_cancelled = || cancel.is_some_and(|f| f.load(Ordering::Relaxed));
    if files.is_empty() {
        return Err("No files to export.".into());
    }
    if is_cancelled() {
        return Err("Export cancelled.".into());
    }

    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Failed to prepare export directory: {e}"))?;
        }
    }

    let seq = MEDIA_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.{}.{}.tmp",
        dest_path.file_name().and_then(|s| s.to_str()).unwrap_or("export.zip"),
        std::process::id(),
        seq
    );
    let tmp_path = match dest_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.join(tmp_name),
        _ => std::path::PathBuf::from(tmp_name),
    };

    let total = files.iter().filter(|p| p.is_file()).count() as u32;

    let result: Result<u32, String> = (|| {
        let out_file = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("Failed to create ZIP file: {e}"))?;
        let mut zip_writer = zip::ZipWriter::new(out_file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .large_file(true);

        let mut used_names = std::collections::HashSet::new();
        let mut exported = 0u32;
        let mut buf = [0u8; 64 * 1024];

        for src in files {
            if is_cancelled() {
                return Err("Export cancelled.".into());
            }
            if !src.is_file() {
                continue;
            }
            let entry_name = unique_zip_entry_name(src, &mut used_names);
            on_progress(exported, total, &entry_name);
            zip_writer
                .start_file(&entry_name, options)
                .map_err(|e| format!("Failed to start ZIP entry: {e}"))?;
            let mut input = std::fs::File::open(src)
                .map_err(|e| format!("Failed to read {}: {e}", src.display()))?;
            loop {
                if is_cancelled() {
                    return Err("Export cancelled.".into());
                }
                let n = input
                    .read(&mut buf)
                    .map_err(|e| format!("Failed to read {}: {e}", src.display()))?;
                if n == 0 {
                    break;
                }
                zip_writer
                    .write_all(&buf[..n])
                    .map_err(|e| format!("Failed to write {} to ZIP: {e}", entry_name))?;
            }
            exported += 1;
            on_progress(exported, total, &entry_name);
        }

        if exported == 0 {
            return Err("None of the selected files exist on disk.".into());
        }
        if is_cancelled() {
            return Err("Export cancelled.".into());
        }

        zip_writer
            .finish()
            .map_err(|e| format!("Failed to finalize ZIP archive: {e}"))?;
        Ok(exported)
    })();

    match result {
        Ok(count) => {
            if let Err(e) = std::fs::rename(&tmp_path, dest_path) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!("Failed to save ZIP file: {e}"));
            }
            Ok(count)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(e)
        }
    }
}

#[tauri::command]
pub async fn export_items_zip(
    app: AppHandle,
    item_ids: Vec<i64>,
    dest_path: String,
) -> Result<u32, String> {
    if item_ids.is_empty() {
        return Err("No items selected to export.".into());
    }

    if !is_shutdown_requested() {
        ZIP_CANCEL_REQUESTED.store(false, Ordering::SeqCst);
    }

    let dest = std::path::PathBuf::from(dest_path);
    let emit_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = AtomicCounterGuard::new(&ACTIVE_ZIP_EXPORTS);
        let mut seen = std::collections::HashSet::new();
        let mut files = Vec::with_capacity(item_ids.len());
        for id in item_ids {
            if !seen.insert(id) {
                continue;
            }
            if let Ok(path) = resolve_library_item_path(&emit_app, id) {
                files.push(path);
            }
        }
        if files.is_empty() {
            return Err("None of the selected files could be found in the library.".into());
        }
        write_files_to_zip(&files, &dest, Some(&ZIP_CANCEL_REQUESTED), |current, total, filename| {
            let _ = emit_app.emit(
                "zip-export-progress",
                ZipExportProgress {
                    current,
                    total,
                    filename: filename.to_string(),
                },
            );
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

