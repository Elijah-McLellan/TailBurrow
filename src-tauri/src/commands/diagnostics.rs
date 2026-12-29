//! Opt-in local diagnostic ring buffer, system/WebKit metrics, and ffmpeg probe commands.
use super::*;
use std::collections::VecDeque;

const MAX_DIAGNOSTIC_EVENTS: usize = 200;

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticEvent {
    pub timestamp: String,
    pub category: String,
    pub duration_ms: u64,
    pub detail: String,
}

static DIAGNOSTICS_ENABLED: AtomicBool = AtomicBool::new(false);
static DIAGNOSTIC_EVENTS: LazyLock<Mutex<VecDeque<DiagnosticEvent>>> =
    LazyLock::new(|| Mutex::new(VecDeque::with_capacity(MAX_DIAGNOSTIC_EVENTS)));

pub(super) fn record_diagnostic_event(category: &str, duration_ms: u64, detail: String) {
    if !DIAGNOSTICS_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    if let Ok(mut events) = DIAGNOSTIC_EVENTS.lock() {
        if events.len() >= MAX_DIAGNOSTIC_EVENTS {
            events.pop_front();
        }
        events.push_back(DiagnosticEvent {
            timestamp: Utc::now().to_rfc3339(),
            category: category.to_string(),
            duration_ms,
            detail,
        });
    }
}

pub(crate) fn init_diagnostics_from_db(conn: &Connection) {
    let enabled = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'diagnostics_enabled'",
            [],
            |r| r.get::<_, String>(0),
        )
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);
    DIAGNOSTICS_ENABLED.store(enabled, Ordering::Relaxed);
}

#[tauri::command]
pub fn get_diagnostics_enabled(app: AppHandle) -> Result<bool, String> {
    let enabled = match open_reader_for_app(&app) {
        Ok((_root, conn)) => conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'diagnostics_enabled'",
                [],
                |r| r.get::<_, String>(0),
            )
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false),
        Err(_) => DIAGNOSTICS_ENABLED.load(Ordering::Relaxed),
    };
    DIAGNOSTICS_ENABLED.store(enabled, Ordering::Relaxed);
    Ok(enabled)
}

#[tauri::command]
pub fn set_diagnostics_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
    DIAGNOSTICS_ENABLED.store(enabled, Ordering::Relaxed);
    if !enabled {
        if let Ok(mut events) = DIAGNOSTIC_EVENTS.lock() {
            events.clear();
        }
    } else {
        record_diagnostic_event("diagnostics", 0, "Local diagnostic logging enabled".to_string());
    }

    if let Ok(root) = get_root(&app) {
        if let Ok(conn) = db::open(&library::db_path(&root)) {
            let _ = conn.execute(
                "INSERT OR REPLACE INTO settings(key, value) VALUES('diagnostics_enabled', ?1)",
                params![if enabled { "true" } else { "false" }],
            );
        }
    }
    Ok(())
}

#[tauri::command]
pub fn clear_diagnostic_data() -> Result<(), String> {
    if let Ok(mut events) = DIAGNOSTIC_EVENTS.lock() {
        events.clear();
    }
    Ok(())
}

#[tauri::command]
pub async fn get_diagnostic_report(
    app: AppHandle,
    safe_mode: Option<bool>,
) -> Result<String, String> {
    let safe_only = safe_mode.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let enabled = DIAGNOSTICS_ENABLED.load(Ordering::Relaxed);
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let (av1_decoder, vaapi) = probe_linux_video_decoders();
        let mut ffmpeg_cmd = std::process::Command::new("ffmpeg");
        ffmpeg_cmd
            .arg("-version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            ffmpeg_cmd.creation_flags(0x08000000);
        }
        let ffmpeg_ok = ffmpeg_cmd.status().map(|s| s.success()).unwrap_or(false);

        let safe_and = if safe_only { " AND rating = 's'" } else { "" };
        let db_summary = match open_reader_for_app(&app) {
            Ok((root, conn)) => {
                let items: i64 = conn
                    .query_row(
                        &format!("SELECT COUNT(*) FROM items WHERE trashed_at IS NULL{}", safe_and),
                        [],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                let trashed: i64 = conn
                    .query_row(
                        &format!("SELECT COUNT(*) FROM items WHERE trashed_at IS NOT NULL{}", safe_and),
                        [],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                let tags: i64 = if safe_only {
                    conn.query_row(
                        "SELECT COUNT(DISTINCT it.tag_id) FROM item_tags it JOIN items i ON i.item_id = it.item_id WHERE i.trashed_at IS NULL AND i.rating = 's'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap_or(0)
                } else {
                    conn.query_row("SELECT COUNT(*) FROM tags", [], |r| r.get(0))
                        .unwrap_or(0)
                };
                let pools: i64 = if safe_only {
                    conn.query_row(
                        "SELECT COUNT(DISTINCT pp.pool_id) FROM post_pools pp JOIN items i ON i.source='e621' AND i.source_id = pp.source_id WHERE i.trashed_at IS NULL AND i.rating = 's' \
                         AND pp.pool_id NOT IN (SELECT DISTINCT pp2.pool_id FROM post_pools pp2 JOIN items i2 ON i2.source='e621' AND i2.source_id = pp2.source_id WHERE i2.trashed_at IS NULL AND COALESCE(i2.rating, 'e') != 's')",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap_or(0)
                } else {
                    conn.query_row("SELECT COUNT(DISTINCT pool_id) FROM post_pools", [], |r| r.get(0))
                        .unwrap_or(0)
                };
                drop(conn);
                let db_bytes = fs::metadata(library::db_path(&root))
                    .map(|m| m.len())
                    .unwrap_or(0);
                let thumb_bytes = dir_size_bytes(&root.join(".cache").join("thumbs"));
                let remote_bytes = dir_size_bytes(&root.join(".cache").join("remote_media"));
                serde_json::json!({
                    "active_items": items,
                    "trashed_items": trashed,
                    "unique_tags": tags,
                    "pools": pools,
                    "db_bytes": db_bytes,
                    "thumb_cache_bytes": thumb_bytes,
                    "remote_cache_bytes": remote_bytes,
                })
            }
            Err(_) => serde_json::json!({ "loaded": false }),
        };

        let queue_snap = app
            .try_state::<Arc<MaintenanceState>>()
            .map(|m| m.queue_snapshot())
            .unwrap_or_default();

        let recent_events: Vec<DiagnosticEvent> = DIAGNOSTIC_EVENTS
            .lock()
            .map(|e| e.iter().cloned().collect())
            .unwrap_or_default();

        let report = serde_json::json!({
            "app_version": env!("CARGO_PKG_VERSION"),
            "generated_at": Utc::now().to_rfc3339(),
            "diagnostics_enabled": enabled,
            "platform": {
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "cpu_threads": cpus,
                "wayland": std::env::var_os("WAYLAND_DISPLAY").is_some(),
                "gst_plugin_feature_rank": std::env::var("GST_PLUGIN_FEATURE_RANK").ok(),
            },
            "codecs": {
                "ffmpeg_available": ffmpeg_ok,
                "av1_fast_decoder": av1_decoder,
                "vaapi_available": vaapi,
            },
            "library": db_summary,
            "maintenance_queue": queue_snap,
            "recent_events": recent_events,
        });

        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
