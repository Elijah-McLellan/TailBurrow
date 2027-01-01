//! Native Twitter/X bookmarks sync engine and interactive browser login flow.

use super::db_ops::{
    handle_twitter_md5_duplicate, insert_twitter_item_tx, load_known_twitter_source_ids,
    NewTwitterItem,
};
use super::parser::{
    parse_bookmarks_graphql, parse_dom_tweets, sanitize_twitter_handle, ParsedBookmarkTweet,
    X_BOOKMARKS_URL,
};
use super::webview::{
    ensure_twitter_window, has_auth_token_cookie, navigate_and_wait, pop_captured_graphql,
    probe_auth_status, probe_dom_tweets, scroll_bookmarks_page, TwitterWebviewBridge,
    TWITTER_WINDOW_LABEL,
};
use super::{TwitterState, TwitterSyncStatus};
use crate::fa::parser::validate_media_payload;
use crate::{db, library};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const EARLY_STOP_CONSECUTIVE_KNOWN: u32 = 20;
const MAX_EMPTY_SCROLLS: u32 = 5;
const MAX_SCROLL_ROUNDS: u32 = 250;

struct TwitterSyncGuard {
    app: AppHandle,
    state: Arc<parking_lot::Mutex<TwitterSyncStatus>>,
}

impl Drop for TwitterSyncGuard {
    fn drop(&mut self) {
        let snapshot = {
            let mut s = self.state.lock();
            s.running = false;
            s.needs_user_action = false;
            s.clone()
        };
        let _ = self.app.emit("twitter-sync-progress", snapshot);
    }
}

fn emit_status(app: &AppHandle, state: &TwitterState) {
    let snapshot = state.status.lock().clone();
    let _ = app.emit("twitter-sync-progress", snapshot);
}

fn set_status_msg(app: &AppHandle, state: &TwitterState, msg: impl Into<String>, needs_user: bool) {
    {
        let mut s = state.status.lock();
        s.current_message = msg.into();
        s.needs_user_action = needs_user;
    }
    emit_status(app, state);
}

fn is_cancelled(state: &TwitterState, cancel_flag: &AtomicBool) -> bool {
    cancel_flag.load(Ordering::Relaxed) || state.should_cancel.load(Ordering::Relaxed)
}

async fn sleep_interruptible(
    total: Duration,
    state: &TwitterState,
    cancel_flag: &AtomicBool,
    bridge: &TwitterWebviewBridge,
) -> bool {
    let deadline = tokio::time::Instant::now() + total;
    while tokio::time::Instant::now() < deadline {
        if is_cancelled(state, cancel_flag) || bridge.is_window_closed() {
            return false;
        }
        let rem = deadline - tokio::time::Instant::now();
        tokio::time::sleep(rem.min(Duration::from_millis(80))).await;
    }
    !is_cancelled(state, cancel_flag) && !bridge.is_window_closed()
}

/// Interactive browser sign-in flow: opens the visible `"twitter-browser"` window to `x.com`,
/// waits for the user to finish logging in (supporting 2FA/passkeys without storing passwords),
/// persists session state in `.cache/twitter_webview`, and records the detected handle.
pub async fn run_login_flow(app: AppHandle) -> Result<Option<String>, String> {
    let state = app.state::<TwitterState>();
    let bridge = state.bridge.clone();
    let win = ensure_twitter_window(&app, &bridge, X_BOOKMARKS_URL)?;
    let _ = win.set_focus();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10 * 60);
    while tokio::time::Instant::now() < deadline {
        if bridge.is_window_closed() {
            return Err("Twitter/X login window was closed before sign-in completed.".into());
        }
        if let Ok(auth) = probe_auth_status(&win, &bridge).await {
            if auth.logged_in || has_auth_token_cookie(&win) {
                let clean_user = auth.username.as_deref().and_then(sanitize_twitter_handle);
                let _ = crate::secrets::set_secret("twitter_logged_in", "1");
                if let Some(ref u) = clean_user {
                    let _ = crate::secrets::set_secret("twitter_username", u);
                }
                let _ = app.emit("twitter-auth-updated", clean_user.clone());
                let _ = win.close();
                return Ok(clean_user);
            }
        }
        tokio::time::sleep(Duration::from_millis(1200)).await;
    }
    Err("Timed out waiting for Twitter/X sign-in.".into())
}

