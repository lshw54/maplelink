//! Network diagnostics: fast, resilient multi-provider geo-IP lookup used to
//! tailor China-specific hints (unified `MapleStory.exe` VPN/accelerator mode,
//! `Beanfun.exe` rename suggestion) and report the CDN exit country in the
//! Client Manager.
//!
//! ## Strategy (Two-Tier Concurrent Race)
//!
//! A single plain-HTTP overseas endpoint (`ip-api.com`) frequently times out,
//! gets rate-limited under CGNAT (45 req/min per IP), or gets dropped behind
//! mainland-China ISPs/GFW. Instead we run:
//!
//! 1. **Tier 1 (Global HTTPS/edge race, 3s timeout)** — races Cloudflare Trace
//!    (`www.cloudflare.com/cdn-cgi/trace`, `1.1.1.1/cdn-cgi/trace`),
//!    `api.ip.sb/geoip`, `ipinfo.io/json`, and `ip-api.com` concurrently.
//!    The first valid 2-letter ISO country code wins immediately (~30–150ms)
//!    and the remaining requests are cancelled.
//! 2. **Tier 2 (Domestic CN fallback race, 3s timeout)** — only runs if every
//!    Tier 1 provider failed (e.g., strict GFW / campus firewall blocking all
//!    overseas probes). Races `myip.ipip.net/json` and
//!    `whois.pconline.com.cn/ipJson.jsp?json=true` to reliably distinguish
//!    mainland China (`CN`) from `HK` / `TW` / `MO` without affecting
//!    split-tunnel VPN users whose overseas traffic already exits outside CN.

use std::sync::OnceLock;
use std::time::Duration;

/// Per-tier network deadline. Both tiers race all their providers concurrently,
/// so a fast answer returns in tens of milliseconds while stalled providers
/// never block startup for long.
const TIER_TIMEOUT: Duration = Duration::from_secs(3);

/// Cached result of [`geo_lookup`], so startup checks that each need the
/// country share a single lookup.
static GEO_CACHE: OnceLock<(String, String)> = OnceLock::new();

/// Serializes the initial cache fill so concurrent startup callers don't fire
/// duplicate probe bursts.
static GEO_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

/// [`geo_lookup`], looked up once per run (deduplicated across concurrent callers).
///
/// A failed lookup isn't cached: the network may simply not be up yet, and a
/// later caller deserves a real answer rather than an empty one.
pub async fn geo_lookup_cached(client: &reqwest::Client) -> (String, String) {
    if let Some(hit) = GEO_CACHE.get() {
        return hit.clone();
    }
    let lock = GEO_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    let _guard = lock.lock().await;
    if let Some(hit) = GEO_CACHE.get() {
        return hit.clone();
    }
    let fresh = geo_lookup(client).await;
    if fresh.1.is_empty() {
        return fresh;
    }
    let _ = GEO_CACHE.set(fresh.clone());
    fresh
}

/// The country requests made with `client` appear to come from, asked fresh.
///
/// Uncached on purpose: the client manager asks along the route its downloads
/// take, and a proxy tool can change that while the app runs. The public
/// address is dropped here, so it never reaches a window — players post
/// screenshots of that window.
pub async fn country_via(client: &reqwest::Client) -> Option<String> {
    let (_ip, country) = geo_lookup(client).await;
    (!country.is_empty()).then_some(country)
}

/// Normalize and validate an ISO-3166-1 alpha-2 country code.
/// Rejects unknown placeholders like `"XX"` or `"T1"` (Tor exit nodes).
fn normalize_country(raw: &str) -> Option<String> {
    let code = raw.trim().to_ascii_uppercase();
    if code.len() != 2 || !code.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    if matches!(code.as_str(), "XX" | "ZZ" | "T1") {
        return None;
    }
    Some(code)
}

/// Parse Cloudflare `/cdn-cgi/trace` key=value lines (`ip=...`, `loc=CN`).
fn parse_cloudflare_trace(body: &str) -> Option<(String, String)> {
    let mut ip = String::new();
    let mut loc = None;
    for line in body.lines() {
        if let Some(v) = line.strip_prefix("ip=") {
            ip = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("loc=") {
            loc = normalize_country(v);
        }
    }
    Some((ip, loc?))
}

/// Parse standard JSON geo-IP payloads (`api.ip.sb/geoip`, `ipinfo.io/json`,
/// `ip-api.com/json`).
fn parse_json_country(body: &str) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    if v.get("status").and_then(|s| s.as_str()) == Some("fail") {
        return None;
    }
    let raw_code = v
        .get("country_code")
        .or_else(|| v.get("countryCode"))
        .or_else(|| v.get("country"))
        .and_then(|s| s.as_str())?;
    let country = normalize_country(raw_code)?;
    let ip = v
        .get("ip")
        .or_else(|| v.get("query"))
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .to_string();
    Some((ip, country))
}

