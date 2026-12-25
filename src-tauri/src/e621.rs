//! Compatibility adapter for e621's post API.
//!
//! In November 2026 e621 made the v2 response format the default for every post
//! endpoint: a bare array instead of `{ "posts": [...] }`, `files`/`stats`
//! groups instead of `file`/`score`, and flat tags unless `mode=extended`.
//! TailBurrow's commands and UI still speak the legacy layout, so requests opt
//! into `mode=extended` and read responses through `posts` / `normalize_post`.

use serde_json::{json, Value};

/// Extract posts from either the v2 bare array or the legacy `{ "posts": [...] }` envelope.
pub fn posts(json: &Value) -> Vec<Value> {
    match json {
        Value::Array(items) => items.clone(),
        Value::Object(_) => json
            .get("posts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Extract posts and map v2 posts onto the legacy field layout.
pub fn normalized_posts(json: &Value) -> Vec<Value> {
    posts(json).iter().map(normalize_post).collect()
}

fn or<'a>(preferred: &'a Value, fallback: &'a Value) -> &'a Value {
    if preferred.is_null() {
        fallback
    } else {
        preferred
    }
}

/// Map a v2 post onto the legacy layout (`file`, `preview`, `sample`, `score`,
/// `fav_count`, `is_favorited`, grouped `tags`). Legacy posts pass through.
pub fn normalize_post(post: &Value) -> Value {
    let Some(files) = post.get("files") else {
        return post.clone();
    };
    let stats = &post["stats"];
    let meta = &files["meta"];
    let original = &files["original"];
    let preview = &files["preview"];
    let sample = &files["sample"];

    // `mode=extended` provides grouped tags. A basic v2 response only has a flat
    // array, which is still usable as general tags.
    let tags = match post.get("tags") {
        Some(Value::Object(_)) => post["tags"].clone(),
        Some(Value::Array(tags)) => json!({ "general": tags }),
        _ => json!({}),
    };

    json!({
        "id": post["id"].clone(),
        "created_at": post["created_at"].clone(),
        "updated_at": post["updated_at"].clone(),
        "change_seq": post["change_seq"].clone(),
        "file": {
            "width": original["width"].clone(),
            "height": original["height"].clone(),
            "ext": meta["ext"].clone(),
            "size": meta["size"].clone(),
            "md5": meta["md5"].clone(),
            "url": original["url"].clone(),
        },
        "preview": {
            "width": preview["width"].clone(),
            "height": preview["height"].clone(),
            "url": or(&preview["jpg"], &preview["webp"]).clone(),
            "alt": preview["webp"].clone(),
        },
        "sample": {
            "has": meta["has_sample"].clone(),
            "width": sample["width"].clone(),
            "height": sample["height"].clone(),
            "url": or(&sample["jpg"], &sample["webp"]).clone(),
            "alt": sample["webp"].clone(),
        },
        "score": stats["score"].clone(),
        "fav_count": stats["fav_count"].clone(),
        "is_favorited": stats["is_favorited"].clone(),
        "tags": tags,
        "rating": post["rating"].clone(),
        "sources": post["sources"].clone(),
        "pools": post["pools"].clone(),
        "relationships": post["relationships"].clone(),
        "flags": post["flags"].clone(),
        "duration": post["duration"].clone(),
        "locked_tags": post["locked_tags"].clone(),
        "description": post["description"].clone(),
        "uploader_id": post["uploader_id"].clone(),
        "uploader_name": post["uploader_name"].clone(),
        "approver_id": post["approver_id"].clone(),
    })
}

/// Extract `(parent_id, children_ids)` from either a v1 or v2 e621 post JSON object.
pub fn extract_relationships(post: &Value) -> (Option<i64>, Vec<i64>) {
    let rel = match post.get("relationships") {
        Some(v) if v.is_object() => v,
        _ => return (None, Vec::new()),
    };
    let parent_id = rel
        .get("parent_id")
        .and_then(Value::as_i64)
        .filter(|&id| id > 0);
    let children = rel
        .get("children")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_i64)
                .filter(|&id| id > 0)
                .collect()
        })
        .unwrap_or_default();
    (parent_id, children)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v2_post() -> Value {
        json!([{
            "id": 42,
            "created_at": "2026-11-30T03:28:31.978-05:00",
            "rating": "s",
            "sources": ["https://example.com/x"],
            "pools": [7],
            "files": {
                "meta": {"md5": "abc", "ext": "png", "size": 10, "has_sample": true},
                "original": {"width": 100, "height": 50, "url": "https://static1.e621.net/x.png"},
                "preview": {
                    "width": 10, "height": 5,
                    "jpg": "https://static1.e621.net/p.jpg",
                    "webp": "https://static1.e621.net/p.webp"
                },
                "sample": {
                    "width": 20, "height": 10,
                    "jpg": "https://static1.e621.net/s.jpg",
                    "webp": "https://static1.e621.net/s.webp"
                }
            },
            "stats": {
                "score": {"up": 5, "down": -1, "total": 4},
                "fav_count": 3,
                "is_favorited": true
            },
            "tags": {
                "general": ["solo"], "artist": ["someone"], "copyright": [],
                "character": [], "species": [], "meta": [], "lore": []
            }
        }])
    }

    #[test]
    fn maps_v2_post_to_legacy_layout() {
        let posts = normalized_posts(&v2_post());
        let post = &posts[0];

        assert_eq!(post["file"]["url"], "https://static1.e621.net/x.png");
        assert_eq!(post["file"]["ext"], "png");
        assert_eq!(post["file"]["md5"], "abc");
        assert_eq!(post["file"]["width"], 100);
        assert_eq!(post["preview"]["url"], "https://static1.e621.net/p.jpg");
        assert_eq!(post["sample"]["url"], "https://static1.e621.net/s.jpg");
        assert_eq!(post["score"]["total"], 4);
        assert_eq!(post["fav_count"], 3);
        assert_eq!(post["is_favorited"], true);
        assert_eq!(post["tags"]["artist"][0], "someone");
        assert_eq!(post["pools"][0], 7);
        assert!(post.get("files").is_none());
    }

    #[test]
    fn passes_legacy_envelope_through() {
        let json = json!({"posts": [{"id": 1, "file": {"url": "u"}}]});
        let posts = normalized_posts(&json);
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["file"]["url"], "u");
        assert_eq!(posts[0]["id"], 1);
    }
}
