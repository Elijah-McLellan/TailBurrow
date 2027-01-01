//! Local collections (albums/playlists) and saved local search presets with Safe Mode SQL enforcement.

use crate::commands::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CollectionDto {
    pub collection_id: i64,
    pub name: String,
    pub slug: String,
    pub item_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedSearchDto {
    pub search_id: i64,
    pub name: String,
    pub query: String,
    pub created_at: String,
}

pub(crate) fn slugify_collection_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Collection name cannot be empty.".into());
    }
    let mut slug = String::with_capacity(trimmed.len());
    let mut prev_sep = false;
    for ch in trimmed.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                slug.push(lc);
            }
            prev_sep = false;
        } else if !prev_sep && !slug.is_empty() {
            slug.push('_');
            prev_sep = true;
        }
    }
    let slug = slug.trim_matches('_').to_string();
    if slug.is_empty() {
        return Err("Collection name must contain at least one letter or number.".into());
    }
    Ok(slug)
}

pub(crate) fn saved_search_is_nsfw(query: &str) -> bool {
    for raw in query.split_whitespace() {
        let lower = raw.to_lowercase();
        let stripped = lower.trim_start_matches('~');
        if matches!(
            stripped,
            "rating:e"
                | "rating:q"
                | "rating:explicit"
                | "rating:questionable"
                | "-rating:s"
                | "-rating:safe"
        ) {
            return true;
        }
    }
    false
}

