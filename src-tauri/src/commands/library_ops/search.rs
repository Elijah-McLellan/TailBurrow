//! Local search query compiler (`score:`, `~or`, `has:pool`, `parent:`, wildcards), `list_items`, and tag autocomplete.

use crate::commands::*;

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
    } else if let Some(val) = lower.strip_prefix("collection:") {
        let trimmed = val.trim();
        if trimmed.is_empty() {
            return None;
        }
        params_store.push(trimmed.to_string());
        let p = params_store.len();
        Some(format!(
            "EXISTS (SELECT 1 FROM collection_items ci JOIN collections c ON ci.collection_id = c.collection_id WHERE ci.item_id = i.item_id AND (c.slug = ?{p} OR LOWER(c.name) = ?{p}))"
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

pub(in crate::commands) fn build_list_items_where_clauses(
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
      let (where_clauses, params_store) =
          build_list_items_where_clauses(&rating_filter, &source_filter, &search_query, safe_only);

      let extra_where = if where_clauses.is_empty() {
          String::new()
      } else {
          format!(" AND {}", where_clauses.join(" AND "))
      };

      // --- 4. ORDERING ---
      let order_clause = match sort_order.as_str() {
          "score" => "ORDER BY i.score_total DESC, i.item_id DESC".to_string(),
          "favs" | "favcount" => "ORDER BY i.fav_count DESC, i.item_id DESC".to_string(),
          "random" => {
              let (mul, add) = random_shuffle_seed(offset == 0);
              format!("ORDER BY ((i.item_id * {} + {}) % 2147483647), i.item_id ASC", mul, add)
          }
          "newest" => "ORDER BY COALESCE(i.created_at, i.added_at) DESC, i.item_id DESC".to_string(),
          "oldest" => "ORDER BY COALESCE(i.created_at, i.added_at) ASC, i.item_id ASC".to_string(),
          _ => "ORDER BY i.added_at DESC, i.item_id DESC".to_string(), // Default: recently added to library
      };

      // Two-stage CTE guarantees SQLite ONLY computes tag/source GROUP_CONCAT subqueries
      // for the returned page (`limit` rows), never across the whole library before sorting.
      let sql = format!(
          r#"
          WITH page AS (
            SELECT
              i.item_id, i.source, i.source_id, i.remote_url, i.file_rel, i.ext,
              i.rating, i.fav_count, i.score_total, i.created_at, i.added_at
            FROM items i
            WHERE i.trashed_at IS NULL{extra_where}
            {order_clause}
            LIMIT {limit} OFFSET {offset}
          )
          SELECT
            p.item_id, p.source, p.source_id, p.remote_url, p.file_rel, p.ext,
            p.rating, p.fav_count, p.score_total, p.created_at, p.added_at,
            (SELECT GROUP_CONCAT(t.name || '$$' || t.type, char(9))
             FROM item_tags it
             JOIN tags t ON it.tag_id = t.tag_id
             WHERE it.item_id = p.item_id),
            (SELECT GROUP_CONCAT(s.url, char(9))
             FROM item_sources isrc
             JOIN sources s ON isrc.source_row_id = s.source_row_id
             WHERE isrc.item_id = p.item_id)
          FROM page p
          "#
      );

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


static RANDOM_SHUFFLE_SEED: LazyLock<Mutex<(i64, i64)>> = LazyLock::new(|| {
    let mut rng = rand::thread_rng();
    let mul: i64 = (rand::Rng::gen_range(&mut rng, 50_000..500_000_000) * 2) + 1;
    let add: i64 = rand::Rng::gen_range(&mut rng, 0..2_147_483_647);
    Mutex::new((mul, add))
});

pub(in crate::commands) fn random_shuffle_seed(refresh: bool) -> (i64, i64) {
    let mut guard = RANDOM_SHUFFLE_SEED.lock().unwrap_or_else(|e| e.into_inner());
    if refresh {
        let mut rng = rand::thread_rng();
        let mul: i64 = (rand::Rng::gen_range(&mut rng, 50_000..500_000_000) * 2) + 1;
        let add: i64 = rand::Rng::gen_range(&mut rng, 0..2_147_483_647);
        *guard = (mul, add);
    }
    *guard
}


#[derive(Serialize)]
pub struct TagSuggestion {
    pub name: String,
    pub tag_type: String,
    pub count: i64,
}

#[tauri::command]
pub async fn search_tags(
    app: AppHandle,
    prefix: String,
    limit: Option<u32>,
    safe_mode: Option<bool>,
) -> Result<Vec<TagSuggestion>, String> {
    let limit = limit.unwrap_or(10);
    let safe_only = safe_mode.unwrap_or(false);
    let prefix = prefix.trim().to_lowercase();
    if prefix.is_empty() {
        return Ok(vec![]);
    }

    tauri::async_runtime::spawn_blocking(move || {
        let (_root, conn) = open_reader_for_app(&app)?;
        let pattern = format!("{}%", escape_like_literal(&prefix));
        let sql = if safe_only {
            "SELECT t.name, t.type, COUNT(DISTINCT i.item_id) AS cnt \
             FROM tags t \
             JOIN item_tags it ON it.tag_id = t.tag_id \
             JOIN items i ON i.item_id = it.item_id \
             WHERE i.trashed_at IS NULL AND i.rating = 's' AND t.name LIKE ?1 ESCAPE '\\' \
             GROUP BY t.tag_id \
             ORDER BY cnt DESC, t.name ASC \
             LIMIT ?2"
        } else {
            "SELECT t.name, t.type, COUNT(DISTINCT i.item_id) AS cnt \
             FROM tags t \
             JOIN item_tags it ON it.tag_id = t.tag_id \
             JOIN items i ON i.item_id = it.item_id \
             WHERE i.trashed_at IS NULL AND t.name LIKE ?1 ESCAPE '\\' \
             GROUP BY t.tag_id \
             ORDER BY cnt DESC, t.name ASC \
             LIMIT ?2"
        };
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;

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

