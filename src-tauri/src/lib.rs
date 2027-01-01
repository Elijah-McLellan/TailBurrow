#![recursion_limit = "256"]
//! Tauri application bootstrap: managed state setup, Linux GStreamer/Wayland config, and IPC registration.
mod commands;
mod config;
mod db;
#[cfg(feature = "experimental-scrapers")]
mod chrome;
mod e621;
mod library;
mod media_server;

pub mod fa; 
pub mod twitter;
mod secrets;

use tauri::{Emitter, Manager}; 
use tauri_plugin_fs::FsExt;
use std::sync::{Arc, Mutex};

#[cfg(target_os = "linux")]
fn is_wayland_session() -> bool {
  if let Ok(gdk_backend) = std::env::var("GDK_BACKEND") {
    let first = gdk_backend.split(',').next().unwrap_or("").trim();
    if first.eq_ignore_ascii_case("x11") {
      return false;
    }
  }
  std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
    || std::env::var("XDG_SESSION_TYPE")
      .map(|v| v.eq_ignore_ascii_case("wayland"))
      .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn configure_linux_media_env() {
  // Use dedicated non-overlay scrollbars on GTK/WebKitGTK so scrollbars don't float over right-edge UI.
  if std::env::var_os("GTK_OVERLAY_SCROLLING").is_none() {
    std::env::set_var("GTK_OVERLAY_SCROLLING", "0");
  }

  // Respect explicit user overrides for GStreamer decoder ranking.
  if std::env::var_os("GST_PLUGIN_FEATURE_RANK").is_some() {
    return;
  }

  // Prefer FFmpeg's multi-threaded SIMD VP9/VP8 decoders (avdec_vp9/avdec_vp8)
  // over libvpx (vp9dec/vp8dec), and prefer fast multi-threaded AV1 decoders
  // (dav1ddec/avdec_av1) over slow single-threaded libaom (av1dec).
  // Hardware VA-API decoders (gst-plugin-va: vavp9dec/vah264dec/vaav1dec) rank
  // at PRIMARY+1, so Intel/AMD hardware decode still wins whenever installed.
  let mut ranks: Vec<&str> = vec![
    "vp9dec:MARGINAL",
    "avdec_vp9:PRIMARY",
    "vp8dec:MARGINAL",
    "avdec_vp8:PRIMARY",
    "av1dec:MARGINAL",
    "dav1ddec:PRIMARY",
    "avdec_av1:PRIMARY",
  ];

  // On hybrid iGPU + NVIDIA laptops where the desktop runs on the iGPU,
  // GStreamer's nvcodec decoders (nvh264dec, nvvp8dec, nvvp9dec) wake the
  // discrete NVIDIA GPU into P0 (~20W) and allocate persistent CUDA VRAM
  // inside WebKitWebProcess, ramping up laptop fans even on short previews.
  // Unless PRIME offload is explicitly requested, keep playback on iGPU VA-API
  // or multi-threaded CPU decode.
  if std::env::var_os("__NV_PRIME_RENDER_OFFLOAD").is_none() {
    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
      let mut has_nvidia = false;
      let mut has_igpu = false;
      for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else { continue };
        if !name_str.starts_with("card") || name_str.contains('-') {
          continue;
        }
        let uevent_path = entry.path().join("device").join("uevent");
        if let Ok(content) = std::fs::read_to_string(uevent_path) {
          for line in content.lines() {
            if let Some(driver) = line.strip_prefix("DRIVER=") {
              match driver {
                "nvidia" => has_nvidia = true,
                "i915" | "xe" | "amdgpu" => has_igpu = true,
                _ => {}
              }
            }
          }
        }
      }

      if has_nvidia && has_igpu {
        ranks.extend_from_slice(&[
          "nvh264dec:NONE",
          "nvh265dec:NONE",
          "nvvp8dec:NONE",
          "nvvp9dec:NONE",
          "nvav1dec:NONE",
          "nvmpeg2videodec:NONE",
          "nvmpeg4videodec:NONE",
          "nvmpegvideodec:NONE",
          "nvjpegdec:NONE",
        ]);
      }
    }
  }

  std::env::set_var("GST_PLUGIN_FEATURE_RANK", ranks.join(","));
}

