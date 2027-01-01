//! Safe window-close guard tracking active background jobs and coordinating clean cancellation.
use super::*;

pub(super) static ACTIVE_ZIP_EXPORTS: AtomicUsize = AtomicUsize::new(0);
pub(super) static ZIP_CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_POOL_SYNCS: AtomicUsize = AtomicUsize::new(0);
pub(super) static POOL_SYNC_CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_UPDATE_DOWNLOADS: AtomicUsize = AtomicUsize::new(0);
pub(super) static UPDATE_CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);
pub(super) static SHUTDOWN_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
pub static ALLOW_APP_CLOSE: AtomicBool = AtomicBool::new(false);

pub(super) fn is_shutdown_requested() -> bool {
    SHUTDOWN_IN_PROGRESS.load(Ordering::Relaxed) || ALLOW_APP_CLOSE.load(Ordering::Relaxed)
}

pub(super) struct AtomicCounterGuard(&'static AtomicUsize);

impl AtomicCounterGuard {
    pub(super) fn new(counter: &'static AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self(counter)
    }
}

impl Drop for AtomicCounterGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn active_background_tasks(app: &tauri::AppHandle) -> Vec<String> {
    let mut active = Vec::new();

    if let Some(sync_state) = app.try_state::<Arc<Mutex<SyncState>>>() {
        if let Ok(st) = sync_state.lock() {
            if st.status.running {
                active.push("e621 Sync".to_string());
            }
        }
    }

    if let Some(fa_state) = app.try_state::<FAState>() {
        if fa_state.status.lock().running {
            active.push("FurAffinity Sync".to_string());
        }
    }

    if let Some(twitter_state) = app.try_state::<crate::twitter::TwitterState>() {
        if twitter_state.status.lock().running {
            active.push("Twitter Sync".to_string());
        }
    }

    if let Some(maint_state) = app.try_state::<Arc<MaintenanceState>>() {
        if maint_state.deleted_check.lock().map(|s| s.running).unwrap_or(false) {
            active.push("Deleted Posts Check".to_string());
        }
        if maint_state.metadata_update.lock().map(|s| s.running).unwrap_or(false) {
            active.push("Metadata Update".to_string());
        }
        if maint_state.fa_upgrade.lock().map(|s| s.running).unwrap_or(false) {
            active.push("FurAffinity Upgrade".to_string());
        }
        if maint_state.thumb_backfill.lock().map(|s| s.running).unwrap_or(false) {
            active.push("Thumbnail Backfill".to_string());
        }
        if maint_state.health_repair.lock().map(|s| s.running).unwrap_or(false) {
            active.push("Library Health Repair".to_string());
        }
    }

    if ACTIVE_ZIP_EXPORTS.load(Ordering::SeqCst) > 0 {
        active.push("ZIP Export".to_string());
    }

    if ACTIVE_POOL_SYNCS.load(Ordering::SeqCst) > 0 {
        active.push("Comic Sync".to_string());
    }

    if ACTIVE_UPDATE_DOWNLOADS.load(Ordering::SeqCst) > 0 {
        active.push("Update Download".to_string());
    }

    active
}

pub fn request_cancel_all_background_tasks(app: &tauri::AppHandle) {
    ZIP_CANCEL_REQUESTED.store(true, Ordering::SeqCst);
    POOL_SYNC_CANCEL_REQUESTED.store(true, Ordering::SeqCst);
    UPDATE_CANCEL_REQUESTED.store(true, Ordering::SeqCst);

    if let Some(sync_state) = app.try_state::<Arc<Mutex<SyncState>>>() {
        if let Ok(mut st) = sync_state.lock() {
            st.cancel_requested = true;
            st.status.cancelled = true;
            st.cancel_flag.store(true, Ordering::SeqCst);
        }
    }

    if let Some(fa_state) = app.try_state::<FAState>() {
        fa_state.should_cancel.store(true, Ordering::SeqCst);
    }

    if let Some(twitter_state) = app.try_state::<crate::twitter::TwitterState>() {
        twitter_state.should_cancel.store(true, Ordering::SeqCst);
    }

    if let Some(maint_state) = app.try_state::<Arc<MaintenanceState>>() {
        maint_state.deleted_cancel.store(true, Ordering::SeqCst);
        maint_state.metadata_cancel.store(true, Ordering::SeqCst);
        maint_state.fa_upgrade_cancel.store(true, Ordering::SeqCst);
        maint_state.thumb_cancel.store(true, Ordering::SeqCst);
        maint_state.health_repair_cancel.store(true, Ordering::SeqCst);
        maint_state.cancel_all_queued();
    }
}

#[tauri::command]
pub async fn confirm_safe_shutdown(app: AppHandle) -> Result<(), String> {
    SHUTDOWN_IN_PROGRESS.store(true, Ordering::SeqCst);
    request_cancel_all_background_tasks(&app);
    let wait_app = app.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while std::time::Instant::now() < deadline {
            if active_background_tasks(&wait_app).is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    })
    .await;

    ALLOW_APP_CLOSE.store(true, Ordering::SeqCst);
    app.exit(0);
    Ok(())
}
