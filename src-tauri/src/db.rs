//! SQLite schema initialization, migrations, and thread-safe connection pool (`DbPool`).
use rusqlite::Connection;
use std::path::Path;
use std::sync::Mutex;
use std::path::PathBuf;

pub fn open(db_path: &Path) -> Result<Connection, String> {
  let conn = Connection::open(db_path).map_err(|e| e.to_string())?;
  conn.busy_timeout(std::time::Duration::from_secs(30))
    .map_err(|e| e.to_string())?;
  conn
    .pragma_update(None, "journal_mode", "WAL")
    .map_err(|e| e.to_string())?;
  conn
    .pragma_update(None, "foreign_keys", "ON")
    .map_err(|e| e.to_string())?;
  Ok(conn)
}

/// Opens a dedicated read-only SQLite connection that can run concurrently
/// with writers in WAL mode without contending on the shared DbPool mutex.
pub fn open_reader(db_path: &Path) -> Result<Connection, String> {
  let conn = Connection::open(db_path).map_err(|e| e.to_string())?;
  conn.busy_timeout(std::time::Duration::from_secs(15))
    .map_err(|e| e.to_string())?;
  conn
    .pragma_update(None, "query_only", "ON")
    .map_err(|e| e.to_string())?;
  Ok(conn)
}

