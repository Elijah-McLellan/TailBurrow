//! FurAffinity webview authentication, Cloudflare user-gate handling, and media streaming downloads.

use super::parser::{
    looks_like_challenge, sanitize_fa_username, validate_media_payload, FaAuthStatus,
    FaGalleryPage, FaSubmissionPage, FA_BASE_URL,
};
use super::sync::{is_cancelled, set_status_msg, sleep_interruptible};
use super::webview::{
    ensure_fa_window, inject_fa_cookies, navigate_and_wait, probe_auth_status, probe_gallery_page,
    probe_submission_page, read_cookies_for_url, FaWebviewBridge,
};
use super::FAState;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

/// Interactive browser sign-in flow: opens the visible FurAffinity window, waits for the user to
/// log in (and complete any browser check themselves), then persists `a`/`b` cookies and username.
pub async fn run_login_flow(app: AppHandle) -> Result<Option<String>, String> {
    let state = app.state::<FAState>();
    let bridge = state.bridge.clone();

    let saved_a = crate::secrets::get_secret("fa_cookie_a").ok().flatten();
    let saved_b = crate::secrets::get_secret("fa_cookie_b").ok().flatten();
    let start_url = if saved_a.is_some() && saved_b.is_some() {
        format!("{}/", FA_BASE_URL)
    } else {
        format!("{}/login/", FA_BASE_URL)
    };

    let win = ensure_fa_window(&app, bridge.clone(), &start_url)?;
    if let (Some(a), Some(b)) = (saved_a, saved_b) {
        let _ = inject_fa_cookies(win.clone(), a, b).await;
        let cancel = AtomicBool::new(false);
        let _ = navigate_and_wait(&win, &bridge, &start_url, Duration::from_secs(30), &cancel).await;
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10 * 60);
    while tokio::time::Instant::now() < deadline {
        if bridge.is_window_closed() {
            return Ok(None);
        }
        if let Ok(auth) = probe_auth_status(&win, &bridge).await {
            if !auth.is_challenge && auth.is_logged_in {
                persist_webview_session(&win, auth.username.as_deref()).await;
                let _ = app.emit("fa-auth-updated", auth.username.clone());
                let _ = win.close();
                return Ok(auth.username);
            }
        }
        tokio::time::sleep(Duration::from_millis(1200)).await;
    }

    Err("Timed out waiting for FurAffinity sign-in.".into())
}

/// Persists `a`/`b` cookies and detected username from the authenticated webview into encrypted secrets.
pub(super) async fn persist_webview_session(win: &WebviewWindow, detected_username: Option<&str>) {
    if let Ok(cookies) = read_cookies_for_url(win.clone(), FA_BASE_URL).await {
        let mut a_val = None;
        let mut b_val = None;
        for (name, val) in cookies {
            if name == "a" && !val.is_empty() {
                a_val = Some(val);
            } else if name == "b" && !val.is_empty() {
                b_val = Some(val);
            }
        }
        if let (Some(a), Some(b)) = (a_val, b_val) {
            let _ = crate::secrets::set_secret("fa_cookie_a", &a);
            let _ = crate::secrets::set_secret("fa_cookie_b", &b);
        }
    }
    if let Some(u) = detected_username.and_then(sanitize_fa_username) {
        let _ = crate::secrets::set_secret("fa_username", &u);
    }
}

/// Waits cleanly while a Cloudflare human check or login page is displayed in the visible window.
/// Never clicks or automates challenges — simply alerts the user and brings the window forward.
pub(super) async fn wait_for_authenticated_session(
    app: &AppHandle,
    state: &FAState,
    win: &WebviewWindow,
    bridge: &FaWebviewBridge,
    cancel_flag: &AtomicBool,
) -> Result<FaAuthStatus, String> {
    let mut prompted_login_nav = false;
    loop {
        if is_cancelled(state, cancel_flag) {
            return Err("Cancelled by user.".into());
        }
        if bridge.is_window_closed() {
            return Err("FurAffinity browser window was closed.".into());
        }

        match probe_auth_status(win, bridge).await {
            Ok(auth) => {
                let challenge = auth.is_challenge || looks_like_challenge(&auth.title, "");
                if challenge {
                    set_status_msg(
                        app,
                        state,
                        "Waiting for you to complete the verification check in the FurAffinity window...",
                        true,
                    );
                    let _ = win.show();
                    let _ = win.unminimize();
                } else if !auth.is_logged_in {
                    if !prompted_login_nav && !auth.url.contains("/login") {
                        prompted_login_nav = true;
                        let login_url = format!("{}/login/", FA_BASE_URL);
                        let _ = navigate_and_wait(
                            win,
                            bridge,
                            &login_url,
                            Duration::from_secs(30),
                            cancel_flag,
                        )
                        .await;
                    }
                    set_status_msg(
                        app,
                        state,
                        "Please sign in to FurAffinity in the popup window to continue syncing...",
                        true,
                    );
                    let _ = win.show();
                    let _ = win.unminimize();
                } else {
                    persist_webview_session(win, auth.username.as_deref()).await;
                    let _ = app.emit("fa-auth-updated", auth.username.clone());
                    return Ok(auth);
                }
            }
            Err(_) => {
                // Page may still be navigating or redirecting; retry gently
            }
        }

        if !sleep_interruptible(Duration::from_millis(1200), state, cancel_flag, bridge).await {
            return Err(if bridge.is_window_closed() {
                "FurAffinity browser window was closed.".into()
            } else {
                "Cancelled by user.".into()
            });
        }
    }
}

