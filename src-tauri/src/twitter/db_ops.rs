//! SQLite operations for Twitter/X bookmark imports, trashed-safe dedup, and cross-source MD5 source merging.

use chrono::Utc;
use rusqlite::{params, Connection};
use std::collections::HashSet;

pub struct NewTwitterItem<'a> {
    pub source_id: &'a str,
    pub file_rel: &'a str,
    pub md5: &'a str,
    pub ext: &'a str,
    pub remote_url: &'a str,
    pub author_handle: &'a str,
    pub created_at_iso: &'a str,
    pub tweet_url: &'a str,
    pub hashtags: &'a [String],
}

/// Loads every `source_id` already present for `source = 'twitter'` (including trashed rows so
/// `UNIQUE(source, source_id)` is never violated and trashed bookmarks aren't re-downloaded).
pub fn load_known_twitter_source_ids(conn: &Connection) -> HashSet<String> {
    let mut set = HashSet::new();
    if let Ok(mut stmt) = conn.prepare("SELECT source_id FROM items WHERE source = 'twitter'") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for sid in rows.flatten() {
                set.insert(sid);
            }
        }
    }
    set
}

/// If a non-trashed item with the same exact MD5 already exists in the library (e.g. from e621/FA),
/// attaches the `x.com` tweet URL to its `sources` and returns `true` so we skip duplicating the file.
pub fn handle_twitter_md5_duplicate(
    conn: &Connection,
    md5_hex: &str,
    tweet_url: &str,
) -> Result<bool, String> {
    let existing_id: Option<i64> = conn
        .query_row(
            "SELECT item_id FROM items WHERE md5 = ?1 AND trashed_at IS NULL LIMIT 1",
            params![md5_hex],
            |r| r.get(0),
        )
        .ok();
    let Some(item_id) = existing_id else {
        return Ok(false);
    };
    if !tweet_url.is_empty() {
        conn.execute(
            "INSERT OR IGNORE INTO sources(url) VALUES(?1)",
            params![tweet_url],
        )
        .map_err(|e| e.to_string())?;
        if let Ok(sid) = conn.query_row(
            "SELECT source_row_id FROM sources WHERE url = ?1",
            params![tweet_url],
            |r| r.get::<_, i64>(0),
        ) {
            let _ = conn.execute(
                "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?1, ?2)",
                params![item_id, sid],
            );
        }
    }
    Ok(true)
}

/// Inserts a Twitter/X bookmark attachment with default rating `'q'` (never leaks into Safe Mode),
/// ISO-8601 `created_at`, artist tag, hashtags, and `x.com` source URL.
pub fn insert_twitter_item_tx(conn: &mut Connection, item: &NewTwitterItem<'_>) -> Result<i64, String> {
    let added_at = Utc::now().to_rfc3339();
    let tx = conn.transaction().map_err(|e| e.to_string())?;

    tx.execute(
        r#"
        INSERT INTO items(
            source, source_id, md5, remote_url, file_rel, ext, rating,
            fav_count, score_total, created_at, added_at, primary_artist
        )
        VALUES('twitter', ?1, ?2, ?3, ?4, ?5, 'q', 0, 0, ?6, ?7, ?8)
        "#,
        params![
            item.source_id,
            item.md5,
            item.remote_url,
            item.file_rel,
            item.ext,
            item.created_at_iso,
            added_at,
            item.author_handle,
        ],
    )
    .map_err(|e| e.to_string())?;

    let item_id = tx.last_insert_rowid();

    if !item.author_handle.is_empty() && item.author_handle != "unknown" {
        tx.execute(
            "INSERT OR IGNORE INTO tags(name, type) VALUES(?1, 'artist')",
            params![item.author_handle],
        )
        .map_err(|e| e.to_string())?;
        let tag_id: i64 = tx
            .query_row(
                "SELECT tag_id FROM tags WHERE name = ?1",
                params![item.author_handle],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR IGNORE INTO item_tags(item_id, tag_id) VALUES(?1, ?2)",
            params![item_id, tag_id],
        )
        .map_err(|e| e.to_string())?;
    }

    for tag in item.hashtags {
        let clean = tag.trim().to_lowercase();
        if clean.is_empty() {
            continue;
        }
        tx.execute(
            "INSERT OR IGNORE INTO tags(name, type) VALUES(?1, 'general')",
            params![clean],
        )
        .map_err(|e| e.to_string())?;
        let tag_id: i64 = tx
            .query_row(
                "SELECT tag_id FROM tags WHERE name = ?1",
                params![clean],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR IGNORE INTO item_tags(item_id, tag_id) VALUES(?1, ?2)",
            params![item_id, tag_id],
        )
        .map_err(|e| e.to_string())?;
    }

    if !item.tweet_url.is_empty() {
        tx.execute(
            "INSERT OR IGNORE INTO sources(url) VALUES(?1)",
            params![item.tweet_url],
        )
        .map_err(|e| e.to_string())?;
        let src_id: i64 = tx
            .query_row(
                "SELECT source_row_id FROM sources WHERE url = ?1",
                params![item.tweet_url],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?1, ?2)",
            params![item_id, src_id],
        )
        .map_err(|e| e.to_string())?;
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(item_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn inserts_twitter_item_with_q_rating_and_detects_md5_and_trashed_dups() {
        let mut conn = Connection::open_in_memory().unwrap();
        db::init_schema(&conn).unwrap();

        let id = insert_twitter_item_tx(
            &mut conn,
            &NewTwitterItem {
                source_id: "1900001_1",
                file_rel: "media/artist_x_1900001_1.png",
                md5: "deadbeef1234",
                ext: "png",
                remote_url: "https://pbs.twimg.com/media/X.png?name=orig",
                author_handle: "coolartist",
                created_at_iso: "2026-12-25T18:00:00+00:00",
                tweet_url: "https://x.com/coolartist/status/1900001",
                hashtags: &["furryart".to_string()],
            },
        )
        .unwrap();

        let rating: String = conn
            .query_row("SELECT rating FROM items WHERE item_id = ?1", params![id], |r| r.get(0))
            .unwrap();
        assert_eq!(rating, "q");

        // Trash the row and confirm load_known_twitter_source_ids still tracks it
        conn.execute(
            "UPDATE items SET trashed_at = '2026-12-26T00:00:00Z' WHERE item_id = ?1",
            params![id],
        )
        .unwrap();
        let known = load_known_twitter_source_ids(&conn);
        assert!(known.contains("1900001_1"));

        // Insert an e621 item with same MD5 and verify cross-source MD5 dedup attaches x.com source
        conn.execute(
            "INSERT INTO items(item_id, source, source_id, md5, file_rel, ext, rating, added_at) VALUES (50, 'e621', '555', 'cafebabe', 'media/e6.png', 'png', 's', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        assert!(handle_twitter_md5_duplicate(
            &conn,
            "cafebabe",
            "https://x.com/other/status/1900002"
        )
        .unwrap());
        let src_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM item_sources isrc JOIN sources s ON s.source_row_id = isrc.source_row_id WHERE isrc.item_id = 50 AND s.url = 'https://x.com/other/status/1900002'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(src_count, 1);
    }
}
