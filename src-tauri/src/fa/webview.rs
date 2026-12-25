//! Visible Tauri webview window controller for FurAffinity login, DOM reading, and cookie/download bridging.

use super::parser::{FaAuthStatus, FaGalleryPage, FaSubmissionPage, FA_BASE_URL};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::webview::{Cookie, DownloadEvent, PageLoadEvent};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tokio::sync::{oneshot, Notify};

pub const FA_WINDOW_LABEL: &str = "fa-browser";
const TITLE_BRIDGE_PREFIX: &str = "__TB_FA__:";

struct PendingDownload {
    dest_path: PathBuf,
    tx: Option<oneshot::Sender<Result<PathBuf, String>>>,
}

#[derive(Default)]
struct PageLoadTracker {
    finished_seq: u64,
    last_url: String,
    window_closed: bool,
}

/// Shared bridge state connecting the visible `"fa-browser"` Tauri webview with async Rust sync tasks.
pub struct FaWebviewBridge {
    next_req_id: AtomicU64,
    pending_evals: Mutex<HashMap<u64, oneshot::Sender<String>>>,
    page_load: Mutex<PageLoadTracker>,
    page_load_notify: Notify,
    pending_download: Mutex<Option<PendingDownload>>,
    window_open: AtomicBool,
}

impl FaWebviewBridge {
    pub fn new() -> Self {
        Self {
            next_req_id: AtomicU64::new(1),
            pending_evals: Mutex::new(HashMap::new()),
            page_load: Mutex::new(PageLoadTracker::default()),
            page_load_notify: Notify::new(),
            pending_download: Mutex::new(None),
            window_open: AtomicBool::new(false),
        }
    }

    pub fn is_window_closed(&self) -> bool {
        self.page_load.lock().window_closed || !self.window_open.load(Ordering::SeqCst)
    }

    pub fn current_finished_seq(&self) -> u64 {
        self.page_load.lock().finished_seq
    }

    fn handle_title_message(&self, title: &str) {
        let Some(rest) = title.strip_prefix(TITLE_BRIDGE_PREFIX) else {
            return;
        };
        let Some((id_str, payload)) = rest.split_once(':') else {
            return;
        };
        let Ok(req_id) = id_str.parse::<u64>() else {
            return;
        };
        if let Some(tx) = self.pending_evals.lock().remove(&req_id) {
            let _ = tx.send(payload.to_string());
        }
    }

    fn handle_page_load(&self, event: PageLoadEvent, url: String) {
        if matches!(event, PageLoadEvent::Finished) {
            {
                let mut tracker = self.page_load.lock();
                tracker.finished_seq = tracker.finished_seq.saturating_add(1);
                tracker.last_url = url;
            }
            self.page_load_notify.notify_waiters();
        }
    }

    fn handle_window_closed(&self) {
        self.window_open.store(false, Ordering::SeqCst);
        {
            let mut tracker = self.page_load.lock();
            tracker.window_closed = true;
        }
        self.page_load_notify.notify_waiters();
        // Wake any pending evals or downloads cleanly
        self.pending_evals.lock().clear();
        if let Some(mut dl) = self.pending_download.lock().take() {
            if let Some(tx) = dl.tx.take() {
                let _ = tx.send(Err("FurAffinity browser window was closed.".into()));
            }
        }
    }

    fn handle_download_event(&self, event: DownloadEvent<'_>) -> bool {
        let mut guard = self.pending_download.lock();
        let Some(pending) = guard.as_mut() else {
            return true;
        };
        match event {
            DownloadEvent::Requested { destination, .. } => {
                *destination = pending.dest_path.clone();
                true
            }
            DownloadEvent::Finished { path, success, .. } => {
                if let Some(mut finished) = guard.take() {
                    if let Some(tx) = finished.tx.take() {
                        if success {
                            let final_path = path.unwrap_or(finished.dest_path);
                            let _ = tx.send(Ok(final_path));
                        } else {
                            let _ = tx.send(Err("Webview file download failed.".into()));
                        }
                    }
                }
                true
            }
            _ => true,
        }
    }

