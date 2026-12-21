//! Zero-I/O compile-time embedded internationalization (`en-US`, `zh-TW`, `zh-CN`).
//!
//! Locale JSON files are embedded directly into the binary via `include_str!` and
//! parsed lazily once into static `HashMap`s for O(1) lookup with `en-US` fallback.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::models::config::Language;
use crate::models::error::ErrorDto;

fn load_locale(gz_bytes: &[u8]) -> HashMap<String, String> {
    let decoder = flate2::read::GzDecoder::new(gz_bytes);
    serde_json::from_reader(decoder).unwrap_or_default()
}

static EN_US: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| load_locale(include_bytes!(concat!(env!("OUT_DIR"), "/en-US.json.gz"))));

static ZH_TW: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| load_locale(include_bytes!(concat!(env!("OUT_DIR"), "/zh-TW.json.gz"))));

static ZH_CN: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| load_locale(include_bytes!(concat!(env!("OUT_DIR"), "/zh-CN.json.gz"))));

/// Return whether a translation key exists in the embedded locale dictionaries.
pub fn has_key(key: &str) -> bool {
    EN_US.contains_key(key) || ZH_TW.contains_key(key) || ZH_CN.contains_key(key)
}

/// Look up a translation string for `lang` with automatic fallback to `en-US`,
/// and finally returning the key itself if missing.
pub fn t(lang: &Language, key: &str) -> String {
    let map = match lang {
        Language::EnUS => &*EN_US,
        Language::ZhTW => &*ZH_TW,
        Language::ZhCN => &*ZH_CN,
    };
    if let Some(val) = map.get(key) {
        return val.clone();
    }
    if let Some(val) = EN_US.get(key) {
        return val.clone();
    }
    key.to_string()
}

/// Look up a translation string and interpolate `{{name}}` placeholders.
pub fn tf(lang: &Language, key: &str, vars: &[(&str, &str)]) -> String {
    let mut out = t(lang, key);
    for (name, val) in vars {
        let needle = format!("{{{{{name}}}}}");
        out = out.replace(&needle, val);
    }
    out
}

fn contains_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c as u32,
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x3040..=0x30FF
        )
    })
}

/// Translate a structured [`ErrorDto`] into a clean localized message for `lang`.
pub fn localize_error(lang: &Language, err: &ErrorDto) -> String {
    let code = err.code.trim();
    let msg = err.message.trim();

    // 1. Auth credential failures carry either a localized Beanfun server reply
    //    or an internal English reason string after `"Invalid credentials: "`.
    if code == "AUTH_INVALID_CREDENTIALS" {
        let reason = msg
            .strip_prefix("Invalid credentials:")
            .map(str::trim)
            .unwrap_or(msg);
        return localize_auth_reason(lang, reason);
    }

    // 2. Network HTTP status error: extract status code from `"HTTP error 502: ..."`.
    if code == "NET_HTTP_ERROR" {
        if let Some(rest) = msg.strip_prefix("HTTP error ") {
            let status = rest.split([':', ' ']).next().unwrap_or("").trim();
            if !status.is_empty() && status.chars().all(|c| c.is_ascii_digit()) {
                return tf(lang, "errors.NET_HTTP_ERROR", &[("status", status)]);
            }
        }
        return tf(lang, "errors.NET_HTTP_ERROR", &[("status", "?")]);
    }

    // 3. File system errors carry the target path in `details` or after `": "`.
    if matches!(code, "FS_NOT_FOUND" | "FS_PERMISSION_DENIED" | "FS_IO") {
        let low = msg.to_ascii_lowercase();
        if low.contains("not enough space")
            || low.contains("disk full")
            || low.contains("os error 112")
        {
            return t(lang, "errors.FS_DISK_FULL");
        }
        let path = err
            .details
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| msg.split_once(": ").map(|(_, p)| p))
            .unwrap_or("");
        return tf(lang, &format!("errors.{code}"), &[("path", path)]);
    }

    // 4. Process spawn errors: distinguish permission/elevation failures.
    if code == "PROC_SPAWN_FAILED" {
        let low = msg.to_ascii_lowercase();
        if low.contains("access is denied")
            || low.contains("os error 5")
            || low.contains("requires elevation")
            || low.contains("os error 740")
        {
            return t(lang, "errors.PROC_ACCESS_DENIED");
        }
        return t(lang, "errors.PROC_SPAWN_FAILED");
    }

    // 5. Data-transfer import sentinel tokens embedded in the error message.
    if msg.contains("IMPORT_PASSPHRASE_REQUIRED") {
        return t(lang, "errors.IMPORT_PASSPHRASE_REQUIRED");
    }
    if msg.contains("IMPORT_WRONG_PASSPHRASE") {
        return t(lang, "errors.IMPORT_WRONG_PASSPHRASE");
    }

    // 6. Direct `errors.<CODE>` lookup (covers all `NET_*`, `AUTH_*`, `PROC_*`,
    //    `CFG_*`, `UPD_*`, `SYS_*`, `BROWSER_*`, `CLASSIC_*` codes).
    let key = format!("errors.{code}");
    if !code.is_empty() && has_key(&key) {
        return t(lang, &key);
    }

    // 7. Fall back to heuristic text localization for uncoded/raw errors.
    localize_error_text(lang, msg)
}

