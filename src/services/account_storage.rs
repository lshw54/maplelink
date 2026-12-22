//! Persistence layer for saved login accounts.
//!
//! Stores account credentials encrypted with Windows DPAPI (tied to current user).
//! The encrypted data is stored in `accounts.dat` with the entropy key in `accounts.key`.
//! Falls back to reading legacy plaintext `accounts.json` for migration.

use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::utils::dpapi;

/// A saved login account record.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedAccount {
    pub region: String,
    pub account: String,
    pub password: String,
    pub remember_password: bool,
    /// Remembered advance-check verify info (email / phone) for this account,
    /// pre-filled next time an advance check appears. `#[serde(default)]` keeps
    /// older stored records (without this field) loadable.
    #[serde(default)]
    pub verify_info: Option<String>,
    /// When this account was last logged in. Set on every successful login so
    /// [`get_last_account`] can pick the genuinely most-recent one explicitly,
    /// rather than inferring it from the record's position in the list (which any
    /// reordering could silently break). `None` for records that predate this
    /// field or were never used to log in (e.g. imported or verify-info-only).
    /// Lives inside the DPAPI-encrypted store — never written to config.ini.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

/// Load saved accounts from encrypted storage.
///
/// Tries `accounts.dat` + `accounts.key` (DPAPI) first.
/// Falls back to legacy `accounts.json` (plaintext) and auto-migrates.
pub async fn load_accounts(path: &Path) -> Vec<SavedAccount> {
    let dat_path = path.with_extension("dat");
    let key_path = path.with_extension("key");

    // Try encrypted format first
    if dat_path.exists() && key_path.exists() {
        match load_encrypted(&dat_path, &key_path).await {
            Ok(accounts) => {
                // Clean up any leftover legacy plaintext `accounts.json`.
                if path.exists() {
                    let _ = tokio::fs::remove_file(path).await;
                }
                return accounts;
            }
            Err(e) => {
                tracing::warn!("failed to load encrypted accounts: {e}");
            }
        }
    }

    // Fall back to legacy plaintext JSON
    if path.exists() {
        match tokio::fs::read_to_string(path).await {
            Ok(contents) => {
                let accounts: Vec<SavedAccount> =
                    serde_json::from_str(&contents).unwrap_or_else(|e| {
                        tracing::warn!("failed to parse legacy accounts file: {e}");
                        Vec::new()
                    });

                // Auto-migrate: save as encrypted and remove plaintext
                if !accounts.is_empty() {
                    if let Err(e) = save_accounts(path, &accounts).await {
                        tracing::warn!("failed to migrate accounts to encrypted format: {e}");
                    } else {
                        // Remove legacy plaintext file after successful migration
                        let _ = tokio::fs::remove_file(path).await;
                        tracing::info!(
                            "migrated accounts from plaintext to DPAPI encrypted format"
                        );
                    }
                }
                return accounts;
            }
            Err(e) => {
                tracing::warn!("failed to read legacy accounts file: {e}");
            }
        }
    }

    Vec::new()
}

/// Save accounts to DPAPI-encrypted storage.
pub async fn save_accounts(path: &Path, accounts: &[SavedAccount]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("failed to create directories: {e}"))?;
    }

    let json = serde_json::to_string_pretty(accounts)
        .map_err(|e| format!("failed to serialize accounts: {e}"))?;

    let (ciphertext, entropy) =
        dpapi::protect(json.as_bytes()).map_err(|e| format!("DPAPI encrypt failed: {e}"))?;

    let dat_path = path.with_extension("dat");
    let key_path = path.with_extension("key");
    let dat_tmp = path.with_extension("dat.tmp");
    let key_tmp = path.with_extension("key.tmp");

    tokio::fs::write(&dat_tmp, &ciphertext)
        .await
        .map_err(|e| format!("failed to write accounts.dat.tmp: {e}"))?;
    tokio::fs::write(&key_tmp, &entropy)
        .await
        .map_err(|e| format!("failed to write accounts.key.tmp: {e}"))?;

    tokio::fs::rename(&key_tmp, &key_path)
        .await
        .map_err(|e| format!("failed to commit accounts.key: {e}"))?;
    tokio::fs::rename(&dat_tmp, &dat_path)
        .await
        .map_err(|e| format!("failed to commit accounts.dat: {e}"))?;

    Ok(())
}