async fn stream_download_media(
    client: &reqwest::Client,
    url: &str,
    part_path: &Path,
    state: &TwitterState,
    cancel_flag: &AtomicBool,
) -> Result<String, String> {
    let mut resp = client
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .header("Referer", "https://x.com/")
        .send()
        .await
        .map_err(|e| format!("Network error downloading media: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Media download failed: HTTP {}", resp.status()));
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let mut file = fs::File::create(part_path).map_err(|e| e.to_string())?;
    let mut hasher = md5::Context::new();
    let mut head_buf = Vec::with_capacity(256);

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Stream error downloading media: {e}"))?
    {
        if is_cancelled(state, cancel_flag) {
            drop(file);
            let _ = fs::remove_file(part_path);
            return Err("Cancelled by user.".into());
        }
        if head_buf.len() < 256 {
            let take = (256 - head_buf.len()).min(chunk.len());
            head_buf.extend_from_slice(&chunk[..take]);
        }
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        hasher.consume(&chunk);
    }

    file.flush().map_err(|e| e.to_string())?;
    drop(file);

    if let Err(e) = validate_media_payload(&head_buf, content_type.as_deref()) {
        let _ = fs::remove_file(part_path);
        return Err(e);
    }

    Ok(format!("{:x}", hasher.compute()))
}

pub async fn run_sync(app: AppHandle, stop_after: u32, force_full_sync: bool) {
    let state = app.state::<TwitterState>();
    let bridge = state.bridge.clone();
    let cancel_flag = state.should_cancel.clone();

    {
        cancel_flag.store(false, Ordering::SeqCst);
        let mut s = state.status.lock();
        *s = TwitterSyncStatus {
            running: true,
            current_message: "Opening Twitter / X bookmarks…".into(),
            started_at: Some(chrono::Utc::now().to_rfc3339()),
            ..Default::default()
        };
    }
    emit_status(&app, &state);

    let _guard = TwitterSyncGuard {
        app: app.clone(),
        state: state.status.clone(),
    };

    let result = run_sync_inner(&app, &state, &bridge, &cancel_flag, stop_after, force_full_sync).await;

    if let Err(err) = result {
        let mut s = state.status.lock();
        if err != "Cancelled by user." {
            s.last_error = Some(err.clone());
            s.current_message = err;
        } else {
            s.current_message = "Stopped by user.".into();
        }
    }

    if let Some(win) = app.get_webview_window(TWITTER_WINDOW_LABEL) {
        let _ = win.close();
    }
}

