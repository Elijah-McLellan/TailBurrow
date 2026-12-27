//! Tauri IPC command registry and shared command helpers.
//!
//! Submodules are grouped by domain (`library_ops/`, `maintenance/`, `sync/`,
//! `pools.rs`, `relations.rs`, `stats.rs`, `export.rs`, `security.rs`, `shutdown.rs`,
//! `updater.rs`, `diagnostics.rs`). See `docs/ARCHITECTURE.md` for the full command map.

use crate::{config, db, library};
use sha2::{Sha256, Digest};
use chrono::Utc;
use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_fs::FsExt;
use std::io::{Read, Write};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use crate::fa::{FAState, FASyncStatus};

mod diagnostics;
mod export;
mod library_ops;
mod maintenance;
mod pools;
mod relations;
mod security;
mod shutdown;
mod stats;
mod sync;
mod updater;

pub use diagnostics::*;
pub use export::*;
pub use library_ops::*;
pub use maintenance::*;
pub use pools::*;
pub use relations::*;
pub use security::*;
pub use shutdown::*;
pub use stats::*;
pub use sync::*;
pub use updater::*;

fn open_reader_for_app(app: &tauri::AppHandle) -> Result<(PathBuf, Connection), String> {
    let root = get_root(app)?;
    let db_path = library::db_path(&root);
    if !db_path.exists() {
        return Err("Database not loaded".to_string());
    }
    let conn = db::open_reader(&db_path)?;
    Ok((root, conn))
}

fn sleep_interruptible(duration: std::time::Duration, cancel: &AtomicBool) -> bool {
    let start = std::time::Instant::now();
    let step = std::time::Duration::from_millis(50);
    while start.elapsed() < duration {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        let remaining = duration.saturating_sub(start.elapsed());
        std::thread::sleep(remaining.min(step));
    }
    cancel.load(Ordering::Relaxed)
}


pub fn get_root(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
  let cfg = config::load_config(app)?;
  let root = cfg.library_root.ok_or("Library root not set yet")?;
  Ok(PathBuf::from(root))
}

fn with_db<F, T>(app: &tauri::AppHandle, f: F) -> Result<T, String>
where
    F: FnOnce(&Connection) -> Result<T, String>,
{
    let pool = app.state::<db::DbPool>();
    let guard = pool.get()?;
    let conn = guard.as_ref().unwrap(); // safe because get() checks for None
    f(conn)
}

fn sanitize_slug(s: &str) -> String {
  let mut out = s.trim().to_lowercase().replace(' ', "_");
  for ch in ['<', '>', ';', ':', '"', '/', '\\', '|', '?', '*'] {
    out = out.replace(ch, "");
  }
  if out.is_empty() {
    out = "unknown_artist".into();
  }
  out
}

fn pick_primary_artist(artists: &[String]) -> String {
  let deny = [
    "sound_warning",
    "conditional_dnp",
    "unknown_artist",
    "epilepsy_warning",
    "avoid_posting",
  ];
  artists
    .iter()
    .find(|a| !deny.contains(&a.as_str()))
    .cloned()
    .unwrap_or_else(|| "unknown_artist".into())
}

pub(in crate::commands) fn parse_e621_tags(post: &serde_json::Value) -> E621Tags {
  let tags_obj = post.get("tags");
  let vec_from = |k: &str| -> Vec<String> {
    tags_obj
      .and_then(|t| t.get(k))
      .and_then(|v| v.as_array())
      .map(|a| {
        a.iter()
          .filter_map(|x| x.as_str().map(String::from))
          .collect()
      })
      .unwrap_or_default()
  };
  E621Tags {
    general: vec_from("general"),
    species: vec_from("species"),
    character: vec_from("character"),
    artist: vec_from("artist"),
    meta: vec_from("meta"),
    lore: vec_from("lore"),
    copyright: vec_from("copyright"),
  }
}

#[derive(Serialize)]
pub struct Status {
  pub ok: bool,
  pub message: String,
}


#[derive(Serialize)]
pub struct ItemDto {
  pub item_id: i64,
  pub source: String,
  pub source_id: String,
  pub remote_url: Option<String>,
  pub file_rel: String,
  pub file_abs: String,
  pub thumb_abs: Option<String>,
  pub media_url: Option<String>,
  pub ext: Option<String>,
  pub sources: Vec<String>,
  pub rating: Option<String>,
  pub fav_count: Option<i64>,
  pub score_total: Option<i64>,
  pub timestamp: Option<String>,
  pub added_at: String,
  pub tags_general: Vec<String>,
  pub tags_artist: Vec<String>,
  pub tags_copyright: Vec<String>,
  pub tags_character: Vec<String>,
  pub tags_species: Vec<String>,
  pub tags_meta: Vec<String>,
  pub tags_lore: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ZipExportProgress {
  pub current: u32,
  pub total: u32,
  pub filename: String,
}

#[cfg(test)]
mod tests;