pub fn run() {
  #[cfg(target_os = "linux")]
  configure_linux_media_env();

  let media_server = crate::media_server::MediaServer::start()
    .expect("failed to start local media server");

  tauri::Builder::default()
    .plugin(tauri_plugin_dialog::init())
    .plugin(tauri_plugin_opener::init())
    .plugin(tauri_plugin_fs::init())
    .manage(media_server)
    .manage(Arc::new(Mutex::new(commands::SyncState::default())))
    .manage(Arc::new(commands::MaintenanceState::default()))
    .manage(crate::twitter::TwitterState::new())
    .manage(crate::fa::FAState::new())
    .manage(crate::db::DbPool::new())
    .setup(|app| {
      #[cfg(target_os = "linux")]
      if is_wayland_session() {
        if let Some(window) = app.get_webview_window("main") {
          let _ = window.set_decorations(false);
        }
      }

      // Load DB if library root is already set
      if let Ok(cfg) = crate::config::load_config(app.handle()) {
          if let Some(root) = cfg.library_root {
              let root_path = std::path::PathBuf::from(&root);
              if root_path.exists() {
                  // Ensure directory layout & migrate legacy db/library.sqlite BEFORE opening DbPool
                  let init_res = crate::library::ensure_layout(&root_path).and_then(|()| {
                      let pool = app.state::<crate::db::DbPool>();
                      pool.set_path(crate::library::db_path(&root_path))
                  });

                  match init_res {
                      Ok(()) => {
                          crate::secrets::init(root_path.clone());
                          if let Ok(guard) = app.state::<crate::db::DbPool>().get() {
                              if let Some(conn) = guard.as_ref() {
                                  commands::init_diagnostics_from_db(conn);
                              }
                          }
                          let _ = app.fs_scope().allow_directory(&root_path, true);
                          let _ = crate::library::allow_asset_dirs(app.handle(), &root_path);
                          app.state::<crate::media_server::MediaServer>().set_root(Some(root_path));
                      }
                      Err(e) => {
                          eprintln!("Failed to load database: {}", e);
                          crate::secrets::clear();
                          app.state::<crate::db::DbPool>().clear();
                          app.state::<crate::media_server::MediaServer>().set_root(None);
                          if let Ok(mut cfg2) = crate::config::load_config(app.handle()) {
                              cfg2.library_root = None;
                              let _ = crate::config::save_config(app.handle(), &cfg2);
                          }
                      }
                  }
              }
          }
      }
      Ok(())
    })
    .on_window_event(|window, event| {
      if window.label() != "main" {
        return;
      }
      if let tauri::WindowEvent::CloseRequested { api, .. } = event {
        let app = window.app_handle();
        if !commands::ALLOW_APP_CLOSE.load(std::sync::atomic::Ordering::SeqCst) {
          let active = commands::active_background_tasks(app);
          if !active.is_empty() {
            api.prevent_close();
            let _ = app.emit("app-close-requested", active);
            return;
          }
        }
        commands::request_cancel_all_background_tasks(app);
      }
    })
    .invoke_handler(tauri::generate_handler![
      commands::add_e621_post,
      commands::get_config,
      commands::set_library_root,
      commands::list_items,
      commands::trash_item,
      commands::get_library_stats,
      commands::get_library_detailed_stats,
      commands::clear_library_root,
      commands::update_item_tags,
      commands::fa_set_credentials,
      commands::fa_set_target_username,
      commands::fa_open_login_window,
      commands::fa_focus_window,
      commands::fa_start_sync,
      commands::fa_sync_status,
      commands::fa_cancel_sync,
      commands::get_trashed_items,
      commands::restore_item,
      commands::empty_trash,
      commands::auto_clean_trash,
      commands::fa_get_cred_info,
      commands::fa_clear_credentials,
      commands::update_item_rating,
      commands::update_item_sources,
      commands::get_trash_count,
      commands::ensure_thumbnail,
      commands::check_ffmpeg_status,
      commands::check_ruffle_status,
      commands::open_swf_with_ruffle,
      commands::e621_clear_credentials,
      commands::e621_get_cred_info,
      commands::e621_set_credentials,
      commands::e621_verify_credentials,
      commands::e621_test_connection,
      commands::e621_fetch_posts,
      commands::e621_favorite,
      commands::e621_list_tag_subscriptions,
      commands::e621_follow_artist,
      commands::e621_unfollow_artist,
      commands::e621_sync_start,
      commands::e621_sync_status,
      commands::e621_clear_unavailable,
      commands::e621_sync_cancel,
      commands::e621_unavailable_list,
      commands::has_app_lock,
      commands::set_app_lock,
      commands::verify_app_lock,
      commands::clear_app_lock,
      commands::set_safe_pin,
      commands::has_safe_pin,
      commands::verify_safe_pin,
      commands::clear_safe_pin,
      commands::get_unscanned_e621_ids,
      commands::get_known_pool_ids,
      commands::check_posts_for_pools,
      commands::fetch_pool_infos_batch,
      commands::get_pool_posts,
      commands::save_pools_cache,
      commands::load_pools_cache,
      commands::clear_pools_cache,
      commands::load_comic_progress,
      commands::save_comic_progress_entry,
      commands::proxy_remote_media,
      commands::import_local_files,
      commands::maintenance_start_deleted_check,
      commands::maintenance_deleted_check_status,
      commands::maintenance_start_metadata_update,
      commands::maintenance_metadata_update_status,
      commands::maintenance_start_fa_upgrade,
      commands::maintenance_fa_upgrade_status,
      commands::maintenance_get_deleted_results,
      commands::maintenance_cancel_deleted_check,
      commands::maintenance_cancel_metadata_update,
      commands::maintenance_cancel_fa_upgrade,
      commands::maintenance_start_thumb_backfill,
      commands::maintenance_thumb_backfill_status,
      commands::maintenance_cancel_thumb_backfill,
      commands::run_library_health_check,
      commands::optimize_library_database,
      commands::clear_media_caches,
      commands::maintenance_start_repair_missing,
      commands::maintenance_start_orphan_import,
      commands::maintenance_health_repair_status,
      commands::maintenance_cancel_health_repair,
      commands::maintenance_queue_status,
      commands::maintenance_cancel_queued,
      commands::remove_missing_db_entries,
      commands::e621_unfavorite,
      commands::search_tags,
      commands::get_post_pools,
      commands::load_app_settings,
      commands::twitter_open_login_window,
      commands::twitter_focus_window,
      commands::twitter_get_cred_info,
      commands::twitter_clear_credentials,
      commands::twitter_start_sync,
      commands::twitter_sync_status,
      commands::twitter_cancel_sync,
      commands::save_app_settings,
      commands::copy_library_image,
      commands::open_library_file,
      commands::reveal_library_file,
      commands::export_items_zip,
      commands::confirm_safe_shutdown,
      commands::check_for_updates,
      commands::download_update_asset,
      commands::reveal_downloaded_update,
      commands::get_media_url,
      commands::get_diagnostics_enabled,
      commands::set_diagnostics_enabled,
      commands::get_diagnostic_report,
      commands::clear_diagnostic_data,
      commands::get_post_relations,
      commands::download_e621_post_by_id,
      commands::list_collections,
      commands::create_collection,
      commands::rename_collection,
      commands::delete_collection,
      commands::add_items_to_collection,
      commands::remove_items_from_collection,
      commands::get_item_collections,
      commands::list_saved_searches,
      commands::create_saved_search,
      commands::delete_saved_search,
      commands::get_artist_local_counts,
    ])
    .run(tauri::generate_context!())
    .expect("error while running tauri application");
}