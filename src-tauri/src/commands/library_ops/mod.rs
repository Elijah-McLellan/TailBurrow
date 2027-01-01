//! Core library configuration, item metadata edits, and submodule re-exports.

use crate::commands::*;

mod collections;
mod import;
mod search;
mod thumbnails;
mod trash;

pub use collections::*;
pub use import::*;
pub use search::*;
pub use thumbnails::*;
pub use trash::*;


#[tauri::command]
pub fn get_config(app: AppHandle) -> Result<config::AppConfig, String> {
  config::load_config(&app)
}

#[tauri::command]
pub fn set_library_root(app: AppHandle, library_root: String) -> Result<Status, String> {
  // Stop any running background tasks tied to the previous library before switching roots
  request_cancel_all_background_tasks(&app);
  let root = PathBuf::from(&library_root);

  if !root.exists() {
    return Err("Selected library root does not exist".into());
  }
  if !root.is_dir() {
    return Err("Selected library root is not a directory".into());
  }

  // Test write permission
  let test_file = root.join(".tailburrow_write_test");
  if let Err(e) = std::fs::write(&test_file, b"test") {
    return Err(format!("Cannot write to selected directory: {}", e));
  }
  let _ = std::fs::remove_file(&test_file);

  library::ensure_layout(&root)?;

  // Initialize secrets inside the library folder
  crate::secrets::init(root.clone());

  let pool = app.state::<db::DbPool>();
  pool.set_path(library::db_path(&root))?;

  // allow file access for chosen library root
  if let Err(e) = app.fs_scope().allow_directory(&root, true) {
    return Err(format!("Failed to allow directory in fs scope: {e}"));
  }
  // allow asset:// serving for convertFileSrc(...) including media cache subdirs
  if let Err(e) = library::allow_asset_dirs(&app, &root) {
    return Err(format!("Failed to allow directory in asset protocol scope: {e}"));
  }
  app.state::<crate::media_server::MediaServer>().set_root(Some(root.clone()));

  let mut cfg = config::load_config(&app)?;
  cfg.library_root = Some(library_root);
  config::save_config(&app, &cfg)?;

  Ok(Status {
    ok: true,
    message: "Library root set and DB initialized".into(),
  })
}


#[tauri::command]
pub fn clear_library_root(app: tauri::AppHandle) -> Result<(), String> {
    request_cancel_all_background_tasks(&app);
    config::save_config(&app, &config::AppConfig { library_root: None })?;

    if let Ok(config_dir) = app.path().app_config_dir() {
        let legacy_path = config_dir.join("config.json");
        if legacy_path.exists() {
            let _ = std::fs::remove_file(&legacy_path);
        }
    }

    crate::secrets::clear();
    let pool = app.state::<db::DbPool>();
    pool.clear();
    app.state::<crate::media_server::MediaServer>().set_root(None);

    Ok(())
}