/// Shared helper that navigates to a URL, probes page data, and pauses for user completion if a
/// browser verification check appears mid-sync.
#[allow(clippy::too_many_arguments)]
async fn load_page_with_user_gate<T, F, Fut>(
    app: &AppHandle,
    state: &FAState,
    win: &WebviewWindow,
    bridge: &FaWebviewBridge,
    url: &str,
    settle_ms: u64,
    cancel_flag: &AtomicBool,
    mut probe: F,
    is_challenge_page: fn(&T) -> bool,
) -> Result<T, String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    navigate_and_wait(win, bridge, url, Duration::from_secs(45), cancel_flag).await?;

    loop {
        if is_cancelled(state, cancel_flag) {
            return Err("Cancelled by user.".into());
        }
        if bridge.is_window_closed() {
            return Err("FurAffinity browser window was closed.".into());
        }
        if !sleep_interruptible(Duration::from_millis(settle_ms), state, cancel_flag, bridge).await {
            return Err("Cancelled by user.".into());
        }

        let page = probe().await?;
        if is_challenge_page(&page) {
            set_status_msg(
                app,
                state,
                "Browser check appeared — please complete it in the FurAffinity window to resume...",
                true,
            );
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
            if !sleep_interruptible(Duration::from_millis(1500), state, cancel_flag, bridge).await {
                return Err("Cancelled by user.".into());
            }
            continue;
        }
        return Ok(page);
    }
}

pub(super) async fn load_gallery_page_with_user_gate(
    app: &AppHandle,
    state: &FAState,
    win: &WebviewWindow,
    bridge: &FaWebviewBridge,
    url: &str,
    cancel_flag: &AtomicBool,
) -> Result<FaGalleryPage, String> {
    load_page_with_user_gate(
        app,
        state,
        win,
        bridge,
        url,
        350,
        cancel_flag,
        || probe_gallery_page(win, bridge),
        |p| p.is_challenge || looks_like_challenge(&p.title, ""),
    )
    .await
}

pub(super) async fn load_submission_page_with_user_gate(
    app: &AppHandle,
    state: &FAState,
    win: &WebviewWindow,
    bridge: &FaWebviewBridge,
    url: &str,
    cancel_flag: &AtomicBool,
) -> Result<FaSubmissionPage, String> {
    load_page_with_user_gate(
        app,
        state,
        win,
        bridge,
        url,
        250,
        cancel_flag,
        || probe_submission_page(win, bridge),
        |p| p.is_challenge || looks_like_challenge(&p.title, ""),
    )
    .await
}

/// Builds a `Cookie` header string for `reqwest` from the webview's cookie store.
pub(super) async fn build_cookie_header(win: &WebviewWindow, url: &str) -> String {
    let mut pairs: Vec<(String, String)> = Vec::new();
    if let Ok(c1) = read_cookies_for_url(win.clone(), FA_BASE_URL).await {
        pairs.extend(c1);
    }
    if let Ok(c2) = read_cookies_for_url(win.clone(), url).await {
        for (k, v) in c2 {
            if !pairs.iter().any(|(ek, _)| ek == &k) {
                pairs.push((k, v));
            }
        }
    }
    pairs
        .into_iter()
        .map(|(k, v)| format!("{}={}", k, v))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Streams a FurAffinity media file to `part_path` via `reqwest`, returning its MD5 hex digest and byte size.
pub(super) async fn stream_download_reqwest(
    client: &reqwest::Client,
    url: &str,
    cookie_header: &str,
    user_agent: &str,
    part_path: &Path,
    state: &FAState,
    cancel_flag: &AtomicBool,
) -> Result<(String, u64), String> {
    let mut req = client
        .get(url)
        .header("Referer", format!("{}/", FA_BASE_URL))
        .header("Accept", "*/*");
    if !user_agent.is_empty() {
        req = req.header("User-Agent", user_agent);
    }
    if !cookie_header.is_empty() {
        req = req.header("Cookie", cookie_header);
    }

    let mut resp = req
        .send()
        .await
        .map_err(|e| format!("Network error downloading media: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {} downloading media", resp.status()));
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    if let Some(parent) = part_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let mut file = fs::File::create(part_path).map_err(|e| e.to_string())?;
    let mut hasher = md5::Context::new();
    let mut total_bytes: u64 = 0;
    let mut head_buf: Vec<u8> = Vec::with_capacity(256);

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Stream error downloading media: {}", e))?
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
        total_bytes += chunk.len() as u64;
    }

    file.flush().map_err(|e| e.to_string())?;
    drop(file);

    if let Err(e) = validate_media_payload(&head_buf, content_type.as_deref()) {
        let _ = fs::remove_file(part_path);
        return Err(e);
    }

    let md5_hex = format!("{:x}", hasher.compute());
    Ok((md5_hex, total_bytes))
}

/// Computes MD5 + validates an already-downloaded file on disk (used by webview `on_download` fallback).
pub(super) fn validate_and_hash_file(path: &Path) -> Result<(String, u64), String> {
    let data = fs::read(path).map_err(|e| format!("Failed reading downloaded file: {}", e))?;
    validate_media_payload(&data, None)?;
    let digest = format!("{:x}", md5::compute(&data));
    Ok((digest, data.len() as u64))
}

