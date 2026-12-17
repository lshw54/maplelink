// Only the next major version can be staged. All filenames and URLs are
// derived from version numbers, never from the WebView or a QA file path.
use super::*;
use reqwest::header::{CONTENT_RANGE, ETAG, IF_RANGE, RANGE};
use std::io::{self, Read};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub target: u32,
    pub size: u64,
    pub saved: u64,
    validator: Option<String>,
}

fn root() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("com.maplelink.app").join("patches"))
}

pub(super) fn location(target: u32) -> Option<(String, String)> {
    let old = target.checked_sub(1)?;
    let label = format!("{old:05}to{target:05}.patch");
    let url = exe_patch_url(&target.to_string())?.replace("ExePatch.dat", &label);
    Some((label, url))
}

fn valid(path: &Path, size: u64) -> bool {
    if size < 18 {
        return false;
    }
    let mut header = [0; 8];
    std::fs::File::open(path).is_ok_and(|mut file| {
        file.metadata().is_ok_and(|m| m.len() == size)
            && file.read_exact(&mut header).is_ok()
            && &header == b"WzPatch\x1a"
    })
}

pub(super) fn cached(m: &ClientManifest) -> Option<(PathBuf, u64)> {
    if m.cached_at.is_some() {
        return None;
    }
    let path = root()?.join(location(version_number(&m.version)?)?.0);
    let n = path.metadata().ok()?.len();
    valid(&path, n).then_some((path, n))
}

fn client() -> Result<reqwest::Client, String> {
    crate::services::system_proxy::SystemProxy::read()
        .apply(reqwest::Client::builder())
        .connect_timeout(std::time::Duration::from_secs(12))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())
}

fn next(current: &str, qa: &str) -> Option<u32> {
    let target = version_number(qa)?;
    (version_number(current)?.checked_add(1)? == target).then_some(target)
}

fn validator(response: &reqwest::Response) -> Option<String> {
    let headers = response.headers();
    headers
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.starts_with('"'))
        .or_else(|| headers.get(reqwest::header::LAST_MODIFIED)?.to_str().ok())
        .map(String::from)
}

pub(super) async fn discover(m: &ClientManifest) -> Option<Offer> {
    if m.cached_at.is_some() {
        return None;
    }
    tokio::time::timeout(std::time::Duration::from_secs(6), async {
        let target = next(
            &m.version,
            &crate::services::game_download::qa_version().await?,
        )?;
        probe(target).await
    })
    .await
    .ok()
    .flatten()
}

async fn probe(target: u32) -> Option<Offer> {
    let (label, url) = location(target)?;
    let resp = client()
        .ok()?
        .head(url)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let size = resp
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .parse::<u64>()
        .ok()?;
    if !(18..=128 << 30).contains(&size) {
        return None;
    }
    let path = root()?.join(label);
    let mut offer = Offer {
        target,
        size,
        saved: 0,
        validator: validator(&resp),
    };
    offer.saved = if complete(&path, &offer) {
        size
    } else {
        partial(&path, &offer)
    };
    Some(offer)
}

fn complete(path: &Path, offer: &Offer) -> bool {
    valid(path, offer.size)
        && (offer.validator.is_none()
            || std::fs::read_to_string(path.with_extension("tag")).ok() == offer.validator)
}

fn partial(path: &Path, offer: &Offer) -> u64 {
    if offer.validator.is_none()
        || std::fs::read_to_string(path.with_extension("tag")).ok() != offer.validator
    {
        return 0;
    }
    path.with_extension("part")
        .metadata()
        .ok()
        .map(|m| m.len())
        .filter(|n| *n < offer.size)
        .unwrap_or(0)
}