async fn run_sync_inner(
    app: &AppHandle,
    state: &TwitterState,
    bridge: &Arc<TwitterWebviewBridge>,
    cancel_flag: &AtomicBool,
    stop_after: u32,
    force_full_sync: bool,
) -> Result<(), String> {
    let root: PathBuf = crate::commands::get_root(app)?;
    library::ensure_layout(&root)?;
    let media_dir = root.join("media");
    let tmp_dir = root.join(".cache").join("tmp");
    fs::create_dir_all(&media_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;

    let mut known_source_ids = {
        let conn = db::open(&library::db_path(&root))?;
        db::init_schema(&conn)?;
        load_known_twitter_source_ids(&conn)
    };

    let win = ensure_twitter_window(app, bridge, X_BOOKMARKS_URL)?;
    navigate_and_wait(&win, bridge, X_BOOKMARKS_URL, Duration::from_secs(20)).await?;

    // Wait for authenticated session if user needs to sign in
    let mut logged_in = false;
    let auth_deadline = tokio::time::Instant::now() + Duration::from_secs(10 * 60);
    while tokio::time::Instant::now() < auth_deadline {
        if is_cancelled(state, cancel_flag) {
            return Err("Cancelled by user.".into());
        }
        if bridge.is_window_closed() {
            return Err("Twitter/X browser window was closed.".into());
        }
        if let Ok(auth) = probe_auth_status(&win, bridge).await {
            if auth.logged_in || has_auth_token_cookie(&win) {
                let clean_user = auth.username.as_deref().and_then(sanitize_twitter_handle);
                let _ = crate::secrets::set_secret("twitter_logged_in", "1");
                if let Some(ref u) = clean_user {
                    let _ = crate::secrets::set_secret("twitter_username", u);
                    state.status.lock().username = Some(u.clone());
                }
                let _ = app.emit("twitter-auth-updated", clean_user);
                if !auth.url.contains("/i/bookmarks") {
                    navigate_and_wait(&win, bridge, X_BOOKMARKS_URL, Duration::from_secs(20)).await?;
                }
                logged_in = true;
                break;
            }
        }
        set_status_msg(
            app,
            state,
            "Please sign in to Twitter / X in the opened window to continue syncing…",
            true,
        );
        let _ = win.show();
        if !sleep_interruptible(Duration::from_millis(1200), state, cancel_flag, bridge).await {
            return Err("Cancelled by user.".into());
        }
    }
    if !logged_in {
        return Err("Timed out waiting for Twitter/X sign-in.".into());
    }

    set_status_msg(app, state, "Reading Twitter / X bookmarks…", false);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let mut seen_tweets_this_run: HashSet<String> = HashSet::new();
    let mut consecutive_known = 0u32;
    let mut empty_scrolls = 0u32;

    for _round in 0..MAX_SCROLL_ROUNDS {
        if is_cancelled(state, cancel_flag) {
            return Err("Cancelled by user.".into());
        }
        if bridge.is_window_closed() {
            return Err("Twitter/X browser window was closed.".into());
        }

        // Drain all captured Bookmarks GraphQL batches first (gives full MP4 videos + orig photos + dates)
        let mut batch: Vec<ParsedBookmarkTweet> = Vec::new();
        while let Ok(Some(raw_json)) = pop_captured_graphql(&win, bridge).await {
            for t in parse_bookmarks_graphql(&raw_json) {
                if seen_tweets_this_run.insert(t.tweet_id.clone()) {
                    batch.push(t);
                }
            }
        }

        // DOM fallback for any visible image tweets not yet seen via GraphQL
        if let Ok(dom_tweets) = probe_dom_tweets(&win, bridge).await {
            for t in parse_dom_tweets(dom_tweets) {
                if seen_tweets_this_run.insert(t.tweet_id.clone()) {
                    batch.push(t);
                }
            }
        }

        if batch.is_empty() {
            empty_scrolls += 1;
            if empty_scrolls >= MAX_EMPTY_SCROLLS {
                break;
            }
        } else {
            empty_scrolls = 0;
        }

        let mut hit_stop = false;
        for tweet in batch {
            for (idx, att) in tweet.attachments.iter().enumerate() {
                if is_cancelled(state, cancel_flag) {
                    return Err("Cancelled by user.".into());
                }
                let source_id = format!("{}_{}", tweet.tweet_id, idx + 1);
                {
                    let mut s = state.status.lock();
                    s.scanned += 1;
                }

                if known_source_ids.contains(&source_id) {
                    {
                        let mut s = state.status.lock();
                        s.skipped += 1;
                    }
                    consecutive_known += 1;
                    if !force_full_sync && consecutive_known >= EARLY_STOP_CONSECUTIVE_KNOWN {
                        hit_stop = true;
                        break;
                    }
                    continue;
                }

                consecutive_known = 0;
                set_status_msg(
                    app,
                    state,
                    format!("Downloading @{} tweet #{} ({}/{})…", tweet.author_handle, tweet.tweet_id, idx + 1, tweet.attachments.len()),
                    false,
                );

                let part_path = tmp_dir.join(format!("x_{}_{}.part", source_id, chrono::Utc::now().timestamp_millis()));
                let md5_hex = match stream_download_media(&client, &att.media_url, &part_path, state, cancel_flag).await {
                    Ok(h) => h,
                    Err(e) if e == "Cancelled by user." => return Err(e),
                    Err(e) => {
                        let _ = fs::remove_file(&part_path);
                        let mut s = state.status.lock();
                        s.errors += 1;
                        s.current_message = format!("Skipped {}: {}", source_id, e);
                        emit_status(app, state);
                        continue;
                    }
                };

                // Cross-source MD5 dedup: attach x.com source URL to existing e621/FA/local match
                let is_dup = {
                    let conn = db::open(&library::db_path(&root))?;
                    handle_twitter_md5_duplicate(&conn, &md5_hex, &tweet.tweet_url)?
                };
                if is_dup {
                    let _ = fs::remove_file(&part_path);
                    known_source_ids.insert(source_id);
                    let mut s = state.status.lock();
                    s.skipped_md5 += 1;
                    emit_status(app, state);
                    continue;
                }

                let mut filename = format!("{}_x_{}.{}", tweet.author_handle, source_id, att.ext);
                let mut dest_path = media_dir.join(&filename);
                let mut dup_n = 1u32;
                while dest_path.exists() {
                    filename = format!("{}_x_{}_dup{}.{}", tweet.author_handle, source_id, dup_n, att.ext);
                    dest_path = media_dir.join(&filename);
                    dup_n += 1;
                }

                fs::rename(&part_path, &dest_path).map_err(|e| e.to_string())?;
                let file_rel = format!("media/{}", filename);
                crate::commands::generate_and_save_thumb(&root, &file_rel);

                let insert_res = {
                    let mut conn = db::open(&library::db_path(&root))?;
                    insert_twitter_item_tx(
                        &mut conn,
                        &NewTwitterItem {
                            source_id: &source_id,
                            file_rel: &file_rel,
                            md5: &md5_hex,
                            ext: &att.ext,
                            remote_url: &att.media_url,
                            author_handle: &tweet.author_handle,
                            created_at_iso: &tweet.created_at_iso,
                            tweet_url: &tweet.tweet_url,
                            hashtags: &tweet.hashtags,
                        },
                    )
                };

                if let Err(e) = insert_res {
                    let _ = fs::remove_file(&dest_path);
                    let mut s = state.status.lock();
                    s.errors += 1;
                    s.current_message = format!("DB error on {}: {}", source_id, e);
                    emit_status(app, state);
                    continue;
                }

                known_source_ids.insert(source_id);
                let imported_now = {
                    let mut s = state.status.lock();
                    s.imported += 1;
                    s.imported
                };
                emit_status(app, state);

                if stop_after > 0 && imported_now >= stop_after {
                    hit_stop = true;
                    break;
                }
            }
            if hit_stop {
                break;
            }
        }

        if hit_stop {
            break;
        }

        set_status_msg(app, state, "Scrolling for more Twitter / X bookmarks…", false);
        let _ = scroll_bookmarks_page(&win);
        if !sleep_interruptible(Duration::from_millis(1800), state, cancel_flag, bridge).await {
            return Err("Cancelled by user.".into());
        }
    }

    let summary = {
        let s = state.status.lock();
        format!(
            "Done! Imported {}, skipped {} existing / {} duplicate MD5{}.",
            s.imported,
            s.skipped,
            s.skipped_md5,
            if s.errors > 0 { format!(", {} errors", s.errors) } else { String::new() }
        )
    };
    set_status_msg(app, state, summary, false);
    Ok(())
}
