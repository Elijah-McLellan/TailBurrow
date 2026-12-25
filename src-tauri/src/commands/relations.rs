//! Parent/child e621 post relation lookup and one-click download commands.
use super::*;
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize)]
pub struct RelatedPostDto {
    pub source_id: String,
    pub item_id: Option<i64>,
    pub in_library: bool,
    pub thumb_abs: Option<String>,
    pub file_abs: Option<String>,
    pub preview_url: Option<String>,
    pub ext: Option<String>,
    pub rating: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct PostRelationsDto {
    pub parent: Option<RelatedPostDto>,
    pub children: Vec<RelatedPostDto>,
}

enum LocalRelatedLookup {
    Visible(RelatedPostDto),
    HiddenBySafeMode,
    NotInLibrary,
}

fn lookup_local_related(
    conn: &Connection,
    root: &std::path::Path,
    cache_dir: &std::path::Path,
    e621_id: i64,
    safe_only: bool,
) -> LocalRelatedLookup {
    let row = conn
        .query_row(
            "SELECT item_id, file_rel, ext, rating FROM items WHERE source = 'e621' AND source_id = ?1 AND trashed_at IS NULL LIMIT 1",
            params![e621_id.to_string()],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .ok();
    match row {
        Some((item_id, file_rel, ext, rating)) => {
            if safe_only && rating.as_deref() != Some("s") {
                return LocalRelatedLookup::HiddenBySafeMode;
            }
            let thumb_abs = existing_thumb_abs(cache_dir, &file_rel);
            let file_abs = root
                .join(file_rel.replace('\\', "/"))
                .to_string_lossy()
                .to_string();
            LocalRelatedLookup::Visible(RelatedPostDto {
                source_id: e621_id.to_string(),
                item_id: Some(item_id),
                in_library: true,
                thumb_abs,
                file_abs: Some(file_abs),
                preview_url: None,
                ext,
                rating,
            })
        }
        None => LocalRelatedLookup::NotInLibrary,
    }
}

fn fetch_e621_posts_by_ids(ids: &[i64]) -> HashMap<i64, serde_json::Value> {
    let mut map = HashMap::new();
    if ids.is_empty() {
        return map;
    }
    let ids_csv = ids
        .iter()
        .take(30)
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let Ok(client) = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(8))
        .timeout(std::time::Duration::from_secs(12))
        .build()
    else {
        return map;
    };
    let mut req = client
        .get("https://e621.net/posts.json")
        .header(
            "User-Agent",
            concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (relations)"),
        )
        .query(&[
            ("tags", format!("id:{}", ids_csv)),
            ("limit", "40".to_string()),
            ("mode", "extended".to_string()),
        ]);
    if let Ok((user, key)) = load_e621_creds() {
        req = req.basic_auth(user, Some(key));
    }
    let Ok(resp) = req.send() else { return map };
    if !resp.status().is_success() {
        return map;
    }
    let Ok(json) = resp.json::<serde_json::Value>() else {
        return map;
    };
    for post in crate::e621::normalized_posts(&json) {
        if let Some(id) = post.get("id").and_then(|v| v.as_i64()) {
            map.insert(id, post);
        }
    }
    map
}

#[tauri::command]
pub async fn get_post_relations(
    app: AppHandle,
    item_id: i64,
    safe_mode: Option<bool>,
    fetch_remote: Option<bool>,
) -> Result<PostRelationsDto, String> {
    let safe_only = safe_mode.unwrap_or(false);
    let allow_remote = fetch_remote.unwrap_or(true);

    tauri::async_runtime::spawn_blocking(move || {
        let (root, conn) = open_reader_for_app(&app)?;
        let (source, source_id, mut parent_id, children_json): (
            String,
            String,
            Option<i64>,
            Option<String>,
        ) = match conn.query_row(
            "SELECT source, source_id, parent_id, children_json FROM items WHERE item_id = ?1",
            params![item_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        ) {
            Ok(row) => row,
            Err(_) => return Ok(PostRelationsDto::default()),
        };

        if source != "e621" {
            return Ok(PostRelationsDto::default());
        }
        let Ok(this_post_id) = source_id.parse::<i64>() else {
            return Ok(PostRelationsDto::default());
        };

        let mut child_ids: Vec<i64> = children_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<i64>>(s).ok())
            .unwrap_or_default();

        // On-demand relationship backfill for older synced posts whose relationships were not cached yet
        if children_json.is_none() && allow_remote {
            let fetched = fetch_e621_posts_by_ids(&[this_post_id]);
            if let Some(post) = fetched.get(&this_post_id) {
                let (p_id, c_ids) = crate::e621::extract_relationships(post);
                parent_id = p_id;
                child_ids = c_ids;
                let c_json = serde_json::to_string(&child_ids).unwrap_or_else(|_| "[]".into());
                if let Ok(wconn) = db::open(&library::db_path(&root)) {
                    let _ = wconn.execute(
                        "UPDATE items SET parent_id = ?1, children_json = ?2 WHERE item_id = ?3",
                        params![parent_id, c_json, item_id],
                    );
                }
            }
        }

        // Also discover local children whose parent_id points to this post
        if let Ok(mut stmt) = conn.prepare(
            "SELECT source_id FROM items WHERE source = 'e621' AND parent_id = ?1 AND trashed_at IS NULL",
        ) {
            if let Ok(rows) = stmt.query_map(params![this_post_id], |r| r.get::<_, String>(0)) {
                for sid in rows.flatten() {
                    if let Ok(cid) = sid.parse::<i64>() {
                        if cid != this_post_id && !child_ids.contains(&cid) {
                            child_ids.push(cid);
                        }
                    }
                }
            }
        }

        // Dedup and cap children
        let mut seen = HashSet::new();
        seen.insert(this_post_id);
        child_ids.retain(|id| seen.insert(*id));
        child_ids.truncate(24);

        let cache_dir = root.join(".cache").join("thumbs");
        let mut remote_needed: Vec<i64> = Vec::new();

        let mut parent_dto = if let Some(pid) = parent_id.filter(|&p| p != this_post_id) {
            match lookup_local_related(&conn, &root, &cache_dir, pid, safe_only) {
                LocalRelatedLookup::Visible(local) => Some(local),
                LocalRelatedLookup::HiddenBySafeMode => None,
                LocalRelatedLookup::NotInLibrary => {
                    remote_needed.push(pid);
                    Some(RelatedPostDto {
                        source_id: pid.to_string(),
                        item_id: None,
                        in_library: false,
                        thumb_abs: None,
                        file_abs: None,
                        preview_url: None,
                        ext: None,
                        rating: None,
                    })
                }
            }
        } else {
            None
        };

        let mut children_dtos: Vec<RelatedPostDto> = Vec::with_capacity(child_ids.len());
        for cid in &child_ids {
            match lookup_local_related(&conn, &root, &cache_dir, *cid, safe_only) {
                LocalRelatedLookup::Visible(local) => children_dtos.push(local),
                LocalRelatedLookup::HiddenBySafeMode => {}
                LocalRelatedLookup::NotInLibrary => {
                    remote_needed.push(*cid);
                    children_dtos.push(RelatedPostDto {
                        source_id: cid.to_string(),
                        item_id: None,
                        in_library: false,
                        thumb_abs: None,
                        file_abs: None,
                        preview_url: None,
                        ext: None,
                        rating: None,
                    });
                }
            }
        }
        drop(conn);

        // Batch-fetch remote previews for related posts not yet in the local library
        if allow_remote && !remote_needed.is_empty() {
            let remote_map = fetch_e621_posts_by_ids(&remote_needed);
            let enrich = |dto: &mut RelatedPostDto| -> bool {
                if dto.in_library {
                    return true;
                }
                let Ok(id_num) = dto.source_id.parse::<i64>() else {
                    return true;
                };
                if let Some(post) = remote_map.get(&id_num) {
                    let rating = post.get("rating").and_then(|v| v.as_str()).map(String::from);
                    if safe_only && rating.as_deref() != Some("s") {
                        return false;
                    }
                    dto.rating = rating;
                    dto.ext = post
                        .get("file")
                        .and_then(|f| f.get("ext"))
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    dto.preview_url = post
                        .get("preview")
                        .and_then(|p| p.get("url"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .or_else(|| {
                            post.get("sample")
                                .and_then(|p| p.get("url"))
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty())
                                .map(String::from)
                        });
                    true
                } else {
                    !safe_only
                }
            };

            if let Some(ref mut p) = parent_dto {
                if !enrich(p) {
                    parent_dto = None;
                }
            }
            children_dtos.retain_mut(enrich);
        } else if safe_only {
            if parent_dto.as_ref().is_some_and(|p| !p.in_library) {
                parent_dto = None;
            }
            children_dtos.retain(|c| c.in_library);
        }

        Ok(PostRelationsDto {
            parent: parent_dto,
            children: children_dtos,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn download_e621_post_by_id(app: AppHandle, post_id: i64) -> Result<Status, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let fetched = fetch_e621_posts_by_ids(&[post_id]);
        let post = fetched
            .get(&post_id)
            .ok_or_else(|| format!("Post #{} not found on e621 (or deleted/unavailable).", post_id))?;

        let file_url = post
            .get("file")
            .and_then(|f| f.get("url"))
            .and_then(|u| u.as_str())
            .filter(|u| !u.is_empty())
            .ok_or_else(|| format!("Post #{} has no downloadable file URL on e621.", post_id))?
            .to_string();
        let file_ext = post
            .get("file")
            .and_then(|f| f.get("ext"))
            .and_then(|u| u.as_str())
            .unwrap_or("jpg")
            .to_string();
        let file_md5 = post
            .get("file")
            .and_then(|f| f.get("md5"))
            .and_then(|u| u.as_str())
            .map(String::from);
        let tags_obj = post.get("tags").cloned().unwrap_or(serde_json::Value::Null);
        let vec_from = |k: &str| -> Vec<String> {
            tags_obj
                .get(k)
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default()
        };
        let sources: Vec<String> = post
            .get("sources")
            .and_then(|s| s.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let pools: Vec<i64> = post
            .get("pools")
            .and_then(|s| s.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
            .unwrap_or_default();
        let (parent_id, children) = crate::e621::extract_relationships(post);

        let input = E621PostInput {
            id: post_id,
            file_url,
            file_ext,
            file_md5,
            rating: post.get("rating").and_then(|v| v.as_str()).map(String::from),
            fav_count: post.get("fav_count").and_then(|v| v.as_i64()),
            score_total: post
                .get("score")
                .and_then(|s| s.get("total"))
                .and_then(|v| v.as_i64()),
            created_at: post.get("created_at").and_then(|v| v.as_str()).map(String::from),
            sources,
            tags: E621Tags {
                general: vec_from("general"),
                species: vec_from("species"),
                character: vec_from("character"),
                artist: vec_from("artist"),
                meta: vec_from("meta"),
                lore: vec_from("lore"),
                copyright: vec_from("copyright"),
            },
            pools: pools.clone(),
            parent_id,
            children,
        };

        let client = reqwest::blocking::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| e.to_string())?;
        download_and_insert_e621_post(&app, &client, &input, None)?;

        if !pools.is_empty() {
            let _ = tauri::async_runtime::block_on(sync_new_pools_to_cache(&app, &pools));
        }

        Ok(Status {
            ok: true,
            message: format!("Downloaded post #{} into library.", post_id),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}
