//! FurAffinity favorites sync engine using the visible Tauri webview session and streaming media downloads.

use super::db_ops::{handle_md5_duplicate, insert_fa_item_tx, load_known_fa_ids, NewFaItem};
use super::parser::{
    extract_clean_ext, map_fa_rating, normalize_fa_url, sanitize_fa_username,
    sanitize_filename_segment, FaGalleryItem, FA_BASE_URL,
};
use super::session::{
    build_cookie_header, load_gallery_page_with_user_gate, load_submission_page_with_user_gate,
    stream_download_reqwest, validate_and_hash_file, wait_for_authenticated_session,
};
use super::webview::{
    build_favorites_url, ensure_fa_window, inject_fa_cookies, navigate_and_wait,
    recycle_fa_window, FaWebviewBridge, FA_WINDOW_LABEL,
};
use super::{FAState, FASyncStatus};
use crate::{db, library};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const POLITE_DELAY_MS: u64 = 1200;
const EARLY_STOP_CONSECUTIVE_EXISTING: u32 = 25;
const MAX_PAGES: u32 = 500;
/// Recycle the webview process periodically so WebKitGTK/WebView2 never accumulates hundreds of
/// cached full-res pages or becomes unresponsive during large multi-hundred-post syncs.
const RECYCLE_EVERY_NAVS: u32 = 100;

/// RAII guard ensuring `FASyncStatus.running` & `needs_user_action` always reset on exit or panic.
struct FaSyncGuard {
    app: AppHandle,
    state: Arc<parking_lot::Mutex<FASyncStatus>>,
}

impl Drop for FaSyncGuard {
    fn drop(&mut self) {
        let snapshot = {
            let mut s = self.state.lock();
            s.running = false;
            s.needs_user_action = false;
            s.clone()
        };
        let _ = self.app.emit("fa-sync-progress", snapshot);
    }
}

pub(super) fn emit_status(app: &AppHandle, state: &FAState) {
    let snapshot = state.status.lock().clone();
    let _ = app.emit("fa-sync-progress", snapshot);
}

pub(super) fn set_status_msg(app: &AppHandle, state: &FAState, msg: impl Into<String>, needs_user: bool) {
    {
        let mut s = state.status.lock();
        s.current_message = msg.into();
        s.needs_user_action = needs_user;
    }
    emit_status(app, state);
}

pub(super) fn is_cancelled(state: &FAState, cancel_flag: &AtomicBool) -> bool {
    cancel_flag.load(Ordering::Relaxed) || state.should_cancel.load(Ordering::Relaxed)
}

pub(super) async fn sleep_interruptible(
    total: Duration,
    state: &FAState,
    cancel_flag: &AtomicBool,
    bridge: &FaWebviewBridge,
) -> bool {
    let deadline = tokio::time::Instant::now() + total;
    while tokio::time::Instant::now() < deadline {
        if is_cancelled(state, cancel_flag) || bridge.is_window_closed() {
            return false;
        }
        let rem = deadline - tokio::time::Instant::now();
        tokio::time::sleep(rem.min(Duration::from_millis(75))).await;
    }
    !is_cancelled(state, cancel_flag) && !bridge.is_window_closed()
}