/// Load and decrypt accounts from .dat + .key files.
async fn load_encrypted(dat_path: &Path, key_path: &Path) -> Result<Vec<SavedAccount>, String> {
    let ciphertext = tokio::fs::read(dat_path)
        .await
        .map_err(|e| format!("failed to read accounts.dat: {e}"))?;

    let entropy = tokio::fs::read(key_path)
        .await
        .map_err(|e| format!("failed to read accounts.key: {e}"))?;

    let plaintext = dpapi::unprotect(&ciphertext, &entropy)
        .map_err(|e| format!("DPAPI decrypt failed: {e}"))?;

    let json = String::from_utf8(plaintext)
        .map_err(|e| format!("decrypted data is not valid UTF-8: {e}"))?;

    serde_json::from_str(&json).map_err(|e| format!("failed to parse decrypted accounts: {e}"))
}

/// Add or update an account entry.
pub fn upsert_account(
    accounts: &mut Vec<SavedAccount>,
    region: &str,
    account: &str,
    password: &str,
    remember: bool,
) {
    // Remove existing entry first so we can re-add at the end.
    // This ensures get_last_account returns the most recently logged-in account.
    let existing = accounts
        .iter()
        .position(|a| a.region == region && a.account == account)
        .map(|idx| accounts.remove(idx));

    // Clear password immediately when user opts out of "Remember password".
    let pwd = if remember {
        password.to_string()
    } else {
        String::new()
    };

    // Preserve any previously remembered advance-check verify info.
    let verify_info = existing.as_ref().and_then(|p| p.verify_info.clone());

    accounts.push(SavedAccount {
        region: region.to_string(),
        account: account.to_string(),
        password: pwd,
        remember_password: remember,
        verify_info,
        // This call is a successful login, so stamp it as the most recent.
        last_used_at: Some(Utc::now()),
    });
}

/// Remember the advance-check verify info (email / phone) for an account,
/// creating a minimal entry if the account isn't saved yet. Empty clears it.
pub fn set_verify_info(
    accounts: &mut Vec<SavedAccount>,
    region: &str,
    account: &str,
    verify_info: &str,
) {
    let value = if verify_info.trim().is_empty() {
        None
    } else {
        Some(verify_info.trim().to_string())
    };
    if let Some(a) = accounts
        .iter_mut()
        .find(|a| a.region == region && a.account == account)
    {
        a.verify_info = value;
    } else {
        accounts.push(SavedAccount {
            region: region.to_string(),
            account: account.to_string(),
            password: String::new(),
            remember_password: false,
            verify_info: value,
            // Storing verify info is not a login — leave it out of "last used".
            last_used_at: None,
        });
    }
}

/// Get all saved accounts for a specific region.
pub fn get_accounts_for_region<'a>(
    accounts: &'a [SavedAccount],
    region: &str,
) -> Vec<&'a SavedAccount> {
    accounts.iter().filter(|a| a.region == region).collect()
}

/// Get the most recently logged-in account for a region.
///
/// Picks by `last_used_at` rather than list position, so it stays correct no
/// matter how the underlying list gets reordered. Records without a timestamp
/// (legacy or never logged in) sort oldest; when every candidate lacks one,
/// `max_by_key` returns the last match — the previous "last in list" behaviour,
/// so existing data keeps working until the next login stamps a real time.
pub fn get_last_account<'a>(
    accounts: &'a [SavedAccount],
    region: &str,
) -> Option<&'a SavedAccount> {
    accounts
        .iter()
        .filter(|a| a.region == region)
        .max_by_key(|a| a.last_used_at)
}

/// Get a specific saved account by region and account ID.
pub fn get_account<'a>(
    accounts: &'a [SavedAccount],
    region: &str,
    account: &str,
) -> Option<&'a SavedAccount> {
    accounts
        .iter()
        .find(|a| a.region == region && a.account == account)
}

/// Remove a saved account by region and account ID.
pub fn remove_account(accounts: &mut Vec<SavedAccount>, region: &str, account: &str) -> bool {
    let before = accounts.len();
    accounts.retain(|a| !(a.region == region && a.account == account));
    accounts.len() < before
}

// ---------------------------------------------------------------------------
// Display name overrides (local-only renames, DPAPI encrypted)
// ---------------------------------------------------------------------------

/// Local account customizations: display name overrides + sort order.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DisplayOverrides {
    /// account_id → custom display name
    #[serde(default)]
    pub names: std::collections::HashMap<String, String>,
    /// Custom account sort order (list of account serials `sn`, which are stable
    /// across logins — unlike `id`, a per-login encrypted token).
    #[serde(default)]
    pub order: Vec<String>,
}

