//! Compare a local MapleStory TW install against beanfun's official manifest,
//! and fetch back whatever does not match.
//!
//! This is the one place in MapleLink that writes into the player's game
//! folder, so the rules it follows are deliberate:
//!
//! - A file that already matches the manifest is never opened for writing.
//! - Every download lands in a `.mlpart` file next to its target and is only
//!   renamed over the real file once its SHA-256 equals the published one. A
//!   failed download leaves the existing file untouched.
//! - Nothing is ever deleted. Files the manifest does not mention are reported
//!   and left alone.
//! - Manifest paths arrive over the network, so every one is re-validated
//!   against the target folder before it can name a file on disk.
//!
//! A full install is the same code path as a repair: scanning an empty folder
//! reports every file as missing. That also gives resume for free — an
//! interrupted run is just a folder that scans as partly complete.

use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use crate::services::http_util;

/// How many files to fetch at once when nobody has said otherwise. beanfun's
/// CDN is fine with this and it keeps a slow file from stalling the run,
/// without looking like an attack.
///
/// Six connections do not create bandwidth — they share the line. They are
/// faster anyway on a long path, where one TCP stream spends its time waiting
/// out the round trip rather than filling the link. On a genuinely slow or
/// shaped line the trade turns the other way: each file crawls, and the player
/// watches six bars move instead of one finishing. Hence the setting.
pub const DOWNLOAD_CONCURRENCY: usize = 6;
/// The most connections the setting may ask for.
pub const DOWNLOAD_CONCURRENCY_MAX: usize = 8;
/// How many times one file may be fetched before it counts as failed.
///
/// A repair is over a thousand files, so a single dropped connection somewhere
/// in the middle is close to certain — and used to cost the player the whole
/// run, since the only way back was another full scan. Each attempt starts the
/// file over rather than resuming: the SHA-256 check is what makes a retry safe
/// to trust, and it only means anything over the whole file.
const DOWNLOAD_ATTEMPTS: usize = 3;
/// Waited before the second and third attempts. Long enough for a blip to pass,
/// short enough that nobody watches a stalled bar wondering.
const DOWNLOAD_BACKOFF: [std::time::Duration; 2] = [
    std::time::Duration::from_millis(500),
    std::time::Duration::from_secs(2),
];
/// Read buffer for hashing. Large enough that 67 GB does not die of syscalls.
const HASH_BUFFER: usize = 1024 * 1024;

/// One file as beanfun publishes it.
#[derive(Serialize, Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ManifestFile {
    /// Forward-slash relative path under the game folder.
    pub path: String,
    #[serde(rename = "sizeInBytes", deserialize_with = "flexible_u64")]
    pub size: u64,
    /// Lowercase hex SHA-256. Empty when beanfun published none.
    #[serde(default)]
    pub sha256: String,
}

/// The manifest, reduced to what the client manager needs.
#[derive(Deserialize, Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientManifest {
    #[serde(default)]
    pub preload: Option<preload::Offer>,
    #[serde(default)]
    pub cached_patch: Option<u64>,
    pub product_name: String,
    pub version: String,
    /// "YYYY/MM/DD" as beanfun published it; empty when absent.
    pub publish_date: String,
    pub total_bytes: u64,
    pub file_count: usize,
    /// Where a file lives: `{base_url}{folder_name}/{path}`.
    #[serde(skip)]
    pub base_url: String,
    #[serde(skip)]
    pub folder_name: String,
    pub exe_name: String,
    /// Size of `ExePatch.dat` for this version, when the patch CDN answers.
    /// The manifest ships the base executable of the major version; every
    /// minor update (V282.1, V282.4, ...) only replaces `ExePatch.dat`, which
    /// is the whole current executable. When it answers, the executable's
    /// entry is pointed at it (see [`use_exe_patch`]).
    pub exe_patch_size: Option<u64>,
    /// Where the executable comes from instead of the manifest's CDN, when
    /// the patch CDN answered.
    #[serde(skip)]
    pub exe_patch_url: Option<String>,
    /// When that build was published. beanfun replaces `ExePatch.dat` in place
    /// for a minor update without changing the version number, so this date
    /// marks which minor build the CDN is serving.
    pub exe_patch_date: Option<String>,
    /// The full version including the minor part, e.g. `"V282.2"`. `version`
    /// used to carry only the major (`"V282"`), with the minor showing up only
    /// in the names on beanfun's download page; since V282.4 the manifest
    /// states it too, so the higher of the two wins.
    pub full_version: Option<String>,
    /// RFC 3339 time the cached copy was fetched, when this manifest came from
    /// the cache instead of the network. `None` means it is fresh.
    pub cached_at: Option<String>,
    /// Where the manifest itself lives, so a player can open the same list the
    /// scan compares against.
    pub manifest_url: String,
    #[serde(skip)]
    pub files: Vec<ManifestFile>,
}

#[derive(Deserialize)]
struct RawInfo {
    #[serde(rename = "productName", default)]
    product_name: String,
    version: String,
    #[serde(rename = "publishDate", default)]
    publish_date: String,
    #[serde(rename = "baseUrl")]
    base_url: String,
    #[serde(rename = "executionPath", default)]
    execution_path: String,
    #[serde(default)]
    files: Vec<ManifestFile>,
}

/// `sizeInBytes` comes back as a number or as a string, depending on the entry.
fn flexible_u64<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    use serde::de::Error;
    match serde_json::Value::deserialize(d)? {
        serde_json::Value::Number(n) => n
            .as_u64()
            .ok_or_else(|| D::Error::custom("size is not a whole number")),
        serde_json::Value::String(s) => s.trim().parse().map_err(D::Error::custom),
        other => Err(D::Error::custom(format!("size is {other}"))),
    }
}

/// The game's own updater serves the runnable executable here, outside the
/// manifest. Plain HTTP: the host offers no TLS at all.
const EXE_PATCH_URL: &str =
    "http://tw.cdnpatch.maplestory.beanfun.com/maplestory/patch/patchdir/{:05}/ExePatch.dat";

/// `"V282"` or `"V282.4"` -> `282`, so the patch CDN's zero-padded folder can
/// be built. The patch CDN and the WZ marker both key on the major alone.
fn version_number(version: &str) -> Option<u32> {
    let v = version.trim().trim_start_matches(['V', 'v']);
    let major = match v.split_once('.') {
        Some((major, minor)) => {
            minor.parse::<u32>().ok()?;
            major
        }
        None => v,
    };
    major.parse().ok()
}

pub fn exe_patch_url(version: &str) -> Option<String> {
    let n = version_number(version)?;
    Some(EXE_PATCH_URL.replace("{:05}", &format!("{n:05}")))
}

/// The cached manifest body, so a scan still works with no network.
const CACHE_FILE: &str = "client_manifest.json";

#[derive(Serialize, Deserialize)]
struct CachedManifest {
    /// RFC 3339, so the UI can say how old the copy is.
    fetched_at: String,
    /// Where the body came from. Resolving it needs the catalog, which is the
    /// first thing to go when beanfun is unreachable, so it is kept here too.
    #[serde(default)]
    url: String,
    /// The raw `productInfo.json` body, parsed the same way a fresh one is.
    body: String,
}

fn cache_path(dir: &Path) -> PathBuf {
    dir.join(CACHE_FILE)
}

fn read_cache(dir: &Path) -> Option<CachedManifest> {
    let text = std::fs::read_to_string(cache_path(dir)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_cache(dir: &Path, url: &str, body: &str) {
    let entry = CachedManifest {
        fetched_at: chrono::Utc::now().to_rfc3339(),
        url: url.to_string(),
        body: body.to_string(),
    };
    let Ok(json) = serde_json::to_string(&entry) else {
        return;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    // Same temp-then-rename as prefs: a half-written cache must never be the
    // thing a later offline scan reads.
    let tmp = cache_path(dir).with_extension("json.tmp");
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, cache_path(dir));
    }
}

/// Fetch and parse the official manifest, then ask the patch CDN how big the
/// runnable executable is for this version.
///
/// `cache_dir` is where the last good copy is kept. When beanfun cannot be
/// reached, that copy is used instead: a scan can still say which files are
/// wrong, even though repairing them needs the server.
pub async fn fetch_manifest(
    cache_dir: &Path,
    on_attempt: impl Fn(crate::services::game_download::ManifestAttempt) + Send + Sync,
) -> Result<ClientManifest, String> {
    let (body, cached_at, url) =
        match crate::services::game_download::fetch_product_info_learning(cache_dir, on_attempt)
            .await
        {
            Ok((url, body)) => {
                write_cache(cache_dir, &url, &body);
                (body, None, url)
            }
            Err(e) => {
                let cached = read_cache(cache_dir)
                    .ok_or_else(|| format!("{e} (and no cached manifest to fall back on)"))?;
                tracing::info!(
                    "client manager: beanfun unreachable ({e}); using the copy cached at {}",
                    cached.fetched_at
                );
                (cached.body, Some(cached.fetched_at), cached.url)
            }
        };
    let mut manifest = parse_manifest(&body)?;
    manifest.cached_at = cached_at;
    manifest.manifest_url = url;
    // Both are best effort and independent, and on a route that cannot reach
    // one of them each waits out its whole timeout — so they wait together.
    let ((size, date), download_list, offer) = tokio::join!(
        probe_exe_patch(&manifest.version),
        crate::services::game_download::fetch_download_list(),
        preload::discover(&manifest),
    );
    if let (Some(size), Some(url)) = (size, exe_patch_url(&manifest.version)) {
        use_exe_patch(&mut manifest, url, size);
    }
    manifest.preload = offer;
    manifest.cached_patch = preload::cached(&manifest).map(|(_, size)| size);
    manifest.exe_patch_date = date;
    let names: Vec<&str> = match &download_list {
        Ok(items) => items.iter().map(|i| i.name.as_str()).collect(),
        Err(e) => {
            tracing::info!("client manager: download list unavailable for minor version: {e}");
            Vec::new()
        }
    };
    manifest.full_version = minor_version(&names, &manifest.version);
    Ok(manifest)
}

/// Who signs the game's executable. `ExePatch.dat` comes over plain HTTP with
/// no published hash, so this signature is what vouches for it.
const EXE_PATCH_SIGNER: &str = "NEXON Korea Corporation";

/// Make the executable's entry mean the current build rather than the base one.
///
/// The manifest's own `MapleStory.exe` is the major version's first build, and
/// its version string moving (`"V282"` to `"V282.4"`) does not change that
/// file. The minor builds only ever land in `ExePatch.dat`, so a folder is
/// current when it carries that, and a repair fetches that. There is no hash
/// for it; the size is checked here and the signature on download.
fn use_exe_patch(manifest: &mut ClientManifest, url: String, size: u64) {
    let Some(exe) = manifest
        .files
        .iter_mut()
        .find(|f| f.path == manifest.exe_name)
    else {
        return;
    };
    manifest.total_bytes = manifest.total_bytes - exe.size + size;
    exe.size = size;
    exe.sha256.clear();
    manifest.exe_patch_size = Some(size);
    manifest.exe_patch_url = Some(url);
}

impl ClientManifest {
    /// Whether `path` is fetched from the patch CDN instead of the manifest's.
    fn fetches_exe_patch(&self, path: &str) -> bool {
        self.exe_patch_url.is_some() && path == self.exe_name
    }
}

/// Whether `path` carries a valid signature from the game's publisher.
fn signed_by_publisher(path: &Path) -> Result<(), String> {
    let signer = crate::services::authenticode::verified_signer(path)?;
    match signer == EXE_PATCH_SIGNER {
        true => Ok(()),
        false => Err(format!("signed by {signer}, not {EXE_PATCH_SIGNER}")),
    }
}

/// Size and publish date of this version's `ExePatch.dat`. Best effort: a scan
/// still works without them, it just cannot tell a self-patched executable from
/// a damaged one.
async fn probe_exe_patch(version: &str) -> (Option<u64>, Option<String>) {
    match probe_exe_patch_inner(version).await {
        Some((size, date)) => (Some(size), date),
        None => (None, None),
    }
}

async fn probe_exe_patch_inner(version: &str) -> Option<(u64, Option<String>)> {
    let url = exe_patch_url(version)?;
    let client = crate::services::system_proxy::SystemProxy::read()
        .apply(reqwest::Client::builder())
        .user_agent(crate::services::http_util::USER_AGENT)
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .ok()?;
    let resp = client.head(&url).send().await.ok()?;
    if !resp.status().is_success() {
        tracing::info!(
            "client manager: no ExePatch for {version} (HTTP {})",
            resp.status()
        );
        return None;
    }
    // beanfun replaces this file in place for a minor update without moving the
    // version number, so its date is the only public marker of the minor build.
    let date = resp
        .headers()
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    // `content_length()` reports the body length, which is 0 for a HEAD
    // response; the header is the only place the real size shows up.
    let size = resp
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    tracing::info!("client manager: ExePatch for {version} is {size} bytes, published {date:?}");
    Some((size, date))
}

fn parse_manifest(body: &str) -> Result<ClientManifest, String> {
    let raw: RawInfo =
        serde_json::from_str(body).map_err(|e| format!("failed to parse product info: {e}"))?;
    if raw.version.trim().is_empty() {
        return Err("product info has no version".to_string());
    }
    let mut base = raw.base_url.trim().to_string();
    if !base.starts_with("http://") && !base.starts_with("https://") {
        return Err("product info has no usable baseUrl".to_string());
    }
    // Checked here, where every manifest passes — fetched or read from the
    // cache a player may have been handed by someone else.
    crate::services::game_download::check_cdn_base(&base)?;
    if !base.ends_with('/') {
        base.push('/');
    }
    let mut segments = raw.execution_path.split('/').filter(|s| !s.is_empty());
    let folder_name = segments.next().unwrap_or_default().to_string();
    let exe_name = segments.next_back().unwrap_or_default().to_string();
    if folder_name.is_empty() {
        return Err("product info names no game folder".to_string());
    }
    if raw.files.is_empty() {
        return Err("product info lists no files".to_string());
    }
    // Every path must be usable before anything else runs.
    for f in &raw.files {
        check_relative_path(&f.path)?;
    }
    Ok(ClientManifest {
        preload: None,
        cached_patch: None,
        product_name: raw.product_name,
        version: raw.version,
        publish_date: raw.publish_date,
        total_bytes: raw.files.iter().map(|f| f.size).sum(),
        file_count: raw.files.len(),
        base_url: base,
        folder_name,
        exe_name,
        exe_patch_size: None,
        exe_patch_url: None,
        exe_patch_date: None,
        full_version: None,
        cached_at: None,
        manifest_url: String::new(),
        files: raw.files,
    })
}

/// Reject anything that could name a file outside the game folder. Manifest
/// paths come off the network; this is the gate that makes them safe to join.
fn check_relative_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() {
        return Err("manifest has an empty path".to_string());
    }
    if rel.starts_with('/') || rel.len() >= 2 && rel.as_bytes()[1] == b':' {
        return Err(format!("manifest path is absolute: {rel:?}"));
    }
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("manifest path has a bad segment: {rel:?}"));
        }
        if seg.contains('\\') || seg.contains(':') {
            return Err(format!("manifest path has a bad segment: {rel:?}"));
        }
        // Windows strips a trailing dot or space, which would let two manifest
        // entries collide on one real file.
        if seg.ends_with('.') || seg.ends_with(' ') {
            return Err(format!("manifest path has a bad segment: {rel:?}"));
        }
    }
    Ok(())
}