/// Runs the FurAffinity favorites sync using the visible `"fa-browser"` Tauri webview.
pub async fn run_sync(
    app: AppHandle,
    cookie_a: Option<String>,
    cookie_b: Option<String>,
    target_username: Option<String>,
    stop_after: u32,
    force_full_sync: bool,
) {
    let state = app.state::<FAState>();
    let bridge = state.bridge.clone();
    let cancel_flag = state.should_cancel.clone();

    {
        cancel_flag.store(false, Ordering::SeqCst);
        let mut s = state.status.lock();
        *s = FASyncStatus {
            running: true,
            current_message: "Opening FurAffinity window...".into(),
            started_at: Some(chrono::Utc::now().to_rfc3339()),
            ..Default::default()
        };
    }
    emit_status(&app, &state);

    let _guard = FaSyncGuard {
        app: app.clone(),
        state: state.status.clone(),
    };

    let result = run_sync_inner(
        &app,
        &state,
        bridge,
        cancel_flag,
        cookie_a,
        cookie_b,
        target_username,
        stop_after,
        force_full_sync,
    )
    .await;

    if let Err(err_msg) = result {
        let mut s = state.status.lock();
        if err_msg.to_lowercase().contains("cancel") {
            s.current_message = "FurAffinity sync cancelled.".into();
        } else {
            s.last_error = Some(err_msg.clone());
            s.current_message = format!("Stopped: {}", err_msg);
        }
    }

    // Close the browser window cleanly when sync completes so it doesn't linger
    if let Some(win) = app.get_webview_window(FA_WINDOW_LABEL) {
        let _ = win.close();
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_sync_inner(
    app: &AppHandle,
    state: &FAState,
    bridge: Arc<FaWebviewBridge>,
    cancel_flag: Arc<AtomicBool>,
    cookie_a: Option<String>,
    cookie_b: Option<String>,
    target_username: Option<String>,
    stop_after: u32,
    force_full_sync: bool,
) -> Result<(), String> {
    let cfg = crate::config::load_config(app)?;
    let root_str = cfg.library_root.ok_or("Library root is not set.")?;
    let root_path = PathBuf::from(&root_str);
    library::ensure_layout(&root_path)?;

    let start_url = format!("{}/", FA_BASE_URL);
    let mut win = ensure_fa_window(app, bridge.clone(), &start_url)?;

    if let (Some(a), Some(b)) = (cookie_a, cookie_b) {
        set_status_msg(app, state, "Applying saved FurAffinity session cookies...", false);
        let _ = inject_fa_cookies(win.clone(), a, b).await;
        let _ = navigate_and_wait(&win, &bridge, &start_url, Duration::from_secs(30), &cancel_flag).await;
    }

    set_status_msg(app, state, "Checking FurAffinity login session...", false);
    let auth = wait_for_authenticated_session(app, state, &win, &bridge, &cancel_flag).await?;

    let effective_user = target_username
        .as_deref()
        .and_then(sanitize_fa_username)
        .or_else(|| {
            crate::secrets::get_secret("fa_target_username")
                .ok()
                .flatten()
                .and_then(|u| sanitize_fa_username(&u))
        })
        .or_else(|| auth.username.as_deref().and_then(sanitize_fa_username))
        .ok_or("Could not determine FurAffinity username. Set a target username in Settings -> Accounts.")?;

    {
        let mut s = state.status.lock();
        s.username = Some(effective_user.clone());
        s.needs_user_action = false;
        s.current_message = format!("Indexing existing library links for {}...", effective_user);
    }
    emit_status(app, state);

    // Preload ALL known FurAffinity submission IDs ONCE (direct FA items + e621/local posts
    // that already link to furaffinity.net/view/<id> or /full/<id>) so each favorites page can
    // skip already-archived posts instantly without opening their detail pages.
    let db_path = library::db_path(&root_path);
    let mut known_fa_ids: HashSet<String> = tauri::async_runtime::spawn_blocking(move || {
        let conn = db::open_reader(&db_path)?;
        load_known_fa_ids(&conn)
    })
    .await
    .map_err(|e| e.to_string())??;

    // Read cookies ONCE after login instead of calling GTK's nested main-loop cookie API on every post.
    let mut cached_cookie_header = build_cookie_header(&win, FA_BASE_URL).await;

    let http_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let mut next_page_url = build_favorites_url(&effective_user);
    let mut visited_pages: HashSet<String> = HashSet::new();
    let mut queued_ids: HashSet<String> = HashSet::new();
    let mut to_fetch: Vec<FaGalleryItem> = Vec::new();
    let mut consecutive_existing: u32 = 0;
    let mut page_no: u32 = 0;
    let mut navs_since_recycle: u32 = 0;
    let mut consecutive_nav_errors: u32 = 0;

    // ── Phase 1: Walk favorites pages & pre-filter against known_fa_ids ──
    'scan_pages: while page_no < MAX_PAGES {
        if is_cancelled(state, &cancel_flag) {
            return Err("Cancelled by user.".into());
        }
        if !visited_pages.insert(next_page_url.clone()) {
            break;
        }
        if navs_since_recycle >= RECYCLE_EVERY_NAVS {
            set_status_msg(
                app,
                state,
                "Refreshing FurAffinity browser window to keep memory low...",
                false,
            );
            win = recycle_fa_window(app, bridge.clone(), &next_page_url).await?;
            navs_since_recycle = 0;
            cached_cookie_header = build_cookie_header(&win, FA_BASE_URL).await;
        }

        page_no += 1;
        {
            let mut s = state.status.lock();
            s.pages_scanned = page_no;
            s.current_message = format!(
                "Scanning favorites page {} — {} new found so far...",
                page_no,
                to_fetch.len()
            );
        }
        emit_status(app, state);

        let gallery = match load_gallery_page_with_user_gate(
            app,
            state,
            &win,
            &bridge,
            &next_page_url,
            &cancel_flag,
        )
        .await
        {
            Ok(g) => {
                navs_since_recycle += 1;
                g
            }
            Err(e) if e.to_lowercase().contains("cancel") || e.contains("window was closed") => {
                return Err(e);
            }
            Err(_) => {
                set_status_msg(
                    app,
                    state,
                    format!("Refreshing FurAffinity browser window before retrying page {}...", page_no),
                    false,
                );
                win = recycle_fa_window(app, bridge.clone(), &next_page_url).await?;
                navs_since_recycle = 0;
                cached_cookie_header = build_cookie_header(&win, FA_BASE_URL).await;
                load_gallery_page_with_user_gate(
                    app,
                    state,
                    &win,
                    &bridge,
                    &next_page_url,
                    &cancel_flag,
                )
                .await?
            }
        };

        if gallery.is_restricted {
            return Err(
                "FurAffinity says this favorites page is restricted to registered users. Please sign in and retry."
                    .into(),
            );
        }
        if gallery.posts.is_empty() {
            break;
        }

        for item in gallery.posts {
            if is_cancelled(state, &cancel_flag) {
                return Err("Cancelled by user.".into());
            }
            if known_fa_ids.contains(&item.id) {
                {
                    let mut s = state.status.lock();
                    s.scanned += 1;
                    s.skipped_url += 1;
                }
                consecutive_existing += 1;
                if !force_full_sync && consecutive_existing >= EARLY_STOP_CONSECUTIVE_EXISTING {
                    emit_status(app, state);
                    break 'scan_pages;
                }
                continue;
            }
            consecutive_existing = 0;
            if queued_ids.insert(item.id.clone()) {
                state.status.lock().scanned += 1;
                to_fetch.push(item);
                if stop_after > 0 && to_fetch.len() >= stop_after as usize {
                    break 'scan_pages;
                }
            }
        }

        {
            let mut s = state.status.lock();
            s.current_message = format!(
                "Scanned {} {} — {} new to download ({} already in library)",
                page_no,
                if page_no == 1 { "page" } else { "pages" },
                to_fetch.len(),
                s.skipped_url
            );
        }
        emit_status(app, state);

        let Some(raw_next) = gallery.next_url.as_deref() else {
            break;
        };
        let resolved_next = normalize_fa_url(raw_next);
        if resolved_next.is_empty() {
            break;
        }
        next_page_url = resolved_next;

        // Gentle delay between favorites pages
        if !sleep_interruptible(Duration::from_millis(450), state, &cancel_flag, &bridge).await {
            return Err("Cancelled by user.".into());
        }
    }

    if to_fetch.is_empty() {
        set_status_msg(app, state, "Up to date — no new favorites found.", false);
        return Ok(());
    }

    // ── Phase 2: Scrape & download filtered candidates with exact progress ──
    let total_to_fetch = to_fetch.len() as u32;
    {
        let mut s = state.status.lock();
        s.total_to_fetch = total_to_fetch;
        s.processed = 0;
        s.download_started_at = Some(chrono::Utc::now().to_rfc3339());
        s.current_message = format!("Starting download of {} new favorites...", total_to_fetch);
    }
    emit_status(app, state);

    for (idx, item) in to_fetch.into_iter().enumerate() {
        if is_cancelled(state, &cancel_flag) {
            return Err("Cancelled by user.".into());
        }
        if stop_after > 0 && state.status.lock().imported >= stop_after {
            break;
        }

        // Periodically recycle the webview process so WebKitGTK/WebView2 stays snappy over
        // hundreds of pages and never freezes from accumulated back-forward page cache.
        if navs_since_recycle >= RECYCLE_EVERY_NAVS || consecutive_nav_errors >= 2 {
            set_status_msg(
                app,
                state,
                "Refreshing FurAffinity browser window to keep memory low...",
                false,
            );
            let view_url = format!("{}/view/{}/", FA_BASE_URL, item.id);
            win = recycle_fa_window(app, bridge.clone(), &view_url).await?;
            navs_since_recycle = 0;
            consecutive_nav_errors = 0;
            cached_cookie_header = build_cookie_header(&win, FA_BASE_URL).await;
        }

        let current_num = (idx + 1) as u32;
        set_status_msg(
            app,
            state,
            format!(
                "Fetching {}/{} — #{} ({})...",
                current_num, total_to_fetch, item.id, item.title
            ),
            false,
        );

        // Polite delay before navigating to submission page
        if !sleep_interruptible(
            Duration::from_millis(POLITE_DELAY_MS),
            state,
            &cancel_flag,
            &bridge,
        )
        .await
        {
            return Err("Cancelled by user.".into());
        }

        let view_url = format!("{}/view/{}/", FA_BASE_URL, item.id);
        let sub = match load_submission_page_with_user_gate(
            app,
            state,
            &win,
            &bridge,
            &view_url,
            &cancel_flag,
        )
        .await
        {
            Ok(s) => {
                consecutive_nav_errors = 0;
                navs_since_recycle += 1;
                s
            }
            Err(e) if e.to_lowercase().contains("cancel") || e.contains("window was closed") => {
                return Err(e);
            }
            Err(_) => {
                consecutive_nav_errors += 1;
                let mut s = state.status.lock();
                s.errors += 1;
                s.processed = current_num;
                drop(s);
                emit_status(app, state);
                continue;
            }
        };

        if sub.is_system_message {
            let mut s = state.status.lock();
            s.errors += 1;
            s.processed = current_num;
            drop(s);
            emit_status(app, state);
            continue;
        }

        let raw_media_url = if !sub.download_url.is_empty() {
            normalize_fa_url(&sub.download_url)
        } else {
            normalize_fa_url(&sub.fallback_img_url)
        };

        if raw_media_url.is_empty() {
            let mut s = state.status.lock();
            s.errors += 1;
            s.processed = current_num;
            drop(s);
            emit_status(app, state);
            continue;
        }

        let ext = extract_clean_ext(&raw_media_url);
        let artist_raw = if !sub.artist.is_empty() && sub.artist != "unknown" {
            sub.artist.as_str()
        } else {
            item.artist.as_str()
        };
        let safe_artist = sanitize_filename_segment(artist_raw, 48);
        let filename = format!("fa_{}_{}.{}", item.id, safe_artist, ext);
        let file_rel = format!("media/{}", filename);
        let dest_path = root_path.join("media").join(&filename);
        let part_path = root_path.join(".cache").join("tmp").join(format!("{}.part", filename));

        set_status_msg(
            app,
            state,
            format!(
                "Downloading {}/{} — #{} by {}...",
                current_num, total_to_fetch, item.id, artist_raw
            ),
            false,
        );

        let mut dl_res = stream_download_reqwest(
            &http_client,
            &raw_media_url,
            &cached_cookie_header,
            &auth.user_agent,
            &part_path,
            state,
            &cancel_flag,
        )
        .await;

        // Only refresh cookies from the webview if reqwest actually got rejected
        if let Err(ref err) = dl_res {
            if err.contains("HTTP 401") || err.contains("HTTP 403") {
                cached_cookie_header = build_cookie_header(&win, &raw_media_url).await;
                dl_res = stream_download_reqwest(
                    &http_client,
                    &raw_media_url,
                    &cached_cookie_header,
                    &auth.user_agent,
                    &part_path,
                    state,
                    &cancel_flag,
                )
                .await;
            }
        }

        let (md5_hex, size_bytes) = match dl_res {
            Ok(ok) => ok,
            Err(e) if e.to_lowercase().contains("cancel") => return Err(e),
            Err(_) => {
                // Fallback: let the authenticated webview download directly to part_path
                match bridge
                    .download_via_webview(&win, &raw_media_url, part_path.clone(), Duration::from_secs(45))
                    .await
                {
                    Ok(saved_path) => match validate_and_hash_file(&saved_path) {
                        Ok(meta) => {
                            if saved_path != part_path {
                                let _ = fs::rename(&saved_path, &part_path);
                            }
                            meta
                        }
                        Err(_) => {
                            let _ = fs::remove_file(&saved_path);
                            let _ = fs::remove_file(&part_path);
                            let mut s = state.status.lock();
                            s.errors += 1;
                            s.processed = current_num;
                            drop(s);
                            emit_status(app, state);
                            continue;
                        }
                    },
                    Err(_) => {
                        let _ = fs::remove_file(&part_path);
                        let mut s = state.status.lock();
                        s.errors += 1;
                        s.processed = current_num;
                        drop(s);
                        emit_status(app, state);
                        continue;
                    }
                }
            }
        };

        // Deduplicate by MD5 across sources off the async runtime (attaches FA source link to existing e621 item!)
        let md5_dup = {
            let db_app = app.clone();
            let md5_c = md5_hex.clone();
            let view_c = view_url.clone();
            tauri::async_runtime::spawn_blocking(move || -> Result<bool, String> {
                let pool = db_app.state::<db::DbPool>();
                let guard = pool.get()?;
                let conn = guard.as_ref().ok_or("Database not initialized")?;
                handle_md5_duplicate(conn, &md5_c, &view_c)
            })
            .await
            .map_err(|e| e.to_string())??
        };
        if md5_dup {
            let _ = fs::remove_file(&part_path);
            known_fa_ids.insert(item.id.clone());
            let mut s = state.status.lock();
            s.skipped_md5 += 1;
            s.processed = current_num;
            drop(s);
            emit_status(app, state);
            continue;
        }

        // Move .part -> media/<filename>
        if fs::rename(&part_path, &dest_path).is_err() {
            if fs::copy(&part_path, &dest_path).is_ok() {
                let _ = fs::remove_file(&part_path);
            } else {
                let _ = fs::remove_file(&part_path);
                let mut s = state.status.lock();
                s.errors += 1;
                s.processed = current_num;
                drop(s);
                emit_status(app, state);
                continue;
            }
        }

        // Generate static thumbnail off the async runtime
        let thumb_root = root_path.clone();
        let thumb_rel = file_rel.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            crate::commands::generate_and_save_thumb(&thumb_root, &thumb_rel);
        })
        .await;

        // Merge tags: prefer full submission tags, fallback to gallery tags
        let merged_tags: Vec<String> = if !sub.tags.is_empty() {
            sub.tags.clone()
        } else {
            item.gallery_tags.clone()
        };
        let rating = map_fa_rating(if !sub.rating.is_empty() {
            &sub.rating
        } else {
            &item.rating
        });

        let insert_res = {
            let db_app = app.clone();
            let sid_c = item.id.clone();
            let md5_c = md5_hex.clone();
            let remote_c = raw_media_url.clone();
            let rel_c = file_rel.clone();
            let ext_c = ext.clone();
            let created_c = sub.date.clone();
            let artist_c = artist_raw.to_string();
            let tags_c = merged_tags.clone();
            let view_c = view_url.clone();
            let rating_c = rating.to_string();
            tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
                let pool = db_app.state::<db::DbPool>();
                let mut guard = pool.get()?;
                let conn = guard.as_mut().ok_or("Database not initialized")?;
                let new_item = NewFaItem {
                    sid: &sid_c,
                    md5: &md5_c,
                    remote_url: &remote_c,
                    file_rel: &rel_c,
                    ext: &ext_c,
                    size_bytes: size_bytes as i64,
                    rating: &rating_c,
                    created_at: &created_c,
                    artist: &artist_c,
                    tags: &tags_c,
                    view_url: &view_c,
                };
                insert_fa_item_tx(conn, &new_item).map(|_| ())
            })
            .await
            .map_err(|e| e.to_string())?
        };

        match insert_res {
            Ok(_) => {
                known_fa_ids.insert(item.id.clone());
                let mut s = state.status.lock();
                s.imported += 1;
                s.processed = current_num;
                drop(s);
                emit_status(app, state);
            }
            Err(_) => {
                // Clean up media & thumbnail if DB insert failed
                let _ = fs::remove_file(&dest_path);
                let thumb_hash = format!("{:x}", md5::compute(file_rel.as_bytes()));
                let _ = fs::remove_file(
                    root_path.join(".cache").join("thumbs").join(format!("{}.jpg", thumb_hash)),
                );
                let mut s = state.status.lock();
                s.errors += 1;
                s.processed = current_num;
                drop(s);
                emit_status(app, state);
            }
        }
    }

    set_status_msg(app, state, "Sync complete.", false);
    Ok(())
}
