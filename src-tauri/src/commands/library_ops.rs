use super::*;

#[tauri::command]
pub fn get_config(app: AppHandle) -> Result<config::AppConfig, String> {
  config::load_config(&app)
}

#[tauri::command]
pub fn set_library_root(app: AppHandle, library_root: String) -> Result<Status, String> {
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
pub async fn get_trash_count(app: tauri::AppHandle) -> Result<u32, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        let count: u32 = conn.query_row(
            "SELECT COUNT(*) FROM items WHERE trashed_at IS NOT NULL",
            [],
            |row| row.get(0),
        ).unwrap_or(0);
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
pub fn empty_trash(app: tauri::AppHandle) -> Result<(), String> {
    let root = get_root(&app)?;

    with_db(&app, |conn| {
        let mut stmt = conn.prepare("SELECT file_rel FROM items WHERE trashed_at IS NOT NULL")
            .map_err(|e| e.to_string())?;
        
        let files_to_delete: Vec<String> = stmt.query_map([], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();

        let cache_dir = root.join(".cache").join("thumbs");

        for rel_path in &files_to_delete {
            // Delete the actual file
            let abs_path = root.join(rel_path);
            if abs_path.exists() {
                let _ = std::fs::remove_file(abs_path);
            }

            // Delete the thumbnail (using the same hash method as ensure_thumbnail)
            let name_hash = format!("{:x}", md5::compute(rel_path.as_bytes()));
            let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));
            
            if thumb_path.exists() {
                let _ = std::fs::remove_file(thumb_path);
            }
        }

        conn.execute("DELETE FROM items WHERE trashed_at IS NOT NULL", [])
            .map_err(|e| e.to_string())?;

        Ok(())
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

fn escape_like_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn wildcard_to_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '*' => out.push('%'),
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn parse_numeric_filter(
    column: &str,
    raw: &str,
    params_store: &mut Vec<String>,
) -> Option<String> {
    let val = raw.trim();
    if val.is_empty() {
        return None;
    }

    if let Some((left, right)) = val.split_once("..") {
        let left = left.trim();
        let right = right.trim();
        let mut parts = Vec::new();
        if !left.is_empty() {
            let n = left.parse::<i64>().ok()?;
            params_store.push(n.to_string());
            parts.push(format!("{} >= CAST(?{} AS INTEGER)", column, params_store.len()));
        }
        if !right.is_empty() {
            let n = right.parse::<i64>().ok()?;
            params_store.push(n.to_string());
            parts.push(format!("{} <= CAST(?{} AS INTEGER)", column, params_store.len()));
        }
        return if parts.is_empty() {
            None
        } else {
            Some(format!("({})", parts.join(" AND ")))
        };
    }

    let (op, num_str) = if let Some(rest) = val.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = val.strip_prefix("<=") {
        ("<=", rest)
    } else if let Some(rest) = val.strip_prefix('>') {
        (">", rest)
    } else if let Some(rest) = val.strip_prefix('<') {
        ("<", rest)
    } else {
        ("=", val)
    };

    let n = num_str.trim().parse::<i64>().ok()?;
    params_store.push(n.to_string());
    Some(format!("{} {} CAST(?{} AS INTEGER)", column, op, params_store.len()))
}

fn compile_search_term(
    raw_term: &str,
    safe_mode: bool,
    params_store: &mut Vec<String>,
) -> Option<String> {
    let (negated, term) = match raw_term.strip_prefix('-') {
        Some(rest) if !rest.is_empty() => (true, rest),
        _ => (false, raw_term),
    };

    let lower = term.to_lowercase();

    let positive_clause: Option<String> = if let Some(val) = lower.strip_prefix("type:") {
        match val {
            "image" | "img" => Some("(i.ext IN ('jpg', 'jpeg', 'png', 'webp', 'avif'))".to_string()),
            "video" | "vid" => Some("(i.ext IN ('mp4', 'webm', 'mov'))".to_string()),
            "gif" => Some("(i.ext = 'gif')".to_string()),
            _ => None,
        }
    } else if let Some(val) = lower.strip_prefix("ext:") {
        if val.is_empty() {
            None
        } else {
            params_store.push(val.to_string());
            Some(format!("LOWER(i.ext) = ?{}", params_store.len()))
        }
    } else if let Some(val) = lower.strip_prefix("rating:") {
        if safe_mode {
            return None;
        }
        let r = match val {
            "safe" | "s" => "s",
            "questionable" | "q" => "q",
            "explicit" | "e" => "e",
            _ => "s",
        };
        params_store.push(r.to_string());
        Some(format!("i.rating = ?{}", params_store.len()))
    } else if let Some(val) = lower.strip_prefix("score:") {
        parse_numeric_filter("COALESCE(i.score_total, 0)", val, params_store)
    } else if let Some(val) = lower
        .strip_prefix("favcount:")
        .or_else(|| lower.strip_prefix("favs:"))
    {
        parse_numeric_filter("COALESCE(i.fav_count, 0)", val, params_store)
    } else if lower == "has:pool" || lower == "inpool:true" {
        Some("EXISTS (SELECT 1 FROM post_pools pp WHERE pp.source_id = i.source_id AND i.source = 'e621')".to_string())
    } else if lower == "inpool:false" {
        Some("NOT EXISTS (SELECT 1 FROM post_pools pp WHERE pp.source_id = i.source_id AND i.source = 'e621')".to_string())
    } else if lower == "has:parent" {
        Some("i.parent_id IS NOT NULL".to_string())
    } else if lower == "has:children" {
        Some("(i.children_json IS NOT NULL AND i.children_json != '[]' AND i.children_json != '')".to_string())
    } else if let Some(val) = lower.strip_prefix("id:") {
        let trimmed = val.trim();
        if trimmed.is_empty() {
            return None;
        }
        params_store.push(trimmed.to_string());
        Some(format!("i.source_id = ?{}", params_store.len()))
    } else if let Some(val) = lower.strip_prefix("parent:") {
        let pid = val.trim().parse::<i64>().ok()?;
        params_store.push(pid.to_string());
        Some(format!("i.parent_id = CAST(?{} AS INTEGER)", params_store.len()))
    } else if let Some(val) = lower.strip_prefix("pool:") {
        let pid = val.trim().parse::<i64>().ok()?;
        params_store.push(pid.to_string());
        Some(format!(
            "EXISTS (SELECT 1 FROM post_pools pp WHERE pp.source_id = i.source_id AND i.source = 'e621' AND pp.pool_id = CAST(?{} AS INTEGER))",
            params_store.len()
        ))
    } else if let Some((prefix, val)) = lower.split_once(':') {
        match prefix {
            "artist" | "species" | "character" | "copyright" | "lore" | "meta" | "general" => {
                if val.is_empty() {
                    return None;
                }
                if val.contains('*') {
                    params_store.push(wildcard_to_like(val));
                    let name_idx = params_store.len();
                    params_store.push(prefix.to_string());
                    let type_idx = params_store.len();
                    Some(format!(
                        "EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON it.tag_id = t.tag_id WHERE it.item_id = i.item_id AND t.name LIKE ?{} ESCAPE '\\' AND t.type = ?{})",
                        name_idx, type_idx
                    ))
                } else {
                    params_store.push(val.to_string());
                    let name_idx = params_store.len();
                    params_store.push(prefix.to_string());
                    let type_idx = params_store.len();
                    Some(format!(
                        "EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON it.tag_id = t.tag_id WHERE it.item_id = i.item_id AND t.name = ?{} AND t.type = ?{})",
                        name_idx, type_idx
                    ))
                }
            }
            "source" | "order" => return None,
            _ => {
                // Treat unrecognized colon tokens as literal tag names
                params_store.push(lower);
                Some(format!(
                    "EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON it.tag_id = t.tag_id WHERE it.item_id = i.item_id AND t.name = ?{})",
                    params_store.len()
                ))
            }
        }
    } else if lower.contains('*') {
        params_store.push(wildcard_to_like(&lower));
        Some(format!(
            "EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON it.tag_id = t.tag_id WHERE it.item_id = i.item_id AND t.name LIKE ?{} ESCAPE '\\')",
            params_store.len()
        ))
    } else {
        params_store.push(lower);
        Some(format!(
            "EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON it.tag_id = t.tag_id WHERE it.item_id = i.item_id AND t.name = ?{})",
            params_store.len()
        ))
    };

    positive_clause.map(|clause| {
        if negated {
            format!("NOT ({})", clause)
        } else {
            clause
        }
    })
}

pub(super) fn build_list_items_where_clauses(
    rating_filter: &str,
    source_filter: &str,
    search_query: &str,
    safe_mode: bool,
) -> (Vec<String>, Vec<String>) {
    let mut params_store: Vec<String> = vec![];
    let mut where_clauses: Vec<String> = vec![];

    // --- 1. RATING / SAFE MODE FILTER ---
    if safe_mode {
        where_clauses.push("i.rating = 's'".to_string());
    } else if rating_filter != "all" {
        if rating_filter == "nsfw" {
            where_clauses.push("(i.rating = 'q' OR i.rating = 'e')".to_string());
        } else {
            params_store.push(rating_filter.to_string());
            where_clauses.push(format!("i.rating = ?{}", params_store.len()));
        }
    }

    // --- 2. SOURCE FILTER ---
    if source_filter != "all" {
        params_store.push(source_filter.to_string());
        where_clauses.push(format!("i.source = ?{}", params_store.len()));
    }

    // --- 3. TAG & OPERATOR SEARCH ---
    let mut or_clauses: Vec<String> = vec![];
    for term in search_query.split_whitespace() {
        if let Some(or_term) = term.strip_prefix('~') {
            if !or_term.is_empty() {
                if let Some(clause) = compile_search_term(or_term, safe_mode, &mut params_store) {
                    or_clauses.push(clause);
                }
            }
        } else if let Some(clause) = compile_search_term(term, safe_mode, &mut params_store) {
            where_clauses.push(clause);
        }
    }

    if !or_clauses.is_empty() {
        where_clauses.push(format!("({})", or_clauses.join(" OR ")));
    }

    (where_clauses, params_store)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn list_items(
    app: tauri::AppHandle,
    limit: Option<u32>,
    offset: Option<u32>,
    search: Option<String>,
    rating: Option<String>,
    source: Option<String>,
    order: Option<String>,
    safe_mode: Option<bool>,
) -> Result<Vec<ItemDto>, String> {
    let limit = limit.unwrap_or(100);
    let offset = offset.unwrap_or(0);
    let search_query = search.unwrap_or_default();
    let rating_filter = rating.unwrap_or("all".to_string());
    let source_filter = source.unwrap_or("all".to_string());
    let sort_order = order.unwrap_or("newest".to_string());
    let safe_only = safe_mode.unwrap_or(false);

    tauri::async_runtime::spawn_blocking(move || {
      let (root, conn) = open_reader_for_app(&app)?;
      let mut sql = String::from(
          r#"
          SELECT
            i.item_id, i.source, i.source_id, i.remote_url, i.file_rel, i.ext,
            i.rating, i.fav_count, i.score_total, i.created_at, i.added_at,
            -- Fetch ALL tags with their types concatenated by '$$'
            (SELECT GROUP_CONCAT(t.name || '$$' || t.type, char(9)) 
            FROM item_tags it 
            JOIN tags t ON it.tag_id = t.tag_id 
            WHERE it.item_id = i.item_id),
            (SELECT GROUP_CONCAT(s.url, char(9)) FROM item_sources isrc JOIN sources s ON isrc.source_row_id = s.source_row_id WHERE isrc.item_id = i.item_id)
          FROM items i
          WHERE i.trashed_at IS NULL
          "#
      );

      let (where_clauses, params_store) =
          build_list_items_where_clauses(&rating_filter, &source_filter, &search_query, safe_only);

      // --- APPLY WHERE ---
      if !where_clauses.is_empty() {
          sql.push_str(" AND ");
          sql.push_str(&where_clauses.join(" AND "));
      }

      // --- 4. ORDERING ---
      let order_clause = match sort_order.as_str() {
          "score" => "ORDER BY i.score_total DESC, i.item_id DESC".to_string(),
          "favs" | "favcount" => "ORDER BY i.fav_count DESC, i.item_id DESC".to_string(),
          "random" => {
              let (mul, add) = random_shuffle_seed(offset == 0);
              format!("ORDER BY ((i.item_id * {} + {}) % 2147483647), i.item_id ASC", mul, add)
          }
          "oldest" => "ORDER BY i.added_at ASC, i.item_id ASC".to_string(),
          _ => "ORDER BY i.added_at DESC, i.item_id DESC".to_string(), // Default 'newest'
      };

      sql.push_str(&format!(" {} LIMIT {} OFFSET {}", order_clause, limit, offset));

      // Prepare & Execute
      let db_params: Vec<&dyn rusqlite::ToSql> = params_store.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
      let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;

      let media_server = app.state::<crate::media_server::MediaServer>().inner().clone();
      let thumb_cache_dir = root.join(".cache").join("thumbs");
      let rows = stmt.query_map(&*db_params, |r| {
          let file_rel: String = r.get(4)?;
          let file_abs = root.join(&file_rel);
          let ext: Option<String> = r.get(5)?;
          let thumb_abs = existing_thumb_abs(&thumb_cache_dir, &file_rel);
          let media_url = video_url_for(&media_server, &root, &file_abs, ext.as_deref());
          
          // Parse the raw tag string "name$$type\tname2$$type2"
          let raw_tags: Option<String> = r.get(11)?;
          let mut t_gen = vec![];
          let mut t_art = vec![];
          let mut t_cop = vec![];
          let mut t_cha = vec![];
          let mut t_spe = vec![];
          let mut t_met = vec![];
          let mut t_lor = vec![];

          if let Some(s) = raw_tags {
              for entry in s.split('\t') {
                  if let Some((name, type_)) = entry.split_once("$$") {
                      let n = name.to_string();
                      match type_ {
                          "artist" => t_art.push(n),
                          "copyright" => t_cop.push(n),
                          "character" => t_cha.push(n),
                          "species" => t_spe.push(n),
                          "meta" => t_met.push(n),
                          "lore" => t_lor.push(n),
                          _ => t_gen.push(n),
                      }
                  }
              }
          }

          let split_tab = |s: String| -> Vec<String> {
              if s.is_empty() { vec![] } else { s.split('\t').map(|x| x.to_string()).collect() }
          };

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
              tags_general: t_gen,
              tags_artist: t_art,
              tags_copyright: t_cop,
              tags_character: t_cha,
              tags_species: t_spe,
              tags_meta: t_met,
              tags_lore: t_lor,
              sources: split_tab(r.get(12).unwrap_or_default()),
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

pub fn generate_and_save_thumb(root: &std::path::Path, file_rel: &str) {
    let _ = generate_thumbnail_sync(root, file_rel);
}

static RANDOM_SHUFFLE_SEED: LazyLock<Mutex<(i64, i64)>> = LazyLock::new(|| {
    let mut rng = rand::thread_rng();
    let mul: i64 = (rand::Rng::gen_range(&mut rng, 50_000..500_000_000) * 2) + 1;
    let add: i64 = rand::Rng::gen_range(&mut rng, 0..2_147_483_647);
    Mutex::new((mul, add))
});

pub(super) fn random_shuffle_seed(refresh: bool) -> (i64, i64) {
    let mut guard = RANDOM_SHUFFLE_SEED.lock().unwrap_or_else(|e| e.into_inner());
    if refresh {
        let mut rng = rand::thread_rng();
        let mul: i64 = (rand::Rng::gen_range(&mut rng, 50_000..500_000_000) * 2) + 1;
        let add: i64 = rand::Rng::gen_range(&mut rng, 0..2_147_483_647);
        *guard = (mul, add);
    }
    *guard
}

static THUMB_GEN_LIMIT: LazyLock<tokio::sync::Semaphore> =
    LazyLock::new(|| tokio::sync::Semaphore::new(4));
static THUMB_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize)]
pub struct FfmpegStatus {
    pub available: bool,
    pub version: Option<String>,
    pub platform: String,
    pub av1_fast_decoder: Option<String>,
    pub vaapi_available: bool,
}

#[cfg(target_os = "linux")]
pub(super) fn probe_linux_video_decoders() -> (Option<String>, bool) {
    let has_elem = |name: &str| -> bool {
        std::process::Command::new("gst-inspect-1.0")
            .arg(name)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    let av1_fast = if has_elem("vaav1dec") {
        Some("vaav1dec (VA-API)".to_string())
    } else if has_elem("dav1ddec") {
        Some("dav1ddec".to_string())
    } else if has_elem("avdec_av1") {
        Some("avdec_av1".to_string())
    } else {
        None
    };
    let vaapi = has_elem("vah264dec") || has_elem("vavp9dec") || has_elem("vaav1dec");
    (av1_fast, vaapi)
}

#[cfg(not(target_os = "linux"))]
pub(super) fn probe_linux_video_decoders() -> (Option<String>, bool) {
    (Some("native".to_string()), true)
}

#[tauri::command]
pub async fn check_ffmpeg_status() -> FfmpegStatus {
    tauri::async_runtime::spawn_blocking(|| {
        let mut cmd = std::process::Command::new("ffmpeg");
        cmd.arg("-version")
            .stdin(std::process::Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let (available, version) = match cmd.output() {
            Ok(out) if out.status.success() => {
                let first_line = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let short_ver = first_line
                    .split_whitespace()
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(" ");
                (true, if short_ver.is_empty() { None } else { Some(short_ver) })
            }
            _ => (false, None),
        };

        let (av1_fast_decoder, vaapi_available) = probe_linux_video_decoders();

        FfmpegStatus {
            available,
            version,
            platform: std::env::consts::OS.to_string(),
            av1_fast_decoder,
            vaapi_available,
        }
    })
    .await
    .unwrap_or_else(|_| FfmpegStatus {
        available: false,
        version: None,
        platform: std::env::consts::OS.to_string(),
        av1_fast_decoder: None,
        vaapi_available: false,
    })
}

pub(super) fn existing_thumb_abs(cache_dir: &std::path::Path, file_rel: &str) -> Option<String> {
    let name_hash = format!("{:x}", md5::compute(file_rel.as_bytes()));
    let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));
    if thumb_path.is_file() {
        Some(thumb_path.to_string_lossy().to_string())
    } else {
        None
    }
}

pub(super) enum ThumbGenOutcome {
    Generated(String),
    FfmpegMissing,
    Unsupported(String),
}

enum VideoThumbResult {
    Created,
    FfmpegMissing,
    DecodeFailed,
}

fn generate_video_thumbnail(
    src_path: &std::path::Path,
    thumb_path: &std::path::Path,
    tmp_path: &std::path::Path,
) -> Result<VideoThumbResult, String> {
    // Fast input-seeking first (-ss before -i jumps to the nearest keyframe in ~30-80ms
    // instead of software-decoding 30 full frames through thumbnail=30, which is 10-20x slower
    // on high-res VP9/AV1 videos). Fall back to -ss 0 for sub-0.5s clips, then thumbnail=15.
    let attempts: &[&[&str]] = &[
        &["-ss", "0.5", "-vf", "scale='min(400,iw*sar)':-2,setsar=1"],
        &["-ss", "0", "-vf", "scale='min(400,iw*sar)':-2,setsar=1"],
        &["-vf", "thumbnail=15,scale='min(400,iw*sar)':-2,setsar=1"],
    ];

    for extra_args in attempts {
        let mut cmd = std::process::Command::new("ffmpeg");
        cmd.args(["-nostdin", "-loglevel", "error", "-y", "-threads", "2"]);
        if extra_args.first() == Some(&"-ss") {
            cmd.args(&extra_args[..2]);
        }
        cmd.arg("-i").arg(src_path);
        if extra_args.first() == Some(&"-ss") {
            cmd.args(&extra_args[2..]);
        } else {
            cmd.args(*extra_args);
        }
        cmd.args([
            "-frames:v",
            "1",
            "-q:v",
            "5",
            "-f",
            "image2",
        ])
        .arg(tmp_path);

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }

        match cmd.status() {
            Ok(status) if status.success() => {
                if let Ok(meta) = std::fs::metadata(tmp_path) {
                    if meta.len() > 0 {
                        if let Err(e) = std::fs::rename(tmp_path, thumb_path) {
                            let _ = std::fs::remove_file(tmp_path);
                            return Err(e.to_string());
                        }
                        return Ok(VideoThumbResult::Created);
                    }
                }
                let _ = std::fs::remove_file(tmp_path);
            }
            Ok(_) => {
                let _ = std::fs::remove_file(tmp_path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let _ = std::fs::remove_file(tmp_path);
                return Ok(VideoThumbResult::FfmpegMissing);
            }
            Err(_) => {
                let _ = std::fs::remove_file(tmp_path);
            }
        }
    }
    Ok(VideoThumbResult::DecodeFailed)
}

pub(super) fn generate_thumbnail_sync(
    root: &std::path::Path,
    file_rel: &str,
) -> Result<ThumbGenOutcome, String> {
    let cache_dir = root.join(".cache").join("thumbs");
    if !cache_dir.exists() {
        std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    }

    let name_hash = format!("{:x}", md5::compute(file_rel.as_bytes()));
    let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));
    if thumb_path.is_file() {
        return Ok(ThumbGenOutcome::Generated(thumb_path.to_string_lossy().to_string()));
    }

    let canon_root = root
        .canonicalize()
        .map_err(|e| format!("Invalid library root: {e}"))?;
    let norm_rel = file_rel.replace('\\', "/");
    let raw_path = root.join(&norm_rel);
    let path = raw_path
        .canonicalize()
        .map_err(|_| format!("Source file not found: {:?}", raw_path))?;
    if !path.starts_with(&canon_root) || !path.is_file() {
        return Err("Refusing to thumbnail file outside library root".into());
    }

    let seq = THUMB_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = cache_dir.join(format!("{}.{}.tmp.jpg", name_hash, seq));
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    // Flash / non-raster formats cannot be thumbnailed
    if ["swf", "zip", "rar", "7z"].contains(&ext.as_str()) {
        return Ok(ThumbGenOutcome::Unsupported(ext));
    }

    // Video poster frame via ffmpeg
    if ["mp4", "webm", "mov", "mkv", "m4v"].contains(&ext.as_str()) {
        return match generate_video_thumbnail(&path, &thumb_path, &tmp_path)? {
            VideoThumbResult::Created => Ok(ThumbGenOutcome::Generated(
                thumb_path.to_string_lossy().to_string(),
            )),
            VideoThumbResult::FfmpegMissing => Ok(ThumbGenOutcome::FfmpegMissing),
            VideoThumbResult::DecodeFailed => Ok(ThumbGenOutcome::Unsupported(ext)),
        };
    }

    // Static images & GIFs via image crate; fall back to ffmpeg for animated WebP / AVIF / edge-case files
    if let Ok(img) = image::open(&path) {
        let thumb = img.resize(400, u32::MAX, image::imageops::FilterType::Triangle);
        let rgb = image::DynamicImage::ImageRgb8(thumb.to_rgb8());

        let mut bytes: Vec<u8> = Vec::new();
        if rgb
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageOutputFormat::Jpeg(75))
            .is_ok()
        {
            std::fs::write(&tmp_path, &bytes).map_err(|e| e.to_string())?;
            if let Err(e) = std::fs::rename(&tmp_path, &thumb_path) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(e.to_string());
            }
            return Ok(ThumbGenOutcome::Generated(
                thumb_path.to_string_lossy().to_string(),
            ));
        }
    }

    // Fallback: try ffmpeg single-frame extraction (handles animated WebP, AVIF, unusual GIF/PNGs)
    match generate_video_thumbnail(&path, &thumb_path, &tmp_path)? {
        VideoThumbResult::Created => Ok(ThumbGenOutcome::Generated(
            thumb_path.to_string_lossy().to_string(),
        )),
        VideoThumbResult::FfmpegMissing => Ok(ThumbGenOutcome::FfmpegMissing),
        VideoThumbResult::DecodeFailed => Ok(ThumbGenOutcome::Unsupported(
            if ext.is_empty() { "unknown".to_string() } else { ext },
        )),
    }
}

#[tauri::command]
pub async fn ensure_thumbnail(app: tauri::AppHandle, file_rel: String) -> Result<String, String> {
    let root = get_root(&app)?;
    let cache_dir = root.join(".cache").join("thumbs");
    if let Some(existing) = existing_thumb_abs(&cache_dir, &file_rel) {
        return Ok(existing);
    }

    // Throttle concurrent thumbnail generation so loading a grid never saturates CPU/RAM
    let _permit = THUMB_GEN_LIMIT.acquire().await.map_err(|e| e.to_string())?;

    if let Some(existing) = existing_thumb_abs(&cache_dir, &file_rel) {
        return Ok(existing);
    }

    tauri::async_runtime::spawn_blocking(move || match generate_thumbnail_sync(&root, &file_rel)? {
        ThumbGenOutcome::Generated(p) => Ok(p),
        ThumbGenOutcome::FfmpegMissing | ThumbGenOutcome::Unsupported(_) => Ok(String::new()),
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(super) fn insert_tags_for_item(conn: &Connection, item_id: i64, tags: &E621Tags) -> Result<(), String> {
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

pub(super) fn upsert_tag(conn: &Connection, name: &str, tag_type: &str) -> Result<i64, String> {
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

pub(super) fn upsert_source(conn: &Connection, url: &str) -> Result<i64, String> {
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
pub fn auto_clean_trash(app: tauri::AppHandle) {
    let _ = prune_expired_trash(&app);
}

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

#[derive(Serialize)]
pub struct TagSuggestion {
    pub name: String,
    pub tag_type: String,
    pub count: i64,
}

#[tauri::command]
pub async fn search_tags(app: AppHandle, prefix: String, limit: Option<u32>) -> Result<Vec<TagSuggestion>, String> {
    let limit = limit.unwrap_or(10);
    let prefix = prefix.trim().to_lowercase();
    if prefix.is_empty() {
        return Ok(vec![]);
    }

    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        let pattern = format!("{}%", escape_like_literal(&prefix));
        let mut stmt = conn.prepare(
            "SELECT t.name, t.type, COUNT(it.item_id) AS cnt \
             FROM tags t \
             LEFT JOIN item_tags it ON it.tag_id = t.tag_id \
             WHERE t.name LIKE ?1 ESCAPE '\\' \
             GROUP BY t.tag_id \
             ORDER BY cnt DESC, t.name ASC \
             LIMIT ?2"
        ).map_err(|e| e.to_string())?;

        let rows = stmt.query_map(params![pattern, limit], |row| {
            Ok(TagSuggestion {
                name: row.get(0)?,
                tag_type: row.get(1)?,
                count: row.get(2)?,
            })
        }).map_err(|e| e.to_string())?;

        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .await
    .map_err(|e| e.to_string())?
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

pub(super) fn video_url_for(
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

#[derive(Debug, Clone, Serialize)]
pub struct RuffleStatus {
    pub available: bool,
    pub command: Option<String>,
    pub platform: String,
}

fn find_ruffle_command() -> Option<String> {
    for bin in ["ruffle", "ruffle_desktop"] {
        let mut cmd = std::process::Command::new(bin);
        cmd.arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if cmd.status().map(|s| s.success()).unwrap_or(false) {
            return Some(bin.to_string());
        }
    }
    #[cfg(target_os = "linux")]
    {
        if std::process::Command::new("flatpak")
            .args(["info", "rs.ruffle.Ruffle"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return Some("flatpak:rs.ruffle.Ruffle".to_string());
        }
    }
    None
}

#[tauri::command]
pub async fn check_ruffle_status() -> RuffleStatus {
    tauri::async_runtime::spawn_blocking(|| {
        let command = find_ruffle_command();
        RuffleStatus {
            available: command.is_some(),
            command,
            platform: std::env::consts::OS.to_string(),
        }
    })
    .await
    .unwrap_or_else(|_| RuffleStatus {
        available: false,
        command: None,
        platform: std::env::consts::OS.to_string(),
    })
}

#[tauri::command]
pub async fn open_swf_with_ruffle(app: AppHandle, file_rel: String) -> Result<(), String> {
    let root = get_root(&app)?;
    let canon_root = root.canonicalize().map_err(|e| e.to_string())?;
    let target = root.join(file_rel.replace('\\', "/"));
    let canon_target = target.canonicalize().map_err(|_| "SWF file not found on disk".to_string())?;
    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return Err("Refusing to open file outside library root".into());
    }

    tauri::async_runtime::spawn_blocking(move || {
        let Some(cmd_name) = find_ruffle_command() else {
            return Err("Ruffle desktop player is not installed.".to_string());
        };
        if cmd_name == "flatpak:rs.ruffle.Ruffle" {
            std::process::Command::new("flatpak")
                .args(["run", "rs.ruffle.Ruffle"])
                .arg(&canon_target)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("Failed to launch Ruffle (Flatpak): {e}"))?;
        } else {
            std::process::Command::new(&cmd_name)
                .arg(&canon_target)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("Failed to launch Ruffle: {e}"))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn get_media_url(app: AppHandle, path: String) -> Result<Option<String>, String> {
    let root = get_root(&app)?;
    let media_server = app.state::<crate::media_server::MediaServer>();
    Ok(media_server.url_for_file(&root, std::path::Path::new(&path)))
}