    /// Waits until a new `PageLoadEvent::Finished` occurs (seq > `since_seq`), or times out / cancels.
    pub async fn wait_for_page_load(
        &self,
        since_seq: u64,
        timeout: Duration,
        cancel_flag: &AtomicBool,
    ) -> Result<(), String> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if cancel_flag.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            {
                let tracker = self.page_load.lock();
                if tracker.window_closed {
                    return Err("FurAffinity browser window was closed.".into());
                }
                if tracker.finished_seq > since_seq {
                    return Ok(());
                }
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return Err("Timed out waiting for FurAffinity page to load.".into());
            }
            let slice = (deadline - now).min(Duration::from_millis(250));
            let _ = tokio::time::timeout(slice, self.page_load_notify.notified()).await;
        }
    }

    /// Runs a read-only JS extractor in the FA webview and returns its JSON string via `document.title`.
    pub async fn eval_json(
        &self,
        win: &WebviewWindow,
        js_body: &str,
        timeout: Duration,
    ) -> Result<String, String> {
        let req_id = self.next_req_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending_evals.lock().insert(req_id, tx);

        // Wrap extractor so any exception returns structured JSON rather than hanging,
        // and encode via document.title without needing remote Tauri IPC privileges.
        let script = format!(
            r#"(function() {{
                try {{
                    const __res = (function() {{ {body} }})();
                    const __prev = document.title;
                    document.title = "{prefix}{id}:" + JSON.stringify(__res);
                    setTimeout(function() {{
                        if (document.title.startsWith("{prefix}{id}:")) {{
                            document.title = __prev;
                        }}
                    }}, 150);
                }} catch (err) {{
                    document.title = "{prefix}{id}:" + JSON.stringify({{ __error: String(err) }});
                }}
            }})();"#,
            body = js_body,
            prefix = TITLE_BRIDGE_PREFIX,
            id = req_id
        );

        if let Err(e) = win.eval(&script) {
            self.pending_evals.lock().remove(&req_id);
            return Err(format!("Failed to evaluate script in FurAffinity window: {}", e));
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(payload)) => Ok(payload),
            Ok(Err(_)) => Err("FurAffinity browser window closed while reading page.".into()),
            Err(_) => {
                self.pending_evals.lock().remove(&req_id);
                Err("Timed out reading FurAffinity page state.".into())
            }
        }
    }

    /// Arms the `on_download` receiver and triggers a download click in the webview as a fallback.
    pub async fn download_via_webview(
        &self,
        win: &WebviewWindow,
        url: &str,
        dest_path: PathBuf,
        timeout: Duration,
    ) -> Result<PathBuf, String> {
        let (tx, rx) = oneshot::channel();
        {
            let mut guard = self.pending_download.lock();
            *guard = Some(PendingDownload {
                dest_path: dest_path.clone(),
                tx: Some(tx),
            });
        }

        let url_json = serde_json::to_string(url).map_err(|e| e.to_string())?;
        let script = format!(
            r#"(function() {{
                const a = document.createElement('a');
                a.href = {url};
                a.setAttribute('download', '');
                a.style.display = 'none';
                document.body.appendChild(a);
                a.click();
                setTimeout(() => a.remove(), 100);
            }})();"#,
            url = url_json
        );
        if let Err(e) = win.eval(&script) {
            self.pending_download.lock().take();
            return Err(format!("Failed to trigger webview download: {}", e));
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err("FurAffinity browser window closed during download.".into()),
            Err(_) => {
                self.pending_download.lock().take();
                Err("Timed out waiting for browser download.".into())
            }
        }
    }
}

impl Default for FaWebviewBridge {
    fn default() -> Self {
        Self::new()
    }
}