#[tauri::command]
pub fn update_item_tags(app: tauri::AppHandle, item_id: i64, tags: Vec<String>) -> Result<(), String> {
    let root = get_root(&app)?;
    let mut conn = db::open(&library::db_path(&root))?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;

    tx.execute("DELETE FROM item_tags WHERE item_id = ?", [item_id])
        .map_err(|e| e.to_string())?;

    let mut seen = std::collections::HashSet::new();
    for tag in &tags {
        let clean_tag = tag.trim().to_lowercase();
        if clean_tag.is_empty() || !seen.insert(clean_tag.clone()) {
            continue;
        }

        tx.execute(
            "INSERT OR IGNORE INTO tags (name, type) VALUES (?, 'general')",
            [&clean_tag],
        )
        .map_err(|e| e.to_string())?;

        let tag_id: i64 = tx
            .query_row("SELECT tag_id FROM tags WHERE name = ?", [&clean_tag], |row| row.get(0))
            .map_err(|e| e.to_string())?;

        tx.execute(
            "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?, ?)",
            [item_id, tag_id],
        )
        .map_err(|e| e.to_string())?;
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn get_library_stats(app: tauri::AppHandle, safe_mode: Option<bool>) -> Result<u32, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        let sql = if safe_only {
            "SELECT COUNT(*) FROM items WHERE trashed_at IS NULL AND rating = 's'"
        } else {
            "SELECT COUNT(*) FROM items WHERE trashed_at IS NULL"
        };
        let count: u32 = conn.query_row(sql, [], |row| row.get(0)).map_err(|e| e.to_string())?;
        Ok(count)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn update_item_rating(app: tauri::AppHandle, item_id: i64, rating: String) -> Result<(), String> {
    let r = match rating.to_lowercase().as_str() {
        "s" | "safe" => "s",
        "q" | "questionable" => "q",
        "e" | "explicit" => "e",
        _ => return Err("Invalid rating".into()),
    };

    with_db(&app, |conn| {
        conn.execute(
            "UPDATE items SET rating = ? WHERE item_id = ?",
            rusqlite::params![r, item_id],
        ).map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[tauri::command]
pub fn update_item_sources(app: tauri::AppHandle, item_id: i64, sources: Vec<String>) -> Result<(), String> {
    let root = get_root(&app)?;
    let mut conn = db::open(&library::db_path(&root))?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;

    tx.execute("DELETE FROM item_sources WHERE item_id = ?", [item_id])
        .map_err(|e| e.to_string())?;

    let mut seen = std::collections::HashSet::new();
    for url in &sources {
        let clean_url = url.trim();
        if clean_url.is_empty() || !seen.insert(clean_url.to_string()) {
            continue;
        }

        tx.execute("INSERT OR IGNORE INTO sources (url) VALUES (?)", [clean_url])
            .map_err(|e| e.to_string())?;

        let source_row_id: i64 = tx
            .query_row("SELECT source_row_id FROM sources WHERE url = ?", [clean_url], |r| r.get(0))
            .map_err(|e| e.to_string())?;

        tx.execute(
            "INSERT OR IGNORE INTO item_sources (item_id, source_row_id) VALUES (?, ?)",
            [item_id, source_row_id],
        )
        .map_err(|e| e.to_string())?;
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}


pub(in crate::commands) fn insert_tags_for_item(conn: &Connection, item_id: i64, tags: &E621Tags) -> Result<(), String> {
    let categories: &[(&[String], &str)] = &[
        (&tags.general, "general"),
        (&tags.species, "species"),
        (&tags.character, "character"),
        (&tags.artist, "artist"),
        (&tags.meta, "meta"),
        (&tags.lore, "lore"),
        (&tags.copyright, "copyright"),
    ];

    for (tag_list, tag_type) in categories {
        for t in *tag_list {
            let id = upsert_tag(conn, t, tag_type)?;
            conn.execute(
                "INSERT OR IGNORE INTO item_tags(item_id, tag_id) VALUES(?,?)",
                params![item_id, id],
            ).map_err(|e| e.to_string())?;
        }
    }

    Ok(())
}

pub(in crate::commands) fn upsert_tag(conn: &Connection, name: &str, tag_type: &str) -> Result<i64, String> {
  conn.execute(
    "INSERT INTO tags(name, type) VALUES(?, ?) ON CONFLICT(name) DO UPDATE SET type=excluded.type",
    params![name, tag_type],
  ).map_err(|e| e.to_string())?;

  let id: i64 = conn.query_row(
    "SELECT tag_id FROM tags WHERE name=?",
    params![name],
    |r: &Row| r.get(0),
  ).map_err(|e| e.to_string())?;

  Ok(id)
}

pub(in crate::commands) fn upsert_source(conn: &Connection, url: &str) -> Result<i64, String> {
  conn
    .execute(
      "INSERT INTO sources(url) VALUES(?) ON CONFLICT(url) DO NOTHING",
      params![url],
    )
    .map_err(|e| e.to_string())?;

  let id: i64 = conn
    .query_row(
      "SELECT source_row_id FROM sources WHERE url=?",
      params![url],
      |r: &Row| r.get(0),
    )
    .map_err(|e| e.to_string())?;

  Ok(id)
}



#[tauri::command]
pub fn load_app_settings(app: AppHandle) -> Result<String, String> {
    let root = get_root(&app)?;
    let path = root.join(".cache").join("settings.json");
    if !path.exists() {
        return Ok("{}".to_string());
    }
    std::fs::read_to_string(&path).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_app_settings(app: AppHandle, json: String) -> Result<(), String> {
    let root = get_root(&app)?;
    let dir = root.join(".cache");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("settings.json");
    std::fs::write(&path, json).map_err(|e| e.to_string())
}

pub(in crate::commands) fn video_url_for(
    media_server: &crate::media_server::MediaServer,
    root: &std::path::Path,
    file_abs: &std::path::Path,
    ext: Option<&str>,
) -> Option<String> {
    let ext = ext.unwrap_or("").to_ascii_lowercase();
    if matches!(ext.as_str(), "mp4" | "webm" | "mov" | "m4v" | "ogv" | "mkv") {
        media_server.url_for_file(root, file_abs)
    } else {
        None
    }
}


#[tauri::command]
pub fn get_media_url(app: AppHandle, path: String) -> Result<Option<String>, String> {
    let root = get_root(&app)?;
    let media_server = app.state::<crate::media_server::MediaServer>();
    Ok(media_server.url_for_file(&root, std::path::Path::new(&path)))
}

