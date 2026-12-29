//! SQLite deduplication, cross-source MD5 linking, and transactional insertion for FurAffinity items.

use super::parser::{extract_fa_submission_id_from_url, mime_for_ext, normalize_fa_tag};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;

/// Preloads all FurAffinity submission IDs already represented in the library — both direct
/// `furaffinity` items (active or trashed) and any item (e.g. e621) whose `sources` contain a
/// FurAffinity `/view/<id>` or `/full/<id>` URL.
pub(crate) fn load_known_fa_ids(conn: &Connection) -> Result<HashSet<String>, String> {
    let mut known = HashSet::new();

    {
        let mut stmt = conn
            .prepare("SELECT source_id FROM items WHERE source = 'furaffinity'")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        for sid in rows.flatten() {
            let trimmed = sid.trim();
            if !trimmed.is_empty() {
                known.insert(trimmed.to_string());
            }
        }
    }

    {
        let mut stmt = conn
            .prepare(
                "SELECT DISTINCT s.url
                 FROM sources s
                 JOIN item_sources isrc ON isrc.source_row_id = s.source_row_id
                 JOIN items i ON i.item_id = isrc.item_id
                 WHERE s.url LIKE '%furaffinity.net/view/%'
                    OR s.url LIKE '%furaffinity.net/full/%'",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        for url in rows.flatten() {
            if let Some(sid) = extract_fa_submission_id_from_url(&url) {
                known.insert(sid);
            }
        }
    }

    Ok(known)
}

/// Checks if a FurAffinity submission already exists in `items` (active OR trashed).
#[allow(dead_code)]
pub(crate) fn check_fa_source_exists(conn: &Connection, sid: &str) -> Result<bool, String> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT item_id FROM items WHERE source = 'furaffinity' AND source_id = ? LIMIT 1",
            params![sid],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(exists.is_some())
}

/// Checks if an MD5 already exists in `items`. If active, attaches the FA source URL and returns `Ok(true)`.
pub(crate) fn handle_md5_duplicate(
    conn: &Connection,
    md5_hex: &str,
    fa_view_url: &str,
) -> Result<bool, String> {
    let existing: Option<(i64, Option<String>)> = conn
        .query_row(
            "SELECT item_id, trashed_at FROM items WHERE md5 = ? LIMIT 1",
            params![md5_hex],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    let Some((item_id, trashed_at)) = existing else {
        return Ok(false);
    };

    // If the existing item is active (e.g. synced from e621), attach the FA source link to it
    if trashed_at.is_none() {
        let _ = conn.execute(
            "INSERT OR IGNORE INTO sources (url) VALUES (?)",
            params![fa_view_url],
        );
        if let Ok(src_row_id) = conn.query_row(
            "SELECT source_row_id FROM sources WHERE url = ?",
            params![fa_view_url],
            |r| r.get::<_, i64>(0),
        ) {
            let _ = conn.execute(
                "INSERT OR IGNORE INTO item_sources (item_id, source_row_id) VALUES (?, ?)",
                params![item_id, src_row_id],
            );
        }
    }

    Ok(true)
}

pub(crate) struct NewFaItem<'a> {
    pub sid: &'a str,
    pub md5: &'a str,
    pub remote_url: &'a str,
    pub file_rel: &'a str,
    pub ext: &'a str,
    pub size_bytes: i64,
    pub rating: &'a str,
    pub created_at: &'a str,
    pub artist: &'a str,
    pub tags: &'a [String],
    pub view_url: &'a str,
}