/// Parse `https://myip.ipip.net/json`:
/// `{"ret":"ok","data":{"ip":"1.2.3.4","location":["中国","广东","深圳","","电信"]}}`
/// Carefully separates HK / TW / MO from mainland `CN`.
fn parse_ipip_json(body: &str) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    if v.get("ret").and_then(|s| s.as_str()) != Some("ok") {
        return None;
    }
    let data = v.get("data")?;
    let ip = data
        .get("ip")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .to_string();
    let loc = data.get("location")?.as_array()?;
    let c0 = loc.first().and_then(|s| s.as_str()).unwrap_or_default().trim();
    let c1 = loc.get(1).and_then(|s| s.as_str()).unwrap_or_default().trim();

    let code = if c0 == "中国" || c0 == "中國" {
        if c1.contains("香港") {
            "HK"
        } else if c1.contains("台湾") || c1.contains("台灣") {
            "TW"
        } else if c1.contains("澳门") || c1.contains("澳門") {
            "MO"
        } else {
            "CN"
        }
    } else if c0.contains("香港") {
        "HK"
    } else if c0.contains("台湾") || c0.contains("台灣") {
        "TW"
    } else if c0.contains("澳门") || c0.contains("澳門") {
        "MO"
    } else if c0.contains("日本") {
        "JP"
    } else if c0.contains("美国") || c0.contains("美國") {
        "US"
    } else if c0.contains("新加坡") {
        "SG"
    } else if c0.contains("韩国") || c0.contains("韓國") {
        "KR"
    } else {
        return None;
    };

    Some((ip, code.to_string()))
}

