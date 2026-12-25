use crate::{config, db, library};
use sha2::{Sha256, Digest};
use chrono::Utc;
use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_fs::FsExt;
use std::io::{Read, Write};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use crate::fa::{FAState, FASyncStatus};

mod diagnostics;
mod export;
mod library_ops;
mod maintenance;
mod pools;
mod relations;
mod security;
mod shutdown;
mod stats;
mod sync;
mod updater;

pub use diagnostics::*;
pub use export::*;
pub use library_ops::*;
pub use maintenance::*;
pub use pools::*;
pub use relations::*;
pub use security::*;
pub use shutdown::*;
pub use stats::*;
pub use sync::*;
pub use updater::*;

fn open_reader_for_app(app: &tauri::AppHandle) -> Result<(PathBuf, Connection), String> {
    let root = get_root(app)?;
    let db_path = library::db_path(&root);
    if !db_path.exists() {
        return Err("Database not loaded".to_string());
    }
    let conn = db::open_reader(&db_path)?;
    Ok((root, conn))
}

fn sleep_interruptible(duration: std::time::Duration, cancel: &AtomicBool) -> bool {
    let start = std::time::Instant::now();
    let step = std::time::Duration::from_millis(50);
    while start.elapsed() < duration {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        let remaining = duration.saturating_sub(start.elapsed());
        std::thread::sleep(remaining.min(step));
    }
    cancel.load(Ordering::Relaxed)
}


pub fn get_root(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
  let cfg = config::load_config(app)?;
  let root = cfg.library_root.ok_or("Library root not set yet")?;
  Ok(PathBuf::from(root))
}

fn with_db<F, T>(app: &tauri::AppHandle, f: F) -> Result<T, String>
where
    F: FnOnce(&Connection) -> Result<T, String>,
{
    let pool = app.state::<db::DbPool>();
    let guard = pool.get()?;
    let conn = guard.as_ref().unwrap(); // safe because get() checks for None
    f(conn)
}

fn sanitize_slug(s: &str) -> String {
  let mut out = s.trim().to_lowercase().replace(' ', "_");
  for ch in ['<', '>', ';', ':', '"', '/', '\\', '|', '?', '*'] {
    out = out.replace(ch, "");
  }
  if out.is_empty() {
    out = "unknown_artist".into();
  }
  out
}

fn pick_primary_artist(artists: &[String]) -> String {
  let deny = ["sound_warning", "conditional_dnp"];
  artists
    .iter()
    .find(|a| !deny.contains(&a.as_str()))
    .cloned()
    .unwrap_or_else(|| "unknown_artist".into())
}

#[derive(Serialize)]
pub struct Status {
  pub ok: bool,
  pub message: String,
}


#[derive(Serialize)]
pub struct ItemDto {
  pub item_id: i64,
  pub source: String,
  pub source_id: String,
  pub remote_url: Option<String>,
  pub file_rel: String,
  pub file_abs: String,
  pub thumb_abs: Option<String>,
  pub media_url: Option<String>,
  pub ext: Option<String>,
  pub sources: Vec<String>,
  pub rating: Option<String>,
  pub fav_count: Option<i64>,
  pub score_total: Option<i64>,
  pub timestamp: Option<String>,
  pub added_at: String,
  pub tags_general: Vec<String>,
  pub tags_artist: Vec<String>,
  pub tags_copyright: Vec<String>,
  pub tags_character: Vec<String>,
  pub tags_species: Vec<String>,
  pub tags_meta: Vec<String>,
  pub tags_lore: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ZipExportProgress {
  pub current: u32,
  pub total: u32,
  pub filename: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn seed_test_db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::init_schema(&conn).unwrap();

        let samples = [
            (1, "e621", "101", "media/1.png", "png", "s", "fox"),
            (2, "e621", "102", "media/2.png", "png", "q", "fox"),
            (3, "e621", "103", "media/3.mp4", "mp4", "e", "fox"),
            (4, "furaffinity", "104", "media/4.jpg", "jpg", "s", "wolf"),
            (5, "local", "105", "media/5.webm", "webm", "e", "wolf"),
        ];

        for (id, src, sid, rel, ext, rating, tag) in samples {
            conn.execute(
                "INSERT INTO items (item_id, source, source_id, file_rel, ext, rating, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '2026-01-01T00:00:00Z')",
                rusqlite::params![id, src, sid, rel, ext, rating],
            )
            .unwrap();
            conn.execute(
                "INSERT OR IGNORE INTO tags (name, type) VALUES (?1, 'species')",
                rusqlite::params![tag],
            )
            .unwrap();
            let tag_id: i64 = conn
                .query_row("SELECT tag_id FROM tags WHERE name = ?1", [tag], |r| r.get(0))
                .unwrap();
            conn.execute(
                "INSERT INTO item_tags (item_id, tag_id) VALUES (?1, ?2)",
                rusqlite::params![id, tag_id],
            )
            .unwrap();
        }
        conn
    }

