//! Persistent SQLite comic reading progress and page bookmarks.

use crate::commands::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ComicProgressDto {
    pub last_page: i64,
    pub total_pages: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bookmarked_page: Option<i64>,
    pub updated_at: i64,
}

pub(crate) fn load_comic_progress_db(conn: &Connection) -> Result<HashMap<i64, ComicProgressDto>, String> {
    let mut stmt = conn
        .prepare("SELECT pool_id, last_page, total_pages, bookmarked_page, updated_at FROM comic_progress")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                ComicProgressDto {
                    last_page: row.get(1)?,
                    total_pages: row.get(2)?,
                    bookmarked_page: row.get(3)?,
                    updated_at: row.get(4)?,
                },
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut out = HashMap::new();
    for entry in rows {
        let (pid, dto) = entry.map_err(|e| e.to_string())?;
        out.insert(pid, dto);
    }
    Ok(out)
}

pub(crate) fn save_comic_progress_db(
    conn: &Connection,
    pool_id: i64,
    entry: &ComicProgressDto,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO comic_progress (pool_id, last_page, total_pages, bookmarked_page, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(pool_id) DO UPDATE SET
           last_page = excluded.last_page,
           total_pages = excluded.total_pages,
           bookmarked_page = excluded.bookmarked_page,
           updated_at = excluded.updated_at",
        params![
            pool_id,
            entry.last_page,
            entry.total_pages,
            entry.bookmarked_page,
            entry.updated_at,
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn load_comic_progress(app: AppHandle) -> Result<HashMap<i64, ComicProgressDto>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        load_comic_progress_db(&conn)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn save_comic_progress_entry(
    app: AppHandle,
    pool_id: i64,
    last_page: i64,
    total_pages: i64,
    bookmarked_page: Option<i64>,
    updated_at: i64,
) -> Result<(), String> {
    let entry = ComicProgressDto {
        last_page,
        total_pages,
        bookmarked_page,
        updated_at,
    };
    with_db(&app, |conn| save_comic_progress_db(conn, pool_id, &entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comic_progress_bookmarks_persist_and_update_in_sqlite() {
        let conn = Connection::open_in_memory().unwrap();
        db::init_schema(&conn).unwrap();

        let entry = ComicProgressDto {
            last_page: 5,
            total_pages: 42,
            bookmarked_page: Some(5),
            updated_at: 1_700_000_000_000,
        };
        save_comic_progress_db(&conn, 12345, &entry).unwrap();

        let loaded = load_comic_progress_db(&conn).unwrap();
        assert_eq!(loaded.get(&12345), Some(&entry));

        // Clear bookmark while preserving reading progress
        let cleared = ComicProgressDto {
            last_page: 9,
            total_pages: 42,
            bookmarked_page: None,
            updated_at: 1_700_000_005_000,
        };
        save_comic_progress_db(&conn, 12345, &cleared).unwrap();
        let reloaded = load_comic_progress_db(&conn).unwrap();
        assert_eq!(reloaded.get(&12345), Some(&cleared));
    }
}

