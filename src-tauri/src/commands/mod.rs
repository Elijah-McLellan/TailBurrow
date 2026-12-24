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

mod export;
mod library_ops;
mod maintenance;
mod pools;
mod security;
mod shutdown;
mod stats;
mod sync;
mod updater;

pub use export::*;
pub use library_ops::*;
pub use maintenance::*;
pub use pools::*;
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
}