/// Join a validated manifest path onto the game folder.
fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, String> {
    check_relative_path(rel)?;
    let mut out = root.to_path_buf();
    for seg in rel.split('/') {
        out.push(seg);
    }
    Ok(out)
}

/// How hard to look. `Quick` only compares sizes, which catches missing and
/// truncated files in seconds; `Full` hashes every byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScanMode {
    Quick,
    Full,
}

/// Why a file needs fetching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IssueKind {
    Missing,
    SizeMismatch,
    HashMismatch,
    Unreadable,
    /// A genuine executable from an earlier minor build: signed by the
    /// publisher, just not the one `ExePatch.dat` serves now.
    Outdated,
}

/// Every file the scan looked at, whatever the verdict. The UI lists the
/// untouched ones too, so a player can see what was left alone rather than
/// only what went wrong.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckedFile {
    pub path: String,
    /// `None` when the file matches the manifest.
    pub kind: Option<IssueKind>,
    pub expected_size: u64,
    pub local_size: Option<u64>,
}

impl CheckedFile {
    pub fn is_issue(&self) -> bool {
        self.kind.is_some()
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub total_files: usize,
    pub ok_files: usize,
    /// Every file examined, in manifest order.
    pub files: Vec<CheckedFile>,
    pub issue_count: usize,
    pub bytes_to_fetch: u64,
    pub patch_bytes: Option<u64>,
    /// Present on disk, absent from the manifest. Reported only; never removed.
    pub extra_files: Vec<String>,
    pub cancelled: bool,
}

/// Progress during a scan or a download.
#[derive(Deserialize, Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: String,
    /// The files in flight, with how far each one has got. Empty for a scan,
    /// and at most `DOWNLOAD_CONCURRENCY` long for a download — small enough
    /// to send with every tick.
    pub active: Vec<ActiveFile>,
    #[serde(default)]
    pub space_limited: bool,
    #[serde(default)]
    pub space_shortfall: u64,
    #[serde(default)]
    pub patch_apply: Option<PatchApplyProgress>,
}

/// Progress while indexing or rebuilding files from a downloaded `.patch` archive.
#[derive(Deserialize, Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PatchApplyProgress {
    /// `true` while pre-scanning the compressed `.patch` to build the dependency index;
    /// `false` while rebuilding and SHA-256 verifying target `.wz` files.
    pub indexing: bool,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: String,
}

/// One file being fetched right now.
#[derive(Deserialize, Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveFile {
    pub path: String,
    pub done: u64,
    pub total: u64,
}

/// Shared run control: stop a job, or hold it without losing its place.
#[derive(Debug, Default)]
pub struct Control {
    cancelled: AtomicBool,
    paused: AtomicBool,
}

/// How often a paused job looks up to see whether it may continue.
const PAUSE_POLL: std::time::Duration = std::time::Duration::from_millis(120);

impl Control {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        // A paused job must wake up to notice it was cancelled.
        self.paused.store(false, Ordering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Block while paused. `false` means the job should stop.
    fn hold_blocking(&self) -> bool {
        while self.is_paused() && !self.is_cancelled() {
            std::thread::sleep(PAUSE_POLL);
        }
        !self.is_cancelled()
    }

    /// The same, for a job running on the async runtime.
    async fn hold_async(&self) -> bool {
        while self.is_paused() && !self.is_cancelled() {
            tokio::time::sleep(PAUSE_POLL).await;
        }
        !self.is_cancelled()
    }
}

pub type Cancel = Arc<Control>;

/// Compare `dir` against the manifest.
///
/// Runs on a blocking thread: hashing a full install reads ~67 GB.
pub async fn scan(
    dir: PathBuf,
    manifest: Arc<ClientManifest>,
    mode: ScanMode,
    cancel: Cancel,
    on_progress: impl Fn(Progress) + Send + Sync + 'static,
) -> Result<ScanReport, String> {
    let (root, info, control) = (dir.clone(), manifest.clone(), cancel.clone());
    let mut report = tokio::task::spawn_blocking(move || {
        scan_blocking(&dir, &manifest, mode, &cancel, &on_progress)
    })
    .await
    .map_err(|e| format!("scan task failed: {e}"))??;
    if !report.cancelled && report.issue_count > 0 {
        report.patch_bytes = delta::preview(&root, &info, &report).await;
        report.cancelled = control.is_cancelled();
    }
    Ok(report)
}

/// Two passes, because they cost wildly different amounts.
///
/// The first only asks the filesystem for sizes: 1263 of those take a moment
/// and already catch everything missing or truncated. The second hashes what
/// survived, which is the expensive part — so it is the only one that runs in
/// parallel, and the only one whose progress is measured in bytes.
fn scan_blocking(
    dir: &Path,
    manifest: &ClientManifest,
    mode: ScanMode,
    cancel: &Cancel,
    on_progress: &(impl Fn(Progress) + Send + Sync),
) -> Result<ScanReport, String> {
    // A major upgrade can change bytes without changing the file length.
    let mode = match local_version(dir, &manifest.version) {
        Some(v) if !v.matches_official => ScanMode::Full,
        _ => mode,
    };
    let total = manifest.files.len();
    let mut report = ScanReport {
        total_files: total,
        ..Default::default()
    };

    // ---- pass 1: metadata -------------------------------------------------
    let mut pending: Vec<usize> = Vec::new();
    for (i, f) in manifest.files.iter().enumerate() {
        if !cancel.hold_blocking() {
            report.cancelled = true;
            return Ok(report);
        }
        let target = safe_join(dir, &f.path)?;
        let (mut kind, needs_hash) = inspect_metadata(&target, f, mode);
        // An older minor build of the executable is not damage, and saying
        // so tells the player the repair is an update.
        if kind == Some(IssueKind::SizeMismatch)
            && manifest.fetches_exe_patch(&f.path)
            && signed_by_publisher(&target).is_ok()
        {
            kind = Some(IssueKind::Outdated);
        }
        if needs_hash {
            pending.push(i);
        }
        report.files.push(CheckedFile {
            path: f.path.clone(),
            kind,
            expected_size: f.size,
            local_size: std::fs::metadata(&target).ok().map(|m| m.len()),
        });
        if i % 50 == 0 || i + 1 == total {
            on_progress(Progress {
                done: i + 1,
                total,
                bytes_done: 0,
                bytes_total: 0,
                current: f.path.clone(),
                active: Vec::new(),
                space_limited: false,
                space_shortfall: 0,
                patch_apply: None,
            });
        }
    }

    // ---- pass 2: hashing --------------------------------------------------
    if !pending.is_empty() {
        let bytes_total: u64 = pending.iter().map(|&i| manifest.files[i].size).sum();
        let verdicts = hash_in_parallel(dir, manifest, &pending, cancel, bytes_total, on_progress)?;
        for (&i, kind) in pending.iter().zip(verdicts) {
            report.files[i].kind = kind;
        }
    }

    if cancel.is_cancelled() {
        report.cancelled = true;
    }
    for f in &report.files {
        if f.is_issue() {
            report.issue_count += 1;
            report.bytes_to_fetch += f.expected_size;
        } else {
            report.ok_files += 1;
        }
    }
    if !report.cancelled {
        report.extra_files = find_extra_files(dir, manifest, cancel);
    }
    Ok(report)
}

/// Hash the pending files across a few threads.
///
/// Reading several files at once is a large win on flash and a large loss on a
/// spinning disk, where the heads end up seeking between them — so a spinning
/// disk gets one worker.
fn hash_in_parallel(
    dir: &Path,
    manifest: &ClientManifest,
    pending: &[usize],
    cancel: &Cancel,
    bytes_total: u64,
    on_progress: &(impl Fn(Progress) + Send + Sync),
) -> Result<Vec<Option<IssueKind>>, String> {
    let workers = hash_workers(dir).min(pending.len());
    let next = AtomicUsize::new(0);
    let bytes_done = AtomicU64::new(0);
    let done = AtomicUsize::new(0);
    let out: Vec<std::sync::Mutex<Option<IssueKind>>> = (0..pending.len())
        .map(|_| std::sync::Mutex::new(None))
        .collect();

    tracing::info!(
        "client scan: hashing {} files ({} bytes) with {workers} worker(s)",
        pending.len(),
        bytes_total
    );

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                if !cancel.hold_blocking() {
                    return;
                }
                let slot = next.fetch_add(1, Ordering::Relaxed);
                let Some(&index) = pending.get(slot) else {
                    return;
                };
                let f = &manifest.files[index];
                let Ok(target) = safe_join(dir, &f.path) else {
                    *out[slot].lock().expect("hash slot") = Some(IssueKind::Unreadable);
                    continue;
                };
                let verdict = match hash_file(&target) {
                    Ok(got) if got.eq_ignore_ascii_case(&f.sha256) => None,
                    Ok(_) => Some(IssueKind::HashMismatch),
                    Err(_) => Some(IssueKind::Unreadable),
                };
                *out[slot].lock().expect("hash slot") = verdict;

                let seen = bytes_done.fetch_add(f.size, Ordering::Relaxed) + f.size;
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                on_progress(Progress {
                    done: n,
                    total: pending.len(),
                    bytes_done: seen,
                    bytes_total,
                    current: f.path.clone(),
                    active: Vec::new(),
                    space_limited: false,
                    space_shortfall: 0,
                    patch_apply: None,
                });
            });
        }
    });

    Ok(out
        .into_iter()
        .map(|m| m.into_inner().expect("hash slot"))
        .collect())
}