pub(crate) fn list_collections_db(conn: &Connection, safe_only: bool) -> Result<Vec<CollectionDto>, String> {
    let sql = if safe_only {
        r#"
        SELECT c.collection_id, c.name, c.slug, COUNT(i.item_id) AS cnt, c.created_at
        FROM collections c
        JOIN collection_items ci ON ci.collection_id = c.collection_id
        JOIN items i ON i.item_id = ci.item_id AND i.trashed_at IS NULL AND i.rating = 's'
        GROUP BY c.collection_id
        HAVING cnt > 0
        ORDER BY LOWER(c.name) ASC
        "#
    } else {
        r#"
        SELECT c.collection_id, c.name, c.slug, COUNT(i.item_id) AS cnt, c.created_at
        FROM collections c
        LEFT JOIN collection_items ci ON ci.collection_id = c.collection_id
        LEFT JOIN items i ON i.item_id = ci.item_id AND i.trashed_at IS NULL
        GROUP BY c.collection_id
        ORDER BY LOWER(c.name) ASC
        "#
    };

    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(CollectionDto {
                collection_id: r.get(0)?,
                name: r.get(1)?,
                slug: r.get(2)?,
                item_count: r.get(3)?,
                created_at: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub(crate) fn list_saved_searches_db(conn: &Connection, safe_only: bool) -> Result<Vec<SavedSearchDto>, String> {
    let mut stmt = conn
        .prepare("SELECT search_id, name, query, created_at FROM saved_searches ORDER BY LOWER(name) ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SavedSearchDto {
                search_id: r.get(0)?,
                name: r.get(1)?,
                query: r.get(2)?,
                created_at: r.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for row in rows {
        let entry = row.map_err(|e| e.to_string())?;
        if safe_only && saved_search_is_nsfw(&entry.query) {
            continue;
        }
        out.push(entry);
    }
    Ok(out)
}

#[tauri::command]
pub async fn list_collections(
    app: AppHandle,
    safe_mode: Option<bool>,
) -> Result<Vec<CollectionDto>, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        list_collections_db(&conn, safe_only)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn create_collection(app: AppHandle, name: String) -> Result<CollectionDto, String> {
    let clean_name = name.trim().to_string();
    let slug = slugify_collection_name(&clean_name)?;
    let now = Utc::now().to_rfc3339();
    with_db(&app, |conn| {
        conn.execute(
            "INSERT INTO collections (name, slug, created_at) VALUES (?1, ?2, ?3)",
            params![&clean_name, &slug, &now],
        )
        .map_err(|e| {
            let msg = e.to_string();
            if msg.contains("UNIQUE") {
                format!("A collection named '{}' already exists.", clean_name)
            } else {
                msg
            }
        })?;
        let collection_id = conn.last_insert_rowid();
        Ok(CollectionDto {
            collection_id,
            name: clean_name,
            slug,
            item_count: 0,
            created_at: now,
        })
    })
}

#[tauri::command]
pub fn rename_collection(
    app: AppHandle,
    collection_id: i64,
    name: String,
) -> Result<CollectionDto, String> {
    let clean_name = name.trim().to_string();
    let slug = slugify_collection_name(&clean_name)?;
    with_db(&app, |conn| {
        let changed = conn
            .execute(
                "UPDATE collections SET name = ?1, slug = ?2 WHERE collection_id = ?3",
                params![&clean_name, &slug, collection_id],
            )
            .map_err(|e| {
                let msg = e.to_string();
                if msg.contains("UNIQUE") {
                    format!("A collection named '{}' already exists.", clean_name)
                } else {
                    msg
                }
            })?;
        if changed == 0 {
            return Err("Collection not found.".into());
        }
        let (created_at, item_count): (String, i64) = conn
            .query_row(
                "SELECT c.created_at, (SELECT COUNT(*) FROM collection_items ci JOIN items i ON i.item_id = ci.item_id WHERE ci.collection_id = c.collection_id AND i.trashed_at IS NULL) FROM collections c WHERE c.collection_id = ?1",
                params![collection_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| e.to_string())?;
        Ok(CollectionDto {
            collection_id,
            name: clean_name,
            slug,
            item_count,
            created_at,
        })
    })
}

#[tauri::command]
pub fn delete_collection(app: AppHandle, collection_id: i64) -> Result<(), String> {
    with_db(&app, |conn| {
        conn.execute("DELETE FROM collections WHERE collection_id = ?1", params![collection_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[tauri::command]
pub fn add_items_to_collection(
    app: AppHandle,
    collection_id: i64,
    item_ids: Vec<i64>,
) -> Result<u32, String> {
    if item_ids.is_empty() {
        return Ok(0);
    }
    let now = Utc::now().to_rfc3339();
    let root = get_root(&app)?;
    let mut conn = db::open(&library::db_path(&root))?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut added = 0u32;
    for id in item_ids {
        let changed = tx
            .execute(
                "INSERT OR IGNORE INTO collection_items (collection_id, item_id, added_at) VALUES (?1, ?2, ?3)",
                params![collection_id, id, &now],
            )
            .map_err(|e| e.to_string())?;
        if changed > 0 {
            added += 1;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(added)
}

#[tauri::command]
pub fn remove_items_from_collection(
    app: AppHandle,
    collection_id: i64,
    item_ids: Vec<i64>,
) -> Result<u32, String> {
    if item_ids.is_empty() {
        return Ok(0);
    }
    let root = get_root(&app)?;
    let mut conn = db::open(&library::db_path(&root))?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut removed = 0u32;
    for id in item_ids {
        let changed = tx
            .execute(
                "DELETE FROM collection_items WHERE collection_id = ?1 AND item_id = ?2",
                params![collection_id, id],
            )
            .map_err(|e| e.to_string())?;
        if changed > 0 {
            removed += 1;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(removed)
}

#[tauri::command]
pub async fn get_item_collections(
    app: AppHandle,
    item_id: i64,
    safe_mode: Option<bool>,
) -> Result<Vec<i64>, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        let sql = if safe_only {
            "SELECT ci.collection_id FROM collection_items ci JOIN items i ON i.item_id = ci.item_id WHERE ci.item_id = ?1 AND i.rating = 's'"
        } else {
            "SELECT collection_id FROM collection_items WHERE item_id = ?1"
        };
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let ids: Vec<i64> = stmt
            .query_map(params![item_id], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        Ok(ids)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_saved_searches(
    app: AppHandle,
    safe_mode: Option<bool>,
) -> Result<Vec<SavedSearchDto>, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        list_saved_searches_db(&conn, safe_only)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn create_saved_search(
    app: AppHandle,
    name: String,
    query: String,
) -> Result<SavedSearchDto, String> {
    let clean_name = name.trim().to_string();
    let clean_query = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if clean_name.is_empty() {
        return Err("Saved search name cannot be empty.".into());
    }
    if clean_query.is_empty() {
        return Err("Saved search query cannot be empty.".into());
    }
    let now = Utc::now().to_rfc3339();
    with_db(&app, |conn| {
        conn.execute(
            "INSERT INTO saved_searches (name, query, created_at) VALUES (?1, ?2, ?3)",
            params![&clean_name, &clean_query, &now],
        )
        .map_err(|e| e.to_string())?;
        let search_id = conn.last_insert_rowid();
        Ok(SavedSearchDto {
            search_id,
            name: clean_name,
            query: clean_query,
            created_at: now,
        })
    })
}

#[tauri::command]
pub fn delete_saved_search(app: AppHandle, search_id: i64) -> Result<(), String> {
    with_db(&app, |conn| {
        conn.execute("DELETE FROM saved_searches WHERE search_id = ?1", params![search_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub(crate) fn get_artist_local_counts_db(
    conn: &Connection,
    artists: &[String],
    safe_only: bool,
) -> Result<HashMap<String, i64>, String> {
    let cleaned: Vec<String> = artists
        .iter()
        .map(|a| a.trim().to_lowercase().replace(' ', "_"))
        .filter(|a| !a.is_empty())
        .collect();
    if cleaned.is_empty() {
        return Ok(HashMap::new());
    }

    let safe_and = if safe_only { " AND i.rating = 's'" } else { "" };
    let mut out = HashMap::new();

    // Chunk to stay comfortably below SQLite's bind-parameter limit
    for chunk in cleaned.chunks(400) {
        let placeholders = (1..=chunk.len())
            .map(|i| format!("?{}", i))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT t.name, COUNT(DISTINCT i.item_id)
             FROM tags t
             JOIN item_tags it ON it.tag_id = t.tag_id
             JOIN items i ON i.item_id = it.item_id
             WHERE t.type = 'artist' AND i.trashed_at IS NULL{} AND t.name IN ({})
             GROUP BY t.name",
            safe_and, placeholders
        );
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let refs: Vec<&dyn rusqlite::ToSql> = chunk.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        let rows = stmt
            .query_map(rusqlite::params_from_iter(refs), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (name, count) = row.map_err(|e| e.to_string())?;
            out.insert(name, count);
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn get_artist_local_counts(
    app: AppHandle,
    artists: Vec<String>,
    safe_mode: Option<bool>,
) -> Result<HashMap<String, i64>, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        get_artist_local_counts_db(&conn, &artists, safe_only)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::library_ops::search::build_list_items_where_clauses;

    #[test]
    fn collections_safe_mode_hides_nsfw_only_collections_and_filters_search() {
        let conn = Connection::open_in_memory().unwrap();
        db::init_schema(&conn).unwrap();

        conn.execute(
            "INSERT INTO items(item_id, source, source_id, file_rel, ext, rating, added_at) VALUES (1, 'e621', '101', 'media/1.png', 'png', 's', '2026-01-01T00:00:00Z'), (2, 'e621', '102', 'media/2.png', 'png', 'e', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO collections(collection_id, name, slug, created_at) VALUES (1, 'Wallpapers', 'wallpapers', '2026-01-01T00:00:00Z'), (2, 'Spicy Only', 'spicy_only', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO collection_items(collection_id, item_id, added_at) VALUES (1, 1, '2026-01-01T00:00:00Z'), (1, 2, '2026-01-01T00:00:00Z'), (2, 2, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        let all = list_collections_db(&conn, false).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all.iter().find(|c| c.slug == "wallpapers").unwrap().item_count, 2);

        let safe = list_collections_db(&conn, true).unwrap();
        assert_eq!(safe.len(), 1);
        assert_eq!(safe[0].slug, "wallpapers");
        assert_eq!(safe[0].item_count, 1);

        // Verify collection:<slug> and -collection:<slug> search SQL
        let (clauses, bind) = build_list_items_where_clauses("all", "all", "collection:wallpapers", true);
        let sql = format!("SELECT i.item_id FROM items i WHERE i.trashed_at IS NULL AND {}", clauses.join(" AND "));
        let params_refs: Vec<&dyn rusqlite::ToSql> = bind.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        let ids: Vec<i64> = conn
            .prepare(&sql)
            .unwrap()
            .query_map(rusqlite::params_from_iter(params_refs), |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(ids, vec![1]);
    }

    #[test]
    fn saved_searches_filter_nsfw_tokens_in_safe_mode() {
        let conn = Connection::open_in_memory().unwrap();
        db::init_schema(&conn).unwrap();

        conn.execute(
            "INSERT INTO saved_searches(name, query, created_at) VALUES ('Cute Foxes', 'fox cute score:>50', '2026-01-01T00:00:00Z'), ('Spicy', 'fox rating:e', '2026-01-01T00:00:00Z'), ('Non-Safe', '-rating:s dragon', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        assert_eq!(list_saved_searches_db(&conn, false).unwrap().len(), 3);
        let safe = list_saved_searches_db(&conn, true).unwrap();
        assert_eq!(safe.len(), 1);
        assert_eq!(safe[0].name, "Cute Foxes");
    }

    #[test]
    fn slugifies_collection_names() {
        assert_eq!(slugify_collection_name("  Best Of 2026! ").unwrap(), "best_of_2026");
        assert!(slugify_collection_name("   ").is_err());
        assert!(slugify_collection_name("!!!").is_err());
    }

    #[test]
    fn artist_local_counts_respects_safe_mode_and_trash() {
        let conn = Connection::open_in_memory().unwrap();
        db::init_schema(&conn).unwrap();

        conn.execute(
            "INSERT INTO items(item_id, source, source_id, file_rel, ext, rating, added_at, trashed_at) VALUES
             (1, 'e621', '1', 'media/1.png', 'png', 's', '2026-01-01T00:00:00Z', NULL),
             (2, 'e621', '2', 'media/2.png', 'png', 'e', '2026-01-01T00:00:00Z', NULL),
             (3, 'e621', '3', 'media/3.png', 'png', 's', '2026-01-01T00:00:00Z', '2026-01-02T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO tags(tag_id, name, type) VALUES (1, 'alpha_artist', 'artist'), (2, 'beta_artist', 'artist')", []).unwrap();
        conn.execute("INSERT INTO item_tags(item_id, tag_id) VALUES (1, 1), (2, 1), (3, 1), (2, 2)", []).unwrap();

        let query = vec!["alpha_artist".into(), "beta_artist".into(), "missing_artist".into()];
        let all = get_artist_local_counts_db(&conn, &query, false).unwrap();
        assert_eq!(all.get("alpha_artist"), Some(&2));
        assert_eq!(all.get("beta_artist"), Some(&1));
        assert_eq!(all.get("missing_artist"), None);

        let safe = get_artist_local_counts_db(&conn, &query, true).unwrap();
        assert_eq!(safe.get("alpha_artist"), Some(&1));
        assert_eq!(safe.get("beta_artist"), None);
    }
}