fn localize_auth_reason(lang: &Language, reason: &str) -> String {
    if reason.is_empty() {
        return t(lang, "errors.AUTH_INVALID_CREDENTIALS");
    }
    let low = reason.to_ascii_lowercase();

    if let Some(rest) = reason.strip_prefix("OTP retrieval failed:") {
        let inner = rest.trim();
        let localized_inner = if contains_cjk(inner) {
            inner.to_string()
        } else {
            localize_error_text(lang, inner)
        };
        return tf(
            lang,
            "errors.AUTH_OTP_FAILED",
            &[("reason", &localized_inner)],
        );
    }

    if low.contains("captcha code incorrect") || low.contains("wrong captcha") {
        return t(lang, "errors.AUTH_CAPTCHA_INCORRECT");
    }
    if low == "verification failed" {
        return t(lang, "errors.AUTH_VERIFY_FAILED");
    }
    if low.contains("temporarily blocked") || low.contains("too many attempts") {
        return t(lang, "errors.AUTH_IP_BLOCKED");
    }
    if low.contains("otp decryption failed") {
        return t(lang, "errors.AUTH_OTP_DECRYPT_FAILED");
    }
    if low.contains("qr login") && low.contains("only available for tw") {
        return t(lang, "errors.AUTH_QR_TW_ONLY");
    }
    if low.contains("bfwebtoken") || low.contains("no auth key") || low.contains("not logged in") {
        return t(lang, "errors.AUTH_TOKEN_MISSING");
    }
    if low.contains("session key") {
        return t(lang, "errors.AUTH_SESSION_KEY_MISSING");
    }
    if low.contains("missing __requestverificationtoken") || low.contains("in login page") {
        return t(lang, "errors.AUTH_LOGIN_PAGE_CHANGED");
    }
    if low.contains("registered-device") {
        return t(lang, "errors.AUTH_REGISTERED_DEVICE_FAILED");
    }
    if low.starts_with("account ") && low.ends_with(" not found") {
        return t(lang, "errors.AUTH_ACCOUNT_NOT_FOUND");
    }
    if low.contains("wrong password")
        || low.contains("incorrect password")
        || low.contains("invalid password")
        || low.contains("invalid credentials")
    {
        return t(lang, "errors.AUTH_INVALID_CREDENTIALS");
    }

    // Preserve direct Beanfun TW/HK Chinese server messages (e.g. "帳號或密碼錯誤",
    // "帳號已被鎖定，可聯繫客服人員了解原因") cleanly without English prefixes.
    if contains_cjk(reason) {
        return reason.to_string();
    }

    // Catch raw network/timeout text that may bubble through auth reasons.
    let from_text = localize_error_text(lang, reason);
    if from_text != reason {
        return from_text;
    }

    t(lang, "errors.AUTH_INVALID_CREDENTIALS")
}

