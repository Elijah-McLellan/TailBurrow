//! Native Rust Twitter/X bookmarks sync powered by a visible Tauri webview session.

pub mod db_ops;
pub mod parser;
pub mod sync;
pub mod webview;

use parking_lot::Mutex;
use serde::Serialize;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tauri::{AppHandle, Manager};

pub use sync::{run_login_flow, run_sync};
pub use webview::{TwitterWebviewBridge, TWITTER_WINDOW_LABEL};

#[derive(Serialize, Clone, Default)]
pub struct TwitterSyncStatus {
    pub running: bool,
    pub scanned: u32,
    pub imported: u32,
    pub skipped: u32,
    pub skipped_md5: u32,
    pub errors: u32,
    pub needs_user_action: bool,
    pub username: Option<String>,
    pub current_message: String,
    pub last_error: Option<String>,
    pub started_at: Option<String>,
}

pub struct TwitterState {
    pub status: Arc<Mutex<TwitterSyncStatus>>,
    pub should_cancel: Arc<AtomicBool>,
    pub bridge: Arc<TwitterWebviewBridge>,
}

impl TwitterState {
    pub fn new() -> Self {
        Self {
            status: Arc::new(Mutex::new(TwitterSyncStatus::default())),
            should_cancel: Arc::new(AtomicBool::new(false)),
            bridge: Arc::new(TwitterWebviewBridge::new()),
        }
    }
}

impl Default for TwitterState {
    fn default() -> Self {
        Self::new()
    }
}

/// Brings the visible Twitter/X browser window to the foreground if open.
pub fn focus_twitter_window(app: &AppHandle) -> Result<bool, String> {
    if let Some(win) = app.get_webview_window(TWITTER_WINDOW_LABEL) {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        Ok(true)
    } else {
        Ok(false)
    }
}
