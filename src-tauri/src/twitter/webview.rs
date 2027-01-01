//! Visible Tauri webview window controller for Twitter/X sign-in and Bookmarks GraphQL interception.

use super::parser::{TwitterAuthStatus, TwitterDomTweet, X_BOOKMARKS_URL};
use base64::Engine as _;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tokio::sync::{oneshot, Notify};

pub const TWITTER_WINDOW_LABEL: &str = "twitter-browser";
const TITLE_BRIDGE_PREFIX: &str = "__TB_TW__:";
const TITLE_CHUNK_SIZE: usize = 480;

/// Installed via `initialization_script` before X's bundle loads: passively clones `Bookmarks`
/// GraphQL JSON responses from `fetch` and `XMLHttpRequest` into `window.__tbXQueue`.
const INIT_BOOKMARKS_HOOK_JS: &str = r#"(function(){
  if (window.__tbXHooked) return;
  window.__tbXHooked = true;
  window.__tbXQueue = window.__tbXQueue || [];
  const pushBody = (text) => {
    try {
      if (typeof text === 'string' && text.length > 20 && (text.includes('bookmark_timeline') || text.includes('tweet_results'))) {
        window.__tbXQueue.push(text);
        if (window.__tbXQueue.length > 60) window.__tbXQueue.shift();
      }
    } catch (_) {}
  };
  const isBookmarkUrl = (u) => {
    const s = String(u || '');
    return s.includes('/i/api/graphql/') && (s.includes('Bookmarks') || s.includes('BookmarkSearch'));
  };
  const origFetch = window.fetch;
  if (typeof origFetch === 'function') {
    window.fetch = function(input, init) {
      const url = typeof input === 'string' ? input : (input && input.url) || '';
      const p = origFetch.apply(this, arguments);
      if (isBookmarkUrl(url)) {
        p.then((resp) => {
          try { resp.clone().text().then(pushBody).catch(() => {}); } catch (_) {}
        }).catch(() => {});
      }
      return p;
    };
  }
  const origOpen = XMLHttpRequest.prototype.open;
  const origSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function(method, url) {
    this.__tbXUrl = String(url || '');
    return origOpen.apply(this, arguments);
  };
  XMLHttpRequest.prototype.send = function() {
    if (isBookmarkUrl(this.__tbXUrl)) {
      this.addEventListener('load', function() {
        try {
          if (typeof this.responseText === 'string') pushBody(this.responseText);
        } catch (_) {}
      });
    }
    return origSend.apply(this, arguments);
  };
})();"#;

struct PendingEval {
    total_chunks: usize,
    received_chunks: usize,
    chunks: Vec<Option<String>>,
    tx: Option<oneshot::Sender<Result<String, String>>>,
}

#[derive(Default)]
struct PageLoadTracker {
    finished_seq: u64,
    last_url: String,
    window_closed: bool,
}

pub struct TwitterWebviewBridge {
    next_req_id: AtomicU64,
    pending_evals: Mutex<HashMap<u64, PendingEval>>,
    page_load: Mutex<PageLoadTracker>,
    page_load_notify: Notify,
    window_open: AtomicBool,
}

impl TwitterWebviewBridge {
    pub fn new() -> Self {
        Self {
            next_req_id: AtomicU64::new(1),
            pending_evals: Mutex::new(HashMap::new()),
            page_load: Mutex::new(PageLoadTracker::default()),
            page_load_notify: Notify::new(),
            window_open: AtomicBool::new(false),
        }
    }

    pub fn is_window_closed(&self) -> bool {
        self.page_load.lock().window_closed || !self.window_open.load(Ordering::SeqCst)
    }

    pub fn current_finished_seq(&self) -> u64 {
        self.page_load.lock().finished_seq
    }

