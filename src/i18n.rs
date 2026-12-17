//! Zero-I/O compile-time embedded internationalization (`en-US`, `zh-TW`, `zh-CN`).
//!
//! Locale JSON files are embedded directly into the binary via `include_str!` and
//! parsed lazily once into static `HashMap`s for O(1) lookup with `en-US` fallback.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::models::config::Language;

static EN_US: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../locales/en-US.json")).unwrap_or_default()
});

static ZH_TW: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../locales/zh-TW.json")).unwrap_or_default()
});

static ZH_CN: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../locales/zh-CN.json")).unwrap_or_default()
});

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_all_three_locales() {
        assert_eq!(t(&Language::EnUS, "app.name"), "MapleLink");
        assert_eq!(t(&Language::ZhTW, "app.name"), "MapleLink");
        assert_eq!(t(&Language::ZhCN, "app.name"), "MapleLink");
        assert_ne!(t(&Language::ZhTW, "login.submit"), "login.submit");
    }

    #[test]
    fn interpolates_placeholders() {
        let s = tf(&Language::EnUS, "app.update_banner", &[("version", "1.2.3")]);
        assert!(s.contains("1.2.3"), "got: {s}");
    }
}
