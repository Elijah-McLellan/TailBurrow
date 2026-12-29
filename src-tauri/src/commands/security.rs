//! App lock PIN and Safe Mode PIN hashing, verification, and management commands.
use super::*;

pub(super) fn hash_pin(pin: &str, prefix: &str) -> String {
    use argon2::{
        password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
        Argon2,
    };
    let salt = SaltString::generate(&mut OsRng);
    let domain_input = format!("{}:{}", prefix, pin);
    Argon2::default()
        .hash_password(domain_input.as_bytes(), &salt)
        .map(|h| h.to_string())
        .unwrap_or_else(|_| {
            // Unreachable with default Argon2 params; fall back to salted SHA-256
            let raw_salt: [u8; 16] = rand::random();
            let salted = format!("{}:{}:{}", prefix, hex::encode(raw_salt), pin);
            let hash = Sha256::digest(salted.as_bytes());
            format!("{}${}", hex::encode(raw_salt), hex::encode(hash))
        })
}

pub(super) fn verify_pin_hash(pin: &str, prefix: &str, stored: &str) -> bool {
    // Current Argon2id PHC format ($argon2id$...)
    if stored.starts_with("$argon2") {
        use argon2::{
            password_hash::{PasswordHash, PasswordVerifier},
            Argon2,
        };
        let Ok(parsed) = PasswordHash::new(stored) else {
            return false;
        };
        let domain_input = format!("{}:{}", prefix, pin);
        return Argon2::default()
            .verify_password(domain_input.as_bytes(), &parsed)
            .is_ok();
    }

    // Legacy MD5 hashes during migration
    if !stored.contains('$') {
        let legacy_salted = format!("{}_{}", prefix, pin);
        let legacy_hash = format!("{:x}", md5::compute(legacy_salted.as_bytes()));
        return legacy_hash == stored;
    }

    // Legacy salted SHA-256 hashes during migration
    let parts: Vec<&str> = stored.splitn(2, '$').collect();
    if parts.len() != 2 { return false; }
    let salted = format!("{}:{}:{}", prefix, parts[0], pin);
    let hash = Sha256::digest(salted.as_bytes());
    format!("{}${}", parts[0], hex::encode(hash)) == stored
}

fn verify_and_upgrade_pin(secret_key: &str, pin: &str, prefix: &str, stored: &str) -> bool {
    let ok = verify_pin_hash(pin, prefix, stored);
    if ok && !stored.starts_with("$argon2") {
        let upgraded = hash_pin(pin, prefix);
        let _ = crate::secrets::set_secret(secret_key, &upgraded);
    }
    ok
}

#[tauri::command]
pub fn has_app_lock() -> Result<bool, String> {
    Ok(crate::secrets::get_secret("app_lock_hash")?.is_some())
}

#[tauri::command]
pub fn set_app_lock(pin: String, current_pin: Option<String>) -> Result<(), String> {
    if let Some(existing) = crate::secrets::get_secret("app_lock_hash")? {
        let provided = current_pin.as_deref().map(str::trim).unwrap_or("");
        if provided.is_empty() || !verify_pin_hash(provided, "tailburrow_lock", &existing) {
            return Err("Current PIN is required to replace an existing app lock.".into());
        }
    }
    let pin = pin.trim();
    if pin.len() < 4 {
        return Err("PIN must be at least 4 characters".into());
    }
    let hash = hash_pin(pin, "tailburrow_lock");
    crate::secrets::set_secret("app_lock_hash", &hash)?;
    Ok(())
}

#[tauri::command]
pub fn verify_app_lock(pin: String) -> Result<bool, String> {
    let stored = match crate::secrets::get_secret("app_lock_hash")? {
        Some(h) => h,
        None => return Ok(true),
    };
    Ok(verify_and_upgrade_pin("app_lock_hash", pin.trim(), "tailburrow_lock", &stored))
}

#[tauri::command]
pub fn clear_app_lock(pin: String) -> Result<(), String> {
    let stored = crate::secrets::get_secret("app_lock_hash")?
        .ok_or("No lock configured")?;
    if !verify_pin_hash(pin.trim(), "tailburrow_lock", &stored) {
        return Err("Incorrect PIN".into());
    }
    crate::secrets::delete_secret("app_lock_hash")?;
    let _ = crate::secrets::delete_secret("app_safe_hash");
    Ok(())
}

#[tauri::command]
pub fn set_safe_pin(pin: String, current_pin: Option<String>) -> Result<(), String> {
    if let Some(existing_safe) = crate::secrets::get_secret("app_safe_hash")? {
        let provided = current_pin.as_deref().map(str::trim).unwrap_or("");
        let matches_safe = !provided.is_empty()
            && verify_pin_hash(provided, "tailburrow_safe", &existing_safe);
        let matches_lock = !provided.is_empty()
            && crate::secrets::get_secret("app_lock_hash")?
                .is_some_and(|lock_h| verify_pin_hash(provided, "tailburrow_lock", &lock_h));
        if !matches_safe && !matches_lock {
            return Err("Current safe PIN (or main lock PIN) is required to replace an existing safe PIN.".into());
        }
    }
    let pin = pin.trim();
    if pin.len() < 4 {
        return Err("PIN must be at least 4 characters".into());
    }
    let hash = hash_pin(pin, "tailburrow_safe");
    crate::secrets::set_secret("app_safe_hash", &hash)?;
    Ok(())
}

#[tauri::command]
pub fn has_safe_pin() -> Result<bool, String> {
    Ok(crate::secrets::get_secret("app_safe_hash")?.is_some())
}

#[tauri::command]
pub fn verify_safe_pin(pin: String) -> Result<bool, String> {
    let stored = match crate::secrets::get_secret("app_safe_hash")? {
        Some(h) => h,
        None => return Ok(false),
    };
    Ok(verify_and_upgrade_pin("app_safe_hash", pin.trim(), "tailburrow_safe", &stored))
}

#[tauri::command]
pub fn clear_safe_pin(pin: String) -> Result<(), String> {
    let stored = crate::secrets::get_secret("app_safe_hash")?
        .ok_or("No safe PIN configured")?;
    let trimmed = pin.trim();
    let matches_safe = !trimmed.is_empty() && verify_pin_hash(trimmed, "tailburrow_safe", &stored);
    let matches_lock = !trimmed.is_empty()
        && crate::secrets::get_secret("app_lock_hash")?
            .is_some_and(|lock_h| verify_pin_hash(trimmed, "tailburrow_lock", &lock_h));
    if !matches_safe && !matches_lock {
        return Err("Incorrect PIN".into());
    }
    crate::secrets::delete_secret("app_safe_hash")?;
    Ok(())
}

