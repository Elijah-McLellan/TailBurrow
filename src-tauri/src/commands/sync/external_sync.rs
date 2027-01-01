//! FurAffinity and Twitter/X credential, browser sign-in, and background sync IPC commands.

use crate::commands::*;

#[tauri::command]
pub fn fa_set_credentials(
    a: String,
    b: String,
    target_username: Option<String>,
) -> Result<(), String> {
    let a_trimmed = a.trim();
    let b_trimmed = b.trim();
    let (final_a, final_b) = if !a_trimmed.is_empty() && b_trimmed.is_empty() {
        // Allow pasting a combined "a=xxx; b=yyy" string into the first field
        crate::fa::parser::parse_cookie_pair(a_trimmed)
            .ok_or("Could not parse FurAffinity cookies. Expected both 'a' and 'b' values.")?
    } else {
        if !crate::fa::parser::is_plausible_cookie_value(a_trimmed)
            || !crate::fa::parser::is_plausible_cookie_value(b_trimmed)
        {
            return Err("FurAffinity 'a' and 'b' cookies look invalid (expected values at least 8 chars).".into());
        }
        (a_trimmed.to_string(), b_trimmed.to_string())
    };

    crate::secrets::set_secret("fa_cookie_a", &final_a)?;
    crate::secrets::set_secret("fa_cookie_b", &final_b)?;

    if let Some(target) = target_username {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            let _ = crate::secrets::delete_secret("fa_target_username");
        } else {
            let clean = crate::fa::parser::sanitize_fa_username(trimmed)
                .ok_or("Invalid FurAffinity target username.")?;
            crate::secrets::set_secret("fa_target_username", &clean)?;
        }
    }
    Ok(())
}

#[tauri::command]
pub fn fa_set_target_username(target_username: String) -> Result<(), String> {
    let trimmed = target_username.trim();
    if trimmed.is_empty() {
        let _ = crate::secrets::delete_secret("fa_target_username");
        return Ok(());
    }
    let clean = crate::fa::parser::sanitize_fa_username(trimmed)
        .ok_or("Invalid FurAffinity username (letters, digits, _, ., -, ~ only).")?;
    crate::secrets::set_secret("fa_target_username", &clean)?;
    Ok(())
}

#[derive(serde::Serialize)]
pub struct FaCredInfo {
    pub has_creds: bool,
    pub username: Option<String>,
    pub target_username: Option<String>,
}

#[tauri::command]
pub fn fa_get_cred_info() -> Result<FaCredInfo, String> {
    let has_a = crate::secrets::get_secret("fa_cookie_a")?.is_some();
    let has_b = crate::secrets::get_secret("fa_cookie_b")?.is_some();
    let username = crate::secrets::get_secret("fa_username")?;
    let target_username = crate::secrets::get_secret("fa_target_username")?;
    Ok(FaCredInfo {
        has_creds: has_a && has_b,
        username,
        target_username,
    })
}

#[tauri::command]
pub async fn fa_open_login_window(app: tauri::AppHandle) -> Result<Option<String>, String> {
    if app.state::<FAState>().status.lock().running {
        let _ = crate::fa::focus_fa_window(&app);
        return Err("FurAffinity sync is currently running.".into());
    }
    crate::fa::run_login_flow(app).await
}

#[tauri::command]
pub fn fa_focus_window(app: tauri::AppHandle) -> Result<bool, String> {
    crate::fa::focus_fa_window(&app)
}

#[tauri::command]
pub fn fa_start_sync(
    app: tauri::AppHandle,
    limit: Option<u32>,
    force_full_sync: Option<bool>,
    target_username: Option<String>,
) -> Result<(), String> {
    if app.state::<FAState>().status.lock().running {
        return Err("FurAffinity sync is already running.".into());
    }
    let a = crate::secrets::get_secret("fa_cookie_a")?;
    let b = crate::secrets::get_secret("fa_cookie_b")?;
    let stop_after = limit.unwrap_or(0);
    let full = force_full_sync.unwrap_or(false);

    tauri::async_runtime::spawn(async move {
        crate::fa::run_sync(app, a, b, target_username, stop_after, full).await;
    });

    Ok(())
}

#[tauri::command]
pub fn fa_sync_status(state: tauri::State<FAState>) -> FASyncStatus {
    state.status.lock().clone()
}