/// Parse `https://whois.pconline.com.cn/ipJson.jsp?json=true` (UTF-8 or GBK
/// decoded): `{"ip":"...","pro":"广东省","proCode":"440000","addr":"广东省深圳市 电信"}`
/// Mainland Chinese provinces have numeric `proCode` (110000..=650000) while
/// overseas / HK / TW / MO use `"999999"` or region names in `addr`.
fn parse_pconline_json(body: &str) -> Option<(String, String)> {
    let trimmed = body.trim();
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    let v: serde_json::Value = serde_json::from_str(&trimmed[start..=end]).ok()?;
    let ip = v
        .get("ip")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    let pro = v.get("pro").and_then(|s| s.as_str()).unwrap_or_default();
    let addr = v.get("addr").and_then(|s| s.as_str()).unwrap_or_default();
    let pro_code = v
        .get("proCode")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .trim();

    let combined = format!("{pro} {addr}");
    if combined.contains("香港") {
        return Some((ip, "HK".to_string()));
    }
    if combined.contains("台湾") || combined.contains("台灣") {
        return Some((ip, "TW".to_string()));
    }
    if combined.contains("澳门") || combined.contains("澳門") {
        return Some((ip, "MO".to_string()));
    }
    // Mainland Chinese administrative division codes: 110000..=659999 (excluding 71/81/82/99).
    if let Ok(code) = pro_code.parse::<u32>() {
        if (110_000..=659_999).contains(&code) {
            return Some((ip, "CN".to_string()));
        }
    }
    None
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Option<String> {
    let resp = client.get(url).timeout(TIER_TIMEOUT).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    crate::services::http_util::read_capped_text(resp, 64 * 1024).await
}

/// Race a list of provider futures and return the first `Some((ip, country))`.
async fn race_providers(
    futs: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = Option<(String, String)>> + Send>>>,
) -> Option<(String, String)> {
    let mut set = tokio::task::JoinSet::new();
    for f in futs {
        set.spawn(f);
    }
    while let Some(res) = set.join_next().await {
        if let Ok(Some(hit)) = res {
            if !hit.1.is_empty() {
                set.abort_all();
                return Some(hit);
            }
        }
    }
    None
}

/// Two-tier concurrent geo-IP lookup. Returns `(public_ip, country_code)`,
/// empty on complete failure. Best-effort — never errors.
async fn geo_lookup(client: &reqwest::Client) -> (String, String) {
    // Tier 1: Global HTTPS/edge providers (fast, zero-rate-limit Cloudflare
    // trace + ip.sb + ipinfo + ip-api). First valid ISO code wins immediately.
    let c1 = client.clone();
    let c2 = client.clone();
    let c3 = client.clone();
    let c4 = client.clone();
    let c5 = client.clone();
    let tier1: Vec<
        std::pin::Pin<Box<dyn std::future::Future<Output = Option<(String, String)>> + Send>>,
    > = vec![
        Box::pin(async move {
            let body = fetch_text(&c1, "https://www.cloudflare.com/cdn-cgi/trace").await?;
            parse_cloudflare_trace(&body)
        }),
        Box::pin(async move {
            let body = fetch_text(&c2, "https://1.1.1.1/cdn-cgi/trace").await?;
            parse_cloudflare_trace(&body)
        }),
        Box::pin(async move {
            let body = fetch_text(&c3, "https://api.ip.sb/geoip").await?;
            parse_json_country(&body)
        }),
        Box::pin(async move {
            let body = fetch_text(&c4, "https://ipinfo.io/json").await?;
            parse_json_country(&body)
        }),
        Box::pin(async move {
            let body =
                fetch_text(&c5, "http://ip-api.com/json/?fields=status,countryCode,query").await?;
            parse_json_country(&body)
        }),
    ];

    if let Some(hit) = race_providers(tier1).await {
        tracing::debug!(country = %hit.1, "geo_lookup resolved via tier-1 global providers");
        return hit;
    }

    // Tier 2: Mainland-China-native HTTPS providers, used only when all
    // overseas probes were blocked/dropped.
    let d1 = client.clone();
    let d2 = client.clone();
    let tier2: Vec<
        std::pin::Pin<Box<dyn std::future::Future<Output = Option<(String, String)>> + Send>>,
    > = vec![
        Box::pin(async move {
            let body = fetch_text(&d1, "https://myip.ipip.net/json").await?;
            parse_ipip_json(&body)
        }),
        Box::pin(async move {
            let body =
                fetch_text(&d2, "https://whois.pconline.com.cn/ipJson.jsp?json=true").await?;
            parse_pconline_json(&body)
        }),
    ];

    if let Some(hit) = race_providers(tier2).await {
        tracing::debug!(country = %hit.1, "geo_lookup resolved via tier-2 CN fallback");
        return hit;
    }

    tracing::warn!("geo_lookup failed across all tier-1 and tier-2 providers");
    (String::new(), String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cloudflare_trace() {
        let sample = "fl=21f123\nh=www.cloudflare.com\nip=114.114.114.114\nloc=CN\ntls=TLSv1.3\n";
        assert_eq!(
            parse_cloudflare_trace(sample),
            Some(("114.114.114.114".into(), "CN".into()))
        );
        // Unknown / Tor codes must be rejected so another provider can answer.
        assert_eq!(parse_cloudflare_trace("ip=1.2.3.4\nloc=XX\n"), None);
        assert_eq!(parse_cloudflare_trace("ip=1.2.3.4\nloc=T1\n"), None);
    }

    #[test]
    fn parses_standard_json_providers() {
        // ip.sb
        assert_eq!(
            parse_json_country(r#"{"ip":"1.2.3.4","country_code":"TW"}"#),
            Some(("1.2.3.4".into(), "TW".into()))
        );
        // ipinfo.io
        assert_eq!(
            parse_json_country(r#"{"ip":"5.6.7.8","country":"HK"}"#),
            Some(("5.6.7.8".into(), "HK".into()))
        );
        // ip-api.com
        assert_eq!(
            parse_json_country(r#"{"status":"success","countryCode":"cn","query":"9.9.9.9"}"#),
            Some(("9.9.9.9".into(), "CN".into()))
        );
        // ip-api failure payload must be ignored
        assert_eq!(
            parse_json_country(r#"{"status":"fail","message":"rate limit"}"#),
            None
        );
    }

    #[test]
    fn parses_ipip_and_separates_hk_tw_mo_from_mainland_cn() {
        assert_eq!(
            parse_ipip_json(
                r#"{"ret":"ok","data":{"ip":"1.1.1.1","location":["中国","广东","深圳","","电信"]}}"#
            ),
            Some(("1.1.1.1".into(), "CN".into()))
        );
        assert_eq!(
            parse_ipip_json(
                r#"{"ret":"ok","data":{"ip":"2.2.2.2","location":["中国","香港","","",""]}}"#
            ),
            Some(("2.2.2.2".into(), "HK".into()))
        );
        assert_eq!(
            parse_ipip_json(
                r#"{"ret":"ok","data":{"ip":"3.3.3.3","location":["中国","台湾","台北","","中华电信"]}}"#
            ),
            Some(("3.3.3.3".into(), "TW".into()))
        );
        assert_eq!(
            parse_ipip_json(
                r#"{"ret":"ok","data":{"ip":"4.4.4.4","location":["中国","澳门","","",""]}}"#
            ),
            Some(("4.4.4.4".into(), "MO".into()))
        );
    }

    #[test]
    fn parses_pconline_mainland_vs_hk_tw_overseas() {
        assert_eq!(
            parse_pconline_json(
                r#"{"ip":"114.1.1.1","pro":"广东省","proCode":"440000","addr":"广东省深圳市 电信"}"#
            ),
            Some(("114.1.1.1".into(), "CN".into()))
        );
        assert_eq!(
            parse_pconline_json(
                r#"{"ip":"203.1.1.1","pro":"","proCode":"999999","addr":"香港特别行政区"}"#
            ),
            Some(("203.1.1.1".into(), "HK".into()))
        );
        assert_eq!(
            parse_pconline_json(
                r#"{"ip":"61.1.1.1","pro":"","proCode":"999999","addr":"台湾省"}"#
            ),
            Some(("61.1.1.1".into(), "TW".into()))
        );
        assert_eq!(
            parse_pconline_json(
                r#"{"ip":"8.8.8.8","pro":"","proCode":"999999","addr":"美国"}"#
            ),
            None
        );
    }
}
