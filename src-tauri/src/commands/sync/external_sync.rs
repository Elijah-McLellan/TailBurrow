//! FurAffinity and Twitter/X credential and background sync command shims.

use crate::commands::*;

#[tauri::command]
pub fn fa_set_credentials(a: String, b: String) -> Result<(), String> {
  crate::secrets::set_secret("fa_cookie_a", &a)?;
  crate::secrets::set_secret("fa_cookie_b", &b)?;
  Ok(())
}

#[derive(serde::Serialize)]
pub struct FaCredInfo {
    pub has_creds: bool,
}

#[tauri::command]
pub fn fa_get_cred_info() -> Result<FaCredInfo, String> {
  let has_a = crate::secrets::get_secret("fa_cookie_a")?.is_some();
  let has_b = crate::secrets::get_secret("fa_cookie_b")?.is_some();
  Ok(FaCredInfo { has_creds: has_a && has_b })
}

#[tauri::command]
pub fn fa_start_sync(app: tauri::AppHandle, limit: Option<u32>) -> Result<(), String> {
  if app.state::<FAState>().status.lock().running {
    return Err("FurAffinity sync is already running.".into());
  }
  let a = crate::secrets::get_secret("fa_cookie_a")?
    .ok_or("FA cookie A not set")?;
  let b = crate::secrets::get_secret("fa_cookie_b")?
    .ok_or("FA cookie B not set")?;

  let stop_after = limit.unwrap_or(0);

  tauri::async_runtime::spawn(async move {
    crate::fa::run_sync(app, a, b, stop_after).await;
  });

  Ok(())
}

#[tauri::command]
pub fn fa_sync_status(state: tauri::State<FAState>) -> FASyncStatus {
    state.status.lock().clone()
}

#[tauri::command]
pub fn fa_cancel_sync(state: tauri::State<FAState>) {
    *state.should_cancel.lock() = true;
}

#[tauri::command]
pub fn fa_clear_credentials() -> Result<(), String> {
  crate::secrets::delete_secret("fa_cookie_a")?;
  crate::secrets::delete_secret("fa_cookie_b")?;
  Ok(())
}

// ── Twitter Bookmark Sync ──

#[derive(Serialize)]
pub struct TwitterCredInfo {
    pub has_creds: bool,
}

#[tauri::command]
pub fn twitter_set_credentials(username: String, password: String) -> Result<(), String> {
    crate::secrets::set_secret("twitter_username", &username)?;
    crate::secrets::set_secret("twitter_password", &password)?;
    Ok(())
}

#[tauri::command]
pub fn twitter_get_cred_info() -> Result<TwitterCredInfo, String> {
    let has_u = crate::secrets::get_secret("twitter_username")?.is_some();
    let has_p = crate::secrets::get_secret("twitter_password")?.is_some();
    Ok(TwitterCredInfo { has_creds: has_u && has_p })
}

#[tauri::command]
pub fn twitter_clear_credentials() -> Result<(), String> {
    crate::secrets::delete_secret("twitter_username")?;
    crate::secrets::delete_secret("twitter_password")?;
    Ok(())
}

#[tauri::command]
pub fn twitter_start_sync(app: tauri::AppHandle, limit: Option<u32>) -> Result<(), String> {
    if app.state::<crate::twitter::TwitterState>().status.lock().running {
        return Err("Twitter sync is already running.".into());
    }
    let username = crate::secrets::get_secret("twitter_username")?
        .ok_or("Twitter username not set")?;
    let password = crate::secrets::get_secret("twitter_password")?
        .ok_or("Twitter password not set")?;

    let stop_after = limit.unwrap_or(0);

    tauri::async_runtime::spawn(async move {
        crate::twitter::run_sync(app, username, password, stop_after).await;
    });

    Ok(())
}

#[tauri::command]
pub fn twitter_sync_status(state: tauri::State<'_, crate::twitter::TwitterState>) -> crate::twitter::TwitterSyncStatus {
    state.status.lock().clone()
}

#[tauri::command]
pub fn twitter_cancel_sync(state: tauri::State<'_, crate::twitter::TwitterState>) {
    *state.should_cancel.lock() = true;
}