    pub(crate) fn ingest_title_frame(&self, title: &str) -> Option<(u64, usize)> {
        let rest = title.strip_prefix(TITLE_BRIDGE_PREFIX)?;
        let mut parts = rest.splitn(4, ':');
        let req_id: u64 = parts.next()?.parse().ok()?;
        let chunk_idx: usize = parts.next()?.parse().ok()?;
        let total_chunks: usize = parts.next()?.parse().ok()?;
        let b64_chunk = parts.next()?;

        if total_chunks == 0 || chunk_idx >= total_chunks {
            return None;
        }

        let mut map = self.pending_evals.lock();
        let entry = map.get_mut(&req_id)?;
        if entry.total_chunks == 0 {
            entry.total_chunks = total_chunks;
            entry.chunks = vec![None; total_chunks];
        }
        if chunk_idx >= entry.chunks.len() {
            return None;
        }
        if entry.chunks[chunk_idx].is_none() {
            entry.chunks[chunk_idx] = Some(b64_chunk.to_string());
            entry.received_chunks += 1;
        }
        if entry.received_chunks < entry.total_chunks {
            return Some((req_id, chunk_idx + 1));
        }

        let mut completed = map.remove(&req_id)?;
        drop(map);
        let full_b64: String = completed.chunks.into_iter().flatten().collect();
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(full_b64.as_bytes())
            .map_err(|e| format!("Failed to decode Twitter webview payload: {e}"))
            .and_then(|bytes| {
                String::from_utf8(bytes).map_err(|e| format!("Invalid UTF-8 in Twitter payload: {e}"))
            });
        if let Some(tx) = completed.tx.take() {
            let _ = tx.send(decoded);
        }
        None
    }