/// One worker on a spinning disk, a handful on anything else.
fn hash_workers(dir: &Path) -> usize {
    if spinning_disk(dir).unwrap_or(false) {
        return 1;
    }
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    // Past about four readers the drive, not the CPU, is the limit.
    cores.clamp(1, 4)
}

/// What the filesystem alone can say. The second element asks for a hash: the
/// file is the right size, so only its contents are still in question.
fn inspect_metadata(target: &Path, f: &ManifestFile, mode: ScanMode) -> (Option<IssueKind>, bool) {
    let meta = match std::fs::metadata(target) {
        Ok(m) => m,
        Err(_) => return (Some(IssueKind::Missing), false),
    };
    if !meta.is_file() {
        return (Some(IssueKind::Missing), false);
    }
    if meta.len() != f.size {
        return (Some(IssueKind::SizeMismatch), false);
    }
    (None, mode == ScanMode::Full && !f.sha256.is_empty())
}

/// Whether the volume holding `dir` is a spinning disk. `None` when the system
/// will not say, which is treated as "not spinning" by the caller.
#[cfg(target_os = "windows")]
fn spinning_disk(dir: &Path) -> Option<bool> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Ioctl::{
        StorageDeviceSeekPenaltyProperty, DEVICE_SEEK_PENALTY_DESCRIPTOR,
        IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    // `\\.\C:` — the volume the path sits on.
    let root = dir.components().next()?;
    let mut path: Vec<u16> = std::ffi::OsStr::new(r"\\.\")
        .encode_wide()
        .chain(root.as_os_str().encode_wide().take(2))
        .collect();
    path.push(0);

    // SAFETY: `path` is a NUL-terminated UTF-16 device path; the query and
    // descriptor are plain PODs sized by `size_of`, and the handle is closed on
    // every path out.
    unsafe {
        let handle = CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceSeekPenaltyProperty,
            QueryType: 0,
            AdditionalParameters: [0],
        };
        let mut desc: DEVICE_SEEK_PENALTY_DESCRIPTOR = std::mem::zeroed();
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            &query as *const _ as *const _,
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            &mut desc as *mut _ as *mut _,
            std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            &mut returned,
            std::ptr::null_mut(),
        );
        CloseHandle(handle);
        (ok != 0).then_some(desc.IncursSeekPenalty)
    }
}

#[cfg(not(target_os = "windows"))]
fn spinning_disk(_dir: &Path) -> Option<bool> {
    None
}

fn hash_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; HASH_BUFFER];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Files on disk the manifest does not list. Reported so the player can decide;
/// nothing is removed unless the player picks it (see [`remove_extra_files`]).
///
/// Two things this has to get right now that the list can lead to removal:
/// - NTFS ignores case, so `data/base/Base.wz` on disk IS the manifest's
///   `Data/Base/Base.wz`. Compared case-sensitively, a real game file whose
///   folder was renamed in another case would be offered for removal.
/// - A symbolic link or junction inside the game folder can point anywhere.
///   Following one would list — and so offer up — files outside the folder.
fn find_extra_files(dir: &Path, manifest: &ClientManifest, cancel: &Cancel) -> Vec<String> {
    use std::collections::HashSet;
    let known: HashSet<String> = manifest
        .files
        .iter()
        .map(|f| f.path.to_lowercase())
        .collect();
    let mut extra = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        if cancel.is_cancelled() || extra.len() >= 500 {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            // `file_type` does not follow links, and on Windows it reports a
            // junction as one, so neither kind is walked into or listed.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let p = entry.path();
            if kind.is_dir() {
                stack.push(p);
                continue;
            }
            let Ok(rel) = p.strip_prefix(dir) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            // Our own in-flight downloads are not the player's stray files.
            if rel.ends_with(PART_SUFFIX) {
                continue;
            }
            if !known.contains(&rel.to_lowercase()) {
                extra.push(rel);
            }
        }
    }
    extra.sort();
    extra
}

const PART_SUFFIX: &str = ".mlpart";

/// What a clean-up did.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveReport {
    pub removed: Vec<String>,
    pub failures: Vec<DownloadFailure>,
    /// Bytes moved out of the game folder.
    pub bytes: u64,
}

/// Move the chosen extra files to the Recycle Bin.
///
/// This is the only code that takes anything out of the game folder, so every
/// path is checked again here rather than trusted because a scan once listed
/// it. A path is refused unless it is a valid relative path, is not in the
/// manifest under any casing, is a plain file (not a folder, not a link), and
/// really resolves inside the folder once links further up are followed. The
/// Recycle Bin rather than deletion, so a wrong pick costs a restore, not a
/// file.
pub fn remove_extra_files(dir: &Path, manifest: &ClientManifest, paths: &[String]) -> RemoveReport {
    remove_extra_files_with(dir, manifest, paths, recycle)
}

/// [`remove_extra_files`] with the removal itself supplied, so the checks can
/// be tested without filling the Recycle Bin of whoever runs the tests.
fn remove_extra_files_with(
    dir: &Path,
    manifest: &ClientManifest,
    paths: &[String],
    remove: impl Fn(&Path) -> Result<(), String>,
) -> RemoveReport {
    use std::collections::HashSet;
    let known: HashSet<String> = manifest
        .files
        .iter()
        .map(|f| f.path.to_lowercase())
        .collect();
    let root = std::fs::canonicalize(dir).ok();
    let mut report = RemoveReport::default();

    for rel in paths {
        let checked = (|| -> Result<(PathBuf, u64), String> {
            if known.contains(&rel.to_lowercase()) {
                return Err("listed in the official manifest; not removed".to_string());
            }
            let target = safe_join(dir, rel)?;
            if crate::utils::fs_guard::any_reparse_point_between(dir, &target) {
                return Err("contains a symlink or junction; not removed".to_string());
            }
            let meta = std::fs::symlink_metadata(&target)
                .map_err(|e| format!("could not read it: {e}"))?;
            if !meta.file_type().is_file() {
                return Err("not a plain file; not removed".to_string());
            }
            // A junction further up the path would put the file somewhere else.
            let real =
                std::fs::canonicalize(&target).map_err(|e| format!("could not resolve it: {e}"))?;
            match &root {
                Some(root) if real.starts_with(root) => {}
                _ => return Err("resolves outside the game folder; not removed".to_string()),
            }
            Ok((real, meta.len()))
        })();

        let outcome = checked.and_then(|(target, size)| remove(&target).map(|()| size));
        match outcome {
            Ok(size) => {
                report.bytes += size;
                report.removed.push(rel.clone());
            }
            Err(error) => report.failures.push(DownloadFailure {
                path: rel.clone(),
                error,
            }),
        }
    }
    report
}

/// Send one file to the Recycle Bin.
///
/// `FOF_WANTNUKEWARNING` matters: when a file cannot be recycled — too big for
/// the bin, or the bin is off for that drive — Windows would otherwise delete
/// it outright without a word, which is exactly what choosing the bin was
/// meant to rule out. With it, Windows asks first.
#[cfg(target_os = "windows")]
fn recycle(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
    };

    // A list of paths, each ending in NUL, the whole list ending in another.
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    from.extend([0, 0]);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_WANTNUKEWARNING
            | FOF_NOERRORUI
            | FOF_SILENT) as u16,
        ..Default::default()
    };
    // SAFETY: `op` is fully initialised, and `from` is a double-NUL-terminated
    // UTF-16 list that outlives the call.
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(format!(
            "could not move it to the Recycle Bin (code {code})"
        ));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err("not moved: the move was cancelled".to_string());
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn recycle(_path: &Path) -> Result<(), String> {
    Err("moving to the Recycle Bin is only supported on Windows".to_string())
}

#[derive(Deserialize, Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadReport {
    pub requested: usize,
    pub written: usize,
    pub failures: Vec<DownloadFailure>,
    pub cancelled: bool,
}

#[derive(Deserialize, Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadFailure {
    pub path: String,
    pub error: String,
}

/// Live counters for a download, so a caller can report smooth progress while
/// a single large file is still in flight.
#[derive(Debug, Default)]
pub struct DownloadProgress {
    pub files_done: AtomicU64,
    pub files_total: AtomicU64,
    pub bytes_done: AtomicU64,
    pub bytes_total: AtomicU64,
    space_limited: AtomicBool,
    space_shortfall: AtomicU64,
    /// What is in flight right now, oldest first.
    ///
    /// Six files are fetched at once, so "the file being downloaded" is a
    /// choice rather than a fact. The oldest is the one that has been on
    /// screen longest and the one most likely to still be there next tick,
    /// which is what keeps the line from flickering between six names. The
    /// rest are not dropped, though: each carries its own byte count, which is
    /// what draws the bar on its row.
    active: std::sync::Mutex<Vec<InFlight>>,
    patch_apply: std::sync::Mutex<Option<Arc<PatchApplyTracker>>>,
}

/// Shared atomic counters updated from the blocking patch index/rebuild worker.
#[derive(Debug)]
pub(super) struct PatchApplyTracker {
    indexing: AtomicBool,
    files_done: AtomicU64,
    files_total: AtomicU64,
    bytes_done: AtomicU64,
    bytes_total: AtomicU64,
    current: std::sync::Mutex<String>,
}

impl PatchApplyTracker {
    pub(super) fn new(indexing: bool, files_total: usize, bytes_total: u64, current: &str) -> Self {
        Self {
            indexing: AtomicBool::new(indexing),
            files_done: AtomicU64::new(0),
            files_total: AtomicU64::new(files_total as u64),
            bytes_done: AtomicU64::new(0),
            bytes_total: AtomicU64::new(bytes_total),
            current: std::sync::Mutex::new(current.to_string()),
        }
    }

    pub(super) fn set_phase(
        &self,
        indexing: bool,
        files_total: usize,
        bytes_total: u64,
        current: &str,
    ) {
        self.indexing.store(indexing, Ordering::Relaxed);
        self.files_done.store(0, Ordering::Relaxed);
        self.files_total
            .store(files_total as u64, Ordering::Relaxed);
        self.bytes_done.store(0, Ordering::Relaxed);
        self.bytes_total.store(bytes_total, Ordering::Relaxed);
        if let Ok(mut cur) = self.current.lock() {
            cur.clear();
            cur.push_str(current);
        }
    }

