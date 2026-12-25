//! Per-library encrypted secrets vault (`.cache/secrets.json`) for API keys and PIN hashes.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use aes_gcm::{aead::Aead, Aes256Gcm, Key, KeyInit, Nonce};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use rand::RngCore;
use sha2::{Digest, Sha256};

static SECRETS_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

// Application-specific key derivation seed
// Frozen KDF domain constant — DO NOT bump with app versions or existing encrypted secrets will become unreadable.
const APP_SECRET: &[u8] = b"tailburrow-v0.3.3-credential-protection";
// Legacy fixed 12-byte nonce — read-only fallback for migrating pre-v0.4.1 files
const LEGACY_NONCE: &[u8; 12] = b"tailburrow01";
const V2_PREFIX: &str = "v2:";

fn derive_key() -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(APP_SECRET);
    let hash = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&hash);
    key
}

fn encrypt(plaintext: &str) -> Result<String, String> {
    let binding = derive_key();
    let key = Key::<Aes256Gcm>::from_slice(&binding);
    let cipher = Aes256Gcm::new(key);

    // Fresh cryptographically random 96-bit nonce per write
    let mut nonce_bytes = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| format!("Encryption failed: {}", e))?;

    let mut payload = Vec::with_capacity(12 + ciphertext.len());
    payload.extend_from_slice(&nonce_bytes);
    payload.extend_from_slice(&ciphertext);

    Ok(format!("{}{}", V2_PREFIX, BASE64.encode(&payload)))
}

fn decrypt_v2(payload_b64: &str) -> Result<String, String> {
    let payload = BASE64
        .decode(payload_b64)
        .map_err(|e| format!("Base64 decode failed: {}", e))?;
    if payload.len() < 12 {
        return Err("Corrupted v2 secrets payload".to_string());
    }
    let (nonce_bytes, ciphertext) = payload.split_at(12);
    let binding = derive_key();
    let key = Key::<Aes256Gcm>::from_slice(&binding);
    let cipher = Aes256Gcm::new(key);
    let nonce = Nonce::from_slice(nonce_bytes);

    let plaintext = cipher
        .decrypt(nonce, ciphertext)
        .map_err(|e| format!("Decryption failed: {}", e))?;
    String::from_utf8(plaintext).map_err(|e| format!("UTF-8 decode failed: {}", e))
}

fn decrypt_legacy_v1(ciphertext_b64: &str) -> Result<String, String> {
    let binding = derive_key();
    let key = Key::<Aes256Gcm>::from_slice(&binding);
    let cipher = Aes256Gcm::new(key);
    let nonce = Nonce::from_slice(LEGACY_NONCE);
    let ciphertext = BASE64
        .decode(ciphertext_b64)
        .map_err(|e| format!("Base64 decode failed: {}", e))?;
    let plaintext = cipher
        .decrypt(nonce, ciphertext.as_ref())
        .map_err(|e| format!("Decryption failed: {}", e))?;
    String::from_utf8(plaintext).map_err(|e| format!("UTF-8 decode failed: {}", e))
}

/// Initialize secrets storage — call with the library root path
pub fn init(library_root: PathBuf) {
    let dir = library_root.join(".cache");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut guard) = SECRETS_DIR.lock() {
        *guard = Some(dir);
    }
}

/// Clear active secrets storage directory (e.g. when unloading a library or on DB init failure)
pub fn clear() {
    if let Ok(mut guard) = SECRETS_DIR.lock() {
        *guard = None;
    }
}

fn load_all_from_dir(dir: &Path) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let path = dir.join("secrets.json");
    if !path.exists() {
        return Ok(serde_json::Map::new());
    }
    let content = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Ok(serde_json::Map::new());
    }

    // Try v2 (random-nonce AES-GCM) format first
    if let Some(v2_b64) = trimmed.strip_prefix(V2_PREFIX) {
        let plaintext = decrypt_v2(v2_b64)?;
        let serde_json::Value::Object(map) = serde_json::from_str(&plaintext)
            .map_err(|e| format!("Corrupted v2 secrets JSON: {e}"))?
        else {
            return Err("Corrupted v2 secrets payload: expected JSON object".to_string());
        };
        return Ok(map);
    }

    // Try legacy v1 (static-nonce AES-GCM) and transparently upgrade to v2
    if let Ok(plaintext) = decrypt_legacy_v1(trimmed) {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str(&plaintext) {
            let _ = save_all_to_dir(dir, &map);
            return Ok(map);
        }
    }

    // Fall back to plaintext JSON (migration from very old versions)
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str(&content) {
        let _ = save_all_to_dir(dir, &map);
        return Ok(map);
    }

    Err("Failed to decrypt or parse secrets.json; refusing to overwrite existing secrets.".to_string())
}