async fn stage(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    offer: &Offer,
    cancel: &Cancel,
    done: &AtomicU64,
    repair_space: u64,
) -> io::Result<()> {
    let size = offer.size;

    if complete(path, offer) {
        done.store(size, Ordering::Relaxed);
        return Ok(());
    }
    let part = path.with_extension("part");
    let mut got = partial(path, offer);
    let cache = path.parent().unwrap();
    let fits = |remaining: u64| space::available(cache) >= remaining.saturating_add(repair_space);
    if !fits(size - got) {
        return Err(io::Error::other(space::LOW));
    }
    let mut request = client.get(url);
    if got > 0 {
        request = request
            .header(RANGE, format!("bytes={got}-"))
            .header(IF_RANGE, offer.validator.as_deref().unwrap());
    }
    let mut resp = request
        .send()
        .await
        .map_err(io::Error::other)?
        .error_for_status()
        .map_err(io::Error::other)?;
    if resp.status() == reqwest::StatusCode::OK {
        got = 0
    } else if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT
        || resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            != Some(format!("bytes {got}-{}/{size}", size - 1).as_str())
    {
        return Err(io::Error::other("Invalid patch range"));
    }
    if resp.content_length() != Some(size - got)
        || (offer.validator.is_some() && validator(&resp) != offer.validator)
    {
        return Err(io::Error::other("Patch changed. Refresh the manifest."));
    }
    if !fits(size - got) {
        return Err(io::Error::other(space::LOW));
    }
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(got > 0)
        .truncate(got == 0)
        .open(&part)
        .await?;
    // The old complete file cannot inherit the validator of a replacement.
    if path.exists() {
        tokio::fs::remove_file(path).await?;
    }
    tokio::fs::write(
        path.with_extension("tag"),
        offer.validator.as_deref().unwrap_or_default(),
    )
    .await?;
    done.store(got, Ordering::Relaxed);
    let mut recheck = got.saturating_add(space::RECHECK);
    while let Some(chunk) = resp.chunk().await.map_err(io::Error::other)? {
        if !cancel.hold_async().await {
            file.flush().await?;
            return Ok(());
        }
        if got.saturating_add(chunk.len() as u64) > recheck {
            if !fits(size - got) {
                file.flush().await?;
                return Err(io::Error::other(space::LOW));
            }
            recheck = got.saturating_add(space::RECHECK);
        }
        got += chunk.len() as u64;
        if got > size {
            return Err(io::ErrorKind::InvalidData.into());
        }
        file.write_all(&chunk).await?;
        done.store(got, Ordering::Relaxed);
    }
    file.flush().await?;
    drop(file);
    if got != size || !valid(&part, size) {
        return Err(io::Error::other("Incomplete or invalid WzPatch"));
    }
    tokio::fs::rename(part, path).await?;
    Ok(())
}

// A release can land halfway through a pre-download. Resume the same
// validated partial file before falling back to the normal repair transfer.
pub(super) async fn resume_released(
    m: &ClientManifest,
    budget: u64,
    game_dir: &Path,
    peak: u64,
    cancel: &Cancel,
    p: &DownloadProgress,
) -> Option<(PathBuf, u64)> {
    if m.cached_at.is_some() {
        return None;
    }
    let target = version_number(&m.version)?;
    let (label, url) = location(target)?;
    let path = root()?.join(&label);
    let saved = path.with_extension("part").metadata().ok()?.len();
    if saved == 0 {
        return None;
    }
    let offer = tokio::time::timeout(std::time::Duration::from_secs(6), probe(target))
        .await
        .ok()??;
    if offer.saved == 0 || offer.size - offer.saved >= budget {
        return None;
    }
    let client = client().ok()?;
    let done = p.begin(&label, offer.size);
    // A resumed patch persists after repair. On the same drive it must
    // leave enough room for the replacement plan, even if Range is ignored.
    let game = game_dir.canonicalize().ok()?;
    let cache = path.parent()?.canonicalize().ok()?;
    let repair_space = if game.components().next() == cache.components().next() {
        peak
    } else {
        0
    };
    let result = stage(&client, &url, &path, &offer, cancel, &done, repair_space).await;
    p.finish(&label);
    result.ok()?;
    cached(m)
}