    pub(super) fn set_current(&self, path: &str) {
        if let Ok(mut cur) = self.current.lock() {
            cur.clear();
            cur.push_str(path);
        }
    }

    pub(super) fn add_bytes(&self, n: u64) {
        self.bytes_done.fetch_add(n, Ordering::Relaxed);
    }

    pub(super) fn inc_files(&self) {
        self.files_done.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn snapshot(&self) -> PatchApplyProgress {
        let current = self.current.lock().map(|s| s.clone()).unwrap_or_default();
        PatchApplyProgress {
            indexing: self.indexing.load(Ordering::Relaxed),
            files_done: self.files_done.load(Ordering::Relaxed) as usize,
            files_total: self.files_total.load(Ordering::Relaxed) as usize,
            bytes_done: self.bytes_done.load(Ordering::Relaxed),
            bytes_total: self.bytes_total.load(Ordering::Relaxed),
            current,
        }
    }
}

/// A file being fetched, and the counter its own progress bar reads.
#[derive(Debug)]
struct InFlight {
    path: String,
    total: u64,
    done: Arc<AtomicU64>,
}

impl DownloadProgress {
    /// Start counting a file, handing back the counter its transfer adds to.
    fn begin(&self, path: &str, total: u64) -> Arc<AtomicU64> {
        let done = Arc::new(AtomicU64::new(0));
        self.active
            .lock()
            .expect("download progress lock")
            .push(InFlight {
                path: path.to_string(),
                total,
                done: done.clone(),
            });
        done
    }

    fn finish(&self, path: &str) {
        let mut active = self.active.lock().expect("download progress lock");
        if let Some(at) = active.iter().position(|f| f.path == path) {
            active.remove(at);
        }
    }

    pub(super) fn begin_patch_apply(
        &self,
        indexing: bool,
        files_total: usize,
        bytes_total: u64,
        current: &str,
    ) -> Arc<PatchApplyTracker> {
        let tracker = Arc::new(PatchApplyTracker::new(
            indexing,
            files_total,
            bytes_total,
            current,
        ));
        *self.patch_apply.lock().expect("patch apply lock") = Some(tracker.clone());
        tracker
    }

    pub(super) fn end_patch_apply(&self) {
        *self.patch_apply.lock().expect("patch apply lock") = None;
    }

    pub fn snapshot(&self) -> Progress {
        let active = self.active.lock().expect("download progress lock");
        let patch_apply = self
            .patch_apply
            .lock()
            .expect("patch apply lock")
            .as_ref()
            .map(|t| t.snapshot());
        Progress {
            done: self.files_done.load(Ordering::Relaxed) as usize,
            total: self.files_total.load(Ordering::Relaxed) as usize,
            bytes_done: self.bytes_done.load(Ordering::Relaxed),
            bytes_total: self.bytes_total.load(Ordering::Relaxed),
            space_limited: self.space_limited.load(Ordering::Relaxed),
            space_shortfall: self.space_shortfall.load(Ordering::Relaxed),
            current: active.first().map(|f| f.path.clone()).unwrap_or_default(),
            active: active
                .iter()
                .map(|f| ActiveFile {
                    path: f.path.clone(),
                    done: f.done.load(Ordering::Relaxed),
                    total: f.total,
                })
                .collect(),
            patch_apply,
        }
    }
}

/// Where one file has got to. The report at the end says the same thing, but a
/// 67 GB run is an hour of a list that never moves.
#[derive(Deserialize, Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileState {
    Downloading,
    Done,
    Failed,
}

/// One file changing state, sent as it happens.
#[derive(Deserialize, Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEvent {
    pub path: String,
    pub state: FileState,
    /// Why it failed, for the file that did.
    pub error: Option<String>,
}

/// Fetch the named manifest paths into `dir`.
///
/// Each file is written beside its target and renamed over it only after its
/// SHA-256 matches what beanfun published, so a failure anywhere leaves the
/// existing file exactly as it was.
///
/// The transfer goes the way Windows' proxy setting says, like a browser or a
/// WebView2 window would (see [`crate::services::system_proxy`]). It used to be
/// able to opt out even of the environment proxy with `no_proxy`, which is
/// exactly the thing a player behind an accelerator must not do.
///
/// `on_file` is told about each file as it starts and as it lands, so the
/// caller can move a list while the run is going rather than at the end of it.
///
/// `concurrency` is clamped to 1..=[`DOWNLOAD_CONCURRENCY_MAX`]; 0 means the
/// default.
pub async fn download(
    dir: PathBuf,
    manifest: Arc<ClientManifest>,
    paths: Vec<String>,
    concurrency: usize,
    cancel: Cancel,
    progress: Arc<DownloadProgress>,
    on_file: impl Fn(FileEvent) + Send + Sync + 'static,
) -> Result<DownloadReport, String> {
    use futures_util::stream::StreamExt;

    let wanted: std::collections::HashSet<String> = paths.into_iter().collect();
    let mut files: Vec<ManifestFile> = manifest
        .files
        .iter()
        .filter(|f| wanted.contains(&f.path))
        .cloned()
        .collect();
    if files.len() != wanted.len() {
        return Err("asked for a file the manifest does not list".to_string());
    }

    if !files.is_empty() && !cancel.is_cancelled() {
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| e.to_string())?;
    }
    let at_once = match concurrency {
        0 => DOWNLOAD_CONCURRENCY,
        n => n.min(DOWNLOAD_CONCURRENCY_MAX),
    };
    let total = files.len();
    progress.files_total.store(total as u64, Ordering::Relaxed);
    progress
        .bytes_total
        .store(files.iter().map(|f| f.size).sum(), Ordering::Relaxed);
    let client = crate::services::system_proxy::SystemProxy::read()
        .apply(reqwest::Client::builder())
        .user_agent(crate::services::http_util::USER_AGENT)
        // No overall timeout: a 186 MB file on a slow line is not a failure.
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))?;
    let mut failures = Vec::new();
    let mut written = 0;

    if let Some(done) = delta::attempt(&client, &dir, &manifest, &files, &cancel, &progress).await {
        files.retain(|f| {
            if !done.contains(&f.path) {
                return true;
            }
            written += 1;
            progress.files_done.fetch_add(1, Ordering::Relaxed);
            progress.bytes_done.fetch_add(f.size, Ordering::Relaxed);
            on_file(FileEvent {
                path: f.path.clone(),
                state: FileState::Done,
                error: None,
            });
            false
        });
    }
    let mut pending = space::plan(&dir, files);
    let mut active = futures_util::stream::FuturesUnordered::new();
    let mut releasing = 0u64;
    let (client, dir, manifest, cancel, progress) =
        (&client, dir.as_path(), &*manifest, &cancel, &progress);
    while !pending.is_empty() || !active.is_empty() {
        if !pending.is_empty() && !cancel.is_cancelled() && active.len() < at_once {
            if !cancel.hold_async().await {
                continue;
            }
            // Only estimate the full remaining plan after the last active
            // rename. Until then, budget just the unwritten temporary bytes.
            let room = if active.is_empty() {
                let room = space::wait_for(dir, space::peak(&pending), cancel, progress).await?;
                if cancel.is_cancelled() {
                    break;
                }
                room
            } else {
                space::available(dir)
            };
            let reserved =
                space::remaining(&progress.active.lock().expect("download progress lock"));
            let batch = space::batch(
                &mut pending,
                at_once - active.len(),
                room.saturating_sub(reserved),
                releasing,
            );
            for space::Job { file: f, old } in batch {
                releasing = releasing.saturating_add(old);
                let counter = progress.begin(&f.path, f.size);
                on_file(FileEvent {
                    path: f.path.clone(),
                    state: FileState::Downloading,
                    error: None,
                });
                active.push(async move {
                    let result =
                        fetch_with_retries(client, dir, manifest, &f, cancel, progress, &counter)
                            .await;
                    (f, old, result)
                });
            }
            progress.space_limited.store(
                !pending.is_empty() && active.len() < at_once,
                Ordering::Relaxed,
            );
        }
        let Some((f, old, result)) = active.next().await else {
            break;
        };
        releasing = releasing.saturating_sub(old);
        progress.finish(&f.path);
        match result {
            Ok(()) => {
                written += 1;
                on_file(FileEvent {
                    path: f.path,
                    state: FileState::Done,
                    error: None,
                });
            }
            Err(_) if cancel.is_cancelled() => {}
            Err(e) if e.starts_with(space::LOW) => {
                // Another process took the space during a transfer. Its
                // partial file has been removed, so plan it again.
                pending.insert(0, space::Job { file: f, old });
                continue;
            }
            Err(e) => {
                tracing::warn!("client manager: {} failed: {e}", f.path);
                on_file(FileEvent {
                    path: f.path.clone(),
                    state: FileState::Failed,
                    error: Some(e.clone()),
                });
                failures.push(DownloadFailure {
                    path: f.path,
                    error: e,
                });
            }
        }
        progress.files_done.fetch_add(1, Ordering::Relaxed);
    }
    progress.space_limited.store(false, Ordering::Relaxed);
    progress.space_shortfall.store(0, Ordering::Relaxed);
    Ok(DownloadReport {
        requested: total,
        written,
        failures,
        cancelled: cancel.is_cancelled(),
    })
}

/// Fetch one file, trying again when what went wrong could go right.
///
/// Every attempt starts from nothing, so the bytes an abandoned one reported
/// are taken back out of the running total first — otherwise a retried 177 MB
/// file counts twice and the bar runs past the end.
async fn fetch_with_retries(
    client: &reqwest::Client,
    dir: &Path,
    manifest: &ClientManifest,
    f: &ManifestFile,
    cancel: &Cancel,
    progress: &Arc<DownloadProgress>,
    counter: &Arc<AtomicU64>,
) -> Result<(), String> {
    for attempt in 1..=DOWNLOAD_ATTEMPTS {
        // This file's own bar starts over with the attempt.
        counter.store(0, Ordering::Relaxed);
        let counted = Arc::new(AtomicU64::new(0));
        let tally = counted.clone();
        let mine = counter.clone();
        let p = progress.clone();
        let result = fetch_one(client, dir, manifest, f, cancel, move |n| {
            tally.fetch_add(n, Ordering::Relaxed);
            mine.fetch_add(n, Ordering::Relaxed);
            p.bytes_done.fetch_add(n, Ordering::Relaxed);
        })
        .await;

        let error = match result {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        // Nothing landed, so nothing this attempt read was progress.
        progress
            .bytes_done
            .fetch_sub(counted.load(Ordering::Relaxed), Ordering::Relaxed);

        let last = attempt == DOWNLOAD_ATTEMPTS;
        if !error.retryable || last || cancel.is_cancelled() {
            return Err(match attempt > 1 {
                true => format!("{} (after {attempt} attempts)", error.message),
                false => error.message,
            });
        }
        tracing::info!(
            "client manager: {} attempt {attempt} failed ({}), trying again",
            f.path,
            error.message
        );
        tokio::time::sleep(DOWNLOAD_BACKOFF[attempt - 1]).await;
        // Pausing during the wait should still hold, and cancelling should
        // still end it here rather than after one more transfer.
        if !cancel.hold_async().await {
            return Err(error.message);
        }
    }
    unreachable!("the loop returns on the last attempt")
}

/// Why one attempt at a file did not land, and whether another could do better.
///
/// The distinction is the whole point of retrying: a dropped connection or a
/// 503 is worth another go, while a 404 means the file is not there and three
/// tries only make the player wait three times as long to be told so.
#[derive(Debug)]
struct FetchError {
    message: String,
    retryable: bool,
}

impl FetchError {
    /// Something on the way there. Worth another attempt.
    fn transient(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: true,
        }
    }

    /// Something about this file, or about this machine. Trying again cannot
    /// change it.
    fn permanent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: false,
        }
    }
}