#[tauri::command]
pub fn fa_cancel_sync(state: tauri::State<FAState>) {
    state.should_cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub fn fa_clear_credentials(app: tauri::AppHandle) -> Result<(), String> {
    let _ = crate::secrets::delete_secret("fa_cookie_a");
    let _ = crate::secrets::delete_secret("fa_cookie_b");
    let _ = crate::secrets::delete_secret("fa_username");
    let _ = crate::secrets::delete_secret("fa_target_username");
    if let Some(win) = app.get_webview_window(crate::fa::FA_WINDOW_LABEL) {
        let _ = win.close();
    }
    // Also clear persisted webview profile directory if present so sign-out is complete
    if let Ok(cfg) = crate::config::load_config(&app) {
        if let Some(root) = cfg.library_root {
            let webview_dir = std::path::PathBuf::from(root).join(".cache").join("fa_webview");
            if webview_dir.exists() {
                let _ = std::fs::remove_dir_all(webview_dir);
            }
        }
    }
    Ok(())
}

// ── Twitter / X Bookmark Sync (Native WebView Session) ──

#[derive(Serialize)]
pub struct TwitterCredInfo {
    pub has_creds: bool,
    pub username: Option<String>,
}

#[tauri::command]
pub fn twitter_get_cred_info(app: tauri::AppHandle) -> Result<TwitterCredInfo, String> {
    let logged_flag = crate::secrets::get_secret("twitter_logged_in")?.is_some();
    let username = crate::secrets::get_secret("twitter_username")?;
    let has_profile_dir = crate::config::load_config(&app)
        .ok()
        .and_then(|c| c.library_root)
        .map(|r| std::path::PathBuf::from(r).join(".cache").join("twitter_webview").exists())
        .unwrap_or(false);
    Ok(TwitterCredInfo {
        has_creds: logged_flag || username.is_some() || has_profile_dir,
        username,
    })
}

#[tauri::command]
pub async fn twitter_open_login_window(app: tauri::AppHandle) -> Result<Option<String>, String> {
    if app.state::<crate::twitter::TwitterState>().status.lock().running {
        let _ = crate::twitter::focus_twitter_window(&app);
        return Err("Twitter / X sync is currently running.".into());
    }
    crate::twitter::run_login_flow(app).await
}

#[tauri::command]
pub fn twitter_focus_window(app: tauri::AppHandle) -> Result<bool, String> {
    crate::twitter::focus_twitter_window(&app)
}

#[tauri::command]
pub fn twitter_clear_credentials(app: tauri::AppHandle) -> Result<(), String> {
    let _ = crate::secrets::delete_secret("twitter_logged_in");
    let _ = crate::secrets::delete_secret("twitter_username");
    let _ = crate::secrets::delete_secret("twitter_password");
    if let Some(win) = app.get_webview_window(crate::twitter::TWITTER_WINDOW_LABEL) {
        let _ = win.close();
    }
    if let Ok(cfg) = crate::config::load_config(&app) {
        if let Some(root) = cfg.library_root {
            let webview_dir = std::path::PathBuf::from(root)
                .join(".cache")
                .join("twitter_webview");
            if webview_dir.exists() {
                let _ = std::fs::remove_dir_all(webview_dir);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub fn twitter_start_sync(
    app: tauri::AppHandle,
    limit: Option<u32>,
    force_full_sync: Option<bool>,
) -> Result<(), String> {
    if app
        .state::<crate::twitter::TwitterState>()
        .status
        .lock()
        .running
    {
        return Err("Twitter / X sync is already running.".into());
    }

    let stop_after = limit.unwrap_or(0);
    let full = force_full_sync.unwrap_or(false);

    tauri::async_runtime::spawn(async move {
        crate::twitter::run_sync(app, stop_after, full).await;
    });

    Ok(())
}

#[tauri::command]
pub fn twitter_sync_status(
    state: tauri::State<'_, crate::twitter::TwitterState>,
) -> crate::twitter::TwitterSyncStatus {
    state.status.lock().clone()
}

#[tauri::command]
pub fn twitter_cancel_sync(state: tauri::State<'_, crate::twitter::TwitterState>) {
    state.should_cancel.store(true, Ordering::SeqCst);
}