    fn handle_title_message(&self, win: &WebviewWindow, title: &str) {
        if let Some((req_id, next_idx)) = self.ingest_title_frame(title) {
            let pull_js = format!(
                "window.__tbTwSendChunk && window.__tbTwSendChunk({}, {});",
                req_id, next_idx
            );
            let _ = win.eval(&pull_js);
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
        self.pending_evals.lock().clear();
    }
}

impl Default for TwitterWebviewBridge {
    fn default() -> Self {
        Self::new()
    }
}

fn webview_data_dir(app: &AppHandle) -> Option<PathBuf> {
    let cfg = crate::config::load_config(app).ok()?;
    let root = cfg.library_root?;
    let dir = PathBuf::from(root).join(".cache").join("twitter_webview");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

pub fn ensure_twitter_window(
    app: &AppHandle,
    bridge: &Arc<TwitterWebviewBridge>,
    start_url: &str,
) -> Result<WebviewWindow, String> {
    if let Some(existing) = app.get_webview_window(TWITTER_WINDOW_LABEL) {
        bridge.window_open.store(true, Ordering::SeqCst);
        bridge.page_load.lock().window_closed = false;
        let _ = existing.show();
        let _ = existing.unminimize();
        return Ok(existing);
    }

    let parsed = Url::parse(start_url).map_err(|e| format!("Invalid X URL: {e}"))?;
    {
        let mut tracker = bridge.page_load.lock();
        tracker.window_closed = false;
        tracker.finished_seq = 0;
        tracker.last_url.clear();
    }
    bridge.window_open.store(true, Ordering::SeqCst);

    let bridge_title = bridge.clone();
    let bridge_load = bridge.clone();
    let bridge_close = bridge.clone();

    let mut builder = WebviewWindowBuilder::new(app, TWITTER_WINDOW_LABEL, WebviewUrl::External(parsed))
        .title("TailBurrow — Twitter / X")
        .inner_size(1060.0, 780.0)
        .resizable(true)
        .visible(true)
        .initialization_script(INIT_BOOKMARKS_HOOK_JS)
        .on_document_title_changed(move |win, title| {
            bridge_title.handle_title_message(&win, &title);
        })
        .on_page_load(move |_win, payload| {
            bridge_load.handle_page_load(payload.event(), payload.url().to_string());
        });

    if let Some(dir) = webview_data_dir(app) {
        builder = builder.data_directory(dir);
    }

    let win = builder
        .build()
        .map_err(|e| format!("Failed to open Twitter/X browser window: {e}"))?;

    win.on_window_event(move |ev| {
        if matches!(ev, WindowEvent::Destroyed) {
            bridge_close.handle_window_closed();
        }
    });

    Ok(win)
}

pub async fn navigate_and_wait(
    win: &WebviewWindow,
    bridge: &TwitterWebviewBridge,
    url: &str,
    timeout: Duration,
) -> Result<(), String> {
    if bridge.is_window_closed() {
        return Err("Twitter/X browser window was closed.".into());
    }
    let before_seq = bridge.current_finished_seq();
    let parsed = Url::parse(url).map_err(|e| format!("Invalid URL: {e}"))?;
    win.navigate(parsed).map_err(|e| format!("Navigation failed: {e}"))?;

    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if bridge.is_window_closed() {
            return Err("Twitter/X browser window was closed.".into());
        }
        if bridge.current_finished_seq() > before_seq {
            tokio::time::sleep(Duration::from_millis(600)).await;
            return Ok(());
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Ok(());
        }
        let _ = tokio::time::timeout(
            (deadline - now).min(Duration::from_millis(500)),
            bridge.page_load_notify.notified(),
        )
        .await;
    }
}

pub async fn eval_json_string(
    win: &WebviewWindow,
    bridge: &TwitterWebviewBridge,
    js_body: &str,
    timeout: Duration,
) -> Result<String, String> {
    if bridge.is_window_closed() {
        return Err("Twitter/X browser window was closed.".into());
    }

    let req_id = bridge.next_req_id.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = oneshot::channel();
    bridge.pending_evals.lock().insert(
        req_id,
        PendingEval {
            total_chunks: 0,
            received_chunks: 0,
            chunks: Vec::new(),
            tx: Some(tx),
        },
    );

    let script = format!(
        r#"(function(){{
          try {{
            const __res = (function(){{ {body} }})();
            const __json = JSON.stringify(__res === undefined ? null : __res);
            const __bytes = new TextEncoder().encode(__json);
            let __bin = '';
            for (let i = 0; i < __bytes.length; i += 4096) {{
              __bin += String.fromCharCode.apply(null, __bytes.subarray(i, i + 4096));
            }}
            const __b64 = btoa(__bin);
            const __chunks = [];
            for (let i = 0; i < __b64.length; i += {chunk_sz}) {{
              __chunks.push(__b64.slice(i, i + {chunk_sz}));
            }}
            if (__chunks.length === 0) __chunks.push('');
            window.__tbTwPayloads = window.__tbTwPayloads || {{}};
            window.__tbTwPayloads[{req_id}] = __chunks;
            window.__tbTwSendChunk = function(id, idx) {{
              const arr = window.__tbTwPayloads && window.__tbTwPayloads[id];
              if (!arr || idx >= arr.length) return;
              document.title = '{prefix}' + id + ':' + idx + ':' + arr.length + ':' + arr[idx];
              if (idx + 1 >= arr.length) delete window.__tbTwPayloads[id];
            }};
            window.__tbTwSendChunk({req_id}, 0);
          }} catch (e) {{
            const __err = btoa(unescape(encodeURIComponent(JSON.stringify({{ __error: String(e) }}))));
            document.title = '{prefix}{req_id}:0:1:' + __err;
          }}
        }})();"#,
        body = js_body,
        chunk_sz = TITLE_CHUNK_SIZE,
        req_id = req_id,
        prefix = TITLE_BRIDGE_PREFIX
    );

    if let Err(e) = win.eval(&script) {
        bridge.pending_evals.lock().remove(&req_id);
        return Err(format!("Twitter webview eval failed: {e}"));
    }

    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(Ok(json))) => Ok(json),
        Ok(Ok(Err(e))) => Err(e),
        Ok(Err(_)) => {
            bridge.pending_evals.lock().remove(&req_id);
            Err("Twitter webview closed while reading page.".into())
        }
        Err(_) => {
            bridge.pending_evals.lock().remove(&req_id);
            Err("Timed out reading Twitter/X page.".into())
        }
    }
}