fn save_all_to_dir(
    dir: &Path,
    map: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    if !dir.exists() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(&serde_json::Value::Object(map.clone()))
        .map_err(|e| e.to_string())?;
    let encrypted = encrypt(&json)?;

    // Write atomically via a temporary file with restrictive permissions
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!("secrets.{}.{}.tmp", std::process::id(), seq));
    let final_path = dir.join("secrets.json");

    std::fs::write(&tmp_path, encrypted).map_err(|e| e.to_string())?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600));
    }

    if let Err(e) = std::fs::rename(&tmp_path, &final_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.to_string());
    }
    Ok(())
}

pub fn set_secret(key: &str, value: &str) -> Result<(), String> {
    let guard = SECRETS_DIR.lock().map_err(|e| e.to_string())?;
    let dir = guard
        .as_ref()
        .ok_or_else(|| "Secrets storage not initialized".to_string())?;
    let mut map = load_all_from_dir(dir)?;
    map.insert(
        key.to_string(),
        serde_json::Value::String(value.to_string()),
    );
    save_all_to_dir(dir, &map)
}

pub fn get_secret(key: &str) -> Result<Option<String>, String> {
    let guard = SECRETS_DIR.lock().map_err(|e| e.to_string())?;
    let dir = guard
        .as_ref()
        .ok_or_else(|| "Secrets storage not initialized".to_string())?;
    let map = load_all_from_dir(dir)?;
    Ok(map.get(key).and_then(|v| v.as_str()).map(|s| s.to_string()))
}

pub fn delete_secret(key: &str) -> Result<(), String> {
    let guard = SECRETS_DIR.lock().map_err(|e| e.to_string())?;
    let dir = guard
        .as_ref()
        .ok_or_else(|| "Secrets storage not initialized".to_string())?;
    let mut map = load_all_from_dir(dir)?;
    map.remove(key);
    save_all_to_dir(dir, &map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_temp_dir(label: &str) -> PathBuf {
        let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "tailburrow-secrets-test-{}-{}-{}",
            std::process::id(),
            n,
            label
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn v2_uses_fresh_random_nonce_per_write() {
        let a = encrypt("{\"token\":\"abc\"}").unwrap();
        let b = encrypt("{\"token\":\"abc\"}").unwrap();
        assert!(a.starts_with(V2_PREFIX));
        assert!(b.starts_with(V2_PREFIX));
        assert_ne!(a, b, "identical plaintexts must produce distinct ciphertexts");
        assert_eq!(decrypt_v2(a.strip_prefix(V2_PREFIX).unwrap()).unwrap(), "{\"token\":\"abc\"}");
        assert_eq!(decrypt_v2(b.strip_prefix(V2_PREFIX).unwrap()).unwrap(), "{\"token\":\"abc\"}");
    }

    #[test]
    fn migrates_legacy_v1_and_plaintext_files_to_v2() {
        let dir = make_temp_dir("migrate");
        let path = dir.join("secrets.json");

        // 1. Write legacy v1 encrypted blob (static nonce)
        let binding = derive_key();
        let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&binding));
        let legacy_ct = cipher
            .encrypt(Nonce::from_slice(LEGACY_NONCE), br#"{"api_key":"legacy_v1"}"#.as_ref())
            .unwrap();
        std::fs::write(&path, BASE64.encode(legacy_ct)).unwrap();

        let loaded = load_all_from_dir(&dir).unwrap();
        assert_eq!(loaded.get("api_key").and_then(|v| v.as_str()), Some("legacy_v1"));
        let upgraded = std::fs::read_to_string(&path).unwrap();
        assert!(upgraded.starts_with(V2_PREFIX), "v1 file should transparently upgrade to v2");

        // 2. Write plaintext JSON and verify upgrade to v2
        std::fs::write(&path, r#"{"api_key":"plaintext_val"}"#).unwrap();
        let loaded2 = load_all_from_dir(&dir).unwrap();
        assert_eq!(loaded2.get("api_key").and_then(|v| v.as_str()), Some("plaintext_val"));
        let upgraded2 = std::fs::read_to_string(&path).unwrap();
        assert!(upgraded2.starts_with(V2_PREFIX), "plaintext file should transparently upgrade to v2");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