/// Persistent webview profile directory inside `<library_root>/.cache/fa_webview` (or OS cache dir).
fn fa_webview_data_dir(app: &AppHandle) -> PathBuf {
    if let Ok(cfg) = crate::config::load_config(app) {
        if let Some(root) = cfg.library_root {
            let dir = PathBuf::from(root).join(".cache").join("fa_webview");
            let _ = std::fs::create_dir_all(&dir);
            return dir;
        }
    }
    let fallback = app
        .path()
        .app_cache_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("fa_webview");
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

/// Ensures the visible `"fa-browser"` Tauri window exists (or reuses it) and navigates if freshly opened.
pub fn ensure_fa_window(
    app: &AppHandle,
    bridge: Arc<FaWebviewBridge>,
    initial_url: &str,
) -> Result<WebviewWindow, String> {
    if let Some(existing) = app.get_webview_window(FA_WINDOW_LABEL) {
        bridge.window_open.store(true, Ordering::SeqCst);
        bridge.page_load.lock().window_closed = false;
        let _ = existing.show();
        let _ = existing.unminimize();
        let _ = existing.set_focus();
        return Ok(existing);
    }

    let parsed_url: Url = initial_url
        .parse()
        .map_err(|e| format!("Invalid FurAffinity URL: {}", e))?;

    bridge.window_open.store(true, Ordering::SeqCst);
    {
        let mut tracker = bridge.page_load.lock();
        tracker.window_closed = false;
        tracker.last_url.clear();
    }

    let b_title = bridge.clone();
    let b_load = bridge.clone();
    let b_dl = bridge.clone();
    let b_close = bridge.clone();

    let mut builder = WebviewWindowBuilder::new(app, FA_WINDOW_LABEL, WebviewUrl::External(parsed_url))
        .title("TailBurrow — FurAffinity")
        .inner_size(1024.0, 740.0)
        .min_inner_size(640.0, 480.0)
        .center()
        .visible(true)
        .focused(true)
        .data_directory(fa_webview_data_dir(app))
        .on_document_title_changed(move |_win, title| {
            b_title.handle_title_message(&title);
        })
        .on_page_load(move |_win, payload| {
            b_load.handle_page_load(payload.event(), payload.url().to_string());
        })
        .on_download(move |_webview, event| b_dl.handle_download_event(event));

    // Keep standard titlebar on the FA login/browser window so users can easily move/close it everywhere.
    builder = builder.decorations(true);

    let win = builder
        .build()
        .map_err(|e| format!("Failed to open FurAffinity browser window: {}", e))?;

    win.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed | WindowEvent::CloseRequested { .. }) {
            b_close.handle_window_closed();
        }
    });

    Ok(win)
}

/// Applies user-supplied `a` and `b` FurAffinity session cookies to the webview on a blocking worker thread.
pub async fn inject_fa_cookies(win: WebviewWindow, a: String, b: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        for (name, val) in [("a", a), ("b", b)] {
            let cookie = Cookie::build((name.to_string(), val))
                .domain(".furaffinity.net")
                .path("/")
                .secure(true)
                .http_only(true)
                .build();
            win.set_cookie(cookie)
                .map_err(|e| format!("Failed to set FA cookie '{}': {}", name, e))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("Cookie injection task panicked: {}", e))?
}

/// Reads cookies for `url` on a blocking worker thread (required to avoid WebView2 deadlocks on Windows).
pub async fn read_cookies_for_url(
    win: WebviewWindow,
    url_str: &str,
) -> Result<Vec<(String, String)>, String> {
    let url: Url = url_str
        .parse()
        .map_err(|e| format!("Invalid URL for cookie read: {}", e))?;
    tauri::async_runtime::spawn_blocking(move || {
        let cookies = win
            .cookies_for_url(url)
            .map_err(|e| format!("Failed to read webview cookies: {}", e))?;
        Ok(cookies
            .into_iter()
            .map(|c| (c.name().to_string(), c.value().to_string()))
            .collect())
    })
    .await
    .map_err(|e| format!("Cookie read task panicked: {}", e))?
}

/// Navigates the FA window to `url_str` and waits for `PageLoadEvent::Finished`.
pub async fn navigate_and_wait(
    win: &WebviewWindow,
    bridge: &FaWebviewBridge,
    url_str: &str,
    timeout: Duration,
    cancel_flag: &AtomicBool,
) -> Result<(), String> {
    let since = bridge.current_finished_seq();
    let url: Url = url_str
        .parse()
        .map_err(|e| format!("Invalid URL '{}': {}", url_str, e))?;
    win.navigate(url)
        .map_err(|e| format!("Failed to navigate FurAffinity window: {}", e))?;
    bridge.wait_for_page_load(since, timeout, cancel_flag).await
}

