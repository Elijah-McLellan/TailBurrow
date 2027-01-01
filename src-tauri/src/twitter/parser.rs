//! Pure parsers for X/Twitter Bookmarks GraphQL payloads, timestamps, media URLs, and DOM fallback.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

pub const X_BASE_URL: &str = "https://x.com";
pub const X_BOOKMARKS_URL: &str = "https://x.com/i/bookmarks";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwitterMediaAttachment {
    pub media_url: String,
    pub ext: String,
    pub is_video: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedBookmarkTweet {
    pub tweet_id: String,
    pub author_handle: String,
    pub created_at_iso: String,
    pub tweet_url: String,
    pub hashtags: Vec<String>,
    pub attachments: Vec<TwitterMediaAttachment>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct TwitterAuthStatus {
    #[serde(default)]
    pub logged_in: bool,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct TwitterDomTweet {
    #[serde(default)]
    pub tweet_id: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub images: Vec<String>,
}

pub fn sanitize_twitter_handle(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .trim_start_matches('@')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if clean.is_empty() || clean.len() > 30 {
        None
    } else {
        Some(clean.to_lowercase())
    }
}

/// Converts Twitter's `"Wed Oct 10 20:19:24 +0000 2018"` (or ISO-8601) timestamp into ISO-8601 UTC.
pub fn parse_twitter_date_to_iso(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Utc::now().to_rfc3339();
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return dt.with_timezone(&Utc).to_rfc3339();
    }
    if let Ok(dt) = DateTime::parse_from_str(trimmed, "%a %b %d %H:%M:%S %z %Y") {
        return dt.with_timezone(&Utc).to_rfc3339();
    }
    Utc::now().to_rfc3339()
}

/// Upgrades a `pbs.twimg.com` photo URL to original resolution (`name=orig`) and extracts a clean extension.
pub fn upgrade_twimg_photo_url(raw_url: &str) -> Option<(String, String)> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || !trimmed.starts_with("http") {
        return None;
    }
    let parsed = tauri::Url::parse(trimmed).ok()?;
    let mut format_param: Option<String> = None;
    let mut other_params: Vec<(String, String)> = Vec::new();
    for (k, v) in parsed.query_pairs() {
        if k.eq_ignore_ascii_case("format") {
            format_param = Some(v.to_lowercase());
        } else if !k.eq_ignore_ascii_case("name") {
            other_params.push((k.into_owned(), v.into_owned()));
        }
    }

    let path = parsed.path();
    let path_ext = path
        .rsplit('/')
        .next()
        .and_then(|seg| seg.rsplit_once('.'))
        .map(|(_, e)| e.to_lowercase())
        .filter(|e| matches!(e.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif"));

    let ext = format_param
        .clone()
        .or(path_ext)
        .unwrap_or_else(|| "jpg".to_string());
    let clean_ext = if ext == "jpeg" { "jpg".to_string() } else { ext };

    let mut rebuilt = parsed.clone();
    rebuilt.set_query(None);
    {
        let mut qp = rebuilt.query_pairs_mut();
        for (k, v) in other_params {
            qp.append_pair(&k, &v);
        }
        if format_param.is_some() {
            qp.append_pair("format", &clean_ext);
        }
        qp.append_pair("name", "orig");
    }
    Some((rebuilt.to_string(), clean_ext))
}

fn pick_best_mp4_variant(media_obj: &Value) -> Option<String> {
    let variants = media_obj
        .get("video_info")?
        .get("variants")?
        .as_array()?;
    let mut best: Option<(i64, String)> = None;
    for v in variants {
        let ct = v.get("content_type").and_then(|x| x.as_str()).unwrap_or("");
        if !ct.eq_ignore_ascii_case("video/mp4") {
            continue;
        }
        let Some(url) = v.get("url").and_then(|x| x.as_str()) else {
            continue;
        };
        if !url.starts_with("http") {
            continue;
        }
        let bitrate = v.get("bitrate").and_then(|x| x.as_i64()).unwrap_or(0);
        if best.as_ref().is_none_or(|(b, _)| bitrate >= *b) {
            best = Some((bitrate, url.to_string()));
        }
    }
    best.map(|(_, u)| u)
}

fn extract_tweet_from_result_obj(obj: &Value) -> Option<ParsedBookmarkTweet> {
    // Unwrap TweetWithVisibilityResults wrapper when present
    let tweet = if obj.get("__typename").and_then(|v| v.as_str()) == Some("TweetWithVisibilityResults") {
        obj.get("tweet")?
    } else {
        obj
    };

    let legacy = tweet.get("legacy")?;
    let tweet_id = tweet
        .get("rest_id")
        .and_then(|v| v.as_str())
        .or_else(|| legacy.get("id_str").and_then(|v| v.as_str()))?
        .trim()
        .to_string();
    if tweet_id.is_empty() || !tweet_id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }

    let user_result = tweet
        .get("core")
        .and_then(|c| c.get("user_results"))
        .and_then(|u| u.get("result"));
    let raw_handle = user_result
        .and_then(|u| u.get("legacy"))
        .and_then(|l| l.get("screen_name"))
        .and_then(|s| s.as_str())
        .or_else(|| {
            user_result
                .and_then(|u| u.get("core"))
                .and_then(|c| c.get("screen_name"))
                .and_then(|s| s.as_str())
        })
        .unwrap_or("unknown");
    let author_handle = sanitize_twitter_handle(raw_handle).unwrap_or_else(|| "unknown".into());

    let created_at_iso = legacy
        .get("created_at")
        .and_then(|v| v.as_str())
        .map(parse_twitter_date_to_iso)
        .unwrap_or_else(|| Utc::now().to_rfc3339());

    let hashtags: Vec<String> = legacy
        .get("entities")
        .and_then(|e| e.get("hashtags"))
        .and_then(|h| h.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.get("text").and_then(|t| t.as_str()))
                .map(|s| s.trim().to_lowercase().replace(' ', "_"))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let media_arr = legacy
        .get("extended_entities")
        .and_then(|e| e.get("media"))
        .and_then(|m| m.as_array())
        .or_else(|| {
            legacy
                .get("entities")
                .and_then(|e| e.get("media"))
                .and_then(|m| m.as_array())
        })?;

    let mut attachments = Vec::new();
    for m in media_arr {
        let mtype = m.get("type").and_then(|v| v.as_str()).unwrap_or("photo");
        if mtype == "video" || mtype == "animated_gif" {
            if let Some(mp4_url) = pick_best_mp4_variant(m) {
                attachments.push(TwitterMediaAttachment {
                    media_url: mp4_url,
                    ext: "mp4".into(),
                    is_video: true,
                });
            }
        } else if let Some(raw_url) = m.get("media_url_https").and_then(|v| v.as_str()) {
            if let Some((orig_url, ext)) = upgrade_twimg_photo_url(raw_url) {
                attachments.push(TwitterMediaAttachment {
                    media_url: orig_url,
                    ext,
                    is_video: false,
                });
            }
        }
    }

    if attachments.is_empty() {
        return None;
    }

    Some(ParsedBookmarkTweet {
        tweet_url: format!("{}/{}/status/{}", X_BASE_URL, author_handle, tweet_id),
        tweet_id,
        author_handle,
        created_at_iso,
        hashtags,
        attachments,
    })
}

fn walk_for_tweets(val: &Value, seen_ids: &mut HashSet<String>, out: &mut Vec<ParsedBookmarkTweet>) {
    match val {
        Value::Object(map) => {
            if let Some(tr) = map.get("tweet_results") {
                if let Some(res) = tr.get("result") {
                    if let Some(parsed) = extract_tweet_from_result_obj(res) {
                        if seen_ids.insert(parsed.tweet_id.clone()) {
                            out.push(parsed);
                        }
                    }
                }
            }
            for (k, v) in map {
                // Skip quoted tweets so we don't accidentally scrape someone else's quoted media
                if k == "quoted_status_result" {
                    continue;
                }
                walk_for_tweets(v, seen_ids, out);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                walk_for_tweets(item, seen_ids, out);
            }
        }
        _ => {}
    }
}

/// Parses an X/Twitter Bookmarks GraphQL JSON body into deduplicated tweets with media attachments.
pub fn parse_bookmarks_graphql(raw_json: &str) -> Vec<ParsedBookmarkTweet> {
    let Ok(root) = serde_json::from_str::<Value>(raw_json) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    walk_for_tweets(&root, &mut seen, &mut out);
    out
}

/// Converts DOM-scraped tweet fallback objects into `ParsedBookmarkTweet` entries.
pub fn parse_dom_tweets(dom_tweets: Vec<TwitterDomTweet>) -> Vec<ParsedBookmarkTweet> {
    let mut out = Vec::new();
    for dt in dom_tweets {
        if dt.tweet_id.is_empty() || !dt.tweet_id.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let author = sanitize_twitter_handle(&dt.author).unwrap_or_else(|| "unknown".into());
        let attachments: Vec<TwitterMediaAttachment> = dt
            .images
            .iter()
            .filter_map(|u| upgrade_twimg_photo_url(u))
            .map(|(media_url, ext)| TwitterMediaAttachment {
                media_url,
                ext,
                is_video: false,
            })
            .collect();
        if attachments.is_empty() {
            continue;
        }
        out.push(ParsedBookmarkTweet {
            tweet_url: format!("{}/{}/status/{}", X_BASE_URL, author, dt.tweet_id),
            tweet_id: dt.tweet_id,
            author_handle: author,
            created_at_iso: parse_twitter_date_to_iso(&dt.created_at),
            hashtags: Vec::new(),
            attachments,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_twitter_dates_to_iso() {
        assert_eq!(
            parse_twitter_date_to_iso("Wed Oct 10 20:19:24 +0000 2018"),
            "2018-10-10T20:19:24+00:00"
        );
        assert_eq!(
            parse_twitter_date_to_iso("2026-12-25T15:30:00Z"),
            "2026-12-25T15:30:00+00:00"
        );
    }

    #[test]
    fn upgrades_twimg_urls_to_orig_and_cleans_ext() {
        let (u1, e1) = upgrade_twimg_photo_url(
            "https://pbs.twimg.com/media/AbCdEfG?format=png&name=small",
        )
        .unwrap();
        assert!(u1.contains("format=png"));
        assert!(u1.contains("name=orig"));
        assert_eq!(e1, "png");

        let (u2, e2) = upgrade_twimg_photo_url("https://pbs.twimg.com/media/AbCd.jpeg").unwrap();
        assert!(u2.ends_with("?name=orig"));
        assert_eq!(e2, "jpg");
    }

    #[test]
    fn parses_graphql_bookmarks_photos_videos_and_skips_quoted() {
        let payload = r#"{
          "data": {
            "bookmark_timeline_v2": {
              "timeline": {
                "instructions": [{
                  "entries": [{
                    "content": {
                      "itemContent": {
                        "tweet_results": {
                          "result": {
                            "rest_id": "190000001",
                            "core": { "user_results": { "result": { "legacy": { "screen_name": "CoolArtist" } } } },
                            "legacy": {
                              "created_at": "Fri Dec 25 18:00:00 +0000 2026",
                              "entities": { "hashtags": [{ "text": "FurryArt" }] },
                              "extended_entities": {
                                "media": [
                                  { "type": "photo", "media_url_https": "https://pbs.twimg.com/media/Img1.png" },
                                  {
                                    "type": "video",
                                    "video_info": {
                                      "variants": [
                                        { "content_type": "application/x-mpegURL", "url": "https://video.twimg.com/a.m3u8" },
                                        { "content_type": "video/mp4", "bitrate": 432000, "url": "https://video.twimg.com/low.mp4" },
                                        { "content_type": "video/mp4", "bitrate": 2176000, "url": "https://video.twimg.com/high.mp4" }
                                      ]
                                    }
                                  }
                                ]
                              }
                            },
                            "quoted_status_result": {
                              "result": {
                                "rest_id": "190000099",
                                "core": { "user_results": { "result": { "legacy": { "screen_name": "QuotedUser" } } } },
                                "legacy": {
                                  "extended_entities": {
                                    "media": [{ "type": "photo", "media_url_https": "https://pbs.twimg.com/media/Quoted.jpg" }]
                                  }
                                }
                              }
                            }
                          }
                        }
                      }
                    }
                  }]
                }]
              }
            }
          }
        }"#;

        let tweets = parse_bookmarks_graphql(payload);
        assert_eq!(tweets.len(), 1);
        let t = &tweets[0];
        assert_eq!(t.tweet_id, "190000001");
        assert_eq!(t.author_handle, "coolartist");
        assert_eq!(t.created_at_iso, "2026-12-25T18:00:00+00:00");
        assert_eq!(t.hashtags, vec!["furryart"]);
        assert_eq!(t.attachments.len(), 2);
        assert!(!t.attachments[0].is_video);
        assert_eq!(t.attachments[0].ext, "png");
        assert!(t.attachments[0].media_url.contains("name=orig"));
        assert!(t.attachments[1].is_video);
        assert_eq!(t.attachments[1].ext, "mp4");
        assert_eq!(t.attachments[1].media_url, "https://video.twimg.com/high.mp4");
    }
}
