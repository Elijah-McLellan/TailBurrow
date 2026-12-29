//! Library analytics queries (top artists, unusual tags, monthly trends, cache size) with fast SQLite caching and non-blocking HDD disk scans.
use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedCount {
    pub name: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnusualTagStat {
    pub name: String,
    pub tag_type: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonthBucket {
    pub label: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HighlightPost {
    pub item_id: i64,
    pub source_id: String,
    pub artist: String,
    pub value: i64,
    pub ext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryDetailedStats {
    pub total_items: u64,
    pub total_images: u64,
    pub total_gifs: u64,
    pub total_videos: u64,
    pub trashed_items: u64,
    pub total_pools: u64,
    pub unique_artists: u64,
    pub unique_tags: u64,
    pub avg_tags_per_item: f64,
    pub avg_score: f64,
    pub media_bytes: u64,
    pub thumb_cache_bytes: u64,
    pub remote_cache_bytes: u64,
    pub rating_safe: u64,
    pub rating_questionable: u64,
    pub rating_explicit: u64,
    pub by_format: Vec<NamedCount>,
    pub by_source: Vec<NamedCount>,
    pub added_by_month: Vec<MonthBucket>,
    pub created_by_year: Vec<MonthBucket>,
    pub top_artists: Vec<NamedCount>,
    pub top_species: Vec<NamedCount>,
    pub top_characters: Vec<NamedCount>,
    pub top_general_tags: Vec<NamedCount>,
    pub unusual_tags: Vec<UnusualTagStat>,
    pub one_off_tags: Vec<UnusualTagStat>,
    pub highest_scored: Option<HighlightPost>,
    pub most_favorited: Option<HighlightPost>,
    pub most_tagged: Option<HighlightPost>,
    #[serde(default)]
    pub cached: bool,
    #[serde(default)]
    pub computed_at: Option<String>,
    #[serde(default)]
    pub disk_usage_pending: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct DbStatsFingerprint {
    total_items: u64,
    trashed_items: u64,
    max_item_id: i64,
    pool_count: u64,
    safe_mode: bool,
    #[serde(default)]
    tag_links: u64,
    #[serde(default)]
    score_sum: i64,
    #[serde(default)]
    fav_sum: i64,
    #[serde(default)]
    rating_s: u64,
    #[serde(default)]
    rating_q: u64,
    #[serde(default)]
    rating_e: u64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
struct DirMtimes {
    #[serde(default)]
    media_mtime: u64,
    #[serde(default)]
    thumb_mtime: u64,
    #[serde(default)]
    remote_mtime: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct StatsFingerprint {
    #[serde(flatten)]
    db: DbStatsFingerprint,
    #[serde(flatten)]
    dirs: DirMtimes,
    #[serde(default)]
    disk_measured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedStatsEntry {
    fingerprint: StatsFingerprint,
    stats: LibraryDetailedStats,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatsStorageUpdate {
    pub safe_mode: bool,
    pub library_root: String,
    pub media_bytes: u64,
    pub thumb_cache_bytes: u64,
    pub remote_cache_bytes: u64,
}

static STATS_MEM_CACHE: LazyLock<Mutex<HashMap<(PathBuf, bool), CachedStatsEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Per-`(root, safe_mode)` generation counter so concurrent scans (e.g., Refresh, safeMode toggle,
/// or library switch) supersede stale scans cleanly and never strand the UI spinner.
static DISK_SCAN_GEN: LazyLock<Mutex<HashMap<(PathBuf, bool), u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// O(1) single `stat()` call returning a directory's modification time in milliseconds since UNIX_EPOCH.
/// Avoids enumerating 30k+ directory entries on slow HDDs just to check cache validity.
fn dir_mtime_ms(dir: &std::path::Path) -> u64 {
    std::fs::metadata(dir)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn read_dir_mtimes(root: &std::path::Path) -> DirMtimes {
    DirMtimes {
        media_mtime: dir_mtime_ms(&root.join("media")),
        thumb_mtime: dir_mtime_ms(&root.join(".cache").join("thumbs")),
        remote_mtime: dir_mtime_ms(&root.join(".cache").join("remote_media")),
    }
}

fn compute_db_fingerprint(conn: &Connection, safe_mode: bool) -> Result<DbStatsFingerprint, String> {
    let safe_filter = if safe_mode { " AND rating = 's'" } else { "" };
    let (total_items, max_item_id, score_sum, fav_sum, rating_s, rating_q, rating_e): (
        u64,
        i64,
        i64,
        i64,
        u64,
        u64,
        u64,
    ) = conn
        .query_row(
            &format!(
                "SELECT COUNT(*), COALESCE(MAX(item_id), 0), COALESCE(SUM(COALESCE(score_total, 0)), 0), COALESCE(SUM(COALESCE(fav_count, 0)), 0), \
                 SUM(CASE WHEN LOWER(COALESCE(rating,'s'))='s' THEN 1 ELSE 0 END), \
                 SUM(CASE WHEN LOWER(COALESCE(rating,''))='q' THEN 1 ELSE 0 END), \
                 SUM(CASE WHEN LOWER(COALESCE(rating,''))='e' THEN 1 ELSE 0 END) \
                 FROM items WHERE trashed_at IS NULL{}",
                safe_filter
            ),
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)? as u64,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<i64>>(4)?.unwrap_or(0) as u64,
                    r.get::<_, Option<i64>>(5)?.unwrap_or(0) as u64,
                    r.get::<_, Option<i64>>(6)?.unwrap_or(0) as u64,
                ))
            },
        )
        .map_err(|e| e.to_string())?;
    let trashed_items: u64 = conn
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM items WHERE trashed_at IS NOT NULL{}",
                safe_filter
            ),
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as u64;
    let pool_count: u64 = if safe_mode {
        conn.query_row(
            "SELECT COUNT(DISTINCT pp.pool_id) FROM post_pools pp JOIN items i ON i.source='e621' AND i.source_id = pp.source_id WHERE i.trashed_at IS NULL AND i.rating = 's' \
             AND pp.pool_id NOT IN (SELECT DISTINCT pp2.pool_id FROM post_pools pp2 JOIN items i2 ON i2.source='e621' AND i2.source_id = pp2.source_id WHERE i2.trashed_at IS NULL AND COALESCE(i2.rating, 'e') != 's')",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as u64
    } else {
        conn.query_row("SELECT COUNT(DISTINCT pool_id) FROM post_pools", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap_or(0) as u64
    };
    let tag_links: u64 = conn
        .query_row("SELECT COUNT(*) FROM item_tags", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as u64;

    Ok(DbStatsFingerprint {
        total_items,
        trashed_items,
        max_item_id,
        pool_count,
        safe_mode,
        tag_links,
        score_sum,
        fav_sum,
        rating_s,
        rating_q,
        rating_e,
    })
}

fn stats_cache_key(safe_mode: bool) -> &'static str {
    if safe_mode {
        "detailed_stats_safe"
    } else {
        "detailed_stats_all"
    }
}

fn read_db_stats_cache(conn: &Connection, safe_mode: bool) -> Option<CachedStatsEntry> {
    let key = stats_cache_key(safe_mode);
    let (fp_json, stats_json): (String, String) = conn
        .query_row(
            "SELECT fingerprint_json, stats_json FROM stats_cache WHERE cache_key = ?1",
            params![key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()?;
    let fingerprint: StatsFingerprint = serde_json::from_str(&fp_json).ok()?;
    let stats: LibraryDetailedStats = serde_json::from_str(&stats_json).ok()?;
    Some(CachedStatsEntry { fingerprint, stats })
}

fn write_db_stats_cache(root: &std::path::Path, safe_mode: bool, entry: &CachedStatsEntry) {
    let Ok(fp_json) = serde_json::to_string(&entry.fingerprint) else { return };
    let Ok(stats_json) = serde_json::to_string(&entry.stats) else { return };
    if let Ok(conn) = db::open(&library::db_path(root)) {
        let _ = conn.execute(
            "INSERT OR REPLACE INTO stats_cache(cache_key, fingerprint_json, stats_json, updated_at) VALUES(?1, ?2, ?3, ?4)",
            params![
                stats_cache_key(safe_mode),
                fp_json,
                stats_json,
                Utc::now().to_rfc3339()
            ],
        );
    }
    let legacy = root.join(".cache").join(if safe_mode {
        "stats_cache_safe.json"
    } else {
        "stats_cache.json"
    });
    if legacy.is_file() {
        let _ = fs::remove_file(legacy);
    }
}

pub(super) fn dir_size_bytes(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                total = total.saturating_add(dir_size_bytes(&entry.path()));
            }
        }
    }
    total
}

const STATS_BOILERPLATE_TAGS: &[&str] = &[
    "anthro", "mammal", "solo", "fur", "biped", "male", "female", "clothed",
    "clothing", "standing", "looking_at_viewer", "simple_background", "detailed_background",
    "white_background", "smile", "open_mouth", "blush", "hair", "eyes", "tail",
    "tuft", "ears", "paws", "hands", "fingers", "claws", "teeth", "tongue",
    "duo", "group", "ambiguous_gender", "intersex", "humanoid", "feral", "nude",
    "hi_res", "absurd_res", "digital_media_(artwork)", "digital_drawing_(artwork)",
    "2020", "2021", "2022", "2023", "2024", "2025", "2026", "english_text",
    "dialogue", "text", "sound_effects", "animated", "short_playtime", "loop",
];

const STATS_ARTIST_DENY: &[&str] = &[
    "unknown_artist", "conditional_dnp", "sound_warning", "epilepsy_warning", "avoid_posting",
];

const STATS_SPECIES_DENY: &[&str] = &["mammal", "mammal_(disambiguation)"];

/// Computes all library analytics using just 3 consolidated SQL passes (1× `items`, 1× grouped
/// `item_tags`, 1× `most_tagged`) instead of 17 separate table scans, keeping cold HDD runs fast.
pub(super) fn compute_library_detailed_stats(
    conn: &Connection,
    root: Option<&std::path::Path>,
    safe_mode: bool,
) -> Result<LibraryDetailedStats, String> {
    let safe_filter = if safe_mode { " AND i.rating = 's'" } else { "" };

    let trashed_items: u64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM items i WHERE i.trashed_at IS NOT NULL{}", safe_filter),
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as u64;

    let total_pools: u64 = if safe_mode {
        conn.query_row(
            "SELECT COUNT(DISTINCT pp.pool_id) FROM post_pools pp JOIN items i ON i.source='e621' AND i.source_id = pp.source_id WHERE i.trashed_at IS NULL AND i.rating = 's' \
             AND pp.pool_id NOT IN (SELECT DISTINCT pp2.pool_id FROM post_pools pp2 JOIN items i2 ON i2.source='e621' AND i2.source_id = pp2.source_id WHERE i2.trashed_at IS NULL AND COALESCE(i2.rating, 'e') != 's')",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as u64
    } else {
        conn.query_row("SELECT COUNT(DISTINCT pool_id) FROM post_pools", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0) as u64
    };

    // ── Pass 1: Single sequential scan over active `items` ──
    let mut total_items = 0u64;
    let mut rating_safe = 0u64;
    let mut rating_questionable = 0u64;
    let mut rating_explicit = 0u64;
    let mut total_images = 0u64;
    let mut total_gifs = 0u64;
    let mut total_videos = 0u64;
    let mut format_counts: HashMap<String, u64> = HashMap::new();
    let mut source_counts: HashMap<String, u64> = HashMap::new();
    let mut month_counts: HashMap<String, u64> = HashMap::new();
    let mut year_counts: HashMap<String, u64> = HashMap::new();
    let mut score_sum = 0i64;
    let mut score_count = 0u64;
    let mut db_media_bytes_est = 0u64;
    let mut best_score: Option<(i64, String, i64, String)> = None;
    let mut best_favs: Option<(i64, String, i64, String)> = None;

    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT i.item_id, i.source_id, LOWER(COALESCE(i.rating, 's')), LOWER(COALESCE(i.ext, 'unknown')), \
                 LOWER(COALESCE(i.source, 'local')), i.score_total, i.fav_count, i.added_at, i.created_at, COALESCE(i.size_bytes, 0) \
                 FROM items i WHERE i.trashed_at IS NULL{}",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        while let Some(r) = rows.next().map_err(|e| e.to_string())? {
            total_items += 1;
            let item_id: i64 = r.get(0).unwrap_or(0);
            let source_id: String = r.get(1).unwrap_or_default();
            let rating: String = r.get(2).unwrap_or_else(|_| "s".into());
            let ext: String = r.get(3).unwrap_or_else(|_| "unknown".into());
            let source: String = r.get(4).unwrap_or_else(|_| "local".into());
            let score_opt: Option<i64> = r.get(5).ok().flatten();
            let fav_opt: Option<i64> = r.get(6).ok().flatten();
            let added_at: String = r.get(7).unwrap_or_default();
            let created_at: Option<String> = r.get(8).ok().flatten();
            let size_b: i64 = r.get(9).unwrap_or(0);

            if size_b > 0 {
                db_media_bytes_est = db_media_bytes_est.saturating_add(size_b as u64);
            }

            match rating.as_str() {
                "s" | "safe" => rating_safe += 1,
                "q" | "questionable" => rating_questionable += 1,
                "e" | "explicit" => rating_explicit += 1,
                _ => rating_safe += 1,
            }

            match ext.as_str() {
                "mp4" | "webm" | "mov" | "mkv" | "m4v" | "ogv" => total_videos += 1,
                "gif" => total_gifs += 1,
                "swf" => {}
                _ => total_images += 1,
            }
            *format_counts.entry(ext.to_uppercase()).or_insert(0) += 1;
            *source_counts.entry(source).or_insert(0) += 1;

            if let Some(sc) = score_opt {
                score_sum += sc;
                score_count += 1;
                let replace = match &best_score {
                    None => true,
                    Some((bid, _, bval, _)) => sc > *bval || (sc == *bval && item_id > *bid),
                };
                if replace {
                    best_score = Some((item_id, source_id.clone(), sc, ext.clone()));
                }
            }

            if let Some(fv) = fav_opt {
                let replace = match &best_favs {
                    None => true,
                    Some((bid, _, bval, _)) => fv > *bval || (fv == *bval && item_id > *bid),
                };
                if replace {
                    best_favs = Some((item_id, source_id, fv, ext));
                }
            }

            if added_at.len() >= 7 && added_at.is_char_boundary(7) {
                *month_counts.entry(added_at[..7].to_string()).or_insert(0) += 1;
            }
            if let Some(ref ca) = created_at {
                if ca.len() >= 4 && ca.is_char_boundary(4) {
                    let yr = &ca[..4];
                    if yr.chars().all(|c| c.is_ascii_digit()) {
                        *year_counts.entry(yr.to_string()).or_insert(0) += 1;
                    }
                }
            }
        }
    }

    let avg_score = if score_count > 0 {
        (score_sum as f64) / (score_count as f64)
    } else {
        0.0
    };

    let mut by_format: Vec<NamedCount> = format_counts
        .into_iter()
        .map(|(name, count)| NamedCount { name, count })
        .collect();
    by_format.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));

    let mut by_source: Vec<NamedCount> = source_counts
        .into_iter()
        .map(|(src, count)| {
            let name = match src.as_str() {
                "e621" => "e621".to_string(),
                "local" => "Local Import".to_string(),
                "furaffinity" => "FurAffinity".to_string(),
                other => other.to_string(),
            };
            NamedCount { name, count }
        })
        .collect();
    by_source.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));

    let mut added_by_month: Vec<MonthBucket> = month_counts
        .into_iter()
        .map(|(label, count)| MonthBucket { label, count })
        .collect();
    added_by_month.sort_by(|a, b| b.label.cmp(&a.label));
    added_by_month.truncate(12);
    added_by_month.reverse();

    let mut created_by_year: Vec<MonthBucket> = year_counts
        .into_iter()
        .map(|(label, count)| MonthBucket { label, count })
        .collect();
    created_by_year.sort_by(|a, b| b.label.cmp(&a.label));
    created_by_year.truncate(12);
    created_by_year.reverse();

    // ── Pass 2: Single consolidated grouped scan over `item_tags` + `tags` (replaces 8 full scans) ──
    let mut unique_tags = 0u64;
    let mut total_tag_links = 0u64;
    let mut unique_artists = 0u64;
    let mut artists_all: Vec<NamedCount> = Vec::new();
    let mut species_all: Vec<NamedCount> = Vec::new();
    let mut characters_all: Vec<NamedCount> = Vec::new();
    let mut general_all: Vec<NamedCount> = Vec::new();
    let mut unusual_all: Vec<UnusualTagStat> = Vec::new();
    let mut one_off_all: Vec<UnusualTagStat> = Vec::new();
    let max_niche = ((total_items as f64) * 0.06).ceil().clamp(3.0, 12.0) as u64;

    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT t.name, t.type, COUNT(*) AS c \
                 FROM item_tags it \
                 JOIN tags t ON t.tag_id = it.tag_id \
                 JOIN items i ON i.item_id = it.item_id \
                 WHERE i.trashed_at IS NULL{} \
                 GROUP BY t.tag_id",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        while let Some(r) = rows.next().map_err(|e| e.to_string())? {
            let name: String = r.get(0).unwrap_or_default();
            let tag_type: String = r.get(1).unwrap_or_default();
            let count: u64 = r.get::<_, i64>(2).unwrap_or(0) as u64;

            unique_tags += 1;
            total_tag_links += count;

            match tag_type.as_str() {
                "artist" => {
                    if !STATS_ARTIST_DENY.contains(&name.as_str()) {
                        unique_artists += 1;
                        artists_all.push(NamedCount { name, count });
                    }
                    continue;
                }
                "species" => {
                    if !STATS_SPECIES_DENY.contains(&name.as_str()) {
                        species_all.push(NamedCount {
                            name: name.clone(),
                            count,
                        });
                    }
                }
                "character" => {
                    characters_all.push(NamedCount { name, count });
                    continue;
                }
                "general" if !STATS_BOILERPLATE_TAGS.contains(&name.as_str()) => {
                    general_all.push(NamedCount {
                        name: name.clone(),
                        count,
                    });
                }
                _ => {}
            }

            if matches!(tag_type.as_str(), "general" | "lore" | "copyright" | "species")
                && name.len() >= 4
                && !STATS_BOILERPLATE_TAGS.contains(&name.as_str())
                && !name.chars().all(|c| c.is_ascii_digit())
            {
                if count >= 2 && count <= max_niche {
                    unusual_all.push(UnusualTagStat {
                        name,
                        tag_type,
                        count,
                    });
                } else if count == 1 {
                    one_off_all.push(UnusualTagStat {
                        name,
                        tag_type,
                        count,
                    });
                }
            }
        }
    }

    let avg_tags_per_item = if total_items > 0 {
        (total_tag_links as f64) / (total_items as f64)
    } else {
        0.0
    };

    let sort_top = |mut list: Vec<NamedCount>, limit: usize| -> Vec<NamedCount> {
        list.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        list.truncate(limit);
        list
    };
    let top_artists = sort_top(artists_all, 10);
    let top_species = sort_top(species_all, 8);
    let top_characters = sort_top(characters_all, 8);
    let top_general_tags = sort_top(general_all, 10);

    let type_rank = |t: &str| match t {
        "lore" => 3u8,
        "copyright" => 2,
        "species" => 2,
        _ => 1,
    };
    unusual_all.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| type_rank(&b.tag_type).cmp(&type_rank(&a.tag_type)))
            .then_with(|| b.name.len().cmp(&a.name.len()))
            .then_with(|| a.name.cmp(&b.name))
    });
    unusual_all.truncate(14);

    one_off_all.sort_by(|a, b| b.name.len().cmp(&a.name.len()).then_with(|| a.name.cmp(&b.name)));
    one_off_all.truncate(12);

    // ── Pass 3: Highlights (`most_tagged` + artists for up to 3 highlight posts) ──
    let pick_artist_for_item = |item_id: i64| -> String {
        let mut stmt = match conn.prepare(
            "SELECT t.name FROM item_tags it JOIN tags t ON t.tag_id = it.tag_id WHERE it.item_id = ?1 AND t.type = 'artist' ORDER BY t.name ASC",
        ) {
            Ok(s) => s,
            Err(_) => return "Unknown".to_string(),
        };
        let names: Vec<String> = stmt
            .query_map(params![item_id], |r| r.get::<_, String>(0))
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|n| !STATS_ARTIST_DENY.contains(&n.as_str()))
            .collect();
        if names.is_empty() {
            "Unknown".to_string()
        } else {
            names.join(", ")
        }
    };

    let highest_scored = best_score.map(|(item_id, source_id, value, ext)| HighlightPost {
        artist: pick_artist_for_item(item_id),
        item_id,
        source_id,
        value,
        ext,
    });

    let most_favorited = best_favs.map(|(item_id, source_id, value, ext)| HighlightPost {
        artist: pick_artist_for_item(item_id),
        item_id,
        source_id,
        value,
        ext,
    });

    let most_tagged = conn
        .query_row(
            &format!(
                "SELECT i.item_id, i.source_id, COUNT(it.tag_id) AS tc, COALESCE(i.ext, '') FROM items i JOIN item_tags it ON it.item_id = i.item_id WHERE i.trashed_at IS NULL{} GROUP BY i.item_id ORDER BY tc DESC, i.item_id DESC LIMIT 1",
                safe_filter
            ),
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)),
        )
        .ok()
        .map(|(item_id, source_id, value, ext)| HighlightPost {
            artist: pick_artist_for_item(item_id),
            item_id,
            source_id,
            value,
            ext,
        });

    let (media_bytes, thumb_cache_bytes, remote_cache_bytes) = match root {
        Some(r) => (
            dir_size_bytes(&r.join("media")),
            dir_size_bytes(&r.join(".cache").join("thumbs")),
            dir_size_bytes(&r.join(".cache").join("remote_media")),
        ),
        None => (db_media_bytes_est, 0, 0),
    };

    Ok(LibraryDetailedStats {
        total_items,
        total_images,
        total_gifs,
        total_videos,
        trashed_items,
        total_pools,
        unique_artists,
        unique_tags,
        avg_tags_per_item,
        avg_score,
        media_bytes,
        thumb_cache_bytes,
        remote_cache_bytes,
        rating_safe,
        rating_questionable,
        rating_explicit,
        by_format,
        by_source,
        added_by_month,
        created_by_year,
        top_artists,
        top_species,
        top_characters,
        top_general_tags,
        unusual_tags: unusual_all,
        one_off_tags: one_off_all,
        highest_scored,
        most_favorited,
        most_tagged,
        cached: false,
        computed_at: Some(Utc::now().to_rfc3339()),
        disk_usage_pending: false,
    })
}

