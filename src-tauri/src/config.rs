//! Persistent app config (`config.json`) storing the active library root directory.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppConfig {
    pub library_root: Option<String>,
}

const POINTER_FILENAME: &str = ".tailburrow-root";

fn portable_pointer_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join(POINTER_FILENAME)))
}

fn persistent_pointer_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    Ok(dir.join(POINTER_FILENAME))
}

fn legacy_temp_pointer_path() -> PathBuf {
    std::env::temp_dir().join("tailburrow").join(POINTER_FILENAME)
}

fn read_non_empty(path: &Path) -> Result<Option<String>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let content = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let trimmed = content.trim().to_string();
    Ok(if trimmed.is_empty() { None } else { Some(trimmed) })
}

fn read_pointer_from_paths(
    portable: Option<&Path>,
    persistent: &Path,
    legacy_tmp: &Path,
) -> Result<Option<String>, String> {
    if let Some(p) = portable {
        if let Some(root) = read_non_empty(p)? {
            return Ok(Some(root));
        }
    }

    if let Some(root) = read_non_empty(persistent)? {
        return Ok(Some(root));
    }

    // One-time migration from legacy /tmp/tailburrow/.tailburrow-root
    if let Some(root) = read_non_empty(legacy_tmp)? {
        if let Some(parent) = persistent.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(persistent, &root);
        return Ok(Some(root));
    }

    Ok(None)
}

fn write_pointer_to_paths(
    portable: Option<&Path>,
    persistent: &Path,
    root: &str,
) -> Result<(), String> {
    // Preserve portable mode if the user explicitly has a pointer next to the executable
    if let Some(p) = portable {
        if p.is_file() && fs::write(p, root).is_ok() {
            return Ok(());
        }
    }

    if let Some(parent) = persistent.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(persistent, root).map_err(|e| e.to_string())
}

fn clear_pointer_paths(portable: Option<&Path>, persistent: &Path, legacy_tmp: &Path) {
    if let Some(p) = portable {
        if p.is_file() {
            let _ = fs::remove_file(p);
        }
    }
    let _ = fs::remove_file(persistent);
    let _ = fs::remove_file(legacy_tmp);
}

pub fn load_config(app: &AppHandle) -> Result<AppConfig, String> {
    let portable = portable_pointer_path();
    let persistent = persistent_pointer_path(app)?;
    let legacy_tmp = legacy_temp_pointer_path();
    let root = read_pointer_from_paths(portable.as_deref(), &persistent, &legacy_tmp)?;
    Ok(AppConfig { library_root: root })
}

pub fn save_config(app: &AppHandle, cfg: &AppConfig) -> Result<(), String> {
    let portable = portable_pointer_path();
    let persistent = persistent_pointer_path(app)?;
    let legacy_tmp = legacy_temp_pointer_path();
    match &cfg.library_root {
        Some(root) => write_pointer_to_paths(portable.as_deref(), &persistent, root),
        None => {
            clear_pointer_paths(portable.as_deref(), &persistent, &legacy_tmp);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(label: &str) -> PathBuf {
        let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "tailburrow-config-test-{}-{}-{}",
            std::process::id(),
            n,
            label
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn migrates_legacy_temp_pointer_to_persistent() {
        let base = make_temp_dir("migrate");
        let portable = base.join("exe").join(POINTER_FILENAME);
        let persistent = base.join("config").join(POINTER_FILENAME);
        let legacy = base.join("tmp").join(POINTER_FILENAME);

        fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        fs::write(&legacy, "/home/user/MyLibrary\n").unwrap();

        let loaded = read_pointer_from_paths(Some(&portable), &persistent, &legacy).unwrap();
        assert_eq!(loaded.as_deref(), Some("/home/user/MyLibrary"));
        assert_eq!(
            fs::read_to_string(&persistent).unwrap(),
            "/home/user/MyLibrary"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn prefers_portable_pointer_when_present() {
        let base = make_temp_dir("portable");
        let portable = base.join("exe").join(POINTER_FILENAME);
        let persistent = base.join("config").join(POINTER_FILENAME);
        let legacy = base.join("tmp").join(POINTER_FILENAME);

        fs::create_dir_all(portable.parent().unwrap()).unwrap();
        fs::create_dir_all(persistent.parent().unwrap()).unwrap();
        fs::write(&portable, "/portable/lib").unwrap();
        fs::write(&persistent, "/persistent/lib").unwrap();

        let loaded = read_pointer_from_paths(Some(&portable), &persistent, &legacy).unwrap();
        assert_eq!(loaded.as_deref(), Some("/portable/lib"));

        // Writing updates the portable pointer if it already exists
        write_pointer_to_paths(Some(&portable), &persistent, "/portable/lib2").unwrap();
        assert_eq!(fs::read_to_string(&portable).unwrap(), "/portable/lib2");
        assert_eq!(fs::read_to_string(&persistent).unwrap(), "/persistent/lib");

        // Clearing removes all pointers
        clear_pointer_paths(Some(&portable), &persistent, &legacy);
        assert!(!portable.exists());
        assert!(!persistent.exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn writes_to_persistent_by_default() {
        let base = make_temp_dir("persistent");
        let portable = base.join("exe").join(POINTER_FILENAME);
        let persistent = base.join("config").join(POINTER_FILENAME);
        let legacy = base.join("tmp").join(POINTER_FILENAME);

        write_pointer_to_paths(Some(&portable), &persistent, "/user/lib").unwrap();
        assert!(!portable.exists());
        assert_eq!(fs::read_to_string(&persistent).unwrap(), "/user/lib");

        let loaded = read_pointer_from_paths(Some(&portable), &persistent, &legacy).unwrap();
        assert_eq!(loaded.as_deref(), Some("/user/lib"));

        let _ = fs::remove_dir_all(&base);
    }
}
