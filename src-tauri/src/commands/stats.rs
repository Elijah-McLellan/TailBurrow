//! Library analytics queries (top artists, unusual tags, monthly trends, cache size) with SQLite caching.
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
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct StatsFingerprint {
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
    #[serde(default)]
    thumb_entries: u64,
    #[serde(default)]
    remote_entries: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedStatsEntry {
    fingerprint: StatsFingerprint,
    stats: LibraryDetailedStats,
}

static STATS_MEM_CACHE: LazyLock<Mutex<HashMap<(PathBuf, bool), CachedStatsEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn dir_entry_count(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|rd| rd.count() as u64)
        .unwrap_or(0)
}

fn compute_stats_fingerprint(
    conn: &Connection,
    thumb_entries: u64,
    remote_entries: u64,
    safe_mode: bool,
) -> Result<StatsFingerprint, String> {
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
            "SELECT COUNT(DISTINCT pp.pool_id) FROM post_pools pp JOIN items i ON i.source='e621' AND i.source_id = pp.source_id WHERE i.trashed_at IS NULL AND i.rating = 's'",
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

    Ok(StatsFingerprint {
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
        thumb_entries,
        remote_entries,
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
    // Clean up legacy JSON cache files in .cache/ now that stats cache lives in SQLite.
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

pub(super) fn compute_library_detailed_stats(
    conn: &Connection,
    root: Option<&std::path::Path>,
    safe_mode: bool,
) -> Result<LibraryDetailedStats, String> {
    let safe_filter = if safe_mode { " AND i.rating = 's'" } else { "" };

    let total_items: u64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM items i WHERE i.trashed_at IS NULL{}", safe_filter),
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())? as u64;

    let trashed_items: u64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM items i WHERE i.trashed_at IS NOT NULL{}", safe_filter),
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())? as u64;

    let total_pools: u64 = if safe_mode {
        conn.query_row(
            "SELECT COUNT(DISTINCT pp.pool_id) FROM post_pools pp JOIN items i ON i.source='e621' AND i.source_id = pp.source_id WHERE i.trashed_at IS NULL AND i.rating = 's'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as u64
    } else {
        conn.query_row("SELECT COUNT(DISTINCT pool_id) FROM post_pools", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0) as u64
    };

    // Ratings
    let mut rating_safe = 0u64;
    let mut rating_questionable = 0u64;
    let mut rating_explicit = 0u64;
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT LOWER(COALESCE(i.rating, 's')), COUNT(*) FROM items i WHERE i.trashed_at IS NULL{} GROUP BY LOWER(COALESCE(i.rating, 's'))",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            match row.0.as_str() {
                "s" | "safe" => rating_safe += row.1,
                "q" | "questionable" => rating_questionable += row.1,
                "e" | "explicit" => rating_explicit += row.1,
                _ => rating_safe += row.1,
            }
        }
    }

    // Formats & media type counts
    let mut total_images = 0u64;
    let mut total_gifs = 0u64;
    let mut total_videos = 0u64;
    let mut by_format = Vec::new();
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT LOWER(COALESCE(i.ext, 'unknown')), COUNT(*) FROM items i WHERE i.trashed_at IS NULL{} GROUP BY LOWER(COALESCE(i.ext, 'unknown')) ORDER BY COUNT(*) DESC",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))
            .map_err(|e| e.to_string())?;
        for (ext, count) in rows.flatten() {
            match ext.as_str() {
                "mp4" | "webm" | "mov" | "mkv" | "m4v" | "ogv" => total_videos += count,
                "gif" => total_gifs += count,
                "swf" => {}
                _ => total_images += count,
            }
            by_format.push(NamedCount {
                name: ext.to_uppercase(),
                count,
            });
        }
    }

    // Sources
    let mut by_source = Vec::new();
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT LOWER(COALESCE(i.source, 'local')), COUNT(*) FROM items i WHERE i.trashed_at IS NULL{} GROUP BY LOWER(COALESCE(i.source, 'local')) ORDER BY COUNT(*) DESC",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))
            .map_err(|e| e.to_string())?;
        for (src, count) in rows.flatten() {
            let label = match src.as_str() {
                "e621" => "e621".to_string(),
                "local" => "Local Import".to_string(),
                "furaffinity" => "FurAffinity".to_string(),
                other => other.to_string(),
            };
            by_source.push(NamedCount { name: label, count });
        }
    }

    // Avg score
    let avg_score: f64 = conn
        .query_row(
            &format!(
                "SELECT COALESCE(AVG(CAST(i.score_total AS REAL)), 0.0) FROM items i WHERE i.trashed_at IS NULL AND i.score_total IS NOT NULL{}",
                safe_filter
            ),
            [],
            |r| r.get(0),
        )
        .unwrap_or(0.0);

    // Unique tags, unique artists, avg tags/item
    let (unique_tags, total_tag_links): (u64, u64) = conn
        .query_row(
            &format!(
                "SELECT COUNT(DISTINCT it.tag_id), COUNT(*) FROM item_tags it JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL{}",
                safe_filter
            ),
            [],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )
        .unwrap_or((0, 0));

    let avg_tags_per_item = if total_items > 0 {
        (total_tag_links as f64) / (total_items as f64)
    } else {
        0.0
    };

    // Added by month (last 12 months with activity)
    let mut added_by_month = Vec::new();
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT substr(i.added_at, 1, 7) AS ym, COUNT(*) FROM items i WHERE i.trashed_at IS NULL AND length(i.added_at) >= 7{} GROUP BY ym ORDER BY ym DESC LIMIT 12",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok(MonthBucket { label: r.get(0)?, count: r.get::<_, i64>(1)? as u64 }))
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            added_by_month.push(row);
        }
        added_by_month.reverse();
    }

    // Original artwork year distribution (created_at)
    let mut created_by_year = Vec::new();
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT substr(i.created_at, 1, 4) AS yr, COUNT(*) FROM items i WHERE i.trashed_at IS NULL AND i.created_at IS NOT NULL AND length(i.created_at) >= 4{} GROUP BY yr ORDER BY yr DESC LIMIT 12",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok(MonthBucket { label: r.get(0)?, count: r.get::<_, i64>(1)? as u64 }))
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            if row.label.chars().all(|c| c.is_ascii_digit()) {
                created_by_year.push(row);
            }
        }
        created_by_year.reverse();
    }

    // Helper for top tags by type — push LIMIT into SQL so 34k+ libraries don't stream every tag into Rust.
    let query_top_by_type = |tag_type: &str, limit: usize, deny: &[&str]| -> Result<Vec<NamedCount>, String> {
        let fetch_limit = (limit + deny.len() + 8) as i64;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT t.name, COUNT(*) AS c FROM item_tags it JOIN tags t ON t.tag_id = it.tag_id JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL AND t.type = ?1{} GROUP BY t.tag_id ORDER BY c DESC, t.name ASC LIMIT ?2",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![tag_type, fetch_limit], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))
            .map_err(|e| e.to_string())?;
        let mut list = Vec::new();
        for (name, count) in rows.flatten() {
            if deny.contains(&name.as_str()) {
                continue;
            }
            list.push(NamedCount { name, count });
            if list.len() >= limit {
                break;
            }
        }
        Ok(list)
    };

    let unique_artists: u64 = {
        let deny_sql = STATS_ARTIST_DENY
            .iter()
            .map(|s| format!("'{}'", s))
            .collect::<Vec<_>>()
            .join(",");
        conn.query_row(
            &format!(
                "SELECT COUNT(DISTINCT t.tag_id) FROM item_tags it JOIN tags t ON t.tag_id = it.tag_id JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL AND t.type = 'artist' AND t.name NOT IN ({}){}",
                deny_sql, safe_filter
            ),
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as u64
    };

    let top_artists = query_top_by_type("artist", 10, STATS_ARTIST_DENY)?;
    let top_species = query_top_by_type("species", 8, &["mammal", "mammal_(disambiguation)"])?;
    let top_characters = query_top_by_type("character", 8, &[])?;
    let top_general_tags = query_top_by_type("general", 10, STATS_BOILERPLATE_TAGS)?;

    // Unusual / niche recurring tags & 1-of-1 deep cuts — filter with HAVING + LIMIT in SQL
    // so large libraries never stream tens of thousands of rows into Rust.
    let max_niche = ((total_items as f64) * 0.06).ceil().clamp(3.0, 12.0) as i64;
    let unusual_tags: Vec<UnusualTagStat> = {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT t.name, t.type, COUNT(*) AS c FROM item_tags it JOIN tags t ON t.tag_id = it.tag_id JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL AND length(t.name) >= 4 AND t.type IN ('general', 'lore', 'copyright', 'species'){} GROUP BY t.tag_id HAVING c BETWEEN 2 AND ?1 ORDER BY c DESC, CASE t.type WHEN 'lore' THEN 3 WHEN 'copyright' THEN 2 WHEN 'species' THEN 2 ELSE 1 END DESC, length(t.name) DESC, t.name ASC LIMIT 80",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![max_niche], |r| {
                Ok(UnusualTagStat {
                    name: r.get(0)?,
                    tag_type: r.get(1)?,
                    count: r.get::<_, i64>(2)? as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.flatten()
            .filter(|tag| {
                !STATS_BOILERPLATE_TAGS.contains(&tag.name.as_str())
                    && !tag.name.chars().all(|c| c.is_ascii_digit())
            })
            .take(14)
            .collect()
    };

    let one_off_tags: Vec<UnusualTagStat> = {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT t.name, t.type, COUNT(*) AS c FROM item_tags it JOIN tags t ON t.tag_id = it.tag_id JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL AND length(t.name) >= 4 AND t.type IN ('general', 'lore', 'copyright', 'species'){} GROUP BY t.tag_id HAVING c = 1 ORDER BY length(t.name) DESC, t.name ASC LIMIT 40",
                safe_filter
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(UnusualTagStat {
                    name: r.get(0)?,
                    tag_type: r.get(1)?,
                    count: r.get::<_, i64>(2)? as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.flatten()
            .filter(|tag| {
                !STATS_BOILERPLATE_TAGS.contains(&tag.name.as_str())
                    && !tag.name.chars().all(|c| c.is_ascii_digit())
            })
            .take(12)
            .collect()
    };

    // Highlights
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

    let highest_scored = conn
        .query_row(
            &format!(
                "SELECT i.item_id, i.source_id, COALESCE(i.score_total, 0), COALESCE(i.ext, '') FROM items i WHERE i.trashed_at IS NULL AND i.score_total IS NOT NULL{} ORDER BY i.score_total DESC, i.item_id DESC LIMIT 1",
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

    let most_favorited = conn
        .query_row(
            &format!(
                "SELECT i.item_id, i.source_id, COALESCE(i.fav_count, 0), COALESCE(i.ext, '') FROM items i WHERE i.trashed_at IS NULL AND i.fav_count IS NOT NULL{} ORDER BY i.fav_count DESC, i.item_id DESC LIMIT 1",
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
        None => (0, 0, 0),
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
        unusual_tags,
        one_off_tags,
        highest_scored,
        most_favorited,
        most_tagged,
        cached: false,
        computed_at: Some(Utc::now().to_rfc3339()),
    })
}

#[tauri::command]
pub async fn get_library_detailed_stats(
    app: AppHandle,
    safe_mode: Option<bool>,
    force_refresh: Option<bool>,
) -> Result<LibraryDetailedStats, String> {
    let safe_only = safe_mode.unwrap_or(false);
    let force = force_refresh.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        // Count cache entries before opening SQLite so we never walk directories while holding a DB connection
        let root = get_root(&app)?;
        let thumb_entries = dir_entry_count(&root.join(".cache").join("thumbs"));
        let remote_entries = dir_entry_count(&root.join(".cache").join("remote_media"));

        // Use a dedicated read-only SQLite connection so Stats never locks the shared DbPool
        // and never blocks UI queries or background sync writers.
        let (_root, conn) = open_reader_for_app(&app)?;
        let fp = compute_stats_fingerprint(&conn, thumb_entries, remote_entries, safe_only)?;

        if !force {
            // 1. Check in-memory cache first (< 1ms)
            if let Ok(cache) = STATS_MEM_CACHE.lock() {
                if let Some(entry) = cache.get(&(root.clone(), safe_only)) {
                    if entry.fingerprint == fp {
                        let mut cached_stats = entry.stats.clone();
                        cached_stats.cached = true;
                        return Ok(cached_stats);
                    }
                }
            }

            // 2. Check SQLite-persisted stats_cache table (< 2ms across app restarts, survives cache clears)
            if let Some(entry) = read_db_stats_cache(&conn, safe_only) {
                if entry.fingerprint == fp {
                    let mut cached_stats = entry.stats.clone();
                    cached_stats.cached = true;
                    if let Ok(mut cache) = STATS_MEM_CACHE.lock() {
                        cache.insert((root.clone(), safe_only), entry);
                    }
                    return Ok(cached_stats);
                }
            }
        }

        let started = std::time::Instant::now();
        let mut stats = compute_library_detailed_stats(&conn, None, safe_only)?;
        drop(conn);

        // Walk disk usage AFTER closing the SQLite connection.
        stats.media_bytes = dir_size_bytes(&root.join("media"));
        stats.thumb_cache_bytes = dir_size_bytes(&root.join(".cache").join("thumbs"));
        stats.remote_cache_bytes = dir_size_bytes(&root.join(".cache").join("remote_media"));
        stats.cached = false;
        stats.computed_at = Some(Utc::now().to_rfc3339());

        let entry = CachedStatsEntry {
            fingerprint: fp,
            stats: stats.clone(),
        };
        if let Ok(mut cache) = STATS_MEM_CACHE.lock() {
            cache.insert((root.clone(), safe_only), entry.clone());
        }
        write_db_stats_cache(&root, safe_only, &entry);
        record_diagnostic_event(
            "stats",
            started.elapsed().as_millis() as u64,
            format!("computed detailed stats for {} items (safe_mode={})", stats.total_items, safe_only),
        );

        Ok(stats)
    })
    .await
    .map_err(|e| e.to_string())?
}