/// Spawns a background thread keyed by `(root, safe_mode)` generation to compute disk sizes only
/// for directories whose `mtime` actually changed (so slow spinning HDDs never block opening Stats,
/// and concurrent Refresh / safeMode / library switches never strand the spinner or leak cross-library bytes).
fn spawn_background_disk_scan(
    app: AppHandle,
    root: PathBuf,
    safe_only: bool,
    base_entry: CachedStatsEntry,
    target_mtimes: DirMtimes,
    [scan_media, scan_thumbs, scan_remote]: [bool; 3],
) {
    let key = (root.clone(), safe_only);
    let my_gen = {
        let mut map = DISK_SCAN_GEN.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(key.clone()).or_insert(0);
        *entry += 1;
        *entry
    };

    std::thread::spawn(move || {
        let is_superseded = || {
            DISK_SCAN_GEN
                .lock()
                .ok()
                .and_then(|m| m.get(&key).copied())
                .is_some_and(|latest| latest != my_gen)
        };

        let mut updated = base_entry;
        if scan_media {
            if is_superseded() { return; }
            updated.stats.media_bytes = dir_size_bytes(&root.join("media"));
            updated.fingerprint.dirs.media_mtime = target_mtimes.media_mtime;
        }
        if scan_thumbs {
            if is_superseded() { return; }
            updated.stats.thumb_cache_bytes = dir_size_bytes(&root.join(".cache").join("thumbs"));
            updated.fingerprint.dirs.thumb_mtime = target_mtimes.thumb_mtime;
        }
        if scan_remote {
            if is_superseded() { return; }
            updated.stats.remote_cache_bytes = dir_size_bytes(&root.join(".cache").join("remote_media"));
            updated.fingerprint.dirs.remote_mtime = target_mtimes.remote_mtime;
        }
        if is_superseded() {
            return;
        }

        updated.fingerprint.disk_measured = true;
        updated.stats.disk_usage_pending = false;

        if let Ok(mut cache) = STATS_MEM_CACHE.lock() {
            cache.insert((root.clone(), safe_only), updated.clone());
        }
        write_db_stats_cache(&root, safe_only, &updated);

        let _ = app.emit(
            "stats-storage-updated",
            StatsStorageUpdate {
                safe_mode: safe_only,
                library_root: root.to_string_lossy().to_string(),
                media_bytes: updated.stats.media_bytes,
                thumb_cache_bytes: updated.stats.thumb_cache_bytes,
                remote_cache_bytes: updated.stats.remote_cache_bytes,
            },
        );
    });
}