/// Translate raw error text (e.g. from `tokio::JoinError`, `reqwest`, or
/// background services without an `ErrorDto` code) into a localized string.
pub fn localize_error_text(lang: &Language, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return t(lang, "errors.UNKNOWN");
    }
    if contains_cjk(trimmed) {
        return trimmed.to_string();
    }
    let low = trimmed.to_ascii_lowercase();

    if low.contains("import_passphrase_required") {
        return t(lang, "errors.IMPORT_PASSPHRASE_REQUIRED");
    }
    if low.contains("import_wrong_passphrase")
        || low.contains("wrong passphrase")
        || low.contains("incorrect passphrase")
        || low.contains("aead")
        || low.contains("decryption failed")
    {
        return t(lang, "errors.IMPORT_WRONG_PASSPHRASE");
    }
    if low.contains("timed out") || low.contains("timeout") {
        return t(lang, "errors.NET_TIMEOUT");
    }
    if low.contains("dns error") || low.contains("failed to lookup") || low.contains("no such host")
    {
        return t(lang, "errors.NET_DNS_FAILED");
    }
    if low.contains("certificate") || low.contains("tls") || low.contains("handshake") {
        return t(lang, "errors.NET_TLS_FAILED");
    }
    if low.contains("connection refused")
        || low.contains("connection reset")
        || low.contains("connection closed")
        || low.contains("connection failed")
        || low.contains("error sending request")
        || low.contains("network is unreachable")
    {
        return t(lang, "errors.NET_CONNECTION_FAILED");
    }
    if low.contains("not enough space") || low.contains("disk full") || low.contains("os error 112")
    {
        return t(lang, "errors.FS_DISK_FULL");
    }
    if low.contains("access is denied")
        || low.contains("permission denied")
        || low.contains("os error 5")
    {
        return t(lang, "errors.PROC_ACCESS_DENIED");
    }
    if low.contains("invalid credentials")
        || low.contains("wrong password")
        || low.contains("incorrect password")
    {
        return t(lang, "errors.AUTH_INVALID_CREDENTIALS");
    }
    if low.contains("session expired") {
        return t(lang, "errors.AUTH_SESSION_EXPIRED");
    }
    if low.contains("totp") && low.contains("fail") {
        return t(lang, "errors.AUTH_TOTP_FAILED");
    }
    if low.contains("corrupt") || low.contains("invalid backup") {
        return t(lang, "errors.IMPORT_CORRUPT_FILE");
    }

    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::error::ErrorCategory;

    fn dto(code: &str, msg: &str) -> ErrorDto {
        ErrorDto {
            code: code.to_string(),
            message: msg.to_string(),
            category: ErrorCategory::Network,
            details: None,
        }
    }

    #[test]
    fn loads_all_three_locales() {
        assert_eq!(t(&Language::EnUS, "app.name"), "MapleLink");
        assert_eq!(t(&Language::ZhTW, "app.name"), "MapleLink");
        assert_eq!(t(&Language::ZhCN, "app.name"), "MapleLink");
        assert_ne!(t(&Language::ZhTW, "login.submit"), "login.submit");
    }

    #[test]
    fn interpolates_placeholders() {
        let s = tf(
            &Language::EnUS,
            "app.update_banner",
            &[("version", "1.2.3")],
        );
        assert!(s.contains("1.2.3"), "got: {s}");
    }

    #[test]
    fn localizes_timeout_and_connection_errors() {
        let e = dto("NET_TIMEOUT", "Request timeout: https://tw.beanfun.com");
        assert_eq!(
            localize_error(&Language::ZhTW, &e),
            "連線逾時，請檢查網路狀態或稍後再試。"
        );
        assert_eq!(
            localize_error(&Language::ZhCN, &e),
            "连接超时，请检查网络状态或稍后再试。"
        );
        assert!(localize_error(&Language::EnUS, &e).contains("timed out"));

        let http = dto("NET_HTTP_ERROR", "HTTP error 502: https://tw.beanfun.com");
        assert!(localize_error(&Language::ZhTW, &http).contains("502"));
    }

    #[test]
    fn localizes_invalid_credentials_and_preserves_chinese_server_reply() {
        let server_zh = dto(
            "AUTH_INVALID_CREDENTIALS",
            "Invalid credentials: 帳號或密碼錯誤",
        );
        assert_eq!(
            localize_error(&Language::ZhTW, &server_zh),
            "帳號或密碼錯誤"
        );

        let captcha = dto(
            "AUTH_INVALID_CREDENTIALS",
            "Invalid credentials: captcha code incorrect",
        );
        assert_eq!(
            localize_error(&Language::ZhTW, &captcha),
            "圖形驗證碼錯誤，請重新輸入。"
        );

        let totp = dto("AUTH_TOTP_FAILED", "TOTP verification failed");
        assert_eq!(
            localize_error(&Language::ZhTW, &totp),
            "兩步驟驗證碼錯誤，請重新輸入。"
        );
    }

    #[test]
    fn all_three_locales_share_all_error_keys() {
        for key in EN_US.keys().filter(|k| k.starts_with("errors.")) {
            assert!(ZH_TW.contains_key(key), "zh-TW missing {key}");
            assert!(ZH_CN.contains_key(key), "zh-CN missing {key}");
        }
    }

    #[test]
    fn all_three_locales_share_identical_keys() {
        for key in EN_US.keys() {
            assert!(ZH_TW.contains_key(key), "zh-TW missing {key}");
            assert!(ZH_CN.contains_key(key), "zh-CN missing {key}");
        }
        for key in ZH_TW.keys() {
            assert!(EN_US.contains_key(key), "en-US missing {key}");
            assert!(ZH_CN.contains_key(key), "zh-CN missing {key}");
        }
        for key in ZH_CN.keys() {
            assert!(EN_US.contains_key(key), "en-US missing {key}");
            assert!(ZH_TW.contains_key(key), "zh-TW missing {key}");
        }
    }
}