/// Download one file, verify it, then put it in place.
async fn fetch_one(
    client: &reqwest::Client,
    dir: &Path,
    manifest: &ClientManifest,
    f: &ManifestFile,
    cancel: &Cancel,
    mut on_bytes: impl FnMut(u64),
) -> Result<(), FetchError> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    let root = std::fs::canonicalize(dir)
        .map_err(|e| FetchError::permanent(format!("could not resolve {}: {e}", dir.display())))?;
    let target = safe_join(dir, &f.path).map_err(FetchError::permanent)?;
    if crate::utils::fs_guard::any_reparse_point_between(dir, &target) {
        return Err(FetchError::permanent(format!(
            "refusing to write through symlink/junction: {}",
            target.display()
        )));
    }
    let part = target.with_extension(format!(
        "{}{}",
        target
            .extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default(),
        PART_SUFFIX
    ));
    if crate::utils::fs_guard::is_reparse_point(&part) {
        return Err(FetchError::permanent(format!(
            "refusing to write through symlink/junction: {}",
            part.display()
        )));
    }
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|e| {
            FetchError::permanent(format!("could not create {}: {e}", parent.display()))
        })?;
        let canon_parent = std::fs::canonicalize(parent).map_err(|e| {
            FetchError::permanent(format!("could not resolve {}: {e}", parent.display()))
        })?;
        if !canon_parent.starts_with(&root)
            || crate::utils::fs_guard::any_reparse_point_between(dir, &target)
        {
            return Err(FetchError::permanent(format!(
                "target escapes game folder: {}",
                target.display()
            )));
        }
    }

    let from_patch = manifest.fetches_exe_patch(&f.path);
    let url = match (&manifest.exe_patch_url, from_patch) {
        (Some(url), true) => url.clone(),
        _ => format!("{}{}/{}", manifest.base_url, manifest.folder_name, f.path),
    };
    let resp = client.get(&url).send().await.map_err(|e| {
        FetchError::transient(format!("request failed: {}", http_util::with_causes(&e)))
    })?;
    // 5xx, 408 and 429 are the server saying "not now"; every other refusal is
    // about this URL and will say the same thing three times.
    if !resp.status().is_success() {
        let status = resp.status();
        let again = status.is_server_error()
            || status == reqwest::StatusCode::REQUEST_TIMEOUT
            || status == reqwest::StatusCode::TOO_MANY_REQUESTS;
        let message = format!("HTTP {status}");
        return Err(match again {
            true => FetchError::transient(message),
            false => FetchError::permanent(message),
        });
    }

    let mut file = tokio::fs::File::create(&part)
        .await
        .map_err(|e| FetchError::permanent(format!("could not open {}: {e}", part.display())))?;
    let mut hasher = Sha256::new();
    let mut written = 0u64;
    let mut recheck = 0;
    let mut stream = resp.bytes_stream();
    let outcome = loop {
        // Pausing mid-file matters: one of these is 177 MB.
        if !cancel.hold_async().await {
            break Err(FetchError::permanent("cancelled"));
        }
        match stream.next().await {
            None => break Ok(()),
            Some(Err(e)) => {
                break Err(FetchError::transient(format!(
                    "transfer failed: {}",
                    http_util::with_causes(&e)
                )))
            }
            Some(Ok(chunk)) => {
                written += chunk.len() as u64;
                if written > f.size {
                    break Err(FetchError::transient(
                        "server sent more than the manifest states",
                    ));
                }
                if written > recheck {
                    if space::available(dir) < f.size - written + chunk.len() as u64 {
                        break Err(FetchError::permanent(space::LOW));
                    }
                    recheck = written.saturating_add(space::RECHECK);
                }
                hasher.update(&chunk);
                if let Err(e) = file.write_all(&chunk).await {
                    break Err(FetchError::permanent(format!("write failed: {e}")));
                }
                on_bytes(chunk.len() as u64);
            }
        }
    };
    let flushed = file
        .flush()
        .await
        .map_err(|e| FetchError::permanent(format!("flush failed: {e}")));
    drop(file);

    let verdict = outcome.and(flushed).and_then(|()| {
        // Both of these are what a transfer that was cut short or mangled on
        // the way looks like from here, so both are worth fetching again.
        if written != f.size {
            return Err(FetchError::transient(format!(
                "got {written} bytes, manifest says {}",
                f.size
            )));
        }
        let got = hex(&hasher.finalize());
        if !f.sha256.is_empty() && !got.eq_ignore_ascii_case(&f.sha256) {
            return Err(FetchError::transient("SHA-256 does not match the manifest"));
        }
        Ok(())
    });
    // No hash vouches for the executable from the patch CDN, so its signature
    // has to before it may replace the player's.
    let verdict = match (verdict, from_patch) {
        (Ok(()), true) => {
            let checked = part.clone();
            tokio::task::spawn_blocking(move || signed_by_publisher(&checked))
                .await
                .map_err(|e| format!("signature check did not finish: {e}"))
                .and_then(|r| r)
                .map_err(|e| FetchError::permanent(format!("ExePatch refused: {e}")))
        }
        (verdict, _) => verdict,
    };

    match verdict {
        Ok(()) => {
            // Re-verify target has not been swapped to a symlink/junction before atomic replace.
            if crate::utils::fs_guard::any_reparse_point_between(dir, &target)
                || crate::utils::fs_guard::is_reparse_point(&part)
            {
                let _ = tokio::fs::remove_file(&part).await;
                return Err(FetchError::permanent(format!(
                    "refusing to replace symlink/junction: {}",
                    target.display()
                )));
            }
            // Only now does the player's file change.
            tokio::fs::rename(&part, &target).await.map_err(|e| {
                FetchError::permanent(format!("could not replace {}: {e}", target.display()))
            })
        }
        Err(e) => {
            let _ = tokio::fs::remove_file(&part).await;
            Err(e)
        }
    }
}

/// How this machine reaches beanfun's CDN, as the downloads would.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkStatus {
    /// Country code the route appears to come out in. Never the address.
    pub country: Option<String>,
    /// The Windows proxy the downloads go through, if one is set.
    pub proxy: Option<String>,
    /// Windows points at a PAC script, which is not followed.
    pub pac: bool,
    /// One request's round trip to the CDN on a connection already open.
    pub latency_ms: Option<u64>,
    /// Why the CDN could not be reached, when it could not.
    pub error: Option<String>,
}

/// Rounds of the latency check. The first opens the connection and pays for
/// DNS, TCP and TLS; the rest reuse it, so they measure what a player means by
/// latency rather than what a handshake costs.
const LATENCY_ROUNDS: usize = 3;

/// Measure the route to the CDN: which proxy, which country it comes out in,
/// and how quickly the CDN answers along it.
pub async fn network_status(manifest: &ClientManifest) -> NetworkStatus {
    let proxy = crate::services::system_proxy::SystemProxy::read();
    let (described, pac) = (proxy.describe().map(str::to_string), proxy.pac);
    let client = match proxy
        .apply(reqwest::Client::builder())
        .user_agent(http_util::USER_AGENT)
        .timeout(std::time::Duration::from_secs(8))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return NetworkStatus {
                country: None,
                proxy: described,
                pac,
                latency_ms: None,
                error: Some(format!("failed to build HTTP client: {e}")),
            }
        }
    };

    // A file the manifest says exists; HEAD, so nothing is downloaded.
    let url = format!(
        "{}{}/{}",
        manifest.base_url, manifest.folder_name, manifest.exe_name
    );
    let latency = async {
        let mut rounds = Vec::with_capacity(LATENCY_ROUNDS);
        let mut error = None;
        for _ in 0..LATENCY_ROUNDS {
            let started = std::time::Instant::now();
            // Any answer is a round trip; the status code does not matter here.
            match client.head(&url).send().await {
                Ok(_) => rounds.push(started.elapsed().as_millis() as u64),
                Err(e) => error = Some(http_util::with_causes(&e)),
            }
        }
        let warm = match rounds.len() {
            0 => None,
            1 => rounds.first().copied(),
            _ => rounds[1..].iter().min().copied(),
        };
        (warm, if warm.is_some() { None } else { error })
    };
    let ((latency_ms, error), country) = tokio::join!(
        latency,
        crate::services::network_service::country_via(&client)
    );

    NetworkStatus {
        country,
        proxy: described,
        pac,
        latency_ms,
        error,
    }
}

/// Pull the full version out of beanfun's download-page item names.
///
/// The manifest used to state only the major (`"V282"`), while the download
/// page lists entries like `【官方載點】V282.2 手動更新`. Since V282.4 the
/// manifest may say `"V282.4"` itself, so its own minor counts as one more
/// name. Only minors belonging to the published major count, and the highest
/// one wins.
fn minor_version(names: &[&str], version: &str) -> Option<String> {
    let major = version_number(version)?;
    let pattern = regex::Regex::new(r"[Vv]?(\d+)\.(\d+)").ok()?;
    let best = names
        .iter()
        .copied()
        .chain(std::iter::once(version))
        .flat_map(|name| pattern.captures_iter(name))
        .filter_map(|c| {
            let found: u32 = c.get(1)?.as_str().parse().ok()?;
            let minor: u32 = c.get(2)?.as_str().parse().ok()?;
            (found == major).then_some(minor)
        })
        .max()?;
    Some(format!("V{major}.{best}"))
}

/// What the installed client's own data says about its version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalVersion {
    /// The 8-bit marker stored in `Data/Base/Base.wz`.
    pub marker: u16,
    /// Whether that marker is the one the published version would produce.
    pub matches_official: bool,
    /// Versions that would produce this marker. It is only a checksum, so a
    /// few distant versions collide; the list is shown rather than guessed at.
    pub candidates: Vec<u32>,
}

/// MapleStory's version marker: a checksum over the decimal digits of the
/// version, stored in the WZ header. Several versions share one value, so it
/// confirms a version rather than naming one.
fn version_marker(version: u32) -> u16 {
    let mut hash: u32 = 0;
    for ch in version.to_string().bytes() {
        hash = hash.wrapping_mul(32).wrapping_add(ch as u32 + 1);
    }
    let [a, b, c, d] = hash.to_be_bytes();
    (0xFF ^ a ^ b ^ c ^ d) as u16
}

/// Read the marker out of `Data/Base/Base.wz`.
fn read_wz_marker(dir: &Path) -> Option<u16> {
    use std::io::Read;

    let path = dir.join("Data").join("Base").join("Base.wz");
    let mut head = [0u8; 4096];
    let read = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    if read < 16 || &head[0..4] != b"PKG1" {
        return None;
    }
    let data_start = u32::from_le_bytes([head[12], head[13], head[14], head[15]]) as usize;
    if data_start + 2 > read {
        return None;
    }
    Some(u16::from_le_bytes([head[data_start], head[data_start + 1]]))
}

/// Identify the installed client's version against the published one.
pub fn local_version(dir: &Path, official: &str) -> Option<LocalVersion> {
    let marker = read_wz_marker(dir)?;
    let official_number = version_number(official);
    let mut candidates: Vec<u32> = (1..=2000)
        .filter(|v| version_marker(*v) == marker)
        .collect();
    // Put the most plausible previous version (closest below `official_number`,
    // e.g. V283 for V284) first instead of burying it behind V204.
    if let Some(off) = official_number {
        candidates.sort_by_key(|&v| {
            let is_future = v > off;
            let dist = v.abs_diff(off);
            (is_future, dist)
        });
    }
    Some(LocalVersion {
        marker,
        matches_official: official_number.is_some_and(|v| version_marker(v) == marker),
        candidates,
    })
}