/// One-time idempotent migration that converts legacy human-readable FA `created_at` strings
/// (e.g. `"Dec 25, 2026 10:00 PM"`) into ISO-8601 timestamps so sorting and Stats work accurately.
pub(crate) fn normalize_legacy_fa_dates(conn: &Connection) {
    let rows: Vec<(i64, String, String)> = {
        let Ok(mut stmt) = conn.prepare(
            "SELECT item_id, created_at, added_at FROM items \
             WHERE source = 'furaffinity' AND created_at IS NOT NULL \
               AND created_at NOT GLOB '[0-9][0-9][0-9][0-9]-*'",
        ) else {
            return;
        };
        let collected: Vec<(i64, String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .collect();
        collected
    };

    for (item_id, raw_created, added_at) in rows {
        let iso = super::parser::parse_fa_date_to_iso(&raw_created).unwrap_or(added_at);
        let _ = conn.execute(
            "UPDATE items SET created_at = ?1 WHERE item_id = ?2",
            params![iso, item_id],
        );
    }
}

/// Inserts a FurAffinity submission, its tags, artist tag, and source URL atomically in one transaction.
pub(crate) fn insert_fa_item_tx(conn: &mut Connection, item: &NewFaItem<'_>) -> Result<i64, String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let now = chrono::Utc::now().to_rfc3339();
    let mime = mime_for_ext(item.ext);
    let parsed_created = super::parser::parse_fa_date_to_iso(item.created_at);
    let created = parsed_created.as_deref().unwrap_or(now.as_str());

    tx.execute(
        "INSERT INTO items (source, source_id, md5, remote_url, file_rel, ext, mime, size_bytes, rating, fav_count, score_total, created_at, added_at, primary_artist)
         VALUES ('furaffinity', ?, ?, ?, ?, ?, ?, ?, ?, 0, 0, ?, ?, ?)",
        params![
            item.sid,
            item.md5,
            item.remote_url,
            item.file_rel,
            item.ext,
            mime,
            item.size_bytes,
            item.rating,
            created,
            now,
            item.artist,
        ],
    )
    .map_err(|e| e.to_string())?;

    let item_id = tx.last_insert_rowid();

    // Artist tag
    if let Some(artist_tag) = normalize_fa_tag(item.artist) {
        if artist_tag != "unknown" {
            tx.execute(
                "INSERT OR IGNORE INTO tags (name, type) VALUES (?, 'artist')",
                params![artist_tag],
            )
            .map_err(|e| e.to_string())?;
            let tag_id: i64 = tx
                .query_row(
                    "SELECT tag_id FROM tags WHERE name = ?",
                    params![artist_tag],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?, ?)",
                params![item_id, tag_id],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    // Submission tags
    for raw_tag in item.tags {
        if let Some(tag_name) = normalize_fa_tag(raw_tag) {
            tx.execute(
                "INSERT OR IGNORE INTO tags (name, type) VALUES (?, 'general')",
                params![tag_name],
            )
            .map_err(|e| e.to_string())?;
            let tag_id: i64 = tx
                .query_row(
                    "SELECT tag_id FROM tags WHERE name = ?",
                    params![tag_name],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?, ?)",
                params![item_id, tag_id],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    // Source link
    tx.execute(
        "INSERT OR IGNORE INTO sources (url) VALUES (?)",
        params![item.view_url],
    )
    .map_err(|e| e.to_string())?;
    let src_row_id: i64 = tx
        .query_row(
            "SELECT source_row_id FROM sources WHERE url = ?",
            params![item.view_url],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT OR IGNORE INTO item_sources (item_id, source_row_id) VALUES (?, ?)",
        params![item_id, src_row_id],
    )
    .map_err(|e| e.to_string())?;

    tx.commit().map_err(|e| e.to_string())?;
    Ok(item_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn open_test_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::init_schema(&conn).unwrap();
        conn
    }

    #[test]
    fn inserts_fa_item_tags_and_source_and_detects_trashed_duplicates() {
        let mut conn = open_test_db();
        let tags = vec!["Fox".to_string(), "Digital Art".to_string(), "fox".to_string()];
        let item = NewFaItem {
            sid: "65855682",
            md5: "deadbeef0123456789abcdef01234567",
            remote_url: "https://d.furaffinity.net/art/coolartist/65855682.png",
            file_rel: "media/fa_65855682_coolartist.png",
            ext: "png",
            size_bytes: 12345,
            rating: "q",
            created_at: "Dec 25, 2026 10:00 PM",
            artist: "CoolArtist",
            tags: &tags,
            view_url: "https://www.furaffinity.net/view/65855682/",
        };

        let item_id = insert_fa_item_tx(&mut conn, &item).unwrap();
        assert!(check_fa_source_exists(&conn, "65855682").unwrap());
        assert!(!check_fa_source_exists(&conn, "999999").unwrap());

        // Verify normalized tags + artist tag were inserted without duplicate errors
        let tag_names: Vec<(String, String)> = {
            let mut stmt = conn
                .prepare("SELECT t.name, t.type FROM tags t JOIN item_tags it ON it.tag_id = t.tag_id WHERE it.item_id = ? ORDER BY t.name")
                .unwrap();
            stmt.query_map(params![item_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(
            tag_names,
            vec![
                ("coolartist".to_string(), "artist".to_string()),
                ("digital_art".to_string(), "general".to_string()),
                ("fox".to_string(), "general".to_string()),
            ]
        );

        // Soft-delete (trash) item and verify check_fa_source_exists STILL prevents UNIQUE re-insert
        conn.execute(
            "UPDATE items SET trashed_at = '2026-12-25T00:00:00Z' WHERE item_id = ?",
            params![item_id],
        )
        .unwrap();
        assert!(check_fa_source_exists(&conn, "65855682").unwrap());
    }

    #[test]
    fn md5_dedup_attaches_fa_source_url_to_existing_e621_item() {
        let conn = open_test_db();
        conn.execute(
            "INSERT INTO items (source, source_id, md5, file_rel, ext, rating, added_at)
             VALUES ('e621', '12345', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'media/e621_12345.png', 'png', 's', '2026-12-25T00:00:00Z')",
            [],
        )
        .unwrap();
        let e6_id = conn.last_insert_rowid();

        let fa_url = "https://www.furaffinity.net/view/55555/";
        assert!(handle_md5_duplicate(&conn, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", fa_url).unwrap());
        assert!(!handle_md5_duplicate(&conn, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", fa_url).unwrap());

        let linked_url: String = conn
            .query_row(
                "SELECT s.url FROM sources s JOIN item_sources isrc ON isrc.source_row_id = s.source_row_id WHERE isrc.item_id = ?",
                params![e6_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(linked_url, fa_url);
    }

    #[test]
    fn load_known_fa_ids_includes_fa_items_trashed_items_and_e621_fa_sources() {
        let conn = open_test_db();
        // Direct active FA item
        conn.execute(
            "INSERT INTO items (source, source_id, file_rel, ext, rating, added_at)
             VALUES ('furaffinity', '11111', 'media/fa_11111.png', 'png', 's', '2026-12-25T00:00:00Z')",
            [],
        )
        .unwrap();
        // Direct trashed FA item
        conn.execute(
            "INSERT INTO items (source, source_id, file_rel, ext, rating, added_at, trashed_at)
             VALUES ('furaffinity', '22222', 'media/fa_22222.png', 'png', 's', '2026-12-25T00:00:00Z', '2026-12-25T01:00:00Z')",
            [],
        )
        .unwrap();
        // e621 item with FA source URLs (/view/ and /full/)
        conn.execute(
            "INSERT INTO items (source, source_id, file_rel, ext, rating, added_at)
             VALUES ('e621', '99999', 'media/e621_99999.png', 'png', 's', '2026-12-25T00:00:00Z')",
            [],
        )
        .unwrap();
        let e6_id = conn.last_insert_rowid();
        for url in [
            "https://www.furaffinity.net/view/33333/",
            "http://furaffinity.net/full/44444",
            "https://twitter.com/example/status/55555",
        ] {
            conn.execute("INSERT INTO sources (url) VALUES (?)", params![url])
                .unwrap();
            let sid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO item_sources (item_id, source_row_id) VALUES (?, ?)",
                params![e6_id, sid],
            )
            .unwrap();
        }

        let known = load_known_fa_ids(&conn).unwrap();
        assert!(known.contains("11111"));
        assert!(known.contains("22222"));
        assert!(known.contains("33333"));
        assert!(known.contains("44444"));
        assert!(!known.contains("55555"));
        assert!(!known.contains("99999"));
    }
}