const JS_CHECK_AUTH: &str = r##"
    const url = location.href || "";
    const title = document.title || "";
    const bodyText = document.body ? document.body.innerHTML.slice(0, 6000) : "";
    const lowerTitle = title.toLowerCase();
    const isFA = lowerTitle.includes("fur affinity") || lowerTitle.includes("furaffinity");
    const hasChallengeDom = !isFA && (
        !!document.querySelector("iframe[src*='challenges.cloudflare.com'], .cf-turnstile, #challenge-running, #challenge-stage") ||
        lowerTitle.includes("just a moment") ||
        lowerTitle.includes("attention required") ||
        lowerTitle.includes("verify you are human") ||
        bodyText.includes("cf_chl_opt")
    );
    const loginLink = document.querySelector("a[href='/login'], a[href='/login/'], a[href^='/login?']");
    const myUserLink = document.querySelector("a#my-username, a.my-username, .user-nav-controls a[href^='/user/'], .loggedin_user_avatar a[href^='/user/']");
    let username = null;
    if (myUserLink) {
        const href = myUserLink.getAttribute("href") || "";
        const m = href.match(/\/user\/([^\/?#]+)/i);
        if (m) username = m[1];
    }
    const isLoggedIn = !hasChallengeDom && (!!username || (isFA && !loginLink && !url.includes("/login")));
    return {
        url,
        title,
        is_challenge: hasChallengeDom,
        is_logged_in: isLoggedIn,
        username,
        user_agent: navigator.userAgent || ""
    };
"##;

const JS_EXTRACT_GALLERY: &str = r##"
    const url = location.href || "";
    const title = document.title || "";
    const lowerTitle = title.toLowerCase();
    const isFA = lowerTitle.includes("fur affinity") || lowerTitle.includes("furaffinity");
    const isChallenge = !isFA && (
        !!document.querySelector("iframe[src*='challenges.cloudflare.com'], .cf-turnstile, #challenge-running, #challenge-stage") ||
        lowerTitle.includes("just a moment") ||
        lowerTitle.includes("attention required")
    );
    const bodyText = (document.body && document.body.innerText) ? document.body.innerText : "";
    const isRestricted = bodyText.includes("elected to make it available to registered users") ||
                         bodyText.includes("registered users only");
    const loginLink = document.querySelector("a[href='/login'], a[href='/login/']");
    const isLoggedIn = !isChallenge && !loginLink;

    const posts = [];
    const figures = document.querySelectorAll("figure[id^='sid-']");
    for (const fig of figures) {
        const sid = (fig.id || "").replace(/^sid-/, "").trim();
        if (!sid) continue;
        const cls = fig.className || "";
        let rating = "general";
        if (cls.includes("r-adult")) rating = "adult";
        else if (cls.includes("r-mature")) rating = "mature";
        const titleEl = fig.querySelector("figcaption a[href^='/view/']");
        const postTitle = ((titleEl && (titleEl.getAttribute("title") || titleEl.textContent)) || ("sid-" + sid)).trim().slice(0, 180);
        const artistEl = fig.querySelector("figcaption a[href^='/user/'], a[href^='/user/']");
        let artist = "unknown";
        if (artistEl) {
            const href = artistEl.getAttribute("href") || "";
            const m = href.match(/\/user\/([^\/?#]+)/i);
            artist = m ? m[1] : (artistEl.textContent || "unknown").trim();
        }
        const rawTags = (fig.getAttribute("data-tags") || "").trim();
        const galleryTags = rawTags ? rawTags.split(/\s+/).filter(Boolean).slice(0, 40) : [];
        posts.push({
            id: sid,
            title: postTitle,
            artist: artist.slice(0, 64),
            rating,
            gallery_tags: galleryTags
        });
    }

    let nextUrl = null;
    const nextForm = document.querySelector("form[action*='/favorites/'][action*='/next']");
    if (nextForm) {
        nextUrl = nextForm.getAttribute("action");
    } else {
        const nextBtn = document.querySelector("a.button.standard.right[href*='/favorites/'], a[href*='/favorites/'][href*='/next']");
        if (nextBtn) nextUrl = nextBtn.getAttribute("href");
    }

    return {
        url,
        title,
        is_challenge: isChallenge,
        is_restricted: isRestricted,
        is_logged_in: isLoggedIn,
        posts,
        next_url: nextUrl
    };
"##;

const JS_EXTRACT_SUBMISSION: &str = r##"
    const url = location.href || "";
    const title = document.title || "";
    const lowerTitle = title.toLowerCase();
    const isFA = lowerTitle.includes("fur affinity") || lowerTitle.includes("furaffinity");
    const isChallenge = !isFA && (
        !!document.querySelector("iframe[src*='challenges.cloudflare.com'], .cf-turnstile, #challenge-running, #challenge-stage") ||
        lowerTitle.includes("just a moment") ||
        lowerTitle.includes("attention required")
    );
    const sysMsg = !!document.querySelector("section.notice-message") ||
                   title.toLowerCase().includes("system error") ||
                   title.toLowerCase().includes("system message");

    const titleEl = document.querySelector(".submission-title h2 p, .submission-title h2, .classic-submission-title h2");
    const submissionTitle = (titleEl ? titleEl.textContent : title).trim().slice(0, 180);

    let artist = "unknown";
    const artistEl = document.querySelector(".submission-id-sub-container a[href^='/user/'], .classic-submission-title a[href^='/user/'], .submission-user-icon a[href^='/user/']");
    if (artistEl) {
        const href = artistEl.getAttribute("href") || "";
        const m = href.match(/\/user\/([^\/?#]+)/i);
        artist = m ? m[1] : (artistEl.textContent || "unknown").trim();
    }

    let rating = "general";
    const ratingEl = document.querySelector(".rating-box, span.rating-box");
    if (ratingEl) {
        rating = (ratingEl.textContent || "general").trim();
    } else if (document.querySelector(".r-adult")) {
        rating = "adult";
    } else if (document.querySelector(".r-mature")) {
        rating = "mature";
    }

    const tagSet = new Set();
    document.querySelectorAll("a[href*='/search/@keywords']").forEach(el => {
        const t = (el.textContent || "").trim();
        if (t && tagSet.size < 120) tagSet.add(t);
    });

    const dateEl = document.querySelector("span.popup_date");
    const date = dateEl ? (dateEl.getAttribute("title") || dateEl.textContent || "").trim() : "";

    let downloadUrl = "";
    const dlLink = document.querySelector(".download a[href*='d.furaffinity.net'], a[href*='//d.furaffinity.net/art/'], a[href*='https://d.furaffinity.net/art/']");
    if (dlLink) downloadUrl = (dlLink.getAttribute("href") || "").trim();

    let fallbackImgUrl = "";
    const imgEl = document.querySelector("#submissionImg");
    if (imgEl) {
        fallbackImgUrl = (imgEl.getAttribute("data-fullview-src") || imgEl.getAttribute("src") || "").trim();
    }

    return {
        url,
        title,
        is_challenge: isChallenge,
        is_system_message: sysMsg,
        submission_title: submissionTitle,
        artist: artist.slice(0, 64),
        rating,
        tags: Array.from(tagSet),
        date,
        download_url: downloadUrl,
        fallback_img_url: fallbackImgUrl
    };
"##;

pub async fn probe_auth_status(
    win: &WebviewWindow,
    bridge: &FaWebviewBridge,
) -> Result<FaAuthStatus, String> {
    let raw = bridge
        .eval_json(win, JS_CHECK_AUTH, Duration::from_secs(12))
        .await?;
    serde_json::from_str::<FaAuthStatus>(&raw)
        .map_err(|e| format!("Failed to parse FA auth status: {}", e))
}

pub async fn probe_gallery_page(
    win: &WebviewWindow,
    bridge: &FaWebviewBridge,
) -> Result<FaGalleryPage, String> {
    let raw = bridge
        .eval_json(win, JS_EXTRACT_GALLERY, Duration::from_secs(15))
        .await?;
    serde_json::from_str::<FaGalleryPage>(&raw)
        .map_err(|e| format!("Failed to parse FA gallery page: {}", e))
}

pub async fn probe_submission_page(
    win: &WebviewWindow,
    bridge: &FaWebviewBridge,
) -> Result<FaSubmissionPage, String> {
    let raw = bridge
        .eval_json(win, JS_EXTRACT_SUBMISSION, Duration::from_secs(15))
        .await?;
    serde_json::from_str::<FaSubmissionPage>(&raw)
        .map_err(|e| format!("Failed to parse FA submission page: {}", e))
}

pub fn build_favorites_url(username: &str) -> String {
    format!("{}/favorites/{}/", FA_BASE_URL, username)
}