pub fn init_schema(conn: &Connection) -> Result<(), String> {
  conn.execute_batch(
    r#"
    CREATE TABLE IF NOT EXISTS items (
      item_id        INTEGER PRIMARY KEY,
      source         TEXT NOT NULL,
      source_id      TEXT NOT NULL,
      md5            TEXT,
      remote_url     TEXT,
      file_rel       TEXT NOT NULL,
      ext            TEXT,
      mime           TEXT,
      size_bytes     INTEGER,
      width          INTEGER,
      height         INTEGER,
      duration_sec   REAL,
      rating         TEXT,
      fav_count      INTEGER,
      score_total    INTEGER,
      created_at     TEXT,
      added_at       TEXT NOT NULL,
      primary_artist TEXT,
      trashed_at     TEXT,
      deleted_at     TEXT,
      UNIQUE(source, source_id)
    );

    CREATE TABLE IF NOT EXISTS tags (
      tag_id INTEGER PRIMARY KEY,
      name   TEXT NOT NULL UNIQUE,
      type   TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS item_tags (
      item_id INTEGER NOT NULL,
      tag_id  INTEGER NOT NULL,
      PRIMARY KEY (item_id, tag_id),
      FOREIGN KEY (item_id) REFERENCES items(item_id) ON DELETE CASCADE,
      FOREIGN KEY (tag_id)  REFERENCES tags(tag_id)  ON DELETE CASCADE
    );

    CREATE TABLE IF NOT EXISTS sources (
      source_row_id INTEGER PRIMARY KEY,
      url           TEXT NOT NULL UNIQUE
    );

    CREATE TABLE IF NOT EXISTS item_sources (
      item_id       INTEGER NOT NULL,
      source_row_id INTEGER NOT NULL,
      PRIMARY KEY (item_id, source_row_id),
      FOREIGN KEY (item_id) REFERENCES items(item_id) ON DELETE CASCADE,
      FOREIGN KEY (source_row_id) REFERENCES sources(source_row_id) ON DELETE CASCADE
    );

    CREATE TABLE IF NOT EXISTS settings (
      key   TEXT PRIMARY KEY,
      value TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS unavailable_posts (
      row_id       INTEGER PRIMARY KEY,
      source       TEXT NOT NULL,
      source_id    TEXT NOT NULL,
      seen_at      TEXT NOT NULL,
      reason       TEXT NOT NULL,
      sources_json TEXT NOT NULL,
      UNIQUE(source, source_id)
    );

    CREATE TABLE IF NOT EXISTS post_pools (
      source_id TEXT NOT NULL,
      pool_id   INTEGER NOT NULL,
      PRIMARY KEY (source_id, pool_id)
    );

    CREATE TABLE IF NOT EXISTS pool_scan_log (
      source_id TEXT PRIMARY KEY
    );

    CREATE TABLE IF NOT EXISTS stats_cache (
      cache_key        TEXT PRIMARY KEY,
      fingerprint_json TEXT NOT NULL,
      stats_json       TEXT NOT NULL,
      updated_at       TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS comic_progress (
      pool_id         INTEGER PRIMARY KEY,
      last_page       INTEGER NOT NULL DEFAULT 0,
      total_pages     INTEGER NOT NULL DEFAULT 0,
      bookmarked_page INTEGER,
      updated_at      INTEGER NOT NULL
    );

    CREATE TABLE IF NOT EXISTS collections (
      collection_id INTEGER PRIMARY KEY,
      name          TEXT NOT NULL,
      slug          TEXT NOT NULL UNIQUE,
      created_at    TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS collection_items (
      collection_id INTEGER NOT NULL,
      item_id       INTEGER NOT NULL,
      added_at      TEXT NOT NULL,
      PRIMARY KEY (collection_id, item_id),
      FOREIGN KEY (collection_id) REFERENCES collections(collection_id) ON DELETE CASCADE,
      FOREIGN KEY (item_id)       REFERENCES items(item_id) ON DELETE CASCADE
    );

    CREATE TABLE IF NOT EXISTS saved_searches (
      search_id  INTEGER PRIMARY KEY,
      name       TEXT NOT NULL,
      query      TEXT NOT NULL,
      created_at TEXT NOT NULL
    );
    "#,
  )
  .map_err(|e| e.to_string())?;

  // Safe schema migrations for existing libraries (Parent/Child post relationships)
  let mut has_parent_id = false;
  let mut has_children_json = false;
  if let Ok(mut stmt) = conn.prepare("PRAGMA table_info(items)") {
    if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) {
      for col in rows.flatten() {
        if col == "parent_id" {
          has_parent_id = true;
        } else if col == "children_json" {
          has_children_json = true;
        }
      }
    }
  }
  if !has_parent_id {
    conn.execute("ALTER TABLE items ADD COLUMN parent_id INTEGER", []).ok();
  }
  if !has_children_json {
    conn.execute("ALTER TABLE items ADD COLUMN children_json TEXT", []).ok();
  }

  //Create all indexes AFTER all tables exist
  conn.execute("CREATE INDEX IF NOT EXISTS idx_items_added_at ON items(added_at)", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_items_trashed_at ON items(trashed_at)", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_items_active_added ON items(added_at DESC, item_id DESC) WHERE trashed_at IS NULL", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_items_active_rating ON items(rating) WHERE trashed_at IS NULL", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_items_active_score ON items(score_total DESC, item_id DESC) WHERE trashed_at IS NULL", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_items_active_favs ON items(fav_count DESC, item_id DESC) WHERE trashed_at IS NULL", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_items_md5_lookup ON items(md5) WHERE md5 IS NOT NULL", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_items_parent_id ON items(parent_id) WHERE parent_id IS NOT NULL", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_tags_name ON tags(name)", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_tags_type ON tags(type)", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_collection_items_item ON collection_items(item_id)", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_item_tags_tag_id ON item_tags(tag_id)", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_post_pools_pool_id ON post_pools(pool_id)", []).ok();
  conn.execute("CREATE INDEX IF NOT EXISTS idx_unavailable_seen_at ON unavailable_posts(seen_at)", []).ok();

  crate::fa::db_ops::normalize_legacy_fa_dates(conn);

  Ok(())
}


pub struct DbPool {
    conn: Mutex<Option<Connection>>,
    path: Mutex<Option<PathBuf>>,
}

impl DbPool {
    pub fn new() -> Self {
        Self {
            conn: Mutex::new(None),
            path: Mutex::new(None),
        }
    }

    pub fn set_path(&self, db_path: PathBuf) -> Result<(), String> {
        let conn = open(&db_path)?;
        init_schema(&conn)?;
        *self.path.lock().map_err(|e| e.to_string())? = Some(db_path);
        *self.conn.lock().map_err(|e| e.to_string())? = Some(conn);
        Ok(())
    }

    pub fn clear(&self) {
        *self.conn.lock().unwrap() = None;
        *self.path.lock().unwrap() = None;
    }

      pub fn get(&self) -> Result<std::sync::MutexGuard<'_, Option<Connection>>, String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        if guard.is_none() {
            return Err("Database not loaded".to_string());
        }
        Ok(guard)
    }
}