/// Load display overrides from DPAPI-encrypted .dat + .key files.
pub async fn load_display_overrides(path: &Path) -> DisplayOverrides {
    let dat_path = path.with_extension("dat");
    let key_path = path.with_extension("key");

    if dat_path.exists() && key_path.exists() {
        let ciphertext = match tokio::fs::read(&dat_path).await {
            Ok(d) => d,
            Err(_) => return DisplayOverrides::default(),
        };
        let entropy = match tokio::fs::read(&key_path).await {
            Ok(k) => k,
            Err(_) => return DisplayOverrides::default(),
        };
        return match dpapi::unprotect(&ciphertext, &entropy) {
            Ok(plaintext) => {
                let json = String::from_utf8_lossy(&plaintext);
                serde_json::from_str(&json).unwrap_or_default()
            }
            Err(e) => {
                tracing::warn!("failed to decrypt display overrides: {e}");
                DisplayOverrides::default()
            }
        };
    }

    // Legacy plaintext fallback + auto-migrate
    if path.exists() {
        if let Ok(json) = tokio::fs::read_to_string(path).await {
            if let Ok(o) = serde_json::from_str::<DisplayOverrides>(&json) {
                let _ = save_display_overrides(path, &o).await;
                let _ = tokio::fs::remove_file(path).await;
                return o;
            }
            if let Ok(map) =
                serde_json::from_str::<std::collections::HashMap<String, String>>(&json)
            {
                let o = DisplayOverrides {
                    names: map,
                    order: Vec::new(),
                };
                let _ = save_display_overrides(path, &o).await;
                let _ = tokio::fs::remove_file(path).await;
                return o;
            }
        }
    }

    DisplayOverrides::default()
}

/// Save display overrides encrypted with DPAPI.
pub async fn save_display_overrides(
    path: &Path,
    overrides: &DisplayOverrides,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("failed to create dir: {e}"))?;
    }
    let json = serde_json::to_string(overrides)
        .map_err(|e| format!("failed to serialize overrides: {e}"))?;

    let (ciphertext, entropy) =
        dpapi::protect(json.as_bytes()).map_err(|e| format!("DPAPI encrypt failed: {e}"))?;

    let dat_path = path.with_extension("dat");
    let key_path = path.with_extension("key");

    tokio::fs::write(&dat_path, &ciphertext)
        .await
        .map_err(|e| format!("failed to write overrides.dat: {e}"))?;
    tokio::fs::write(&key_path, &entropy)
        .await
        .map_err(|e| format!("failed to write overrides.key: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acct(region: &str, account: &str, ts: Option<i64>) -> SavedAccount {
        SavedAccount {
            region: region.into(),
            account: account.into(),
            password: String::new(),
            remember_password: false,
            verify_info: None,
            last_used_at: ts.map(|s| DateTime::<Utc>::from_timestamp(s, 0).unwrap()),
        }
    }

    #[test]
    fn last_account_follows_timestamp_not_list_position() {
        // "B" logged in more recently but sits BEFORE "A" in the list — the old
        // position-based lookup returned "A", which is the reported bug.
        let accounts = vec![acct("TW", "B", Some(200)), acct("TW", "A", Some(100))];
        assert_eq!(get_last_account(&accounts, "TW").unwrap().account, "B");
    }

    #[test]
    fn last_account_falls_back_to_last_in_list_for_legacy_records() {
        // No timestamps (records predate the field) → previous behaviour: last one.
        let accounts = vec![acct("TW", "A", None), acct("TW", "B", None)];
        assert_eq!(get_last_account(&accounts, "TW").unwrap().account, "B");
    }

    #[test]
    fn last_account_is_scoped_to_the_region() {
        // A newer HK login must not leak into the TW result.
        let accounts = vec![acct("TW", "A", Some(100)), acct("HK", "C", Some(999))];
        assert_eq!(get_last_account(&accounts, "TW").unwrap().account, "A");
    }

    #[test]
    fn upsert_stamps_the_logged_in_account_as_most_recent() {
        let mut accounts = vec![acct("TW", "A", Some(100))];
        upsert_account(&mut accounts, "TW", "B", "pw", true);
        // B was just "logged in", so it must win despite A having an older stamp.
        assert_eq!(get_last_account(&accounts, "TW").unwrap().account, "B");
    }
}