/// Free bytes on the volume holding `dir`, for the "do you have room" check.
#[cfg(target_os = "windows")]
pub fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free: u64 = 0;
    // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call,
    // and `free` is a valid writable u64 for the out-parameter.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

#[cfg(not(target_os = "windows"))]
pub fn free_space(_dir: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temp folder that removes itself; the repo has no tempdir crate.
    pub(super) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(super) fn new(tag: &str) -> Self {
            static N: AtomicU64 = AtomicU64::new(0);
            let p = std::env::temp_dir().join(format!(
                "maplelink_{tag}_{}_{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }

        pub(super) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const INFO: &str = r#"{
        "productName":"新楓之谷","productId":"MS","sizeInBytes":3,
        "version":"V282","publishDate":"2026/09/04",
        "baseUrl":"https://maplestory-download.beanfun.com/maplestory/download/",
        "executionPath":"P2PdPoyK5obH/MapleStory.exe",
        "files":[
            {"path":"a.txt","sizeInBytes":5,"sha256":"2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"},
            {"path":"sub/b.bin","sizeInBytes":"3","sha256":"a665a45920422f9d417e4867efdc4fb8a04a1f3fff1fa07e998e86f7f7a27ae3"}
        ]
    }"#;

    fn manifest() -> ClientManifest {
        parse_manifest(INFO).unwrap()
    }

    #[test]
    fn parses_sizes_given_as_numbers_or_strings() {
        let m = manifest();
        assert_eq!(m.version, "V282");
        assert_eq!(m.folder_name, "P2PdPoyK5obH");
        assert_eq!(m.exe_name, "MapleStory.exe");
        assert_eq!(m.file_count, 2);
        assert_eq!(m.files[0].size, 5);
        assert_eq!(m.files[1].size, 3);
        assert_eq!(m.total_bytes, 8);
    }

    /// The case that made this matter: a manifest file passed between
    /// players. Read from the cache, it is held to the same rule as one fetched.
    #[test]
    fn a_cached_manifest_that_redirects_downloads_is_refused() {
        let dir = TempDir::new("manifest_redirect");
        let doctored = INFO.replace(
            "https://maplestory-download.beanfun.com/",
            "https://files.evil.example/",
        );
        write_cache(
            dir.path(),
            "https://maplestory-download.beanfun.com/x",
            &doctored,
        );

        let cached = read_cache(dir.path()).expect("the file itself is readable");
        let err = parse_manifest(&cached.body).unwrap_err();
        assert!(err.contains("outside"), "{err}");
    }

    #[test]
    fn a_manifest_without_files_or_version_is_refused() {
        assert!(parse_manifest(&INFO.replace("\"V282\"", "\"\"")).is_err());
        let no_files = INFO.replace("\"files\":[", "\"files\":[],\"unused\":[");
        assert!(parse_manifest(&no_files).is_err());
    }

    #[test]
    fn a_manifest_that_tries_to_escape_the_game_folder_is_refused() {
        for bad in [
            "../evil.exe",
            "a/../../evil.exe",
            "/etc/passwd",
            "C:/Windows/system32/evil.dll",
            "sub/",
            "trailingdot.",
        ] {
            let body = INFO.replace("a.txt", bad);
            assert!(
                parse_manifest(&body).is_err(),
                "{bad:?} should have been refused"
            );
        }
    }

    /// Separators and drive letters are checked against the validator itself:
    /// routing them through the JSON fixture would turn `\b` into an escape
    /// rather than the backslash the test means to feed it.
    #[test]
    fn the_path_validator_refuses_separators_and_drive_letters() {
        for bad in [
            "sub\\b.bin",
            "..\\evil.exe",
            "C:\\Windows\\evil.dll",
            "a:b",
            "../evil.exe",
            "",
            "ends.",
            "ends ",
        ] {
            assert!(
                check_relative_path(bad).is_err(),
                "{bad:?} should have been refused"
            );
        }
        for good in ["a.txt", "sub/b.bin", "a/b/c/d.dat", "Data-1_x.wz"] {
            assert!(check_relative_path(good).is_ok(), "{good:?} should be fine");
        }
    }

    #[test]
    fn safe_join_builds_paths_under_the_root_only() {
        let root = Path::new("C:\\Games\\MapleStory");
        assert_eq!(
            safe_join(root, "sub/b.bin").unwrap(),
            root.join("sub").join("b.bin")
        );
        assert!(safe_join(root, "../x").is_err());
        assert!(safe_join(root, "").is_err());
    }

    /// A folder holding `a.txt` correct, `sub/b.bin` corrupted at the same
    /// size, plus a file the manifest never mentions.
    fn sample_dir() -> TempDir {
        let dir = TempDir::new("mlscan");
        std::fs::write(dir.path().join("a.txt"), b"hello").unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub").join("b.bin"), b"XXX").unwrap();
        std::fs::write(dir.path().join("mine.ini"), b"keep me").unwrap();
        dir
    }

    /// Removal against a real folder, with deletion standing in for the
    /// Recycle Bin.
    fn remove_for_test(dir: &Path, manifest: &ClientManifest, paths: &[&str]) -> RemoveReport {
        let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        remove_extra_files_with(dir, manifest, &paths, |p| {
            std::fs::remove_file(p).map_err(|e| e.to_string())
        })
    }

    #[test]
    fn a_picked_extra_file_is_removed_and_counted() {
        let dir = TempDir::new("extra_remove");
        std::fs::write(dir.path().join("old.log"), b"12345678").unwrap();
        let report = remove_for_test(dir.path(), &manifest(), &["old.log"]);

        assert_eq!(report.removed, vec!["old.log"]);
        assert_eq!(report.bytes, 8);
        assert!(report.failures.is_empty());
        assert!(!dir.path().join("old.log").exists());
    }

    /// The whole reason the checks exist: a game file is never removed, not
    /// even when asked for under another casing.
    #[test]
    fn a_file_in_the_manifest_is_never_removed_whatever_its_case() {
        let dir = TempDir::new("extra_manifest");
        std::fs::write(dir.path().join("a.txt"), b"hello").unwrap();
        let report = remove_for_test(dir.path(), &manifest(), &["a.txt", "A.TXT"]);

        assert!(report.removed.is_empty());
        assert_eq!(report.failures.len(), 2);
        assert!(dir.path().join("a.txt").exists());
    }

    #[test]
    fn paths_that_leave_the_folder_or_are_not_plain_files_are_refused() {
        let dir = TempDir::new("extra_escape");
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        let report = remove_for_test(
            dir.path(),
            &manifest(),
            &[
                "../outside.txt",
                "C:/Windows/win.ini",
                "sub",
                "never-existed.txt",
            ],
        );

        assert!(report.removed.is_empty());
        assert_eq!(report.failures.len(), 4);
        assert!(dir.path().join("sub").is_dir());
    }

    /// A link inside the folder is neither listed nor removable.
    #[cfg(target_os = "windows")]
    #[test]
    fn a_link_inside_the_folder_is_not_followed() {
        let outside = TempDir::new("extra_outside");
        std::fs::write(outside.path().join("precious.txt"), b"not the game's").unwrap();
        let dir = TempDir::new("extra_link");
        let link = dir.path().join("linked.txt");
        // Creating a symbolic link needs a privilege most test runs lack.
        if std::os::windows::fs::symlink_file(outside.path().join("precious.txt"), &link).is_err() {
            return;
        }

        let found = find_extra_files(dir.path(), &manifest(), &Arc::new(Control::default()));
        assert!(!found.contains(&"linked.txt".to_string()), "{found:?}");

        let report = remove_for_test(dir.path(), &manifest(), &["linked.txt"]);
        assert!(report.removed.is_empty());
        assert!(outside.path().join("precious.txt").exists());
    }

    /// A junction needs no privilege to make, which makes it the link a game
    /// folder is most likely to really contain. Its files are neither listed
    /// nor removable through it.
    #[cfg(target_os = "windows")]
    #[test]
    fn a_junction_inside_the_folder_is_not_followed() {
        let outside = TempDir::new("extra_junction_target");
        std::fs::write(outside.path().join("precious.txt"), b"not the game's").unwrap();
        let dir = TempDir::new("extra_junction");
        let junction = dir.path().join("elsewhere");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(outside.path())
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(made, "mklink /J should work without privileges");

        let found = find_extra_files(dir.path(), &manifest(), &Arc::new(Control::default()));
        assert!(found.is_empty(), "{found:?}");

        let report = remove_for_test(dir.path(), &manifest(), &["elsewhere/precious.txt"]);
        assert!(report.removed.is_empty(), "{:?}", report.removed);
        assert!(outside.path().join("precious.txt").exists());

        // Take the junction itself down before the folders are cleaned up, so
        // nothing can ever reach through it.
        std::fs::remove_dir(&junction).unwrap();
        assert!(outside.path().join("precious.txt").exists());
    }

    /// A folder renamed in another case still holds the game's file.
    #[test]
    fn a_game_file_in_differently_cased_folders_is_not_extra() {
        let dir = TempDir::new("extra_case");
        std::fs::create_dir_all(dir.path().join("SUB")).unwrap();
        std::fs::write(dir.path().join("SUB").join("B.BIN"), b"123").unwrap();

        let found = find_extra_files(dir.path(), &manifest(), &Arc::new(Control::default()));
        assert!(found.is_empty(), "{found:?}");
    }

    #[tokio::test]
    async fn a_quick_scan_sees_sizes_and_a_full_scan_sees_content() {
        let dir = sample_dir();
        let m = Arc::new(manifest());
        let cancel: Cancel = Arc::new(Control::default());

        let quick = scan(
            dir.path().to_path_buf(),
            m.clone(),
            ScanMode::Quick,
            cancel.clone(),
            |_| {},
        )
        .await
        .unwrap();
        // Both files are the right size, so a quick scan is happy.
        assert_eq!(quick.ok_files, 2);
        assert_eq!(quick.issue_count, 0);
        assert_eq!(quick.files.len(), 2);

        let full = scan(dir.path().to_path_buf(), m, ScanMode::Full, cancel, |_| {})
            .await
            .unwrap();
        assert_eq!(full.ok_files, 1);
        assert_eq!(full.issue_count, 1);
        let bad: Vec<&CheckedFile> = full.files.iter().filter(|f| f.is_issue()).collect();
        assert_eq!(bad[0].path, "sub/b.bin");
        assert_eq!(bad[0].kind, Some(IssueKind::HashMismatch));
        // The untouched file is still reported, so the UI can show it.
        assert!(full
            .files
            .iter()
            .any(|f| f.path == "a.txt" && !f.is_issue()));
        assert_eq!(full.bytes_to_fetch, 3);
        assert_eq!(full.extra_files, vec!["mine.ini".to_string()]);
    }

    #[tokio::test]
    async fn quick_scan_checks_same_size_changes_across_major_versions() {
        let dir = sample_dir();
        let base = dir.path().join("Data/Base");
        std::fs::create_dir_all(&base).unwrap();
        let mut wz = [0u8; 18];
        wz[..4].copy_from_slice(b"PKG1");
        wz[12..16].copy_from_slice(&16u32.to_le_bytes());
        wz[16..].copy_from_slice(&version_marker(283).to_le_bytes());
        std::fs::write(base.join("Base.wz"), wz).unwrap();
        let mut target = manifest();
        target.version = "V284.1".into();
        let report = scan(
            dir.path().into(),
            Arc::new(target),
            ScanMode::Quick,
            Arc::default(),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(report.issue_count, 1);
        assert_eq!(report.files[1].kind, Some(IssueKind::HashMismatch));
    }

    #[tokio::test]
    async fn an_empty_folder_reports_every_file_missing() {
        let dir = TempDir::new("mlempty");
        let m = Arc::new(manifest());
        let report = scan(
            dir.path().to_path_buf(),
            m,
            ScanMode::Quick,
            Arc::new(Control::default()),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(report.ok_files, 0);
        assert_eq!(report.issue_count, 2);
        assert!(report
            .files
            .iter()
            .all(|f| f.kind == Some(IssueKind::Missing) && f.local_size.is_none()));
        assert_eq!(report.bytes_to_fetch, 8);
    }

    #[tokio::test]
    async fn a_truncated_file_is_caught_without_hashing() {
        let dir = sample_dir();
        std::fs::write(dir.path().join("a.txt"), b"hi").unwrap();
        let report = scan(
            dir.path().to_path_buf(),
            Arc::new(manifest()),
            ScanMode::Quick,
            Arc::new(Control::default()),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(report.issue_count, 1);
        let bad = report.files.iter().find(|f| f.is_issue()).unwrap();
        assert_eq!(bad.kind, Some(IssueKind::SizeMismatch));
        assert_eq!(bad.local_size, Some(2));
    }

    #[tokio::test]
    async fn cancelling_stops_the_scan_and_says_so() {
        let dir = sample_dir();
        let cancel: Cancel = Arc::new(Control::default());
        cancel.cancel();
        let report = scan(
            dir.path().to_path_buf(),
            Arc::new(manifest()),
            ScanMode::Full,
            cancel,
            |_| {},
        )
        .await
        .unwrap();
        assert!(report.cancelled);
    }

    #[tokio::test]
    async fn progress_reaches_the_last_file() {
        let dir = sample_dir();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = seen.clone();
        scan(
            dir.path().to_path_buf(),
            Arc::new(manifest()),
            ScanMode::Quick,
            Arc::new(Control::default()),
            move |p| sink.lock().unwrap().push(p),
        )
        .await
        .unwrap();
        let seen = seen.lock().unwrap();
        let last = seen.last().unwrap();
        assert_eq!(last.done, 2);
        assert_eq!(last.total, 2);
        assert_eq!(last.bytes_done, last.bytes_total);
    }

    #[test]
    fn pausing_holds_a_run_and_cancelling_releases_it() {
        let control = Control::default();
        assert!(!control.is_paused());
        // Not paused: the check returns at once and says carry on.
        assert!(control.hold_blocking());

        control.set_paused(true);
        assert!(control.is_paused());

        // Cancelling a paused run must wake it, or it would hold forever.
        control.cancel();
        assert!(!control.is_paused());
        assert!(!control.hold_blocking());
        assert!(control.is_cancelled());
    }

    #[test]
    fn the_minor_version_comes_from_the_download_page_names() {
        let names = [
            "遊戲橘子遊戲管理器(推薦)",
            "【官方載點】V282.2 手動更新",
            "【官方載點】V281~V282",
            "【官方載點】V280~V282",
        ];
        assert_eq!(minor_version(&names, "V282").as_deref(), Some("V282.2"));
        // A minor belonging to another major is not this client's.
        assert_eq!(minor_version(&names, "V281"), None);
        // The highest minor wins.
        let later = ["V282.2 手動更新", "V282.10 手動更新"];
        assert_eq!(minor_version(&later, "V282").as_deref(), Some("V282.10"));
        // Nothing to find, and an unparsable version, both come back empty.
        assert_eq!(minor_version(&["完整程式"], "V282"), None);
        assert_eq!(minor_version(&names, "L.250508.1_2"), None);
        // Since V282.4 the manifest names the minor itself, and it counts even
        // when the download page lags behind or cannot be reached.
        assert_eq!(minor_version(&names, "V282.4").as_deref(), Some("V282.4"));
        assert_eq!(minor_version(&[], "V282.4").as_deref(), Some("V282.4"));
        assert_eq!(minor_version(&later, "V282.4").as_deref(), Some("V282.10"));
    }

    #[test]
    fn the_version_marker_matches_the_one_a_real_client_carries() {
        // A live V282 install stores 127 in Data/Base/Base.wz.
        assert_eq!(version_marker(282), 127);
        // It is only a checksum, so distant versions collide — which is why
        // the UI reports candidates instead of naming one.
        let sharing: Vec<u32> = (1..=500).filter(|v| version_marker(*v) == 127).collect();
        assert!(sharing.contains(&282));
        assert!(sharing.len() > 1);
        assert_ne!(version_marker(281), version_marker(282));
    }

    #[test]
    fn the_local_version_is_read_from_base_wz() {
        let dir = TempDir::new("mlwz");
        assert!(local_version(dir.path(), "V282").is_none());

        // PKG1 header: data_start at offset 12, marker at data_start.
        let base = dir.path().join("Data").join("Base");
        std::fs::create_dir_all(&base).unwrap();
        let mut wz = vec![0u8; 64];
        wz[0..4].copy_from_slice(b"PKG1");
        wz[12..16].copy_from_slice(&60u32.to_le_bytes());
        wz[60..62].copy_from_slice(&127u16.to_le_bytes());
        std::fs::write(base.join("Base.wz"), &wz).unwrap();

        let got = local_version(dir.path(), "V282").unwrap();
        assert_eq!(got.marker, 127);
        assert!(got.matches_official);
        assert!(got.candidates.contains(&282));

        // The same install against a different published version does not match.
        assert!(!local_version(dir.path(), "V281").unwrap().matches_official);
    }

    #[test]
    fn a_file_that_is_not_a_wz_container_is_refused() {
        let dir = TempDir::new("mlwzbad");
        let base = dir.path().join("Data").join("Base");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("Base.wz"), b"not a wz file at all").unwrap();
        assert!(local_version(dir.path(), "V282").is_none());
    }

    #[test]
    fn the_patch_cdn_folder_comes_from_the_manifest_version() {
        assert_eq!(version_number("V282"), Some(282));
        assert_eq!(version_number(" v7 "), Some(7));
        assert_eq!(version_number("V282.4"), Some(282));
        assert_eq!(version_number("V282.x"), None);
        assert_eq!(version_number("L.250508.1_2"), None);
        assert_eq!(
            exe_patch_url("V282").unwrap(),
            "http://tw.cdnpatch.maplestory.beanfun.com/maplestory/patch/patchdir/00282/ExePatch.dat"
        );
        assert_eq!(exe_patch_url("V282.4"), exe_patch_url("V282"));
        assert!(exe_patch_url("nonsense").is_none());
    }

    /// The manifest ships the base executable; the minor builds only land in
    /// ExePatch. An install carrying that build is current, not damaged.
    #[tokio::test]
    async fn an_executable_matching_the_self_patched_build_is_not_an_issue() {
        let dir = sample_dir();
        // `a.txt` stands in for the executable: right file, unexpected size.
        std::fs::write(dir.path().join("a.txt"), b"patched build").unwrap();
        let mut m = manifest();
        m.exe_name = "a.txt".to_string();

        // Without the ExePatch size it reads as damage.
        let plain = scan(
            dir.path().to_path_buf(),
            Arc::new(m.clone()),
            ScanMode::Full,
            Arc::new(Control::default()),
            |_| {},
        )
        .await
        .unwrap();
        assert!(plain
            .files
            .iter()
            .any(|f| f.path == "a.txt" && f.is_issue()));

        // With it, the same folder is clean.
        use_exe_patch(
            &mut m,
            "http://127.0.0.1:9/ExePatch.dat".to_string(),
            b"patched build".len() as u64,
        );
        let aware = scan(
            dir.path().to_path_buf(),
            Arc::new(m),
            ScanMode::Full,
            Arc::new(Control::default()),
            |_| {},
        )
        .await
        .unwrap();
        assert!(aware
            .files
            .iter()
            .any(|f| f.path == "a.txt" && !f.is_issue()));
    }

    #[tokio::test]
    async fn a_cancelled_download_does_not_claim_the_files_it_never_fetched() {
        let dir = TempDir::new("mlcancel");
        let cancel: Cancel = Arc::new(Control::default());
        cancel.cancel();

        let report = download(
            dir.path().to_path_buf(),
            Arc::new(manifest()),
            vec!["a.txt".to_string(), "sub/b.bin".to_string()],
            0,
            cancel,
            Arc::new(DownloadProgress::default()),
            |_| {},
        )
        .await
        .unwrap();

        assert!(report.cancelled);
        assert_eq!(report.requested, 2);
        // Nothing was fetched, so nothing may be reported as written.
        assert_eq!(report.written, 0);
        assert!(report.failures.is_empty());
    }

    /// Answer each connection from a script, and count the connections seen.
    ///
    /// `None` hangs up without replying. A real socket rather than a mocked
    /// client, because what is under test is precisely what happens to a
    /// connection that dies part-way.
    fn serve_script(script: Vec<Option<&'static str>>) -> (String, Arc<AtomicUsize>) {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let seen = hits.clone();
        std::thread::spawn(move || {
            for step in script {
                let Ok((mut sock, _)) = listener.accept() else {
                    return;
                };
                seen.fetch_add(1, Ordering::Relaxed);
                let _ = sock.read(&mut [0u8; 2048]);
                if let Some(response) = step {
                    let _ = sock.write_all(response.as_bytes());
                }
                // Dropped here either way: a partial body followed by a closed
                // connection is the failure this is here to reproduce.
            }
        });
        (format!("http://{addr}/"), hits)
    }

    /// One file of the fixture manifest, served by `base`.
    fn manifest_served_by(base: String) -> ClientManifest {
        let mut m = manifest();
        m.base_url = base;
        m.folder_name = "f".to_string();
        m.files.retain(|f| f.path == "a.txt");
        m
    }

    #[tokio::test]
    async fn low_disk_waits_then_resumes_and_restores_the_configured_limit() {
        let dir = tempfile::tempdir().unwrap();
        let (base, hits) = serve_script(vec![
            Some(
                "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello"
            );
            12
        ]);
        let mut m = manifest_served_by(base);
        let mut file = m.files.pop().unwrap();
        let mut paths = Vec::new();
        for i in 0..12 {
            file.path = format!("{i}.txt");
            std::fs::write(dir.path().join(&file.path), b"older").unwrap();
            paths.push(file.path.clone());
            m.files.push(file.clone());
        }
        let progress = Arc::new(DownloadProgress::default());
        let observe = progress.clone();
        let job = download(
            dir.path().into(),
            Arc::new(m),
            paths,
            8,
            Cancel::default(),
            progress.clone(),
            move |event| {
                if matches!(event.state, FileState::Done) && observe.snapshot().done == 0 {
                    assert_eq!(observe.snapshot().active.len(), 2);
                    assert!(observe.snapshot().space_limited);
                    space::TEST_FREE.with(|bytes| bytes.set(space::RESERVE + 40));
                }
                if matches!(event.state, FileState::Done) && observe.snapshot().done == 1 {
                    assert_eq!(observe.snapshot().active.len(), 7);
                    assert!(!observe.snapshot().space_limited);
                }
            },
        );
        let run = space::TEST_FREE.scope(std::cell::Cell::new(space::RESERVE), async {
            let (result, ()) = tokio::join!(job, async {
                while progress.snapshot().space_shortfall == 0 {
                    tokio::task::yield_now().await;
                }
                assert_eq!(progress.snapshot().space_shortfall, 5);
                assert_eq!(hits.load(Ordering::Relaxed), 0);
                space::TEST_FREE.with(|bytes| bytes.set(space::RESERVE + 15));
            });
            assert_eq!(result.unwrap().written, 12);
            assert_eq!(progress.snapshot().space_shortfall, 0);
        });
        tokio::time::timeout(std::time::Duration::from_secs(10), run)
            .await
            .unwrap();
    }

    /// The failure that cost a 1,116-file repair its last file: one connection
    /// died mid-transfer, and the run had no answer but to report it.
    #[tokio::test]
    async fn a_transfer_that_dies_part_way_is_fetched_again() {
        let (base, hits) = serve_script(vec![
            // Promises five bytes, sends three, hangs up.
            Some("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhel"),
            Some("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello"),
        ]);
        let dir = TempDir::new("mlretry");
        let progress = Arc::new(DownloadProgress::default());
        let report = download(
            dir.path().to_path_buf(),
            Arc::new(manifest_served_by(base)),
            vec!["a.txt".to_string()],
            0,
            Arc::new(Control::default()),
            progress.clone(),
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(report.written, 1, "{:?}", report.failures);
        assert!(report.failures.is_empty());
        assert_eq!(hits.load(Ordering::Relaxed), 2);
        assert_eq!(std::fs::read(dir.path().join("a.txt")).unwrap(), b"hello");
        // The three bytes of the abandoned attempt are not progress as well as
        // the five of the one that worked.
        assert_eq!(progress.bytes_done.load(Ordering::Relaxed), 5);
    }

    /// The other half of the bargain: a file that is not there is reported at
    /// once, not after three rounds of waiting.
    #[tokio::test]
    async fn a_file_the_server_does_not_have_is_asked_for_once() {
        let (base, hits) = serve_script(vec![
            Some(
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"
            );
            DOWNLOAD_ATTEMPTS
        ]);
        let dir = TempDir::new("ml404");
        let report = download(
            dir.path().to_path_buf(),
            Arc::new(manifest_served_by(base)),
            vec!["a.txt".to_string()],
            0,
            Arc::new(Control::default()),
            Arc::new(DownloadProgress::default()),
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(report.written, 0);
        assert_eq!(report.failures.len(), 1);
        assert!(report.failures[0].error.contains("404"));
        assert_eq!(hits.load(Ordering::Relaxed), 1);
    }

    /// The executable comes from the patch CDN, over plain HTTP and with no
    /// hash, so a copy the publisher did not sign never replaces the player's.
    #[tokio::test]
    async fn an_unsigned_exe_patch_is_refused_and_the_old_one_kept() {
        let (patch, hits) = serve_script(vec![Some(
            "HTTP/1.1 200 OK
Content-Length: 7

MZfake!",
        )]);
        let dir = sample_dir();
        let mut m = manifest();
        // The manifest's own CDN is nowhere: the file must come from `patch`.
        m.base_url = "http://127.0.0.1:9/".to_string();
        m.exe_name = "a.txt".to_string();
        use_exe_patch(&mut m, format!("{patch}ExePatch.dat"), 7);
        assert_eq!(m.total_bytes, 7 + 3);

        let report = download(
            dir.path().to_path_buf(),
            Arc::new(m),
            vec!["a.txt".to_string()],
            0,
            Arc::new(Control::default()),
            Arc::new(DownloadProgress::default()),
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(report.written, 0);
        assert!(
            report.failures[0].error.contains("ExePatch refused"),
            "{}",
            report.failures[0].error
        );
        // Refused for what it is, not for the route, so it is not asked again.
        assert_eq!(hits.load(Ordering::Relaxed), 1);
        assert_eq!(std::fs::read(dir.path().join("a.txt")).unwrap(), b"hello");
    }

    #[tokio::test]
    async fn downloading_a_file_the_manifest_does_not_list_is_refused() {
        let dir = TempDir::new("mldl");
        let err = download(
            dir.path().to_path_buf(),
            Arc::new(manifest()),
            vec!["not-in-manifest.dll".to_string()],
            0,
            Arc::new(Control::default()),
            Arc::new(DownloadProgress::default()),
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(err.contains("does not list"));
    }

    const SAMPLE_URL: &str = "http://maplestory-download.beanfun.com/maplestory/productInfo.json";

    const SAMPLE_INFO: &str = r#"{
        "productName": "新楓之谷",
        "version": "V282",
        "publishDate": "2026/09/04",
        "baseUrl": "https://maplestory-download.beanfun.com/maplestory/download/",
        "executionPath": "P2PdPoyK5obH/MapleStory.exe",
        "files": [{"path": "a.wz", "sizeInBytes": 4, "sha256": "ab"}]
    }"#;

    #[test]
    fn a_cached_manifest_round_trips_and_keeps_when_it_was_taken() {
        let dir = TempDir::new("manifest_cache");
        assert!(read_cache(dir.path()).is_none());

        write_cache(dir.path(), SAMPLE_URL, SAMPLE_INFO);
        let cached = read_cache(dir.path()).expect("a copy should have been written");
        assert_eq!(cached.body, SAMPLE_INFO);
        assert_eq!(cached.url, SAMPLE_URL);
        assert!(
            cached.fetched_at.starts_with("20"),
            "not a timestamp: {}",
            cached.fetched_at
        );

        // The cached body is the same text a fresh fetch would have parsed.
        let manifest = parse_manifest(&cached.body).unwrap();
        assert_eq!(manifest.version, "V282");
        assert_eq!(manifest.files.len(), 1);
    }

    #[test]
    fn an_unreadable_cache_reads_as_absent_rather_than_failing() {
        let dir = TempDir::new("manifest_cache_bad");
        std::fs::write(cache_path(dir.path()), b"{ not json").unwrap();
        assert!(read_cache(dir.path()).is_none());
        // And the next good fetch repairs it.
        write_cache(dir.path(), SAMPLE_URL, SAMPLE_INFO);
        assert!(read_cache(dir.path()).is_some());
    }
}

/// Live checks against beanfun. Ignored by default (network + real files);
/// run with `cargo test live_client -- --ignored --nocapture`.
#[cfg(test)]
mod live_tests {
    use super::tests::TempDir;
    use super::*;

    /// The real Recycle Bin call, on a file made for it. Ignored because it
    /// leaves `maplelink_recycle_probe.txt` in the Recycle Bin of whoever runs it.
    #[cfg(target_os = "windows")]
    #[test]
    #[ignore]
    fn live_recycle_moves_a_file_out_of_the_folder() {
        let dir = TempDir::new("recycle_probe");
        let file = dir.path().join("maplelink_recycle_probe.txt");
        std::fs::write(&file, b"safe to delete").unwrap();
        recycle(&file).unwrap();
        assert!(!file.exists());
    }

    #[tokio::test]
    #[ignore]
    async fn live_client_network_status_reaches_the_cdn() {
        let cache = TempDir::new("live_network_cache");
        let manifest = fetch_manifest(cache.path(), |_| {}).await.unwrap();
        let status = network_status(&manifest).await;
        eprintln!("network: {status:?}");
        assert!(status.error.is_none(), "{:?}", status.error);
        assert!(status.latency_ms.is_some());
    }

    #[tokio::test]
    #[ignore]
    async fn live_client_fetches_and_verifies_two_small_files() {
        let cache = TempDir::new("live_manifest_cache");
        let manifest = Arc::new(fetch_manifest(cache.path(), |_| {}).await.unwrap());
        eprintln!(
            "manifest: {} {} — {} files, {} bytes",
            manifest.product_name, manifest.version, manifest.file_count, manifest.total_bytes
        );
        eprintln!(
            "full version {:?}, ExePatch {:?} bytes published {:?}",
            manifest.full_version, manifest.exe_patch_size, manifest.exe_patch_date
        );

        // Two of the smallest files, so the test is quick but real.
        let mut small: Vec<&ManifestFile> = manifest.files.iter().collect();
        small.sort_by_key(|f| f.size);
        let picked: Vec<String> = small.iter().take(2).map(|f| f.path.clone()).collect();
        eprintln!("picked: {picked:?}");

        let dir = TempDir::new("mllive");
        let cancel: Cancel = Arc::new(Control::default());
        let progress = Arc::new(DownloadProgress::default());

        // An empty folder scans as entirely missing — the full-install path.
        let before = scan(
            dir.path().to_path_buf(),
            manifest.clone(),
            ScanMode::Quick,
            cancel.clone(),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(before.issue_count, manifest.file_count);

        let report = download(
            dir.path().to_path_buf(),
            manifest.clone(),
            picked.clone(),
            0,
            cancel.clone(),
            progress.clone(),
            |_| {},
        )
        .await
        .unwrap();
        eprintln!("download: {report:?}");
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert_eq!(report.written, 2);

        // Every fetched file now passes a full hash check, and no stray part
        // files are left behind.
        for path in &picked {
            let f = manifest.files.iter().find(|f| &f.path == path).unwrap();
            let target = safe_join(dir.path(), path).unwrap();
            assert_eq!(std::fs::metadata(&target).unwrap().len(), f.size);
            assert!(hash_file(&target).unwrap().eq_ignore_ascii_case(&f.sha256));
        }
        let after = scan(
            dir.path().to_path_buf(),
            manifest.clone(),
            ScanMode::Full,
            cancel,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(after.ok_files, 2);
        assert!(after.extra_files.is_empty(), "{:?}", after.extra_files);
    }

    /// The whole update path against beanfun: the current executable comes
    /// from ExePatch, lands, and carries the publisher's signature.
    #[tokio::test]
    #[ignore]
    async fn live_client_fetches_the_current_executable_from_exe_patch() {
        let cache = TempDir::new("live_exe_patch_cache");
        let manifest = Arc::new(fetch_manifest(cache.path(), |_| {}).await.unwrap());
        let url = manifest
            .exe_patch_url
            .clone()
            .expect("patch CDN should answer");
        let exe = manifest.exe_name.clone();
        eprintln!(
            "{} from {url}, {:?} bytes",
            manifest.version, manifest.exe_patch_size
        );

        let dir = TempDir::new("mlexepatch");
        let report = download(
            dir.path().to_path_buf(),
            manifest.clone(),
            vec![exe.clone()],
            0,
            Arc::new(Control::default()),
            Arc::new(DownloadProgress::default()),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(report.written, 1, "{:?}", report.failures);
        signed_by_publisher(&dir.path().join(&exe)).unwrap();

        let after = scan(
            dir.path().to_path_buf(),
            manifest,
            ScanMode::Full,
            Arc::new(Control::default()),
            |_| {},
        )
        .await
        .unwrap();
        assert!(after.files.iter().any(|f| f.path == exe && !f.is_issue()));
    }

    #[tokio::test]
    #[ignore]
    async fn live_client_leaves_a_good_file_alone_when_a_download_fails() {
        let cache = TempDir::new("live_manifest_cache2");
        let mut manifest = fetch_manifest(cache.path(), |_| {}).await.unwrap();
        let mut small: Vec<ManifestFile> = manifest.files.clone();
        small.sort_by_key(|f| f.size);
        let victim = small[0].clone();

        // Point the manifest at a path that does not exist on the CDN, so the
        // fetch fails after the local file is already in place.
        manifest.folder_name = "definitely-not-a-real-folder".to_string();
        let manifest = Arc::new(manifest);

        let dir = TempDir::new("mllive_fail");
        let target = safe_join(dir.path(), &victim.path).unwrap();
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, b"existing content the player owns").unwrap();

        let report = download(
            dir.path().to_path_buf(),
            manifest,
            vec![victim.path.clone()],
            0,
            Arc::new(Control::default()),
            Arc::new(DownloadProgress::default()),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(report.written, 0);
        assert_eq!(report.failures.len(), 1);
        eprintln!("expected failure: {:?}", report.failures[0]);

        // Untouched, and nothing half-written left next to it.
        assert_eq!(
            std::fs::read(&target).unwrap(),
            b"existing content the player owns"
        );
        let leftovers: Vec<_> = std::fs::read_dir(target.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(PART_SUFFIX))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }
}

mod delta;
pub mod preload;
mod space;