pub async fn probe_auth_status(
    win: &WebviewWindow,
    bridge: &TwitterWebviewBridge,
) -> Result<TwitterAuthStatus, String> {
    let js = r#"
      const url = location.href || '';
      const isLoginFlow = url.includes('/i/flow/login') || url.includes('/login');
      const profileLink = document.querySelector('a[data-testid="AppTabBar_Profile_Link"]');
      let username = null;
      if (profileLink) {
        const href = profileLink.getAttribute('href') || '';
        const clean = href.replace(/^\//, '').split('/')[0];
        if (clean && !['home','explore','notifications','messages','i'].includes(clean)) {
          username = clean;
        }
      }
      const hasAccountSwitcher = !!document.querySelector('[data-testid="SideNav_AccountSwitcher_Button"]');
      const logged_in = !isLoginFlow && (!!profileLink || hasAccountSwitcher);
      return { logged_in, username, url };
    "#;
    let raw = eval_json_string(win, bridge, js, Duration::from_secs(10)).await?;
    serde_json::from_str::<TwitterAuthStatus>(&raw)
        .map_err(|e| format!("Failed to parse Twitter auth status: {e}"))
}

/// Pops one captured Bookmarks GraphQL JSON body from `window.__tbXQueue` (or returns `None` if empty).
pub async fn pop_captured_graphql(
    win: &WebviewWindow,
    bridge: &TwitterWebviewBridge,
) -> Result<Option<String>, String> {
    let js = r#"
      if (!Array.isArray(window.__tbXQueue) || window.__tbXQueue.length === 0) return null;
      return window.__tbXQueue.shift();
    "#;
    let raw = eval_json_string(win, bridge, js, Duration::from_secs(15)).await?;
    serde_json::from_str::<Option<String>>(&raw)
        .map_err(|e| format!("Failed to decode captured Bookmarks payload: {e}"))
}

/// Fallback DOM extraction of currently rendered bookmarked tweets (handles images if GraphQL was missed).
pub async fn probe_dom_tweets(
    win: &WebviewWindow,
    bridge: &TwitterWebviewBridge,
) -> Result<Vec<TwitterDomTweet>, String> {
    let js = r#"
      return Array.from(document.querySelectorAll('article[data-testid="tweet"]')).map((article) => {
        const link = article.querySelector('a[href*="/status/"]');
        const href = link ? (link.getAttribute('href') || '') : '';
        const m = href.match(/^\/([^\/]+)\/status\/(\d+)/);
        const author = m ? m[1] : '';
        const tweet_id = m ? m[2] : '';
        const timeEl = article.querySelector('time');
        const created_at = timeEl ? (timeEl.getAttribute('datetime') || '') : '';
        const images = Array.from(article.querySelectorAll('img[src*="pbs.twimg.com/media/"]'))
          .map((img) => img.getAttribute('src') || '')
          .filter((src) => src && !src.includes('profile_images') && !src.includes('profile_banners'))
          .filter((v, i, a) => a.indexOf(v) === i);
        return { tweet_id, author, created_at, images };
      }).filter((t) => t.tweet_id.length > 0 && t.images.length > 0);
    "#;
    let raw = eval_json_string(win, bridge, js, Duration::from_secs(12)).await?;
    serde_json::from_str::<Vec<TwitterDomTweet>>(&raw)
        .map_err(|e| format!("Failed to parse Twitter DOM tweets: {e}"))
}

pub fn scroll_bookmarks_page(win: &WebviewWindow) -> Result<(), String> {
    win.eval("window.scrollBy({ top: Math.max(window.innerHeight * 0.9, 900), behavior: 'smooth' });")
        .map_err(|e| e.to_string())
}

pub fn has_auth_token_cookie(win: &WebviewWindow) -> bool {
    let Ok(url) = Url::parse(X_BOOKMARKS_URL) else {
        return false;
    };
    win.cookies_for_url(url)
        .map(|cookies| cookies.iter().any(|c| c.name() == "auth_token" && !c.value().is_empty()))
        .unwrap_or(false)
}