pub async fn download(
    m: &ClientManifest,
    cancel: Cancel,
    p: Arc<DownloadProgress>,
) -> Result<DownloadReport, String> {
    let offer = m.preload.as_ref().ok_or("No pre-download available")?;
    if m.cached_at.is_some()
        || version_number(&m.version).and_then(|n| n.checked_add(1)) != Some(offer.target)
    {
        return Err("Invalid pre-download version".into());
    }
    let root = root().ok_or("No local cache directory")?;
    tokio::fs::create_dir_all(&root)
        .await
        .map_err(|e| e.to_string())?;
    let (label, url) = location(offer.target).ok_or("Invalid patch version")?;
    p.files_total.store(1, Ordering::Relaxed);
    p.bytes_total.store(offer.size, Ordering::Relaxed);
    stage(
        &client()?,
        &url,
        &root.join(label),
        offer,
        &cancel,
        &p.bytes_done,
        0,
    )
    .await
    .map_err(|e| e.to_string())?;
    let cancelled = cancel.is_cancelled();
    p.files_done.store((!cancelled) as u64, Ordering::Relaxed);
    Ok(DownloadReport {
        requested: 1,
        written: usize::from(!cancelled),
        cancelled,
        failures: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[test]
    fn only_adjacent_major_updates_are_offered() {
        assert_eq!(next("V284.3", "V285.1"), Some(285));
        assert_eq!(next("V284", "V284.9"), None);
        assert_eq!(next("V284", "V283"), None);
        assert_eq!(next("V284", "V286"), None);
        assert_eq!(location(285).unwrap().0, "00284to00285.patch");
    }

    async fn simulate(
        status: &'static str,
        body: &'static [u8],
        tag: &'static str,
    ) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/patch", listener.local_addr().unwrap());
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            while !data.ends_with(b"\r\n\r\n") {
                data.push(socket.read_u8().await.unwrap());
            }
            let header=format!("HTTP/1.1 {status}\r\nETag: {tag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len());
            socket.write_all(header.as_bytes()).await.unwrap();
            socket.write_all(body).await.unwrap();
            String::from_utf8(data).unwrap().to_lowercase()
        });
        (url, handle)
    }

    const DATA: &[u8] = b"WzPatch\x1a0123456789";
    async fn exercise(status: &'static str, body: &'static [u8], tag: &'static str, success: bool) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("00284to00285.patch");
        let offer = Offer {
            target: 285,
            size: 18,
            saved: 8,
            validator: Some("\"a\"".into()),
        };
        std::fs::write(path.with_extension("part"), &DATA[..8]).unwrap();
        std::fs::write(path.with_extension("tag"), "\"a\"").unwrap();
        let (url, server) = simulate(status, body, tag).await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let progress = DownloadProgress::default();
        let result = stage(
            &client,
            &url,
            &path,
            &offer,
            &Cancel::default(),
            &progress.bytes_done,
            0,
        )
        .await;
        let request = server.await.unwrap();
        assert!(request.contains("range: bytes=8-"));
        assert!(request.contains("if-range: \"a\""));
        assert_eq!(result.is_ok(), success, "{result:?}");
        assert_eq!(complete(&path, &offer), success);
        if success {
            assert_eq!(std::fs::read(path).unwrap(), DATA);
            assert_eq!(progress.snapshot().bytes_done, 18);
        } else {
            assert_eq!(partial(&path, &offer), 8)
        }
    }

    #[tokio::test]
    async fn pre_download_reserves_room_before_contacting_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.patch");
        let offer = Offer {
            target: 285,
            size: 20 << 30,
            saved: 0,
            validator: None,
        };
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let cancel = Cancel::default();
        let done = AtomicU64::new(0);
        let stage = stage(&client, "invalid", &path, &offer, &cancel, &done, 0);
        let result = space::TEST_FREE
            .scope(std::cell::Cell::new((21 << 30) - 1), stage)
            .await;
        assert_eq!(result.unwrap_err().to_string(), space::LOW);
        assert!(!path.with_extension("part").exists());
    }

    #[tokio::test]
    async fn resumes_at_saved_offset() {
        exercise(
            "206 Partial Content\r\nContent-Range: bytes 8-17/18",
            &DATA[8..],
            "\"a\"",
            true,
        )
        .await;
    }
    #[tokio::test]
    async fn ignored_range_restarts_without_appending() {
        exercise("200 OK", DATA, "\"a\"", true).await;
    }
    #[tokio::test]
    async fn refuses_changed_or_misaligned_patch() {
        exercise(
            "206 Partial Content\r\nContent-Range: bytes 8-17/18",
            &DATA[8..],
            "\"b\"",
            false,
        )
        .await;
        exercise(
            "206 Partial Content\r\nContent-Range: bytes 7-16/18",
            &DATA[8..],
            "\"a\"",
            false,
        )
        .await;
    }
}