    fn query_item_ids(
        conn: &rusqlite::Connection,
        rating_filter: &str,
        source_filter: &str,
        search_query: &str,
        safe_mode: bool,
    ) -> Vec<i64> {
        let (clauses, params) =
            build_list_items_where_clauses(rating_filter, source_filter, search_query, safe_mode);
        let mut sql = String::from("SELECT i.item_id FROM items i WHERE i.trashed_at IS NULL");
        if !clauses.is_empty() {
            sql.push_str(" AND ");
            sql.push_str(&clauses.join(" AND "));
        }
        sql.push_str(" ORDER BY i.item_id ASC");
        let db_params: Vec<&dyn rusqlite::ToSql> =
            params.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        let mut stmt = conn.prepare(&sql).unwrap();
        stmt.query_map(&*db_params, |r| r.get::<_, i64>(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    #[test]
    fn safe_mode_cannot_be_bypassed_by_rating_tokens() {
        let conn = seed_test_db();

        // Normal mode returns all items
        assert_eq!(query_item_ids(&conn, "all", "all", "", false), vec![1, 2, 3, 4, 5]);
        assert_eq!(query_item_ids(&conn, "all", "all", "rating:e", false), vec![3, 5]);

        // Safe mode returns only rating='s' items, even if rating:e / -rating:s / nsfw is requested
        assert_eq!(query_item_ids(&conn, "all", "all", "", true), vec![1, 4]);
        assert_eq!(query_item_ids(&conn, "nsfw", "all", "rating:e -rating:s", true), vec![1, 4]);
        assert_eq!(query_item_ids(&conn, "all", "all", "fox rating:e", true), vec![1]);
    }

    #[test]
    fn random_shuffle_pagination_has_no_duplicates_or_gaps() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::init_schema(&conn).unwrap();
        for id in 1..=25i64 {
            conn.execute(
                "INSERT INTO items (item_id, source, source_id, file_rel, ext, rating, added_at)
                 VALUES (?1, 'e621', ?2, ?3, 'png', 's', '2026-01-01T00:00:00Z')",
                rusqlite::params![id, id.to_string(), format!("media/{id}.png")],
            )
            .unwrap();
        }

        let mut expected_seed = None;
        let mut seen = HashSet::new();
        let mut total = 0;

        for page in 0..3 {
            let offset = page * 10;
            let seed = random_shuffle_seed(offset == 0);
            if page == 0 {
                expected_seed = Some(seed);
            } else {
                assert_eq!(Some(seed), expected_seed);
            }
            let (m, a) = seed;
            let sql = format!(
                "SELECT i.item_id FROM items i ORDER BY ((i.item_id * {} + {}) % 2147483647), i.item_id ASC LIMIT 10 OFFSET {}",
                m, a, offset
            );
            let mut stmt = conn.prepare(&sql).unwrap();
            let ids: Vec<i64> = stmt
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            for id in ids {
                assert!(seen.insert(id), "duplicate id {id} across random pages");
                total += 1;
            }
        }
        assert_eq!(total, 25);
        assert_eq!(seen.len(), 25);
    }

    #[test]
    fn argon2_pin_hashing_and_legacy_migration_work() {
        let hash = hash_pin("1234", "tailburrow_lock");
        assert!(hash.starts_with("$argon2id$"), "expected Argon2id PHC hash, got {hash}");
        assert!(verify_pin_hash("1234", "tailburrow_lock", &hash));
        assert!(!verify_pin_hash("9999", "tailburrow_lock", &hash));
        assert!(!verify_pin_hash("1234", "tailburrow_safe", &hash), "cross-prefix PIN must fail");

        // Legacy salted SHA-256 format still verifies
        let legacy_sha_salt = "00112233445566778899aabbccddeeff";
        let legacy_sha = format!(
            "{}${}",
            legacy_sha_salt,
            hex::encode(Sha256::digest(format!("tailburrow_lock:{legacy_sha_salt}:4321").as_bytes()))
        );
        assert!(verify_pin_hash("4321", "tailburrow_lock", &legacy_sha));
        assert!(!verify_pin_hash("0000", "tailburrow_lock", &legacy_sha));

        // Legacy MD5 format still verifies
        let legacy_md5 = format!("{:x}", md5::compute(b"tailburrow_lock_5678"));
        assert!(verify_pin_hash("5678", "tailburrow_lock", &legacy_md5));
        assert!(!verify_pin_hash("0000", "tailburrow_lock", &legacy_md5));
    }

    #[test]
    fn exports_files_to_zip_and_deduplicates_names() {
        let base = std::env::temp_dir().join(format!("tailburrow-zip-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir_a = base.join("a");
        let dir_b = base.join("b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let file1 = dir_a.join("art.png");
        let file2 = dir_b.join("art.png");
        let file3 = dir_a.join("clip.mp4");
        std::fs::write(&file1, b"PNG_BYTES_ONE").unwrap();
        std::fs::write(&file2, b"PNG_BYTES_TWO").unwrap();
        std::fs::write(&file3, b"MP4_BYTES").unwrap();

        let out_zip = base.join("out.zip");
        let mut progress_steps = Vec::new();
        let count = write_files_to_zip(&[file1, file2, file3], &out_zip, None, |cur, tot, name| {
            progress_steps.push((cur, tot, name.to_string()));
        }).unwrap();
        assert_eq!(count, 3);
        assert!(out_zip.is_file());
        assert_eq!(progress_steps.last(), Some(&(3, 3, "clip.mp4".to_string())));

        let reader = std::fs::File::open(&out_zip).unwrap();
        let mut archive = zip::ZipArchive::new(reader).unwrap();
        assert_eq!(archive.len(), 3);

        let mut entries = std::collections::HashMap::new();
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).unwrap();
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut data).unwrap();
            entries.insert(f.name().to_string(), data);
        }

        assert_eq!(entries.get("art.png").map(|v| v.as_slice()), Some(b"PNG_BYTES_ONE".as_slice()));
        assert_eq!(entries.get("art (2).png").map(|v| v.as_slice()), Some(b"PNG_BYTES_TWO".as_slice()));
        assert_eq!(entries.get("clip.mp4").map(|v| v.as_slice()), Some(b"MP4_BYTES".as_slice()));

        assert!(write_files_to_zip(&[], &out_zip, None, |_, _, _| {}).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn merges_pools_preserving_exact_counts() {
        let existing = vec![PoolInfo {
            pool_id: 10,
            name: "Zebra Comic".into(),
            post_count: 42,
            post_count_exact: true,
            cover_url: "old".into(),
            cover_ext: "jpg".into(),
        }];
        let incoming = vec![
            PoolInfo {
                pool_id: 10,
                name: "Zebra Comic".into(),
                post_count: 45,
                post_count_exact: false,
                cover_url: "new".into(),
                cover_ext: "jpg".into(),
            },
            PoolInfo {
                pool_id: 2,
                name: "Alpha Comic".into(),
                post_count: 12,
                post_count_exact: false,
                cover_url: "a".into(),
                cover_ext: "png".into(),
            },
        ];
        let merged = merge_pools_preserving_exact_counts(existing, incoming);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].pool_id, 2);
        assert_eq!(merged[1].pool_id, 10);
        assert_eq!(merged[1].post_count, 42);
        assert!(merged[1].post_count_exact);
        assert_eq!(merged[1].cover_url, "new");
    }

    #[test]
    fn computes_detailed_stats_and_respects_safe_mode() {
        let conn = seed_test_db();
        // Add extra tags and scores so top artists, highlights, and unusual tags populate
        conn.execute("UPDATE items SET score_total = 150, fav_count = 80, created_at = '2025-06-15T00:00:00Z' WHERE item_id = 1", []).unwrap();
        conn.execute("UPDATE items SET score_total = 500, fav_count = 300, created_at = '2026-01-10T00:00:00Z' WHERE item_id = 3", []).unwrap();
        conn.execute("INSERT OR IGNORE INTO tags (name, type) VALUES ('cool_painter', 'artist'), ('unknown_artist', 'artist'), ('cyberpunk_alley', 'general')", []).unwrap();
        let artist_id: i64 = conn.query_row("SELECT tag_id FROM tags WHERE name = 'cool_painter'", [], |r| r.get(0)).unwrap();
        let unk_id: i64 = conn.query_row("SELECT tag_id FROM tags WHERE name = 'unknown_artist'", [], |r| r.get(0)).unwrap();
        let niche_id: i64 = conn.query_row("SELECT tag_id FROM tags WHERE name = 'cyberpunk_alley'", [], |r| r.get(0)).unwrap();
        for iid in [1, 3, 4] {
            conn.execute("INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2)", params![iid, artist_id]).unwrap();
        }
        conn.execute("INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (1, ?1)", params![unk_id]).unwrap();
        conn.execute("INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (1, ?1), (4, ?1)", params![niche_id]).unwrap();

        let full = compute_library_detailed_stats(&conn, None, false).unwrap();
        assert_eq!(full.total_items, 5);
        assert_eq!(full.rating_safe, 2);
        assert_eq!(full.rating_questionable, 1);
        assert_eq!(full.rating_explicit, 2);
        assert_eq!(full.total_videos, 2);
        assert_eq!(full.top_artists[0].name, "cool_painter");
        assert_eq!(full.top_artists[0].count, 3);
        assert!(full.top_artists.iter().all(|a| a.name != "unknown_artist"));
        assert_eq!(full.highest_scored.as_ref().unwrap().value, 500);
        assert!(full.unusual_tags.iter().any(|t| t.name == "cyberpunk_alley"));

        // Safe mode hides q/e items completely
        let safe = compute_library_detailed_stats(&conn, None, true).unwrap();
        assert_eq!(safe.total_items, 2);
        assert_eq!(safe.rating_safe, 2);
        assert_eq!(safe.rating_questionable, 0);
        assert_eq!(safe.rating_explicit, 0);
        assert_eq!(safe.highest_scored.as_ref().unwrap().value, 150);
    }

    #[test]
    fn zip_export_respects_cancel_and_cleans_up_temp_file() {
        let base = std::env::temp_dir().join(format!("tailburrow-zip-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let file1 = base.join("sample.png");
        std::fs::write(&file1, vec![0xABu8; 256 * 1024]).unwrap();
        let out_zip = base.join("cancelled.zip");

        let cancel = AtomicBool::new(true);
        let res = write_files_to_zip(&[file1], &out_zip, Some(&cancel), |_, _, _| {});
        assert!(res.is_err());
        assert!(!out_zip.exists(), "cancelled export must not leave partial zip");

        let leftover_tmps: Vec<_> = std::fs::read_dir(&base)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftover_tmps.is_empty(), "cancelled export must remove temp files");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sleep_interruptible_wakes_immediately_on_cancel() {
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel2 = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            cancel2.store(true, Ordering::SeqCst);
        });

        let start = std::time::Instant::now();
        let cancelled = sleep_interruptible(std::time::Duration::from_secs(5), &cancel);
        assert!(cancelled);
        assert!(
            start.elapsed() < std::time::Duration::from_millis(500),
            "expected prompt wake-up on cancel, took {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn detailed_stats_scales_cleanly_on_large_library() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::init_schema(&conn).unwrap();

        let tx = conn.transaction().unwrap();
        for t in 1..=150i64 {
            let tag_type = if t <= 20 { "artist" } else { "general" };
            tx.execute(
                "INSERT INTO tags (tag_id, name, type) VALUES (?1, ?2, ?3)",
                params![t, format!("tag_item_{t:04}"), tag_type],
            )
            .unwrap();
        }
        for id in 1..=2_500i64 {
            let rating = match id % 3 {
                0 => "s",
                1 => "q",
                _ => "e",
            };
            tx.execute(
                "INSERT INTO items (item_id, source, source_id, file_rel, ext, rating, score_total, fav_count, created_at, added_at)
                 VALUES (?1, 'e621', ?2, ?3, 'png', ?4, ?5, ?6, '2025-05-01T00:00:00Z', '2026-01-15T00:00:00Z')",
                params![id, id.to_string(), format!("media/{id}.png"), rating, id % 500, id % 300],
            )
            .unwrap();
            let artist_tag = (id % 20) + 1;
            let common_tag = 21 + (id % 10);
            tx.execute(
                "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2), (?1, ?3)",
                params![id, artist_tag, common_tag],
            )
            .unwrap();
            if id <= 5 {
                // Rare recurring tag (count = 5)
                tx.execute(
                    "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, 140)",
                    params![id],
                )
                .unwrap();
            }
            if id == 1 {
                // 1-of-1 deep cut tag
                tx.execute(
                    "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (1, 150)",
                    [],
                )
                .unwrap();
            }
        }
        tx.commit().unwrap();

        let stats = compute_library_detailed_stats(&conn, None, false).unwrap();
        assert_eq!(stats.total_items, 2_500);
        assert_eq!(stats.unique_artists, 20);
        assert!(stats.top_artists.len() <= 10);
        assert!(stats.unusual_tags.len() <= 14);
        assert!(stats.unusual_tags.iter().any(|t| t.name == "tag_item_0140"));
        assert!(stats.one_off_tags.iter().any(|t| t.name == "tag_item_0150"));
    }

    #[test]
    fn rich_local_search_operators_and_or_groups_work() {
        let conn = seed_test_db();
        // Set scores and fav counts
        conn.execute("UPDATE items SET score_total = 15, fav_count = 5 WHERE item_id = 1", []).unwrap();
        conn.execute("UPDATE items SET score_total = 120, fav_count = 80 WHERE item_id = 2", []).unwrap();
        conn.execute("UPDATE items SET score_total = 300, fav_count = 200 WHERE item_id = 3", []).unwrap();
        conn.execute("UPDATE items SET score_total = 50, fav_count = 40 WHERE item_id = 4", []).unwrap();
        conn.execute("UPDATE items SET score_total = 500, fav_count = 450 WHERE item_id = 5", []).unwrap();

        // Add artist tag & pool membership
        conn.execute("INSERT OR IGNORE INTO tags (name, type) VALUES ('painter_a', 'artist')", []).unwrap();
        let art_id: i64 = conn.query_row("SELECT tag_id FROM tags WHERE name = 'painter_a'", [], |r| r.get(0)).unwrap();
        conn.execute("INSERT INTO item_tags (item_id, tag_id) VALUES (1, ?1), (2, ?1)", params![art_id]).unwrap();
        conn.execute("INSERT INTO post_pools (source_id, pool_id) VALUES ('101', 77), ('103', 88)", []).unwrap();

        // Score comparisons & ranges
        assert_eq!(query_item_ids(&conn, "all", "all", "score:>100", false), vec![2, 3, 5]);
        assert_eq!(query_item_ids(&conn, "all", "all", "score:>=120", false), vec![2, 3, 5]);
        assert_eq!(query_item_ids(&conn, "all", "all", "score:50..300", false), vec![2, 3, 4]);
        assert_eq!(query_item_ids(&conn, "all", "all", "score:15", false), vec![1]);
        assert_eq!(query_item_ids(&conn, "all", "all", "favcount:>100", false), vec![3, 5]);
        assert_eq!(query_item_ids(&conn, "all", "all", "favs:<=40", false), vec![1, 4]);

        // OR groups (~tag)
        assert_eq!(query_item_ids(&conn, "all", "all", "~fox ~wolf", false), vec![1, 2, 3, 4, 5]);
        assert_eq!(query_item_ids(&conn, "all", "all", "~ext:jpg ~ext:webm", false), vec![4, 5]);

        // Pool operators
        assert_eq!(query_item_ids(&conn, "all", "all", "has:pool", false), vec![1, 3]);
        assert_eq!(query_item_ids(&conn, "all", "all", "-has:pool", false), vec![2, 4, 5]);
        assert_eq!(query_item_ids(&conn, "all", "all", "pool:77", false), vec![1]);

        // Typed tag prefixes
        assert_eq!(query_item_ids(&conn, "all", "all", "artist:painter_a", false), vec![1, 2]);
        assert_eq!(query_item_ids(&conn, "all", "all", "artist:painter_*", false), vec![1, 2]);
        assert_eq!(query_item_ids(&conn, "all", "all", "species:painter_a", false), Vec::<i64>::new());
        assert_eq!(query_item_ids(&conn, "all", "all", "-artist:painter_a", false), vec![3, 4, 5]);

        // Safe Mode still cannot be bypassed via ~rating:e
        assert_eq!(query_item_ids(&conn, "all", "all", "~fox ~rating:e", true), vec![1]);
    }

    #[test]
    fn updater_semver_assets_and_sha256sums_work() {
        assert!(is_newer_version("0.5.0", "0.5.1"));
        assert!(is_newer_version("0.5.0", "v0.6.0"));
        assert!(is_newer_version("0.5.0", "1.0.0"));
        assert!(!is_newer_version("0.5.0", "v0.5.0"));
        assert!(!is_newer_version("0.5.1", "0.5.0"));
        assert!(!is_newer_version("0.5.0", "not-a-version"));

        let assets = vec![
            UpdateAssetInfo {
                name: "TailBurrow-0.6.0-windows-x64-portable.exe".into(),
                download_url: "https://github.com/Elijah-McLellan/TailBurrow/releases/download/v0.6.0/TailBurrow-0.6.0-windows-x64-portable.exe".into(),
                size: 12_000_000,
            },
            UpdateAssetInfo {
                name: "TailBurrow_0.6.0_amd64.AppImage".into(),
                download_url: "https://github.com/Elijah-McLellan/TailBurrow/releases/download/v0.6.0/TailBurrow_0.6.0_amd64.AppImage".into(),
                size: 80_000_000,
            },
            UpdateAssetInfo {
                name: "TailBurrow_0.6.0_amd64.deb".into(),
                download_url: "https://github.com/Elijah-McLellan/TailBurrow/releases/download/v0.6.0/TailBurrow_0.6.0_amd64.deb".into(),
                size: 10_000_000,
            },
        ];
        assert_eq!(
            pick_recommended_asset(&assets, "windows").unwrap().name,
            "TailBurrow-0.6.0-windows-x64-portable.exe"
        );
        assert_eq!(
            pick_recommended_asset(&assets, "linux").unwrap().name,
            "TailBurrow_0.6.0_amd64.AppImage"
        );

        let sums = parse_sha256sums(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  TailBurrow-0.6.0-windows-x64-portable.exe\n\
             BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB *release-assets/TailBurrow_0.6.0_amd64.AppImage\n\
             invalid-line\n",
        );
        assert_eq!(
            sums.get("TailBurrow-0.6.0-windows-x64-portable.exe").map(String::as_str),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        assert_eq!(
            sums.get("TailBurrow_0.6.0_amd64.AppImage").map(String::as_str),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );

        assert!(is_trusted_release_url(
            "https://github.com/Elijah-McLellan/TailBurrow/releases/download/v0.6.0/SHA256SUMS.txt"
        ));
        assert!(!is_trusted_release_url("https://evil.example.com/payload.exe"));
    }

    #[test]
    fn library_health_check_detects_missing_orphans_duplicates_and_thumbs() {
        let base = std::env::temp_dir().join(format!("tailburrow-health-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let media_dir = base.join("media");
        let thumb_dir = base.join(".cache").join("thumbs");
        std::fs::create_dir_all(&media_dir).unwrap();
        std::fs::create_dir_all(&thumb_dir).unwrap();

        std::fs::write(media_dir.join("present1.png"), b"DATA1").unwrap();
        std::fs::write(media_dir.join("present2.png"), b"DATA1").unwrap();
        std::fs::write(media_dir.join("orphan.png"), b"ORPHAN_BYTES").unwrap();

        // Pre-cache thumbnail for present1.png only
        let hash1 = format!("{:x}", md5::compute(b"media/present1.png"));
        std::fs::write(thumb_dir.join(format!("{hash1}.jpg")), b"JPG").unwrap();

        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::init_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO items (item_id, source, source_id, md5, file_rel, ext, rating, added_at)
             VALUES (1, 'e621', '1', 'dup_md5', 'media/present1.png', 'png', 's', '2026-01-01T00:00:00Z'),
                    (2, 'e621', '2', 'dup_md5', 'media/present2.png', 'png', 's', '2026-01-01T00:00:00Z'),
                    (3, 'e621', '3', 'missing_md5', 'media/gone.png', 'png', 's', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        let report = compute_library_health(&conn, &base).unwrap();
        assert!(report.db_integrity_ok);
        assert_eq!(report.total_items, 3);
        assert_eq!(report.missing_files_count, 1);
        assert_eq!(report.missing_files_sample[0].file_rel, "media/gone.png");
        assert_eq!(report.orphaned_files_count, 1);
        assert_eq!(report.orphaned_bytes, 12);
        assert_eq!(report.missing_thumbs_count, 1);
        assert_eq!(report.duplicate_md5_groups, 1);
        assert_eq!(report.duplicate_extra_files, 1);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn db_stats_cache_and_relations_search_operators_work() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::init_schema(&conn).unwrap();

        conn.execute(
            "INSERT INTO items (item_id, source, source_id, file_rel, ext, rating, added_at, parent_id, children_json)
             VALUES (1, 'e621', '500', 'media/500.png', 'png', 's', '2026-01-01T00:00:00Z', NULL, '[501,502]'),
                    (2, 'e621', '501', 'media/501.png', 'png', 's', '2026-01-02T00:00:00Z', 500, '[]'),
                    (3, 'e621', '502', 'media/502.swf', 'swf', 's', '2026-01-03T00:00:00Z', 500, '[]')",
            [],
        )
        .unwrap();

        assert_eq!(query_item_ids(&conn, "all", "all", "id:501", false), vec![2]);
        assert_eq!(query_item_ids(&conn, "all", "all", "parent:500", false), vec![2, 3]);
        assert_eq!(query_item_ids(&conn, "all", "all", "has:parent", false), vec![2, 3]);
        assert_eq!(query_item_ids(&conn, "all", "all", "has:children", false), vec![1]);

        // Verify stats_cache table round-trip
        conn.execute(
            "INSERT OR REPLACE INTO stats_cache(cache_key, fingerprint_json, stats_json, updated_at)
             VALUES('detailed_stats_all', '{\"ok\":true}', '{\"total_items\":3}', '2026-01-03T00:00:00Z')",
            [],
        )
        .unwrap();
        let stored: String = conn
            .query_row(
                "SELECT stats_json FROM stats_cache WHERE cache_key = 'detailed_stats_all'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, "{\"total_items\":3}");
    }

    #[test]
    fn extract_deletion_reason_handles_multibyte_utf8_and_case_expansion() {
        // Turkish capital I with dot expands under to_lowercase(); multibyte chars straddle byte 500 & 3000
        let prefix = "İ".repeat(200);
        let padding = "🦊".repeat(900);
        let html = format!(
            "<div class=\"bottom-notices\">{prefix}<b>Reason:</b> Artist request ({padding})</p></div>"
        );
        let reason = extract_deletion_reason(&html);
        assert!(reason.starts_with("Artist request"));

        let html2 = format!("{}[DELETION] Duplicate — {}", "K".repeat(120), "あ".repeat(300));
        let reason2 = extract_deletion_reason(&html2);
        assert!(reason2.starts_with("Duplicate"));
    }

    #[test]
    fn like_wildcards_escaped_negated_inpool_and_prerelease_semver() {
        let conn = seed_test_db();
        conn.execute("INSERT INTO tags (name, type) VALUES ('blue_eyes', 'general'), ('bluexeyes', 'general')", []).unwrap();
        let t_under: i64 = conn.query_row("SELECT tag_id FROM tags WHERE name='blue_eyes'", [], |r| r.get(0)).unwrap();
        let t_x: i64 = conn.query_row("SELECT tag_id FROM tags WHERE name='bluexeyes'", [], |r| r.get(0)).unwrap();
        conn.execute("INSERT INTO item_tags (item_id, tag_id) VALUES (1, ?1), (2, ?2)", params![t_under, t_x]).unwrap();

        // Underscore in wildcard query must match literal '_', NOT arbitrary char 'x'
        assert_eq!(query_item_ids(&conn, "all", "all", "blue_*", false), vec![1]);

        // -inpool:false must negate inpool:false (matching only items in a pool)
        conn.execute("INSERT INTO post_pools (source_id, pool_id) VALUES ('101', 99)", []).unwrap();
        assert_eq!(query_item_ids(&conn, "all", "all", "-inpool:false", false), vec![1]);

        // Semver prerelease comparison: 0.6.0-beta.1 < 0.6.0
        assert!(is_newer_version("0.6.0-beta.1", "0.6.0"));
        assert!(!is_newer_version("0.6.0", "0.6.0-beta.1"));
    }

    #[test]
    #[ignore]
    fn perf_benchmark_suite() {
        use std::io::{Read, Write};
        use std::net::TcpStream;
        use std::time::Instant;

        let base = std::env::temp_dir().join(format!("tailburrow-perf-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let media_dir = base.join("media");
        let thumb_dir = base.join(".cache").join("thumbs");
        std::fs::create_dir_all(&media_dir).unwrap();
        std::fs::create_dir_all(&thumb_dir).unwrap();

        let db_path = base.join("library.sqlite");
        let mut conn = crate::db::open(&db_path).unwrap();
        crate::db::init_schema(&conn).unwrap();

        // 1. Seed 30,000 realistic items + tags + pools + relations
        let t_seed = Instant::now();
        {
            let tx = conn.transaction().unwrap();
            let species = ["fox", "wolf", "dragon", "otter", "cat", "deer", "lynx", "raven"];
            let ratings = ["s", "s", "q", "e"];
            let exts = ["png", "jpg", "jpg", "webp", "gif", "webm", "mp4"];
            for s in species {
                tx.execute("INSERT OR IGNORE INTO tags(name, type) VALUES(?1, 'species')", params![s]).unwrap();
            }
            for a in 0..80 {
                tx.execute("INSERT OR IGNORE INTO tags(name, type) VALUES(?1, 'artist')", params![format!("artist_{a}")]).unwrap();
            }
            for g in 0..120 {
                tx.execute("INSERT OR IGNORE INTO tags(name, type) VALUES(?1, 'general')", params![format!("tag_{g}")]).unwrap();
            }
            let species_ids: Vec<i64> = species
                .iter()
                .map(|s| tx.query_row("SELECT tag_id FROM tags WHERE name=?1", params![s], |r| r.get(0)).unwrap())
                .collect();
            let artist_ids: Vec<i64> = (0..80)
                .map(|a| tx.query_row("SELECT tag_id FROM tags WHERE name=?1", params![format!("artist_{a}")], |r| r.get(0)).unwrap())
                .collect();
            let general_ids: Vec<i64> = (0..120)
                .map(|g| tx.query_row("SELECT tag_id FROM tags WHERE name=?1", params![format!("tag_{g}")], |r| r.get(0)).unwrap())
                .collect();

            {
                let mut item_stmt = tx
                    .prepare(
                        "INSERT INTO items(item_id, source, source_id, md5, file_rel, ext, rating, fav_count, score_total, created_at, added_at, primary_artist, parent_id, children_json)
                         VALUES(?1, 'e621', ?2, ?3, ?4, ?5, ?6, ?7, ?8, '2025-06-01T00:00:00Z', ?9, ?10, ?11, ?12)",
                    )
                    .unwrap();
                let mut it_stmt = tx
                    .prepare("INSERT OR IGNORE INTO item_tags(item_id, tag_id) VALUES(?1, ?2)")
                    .unwrap();
                let mut pp_stmt = tx
                    .prepare("INSERT OR IGNORE INTO post_pools(source_id, pool_id) VALUES(?1, ?2)")
                    .unwrap();

                for i in 1..=30_000i64 {
                    let ext = exts[(i as usize) % exts.len()];
                    let rating = ratings[(i as usize) % ratings.len()];
                    let artist_idx = (i as usize) % artist_ids.len();
                    let parent_id: Option<i64> = if i % 15 == 0 { Some(i - 1) } else { None };
                    let children_json = if i % 15 == 14 { format!("[{}]", i + 1) } else { "[]".to_string() };
                    let added = format!("2026-{:02}-{:02}T12:00:00Z", ((i % 12) + 1), ((i % 28) + 1));
                    item_stmt
                        .execute(params![
                            i,
                            i.to_string(),
                            format!("md5_{i:08x}"),
                            format!("media/item_{i}.{ext}"),
                            ext,
                            rating,
                            (i * 7) % 500,
                            (i * 13) % 300,
                            added,
                            format!("artist_{artist_idx}"),
                            parent_id,
                            children_json,
                        ])
                        .unwrap();
                    it_stmt.execute(params![i, species_ids[(i as usize) % species_ids.len()]]).unwrap();
                    it_stmt.execute(params![i, artist_ids[artist_idx]]).unwrap();
                    it_stmt.execute(params![i, general_ids[(i as usize) % general_ids.len()]]).unwrap();
                    if i % 40 == 0 {
                        pp_stmt.execute(params![i.to_string(), (i / 40) % 50 + 1]).unwrap();
                    }
                }
            }
            tx.commit().unwrap();
        }
        let seed_ms = t_seed.elapsed().as_secs_f64() * 1000.0;

        // 2. Default page query (100 rows over 30k items)
        let t_page = Instant::now();
        {
            let mut stmt = conn
                .prepare("SELECT item_id, source, source_id, file_rel, ext, rating, fav_count, score_total FROM items WHERE trashed_at IS NULL ORDER BY added_at DESC, item_id DESC LIMIT 100 OFFSET 0")
                .unwrap();
            let count = stmt.query_map([], |r| r.get::<_, i64>(0)).unwrap().count();
            assert_eq!(count, 100);
        }
        let list_page_ms = t_page.elapsed().as_secs_f64() * 1000.0;

        // 3. Rich search query over 30k items
        let t_search = Instant::now();
        let search_hits = query_item_ids(&conn, "all", "all", "score:>50 ~fox ~wolf artist:artist_1", false);
        let rich_search_ms = t_search.elapsed().as_secs_f64() * 1000.0;
        assert!(!search_hits.is_empty());

        // 4. Random shuffle pagination (5 pages of 100 items)
        let t_rand = Instant::now();
        let (m, a) = random_shuffle_seed(true);
        for page in 0..5 {
            let sql = format!(
                "SELECT i.item_id FROM items i WHERE i.trashed_at IS NULL ORDER BY ((i.item_id * {} + {}) % 2147483647), i.item_id ASC LIMIT 100 OFFSET {}",
                m, a, page * 100
            );
            let mut stmt = conn.prepare(&sql).unwrap();
            let count = stmt.query_map([], |r| r.get::<_, i64>(0)).unwrap().count();
            assert_eq!(count, 100);
        }
        let random_5pages_ms = t_rand.elapsed().as_secs_f64() * 1000.0;

        // 5. Cold Detailed Stats over 30k items + SQLite stats_cache warm read
        let t_stats_cold = Instant::now();
        let stats = compute_library_detailed_stats(&conn, None, false).unwrap();
        let stats_cold_ms = t_stats_cold.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(stats.total_items, 30_000);

        let stats_json = serde_json::to_string(&stats).unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO stats_cache(cache_key, fingerprint_json, stats_json, updated_at) VALUES('bench', '{}', ?1, '2026-01-01T00:00:00Z')",
            params![stats_json],
        )
        .unwrap();
        let t_stats_warm = Instant::now();
        let raw_cached: String = conn
            .query_row("SELECT stats_json FROM stats_cache WHERE cache_key='bench'", [], |r| r.get(0))
            .unwrap();
        let parsed: LibraryDetailedStats = serde_json::from_str(&raw_cached).unwrap();
        let stats_warm_ms = t_stats_warm.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(parsed.total_items, 30_000);

        // 6. Library Health Check over 30k DB rows
        let t_health = Instant::now();
        let health = compute_library_health(&conn, &base).unwrap();
        let health_ms = t_health.elapsed().as_secs_f64() * 1000.0;
        assert!(health.db_integrity_ok);

        // 7. Parallel thumbnail generation throughput (24 synthetic 1200x900 PNGs)
        let mut rels = Vec::new();
        for idx in 0..24u32 {
            let rel = format!("media/bench_{idx}.png");
            let img = image::RgbaImage::from_fn(1200, 900, |x, y| {
                image::Rgba([((x + idx * 17) % 255) as u8, ((y + idx * 31) % 255) as u8, 140, 255])
            });
            img.save(base.join(&rel)).unwrap();
            rels.push(rel);
        }
        let workers = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(2, 6))
            .unwrap_or(4);
        let t_thumbs = Instant::now();
        let cursor = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| loop {
                    let i = cursor.fetch_add(1, Ordering::Relaxed);
                    if i >= rels.len() {
                        break;
                    }
                    let res = generate_thumbnail_sync(&base, &rels[i]).unwrap();
                    assert!(matches!(res, ThumbGenOutcome::Generated(_)));
                });
            }
        });
        let thumbs_secs = t_thumbs.elapsed().as_secs_f64().max(0.001);
        let thumbs_per_sec = (rels.len() as f64) / thumbs_secs;

        // 8. MediaServer local HTTP Range streaming throughput (8 MB file)
        let payload = vec![0xABu8; 8 * 1024 * 1024];
        let vid_path = media_dir.join("bench_stream.mp4");
        std::fs::write(&vid_path, &payload).unwrap();
        let server = crate::media_server::MediaServer::start().unwrap();
        server.set_root(Some(base.clone()));
        let url = server.url_for_file(&base, &vid_path).unwrap();
        let path = url.strip_prefix(&format!("http://127.0.0.1:{}", server.port())).unwrap();
        let t_stream = Instant::now();
        let mut sock = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
        sock.write_all(
            format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=0-\r\n\r\n").as_bytes(),
        )
        .unwrap();
        let mut downloaded = Vec::with_capacity(payload.len() + 512);
        sock.read_to_end(&mut downloaded).unwrap();
        let stream_secs = t_stream.elapsed().as_secs_f64().max(0.0001);
        let media_mb_per_sec = (payload.len() as f64 / (1024.0 * 1024.0)) / stream_secs;
        assert!(downloaded.len() >= payload.len());

        let report_json = serde_json::json!({
            "seed_30k_db_ms": (seed_ms * 10.0).round() / 10.0,
            "list_items_page100_ms": (list_page_ms * 100.0).round() / 100.0,
            "rich_search_30k_ms": (rich_search_ms * 100.0).round() / 100.0,
            "random_shuffle_5pages_ms": (random_5pages_ms * 100.0).round() / 100.0,
            "detailed_stats_cold_ms": (stats_cold_ms * 10.0).round() / 10.0,
            "detailed_stats_db_cache_ms": (stats_warm_ms * 100.0).round() / 100.0,
            "health_check_30k_ms": (health_ms * 10.0).round() / 10.0,
            "parallel_thumbs_per_sec": (thumbs_per_sec * 10.0).round() / 10.0,
            "thumb_workers": workers,
            "media_server_range_mb_per_sec": (media_mb_per_sec * 10.0).round() / 10.0,
        });
        println!("PERF_JSON:{}", report_json);

        let _ = std::fs::remove_dir_all(&base);
    }
}