#[tauri::command]
pub async fn get_library_detailed_stats(
    app: AppHandle,
    safe_mode: Option<bool>,
    force_refresh: Option<bool>,
) -> Result<LibraryDetailedStats, String> {
    let safe_only = safe_mode.unwrap_or(false);
    let force = force_refresh.unwrap_or(false);
    let app_for_bg = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        // O(1) directory mtime checks before opening SQLite (3 stat calls, never walks 30k+ files)
        let root = get_root(&app)?;
        let cur_mtimes = read_dir_mtimes(&root);

        let (_root, conn) = open_reader_for_app(&app)?;
        let db_fp = compute_db_fingerprint(&conn, safe_only)?;

        // Load best available cached entry (in-memory first, then SQLite stats_cache)
        let prev_entry: Option<CachedStatsEntry> = STATS_MEM_CACHE
            .lock()
            .ok()
            .and_then(|c| c.get(&(root.clone(), safe_only)).cloned())
            .or_else(|| read_db_stats_cache(&conn, safe_only));

        if !force {
            if let Some(prev) = prev_entry.as_ref() {
                if prev.fingerprint.db == db_fp {
                    let scan_media = !prev.fingerprint.disk_measured
                        || prev.fingerprint.dirs.media_mtime != cur_mtimes.media_mtime;
                    let scan_thumbs = !prev.fingerprint.disk_measured
                        || prev.fingerprint.dirs.thumb_mtime != cur_mtimes.thumb_mtime;
                    let scan_remote = !prev.fingerprint.disk_measured
                        || prev.fingerprint.dirs.remote_mtime != cur_mtimes.remote_mtime;

                    let mut cached_stats = prev.stats.clone();
                    cached_stats.cached = true;
                    let needs_disk = scan_media || scan_thumbs || scan_remote;
                    cached_stats.disk_usage_pending = needs_disk;

                    if let Ok(mut cache) = STATS_MEM_CACHE.lock() {
                        cache.insert((root.clone(), safe_only), prev.clone());
                    }
                    drop(conn);

                    if needs_disk {
                        spawn_background_disk_scan(
                            app_for_bg,
                            root,
                            safe_only,
                            prev.clone(),
                            cur_mtimes,
                            [scan_media, scan_thumbs, scan_remote],
                        );
                    }
                    return Ok(cached_stats);
                }
            }
        }

        let started = std::time::Instant::now();
        let mut stats = compute_library_detailed_stats(&conn, None, safe_only)?;
        drop(conn);

        // Reuse any cached directory sizes whose mtime hasn't changed; defer changed dirs to background thread
        let (scan_media, scan_thumbs, scan_remote, entry_dirs, disk_measured) = match prev_entry {
            Some(prev) if !force && prev.fingerprint.disk_measured => {
                let sm = prev.fingerprint.dirs.media_mtime != cur_mtimes.media_mtime;
                let st = prev.fingerprint.dirs.thumb_mtime != cur_mtimes.thumb_mtime;
                let sr = prev.fingerprint.dirs.remote_mtime != cur_mtimes.remote_mtime;
                if !sm || prev.stats.media_bytes > 0 {
                    stats.media_bytes = prev.stats.media_bytes;
                }
                stats.thumb_cache_bytes = prev.stats.thumb_cache_bytes;
                stats.remote_cache_bytes = prev.stats.remote_cache_bytes;
                (sm, st, sr, prev.fingerprint.dirs, !(sm || st || sr))
            }
            Some(prev) => {
                if prev.stats.media_bytes > 0 {
                    stats.media_bytes = prev.stats.media_bytes;
                }
                stats.thumb_cache_bytes = prev.stats.thumb_cache_bytes;
                stats.remote_cache_bytes = prev.stats.remote_cache_bytes;
                (true, true, true, prev.fingerprint.dirs, false)
            }
            None => (true, true, true, DirMtimes::default(), false),
        };

        let needs_disk = scan_media || scan_thumbs || scan_remote;
        stats.cached = false;
        stats.disk_usage_pending = needs_disk;
        stats.computed_at = Some(Utc::now().to_rfc3339());

        let entry = CachedStatsEntry {
            fingerprint: StatsFingerprint {
                db: db_fp,
                dirs: if needs_disk { entry_dirs } else { cur_mtimes },
                disk_measured,
            },
            stats: stats.clone(),
        };
        if let Ok(mut cache) = STATS_MEM_CACHE.lock() {
            cache.insert((root.clone(), safe_only), entry.clone());
        }
        write_db_stats_cache(&root, safe_only, &entry);
        record_diagnostic_event(
            "stats",
            started.elapsed().as_millis() as u64,
            format!(
                "computed detailed stats for {} items (safe_mode={}, disk_pending={})",
                stats.total_items, safe_only, needs_disk
            ),
        );

        if needs_disk {
            spawn_background_disk_scan(
                app_for_bg,
                root,
                safe_only,
                entry,
                cur_mtimes,
                [scan_media, scan_thumbs, scan_remote],
            );
        }

        Ok(stats)
    })
    .await
    .map_err(|e| e.to_string())?
}
