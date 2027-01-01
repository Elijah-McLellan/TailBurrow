//! Native Rust FurAffinity favorites sync powered by a visible Tauri webview session.

pub mod db_ops;
pub mod parser;
pub mod session;
pub mod sync;
pub mod webview;

use parking_lot::Mutex;
use serde::Serialize;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tauri::{AppHandle, Manager};

pub use session::run_login_flow;
pub use sync::run_sync;
pub use webview::{FaWebviewBridge, FA_WINDOW_LABEL};

#[derive(Serialize, Clone, Default)]
pub struct FASyncStatus {
    pub running: bool,
    pub scanned: u32,
    pub pages_scanned: u32,
    pub processed: u32,
    pub total_to_fetch: u32,
    pub skipped_url: u32,
    pub skipped_md5: u32,
    pub imported: u32,
    pub upgraded: u32,
    pub errors: u32,
    pub needs_user_action: bool,
    pub username: Option<String>,
    pub current_message: String,
    pub last_error: Option<String>,
    pub started_at: Option<String>,
    pub download_started_at: Option<String>,
}

pub struct FAState {
    pub status: Arc<Mutex<FASyncStatus>>,
    pub should_cancel: Arc<AtomicBool>,
    pub bridge: Arc<FaWebviewBridge>,
}

impl FAState {
    pub fn new() -> Self {
        Self {
            status: Arc::new(Mutex::new(FASyncStatus::default())),
            should_cancel: Arc::new(AtomicBool::new(false)),
            bridge: Arc::new(FaWebviewBridge::new()),
        }
    }
}

impl Default for FAState {
    fn default() -> Self {
        Self::new()
    }
}

/// Brings the visible FurAffinity browser window to the foreground if open.
pub fn focus_fa_window(app: &AppHandle) -> Result<bool, String> {
    if let Some(win) = app.get_webview_window(FA_WINDOW_LABEL) {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        Ok(true)
    } else {
        Ok(false)
    }
}
