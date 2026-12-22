// TMS WzPatch v2 layout documented by HikariCalyx/cmsdl (src/tms_patch.rs).
// Only manifest-selected WZ files may be replaced. Never execute patch actions
// against paths supplied by the patch, including its delete records.
use super::*;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use tempfile::NamedTempFile;

fn word(r: &mut impl Read) -> io::Result<u32> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}
fn name(r: &mut impl Read) -> io::Result<String> {
    let n = word(r)? as usize;
    if !(1..=260).contains(&n) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut b = vec![0; n];
    r.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b)
        .replace('\\', "/")
        .to_ascii_lowercase())
}

// On a tight disk, read the same patch twice. The first pass never opens
// an output. It records the last record that reads each original WZ, plus
// the exact count and byte total of wanted files covered by this patch.
#[derive(Default)]
struct IndexPlan {
    last: HashMap<String, usize>,
    files: usize,
    bytes: u64,
}

enum Pass<'a> {
    Index(&'a mut IndexPlan),
    Apply(Option<&'a HashMap<String, usize>>),
}

struct CountingReader<'a, R> {
    inner: &'a mut R,
    tracker: Option<&'a PatchApplyTracker>,
}

impl<R: Read> Read for CountingReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let k = self.inner.read(buf)?;
        if k > 0 {
            if let Some(t) = self.tracker {
                t.add_bytes(k as u64);
            }
        }
        Ok(k)
    }
}

// A rebuild can stream gigabytes into one output. Recheck the actual
// volume periodically, including inside a single large literal or copy.
struct Output<'a> {
    file: BufWriter<NamedTempFile>,
    remaining: u64,
    until_check: u64,
    tracker: Option<&'a PatchApplyTracker>,
}

impl Output<'_> {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.until_check < bytes.len() as u64 {
            if space::available(self.file.get_ref().path().parent().unwrap()) < self.remaining {
                return Err(io::Error::other(space::LOW));
            }
            self.until_check = space::RECHECK;
        }
        self.file.write_all(bytes)?;
        let n = bytes.len() as u64;
        self.until_check -= n;
        self.remaining -= n;
        if let Some(t) = self.tracker {
            t.add_bytes(n);
        }
        Ok(())
    }
}

fn transfer(
    mut input: impl Read,
    mut n: u64,
    mut out: Option<&mut Output<'_>>,
    cancel: &Control,
    buf: &mut [u8],
) -> io::Result<()> {
    while n > 0 {
        if !cancel.hold_blocking() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let len = n.min(buf.len() as u64) as usize;
        input.read_exact(&mut buf[..len])?;
        if let Some(w) = out.as_mut() {
            w.write_all(&buf[..len])?
        }
        n -= len as u64;
    }
    Ok(())
}

fn rebuild(
    dir: &Path,
    files: &[ManifestFile],
    available: &[ManifestFile],
    mut r: impl Read,
    cancel: &Control,
    mut pass: Pass<'_>,
    tracker: Option<&PatchApplyTracker>,
) -> io::Result<HashSet<String>> {
    let root = dir.canonicalize()?;
    let wanted: HashMap<_, _> = files
        .iter()
        .filter(|f| eligible(f))
        .map(|f| (f.path.to_ascii_lowercase(), f))
        .collect();
    let originals: HashMap<_, _> = available
        .iter()
        .filter(|f| eligible(f))
        .map(|f| (f.path.to_ascii_lowercase(), f))
        .collect();
    let count = word(&mut r)?;
    if count > 500_000 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    for _ in 0..count {
        name(&mut r)?;
        word(&mut r)?;
    }
    let jobs = if matches!(pass, Pass::Apply(Some(_))) {
        space::plan(dir, files.to_vec())
    } else {
        Vec::new()
    };
    let mut staged: HashMap<usize, Vec<(&str, NamedTempFile)>> = HashMap::new();
    let mut seen_keys = HashSet::new();
    let mut done = HashSet::new();
    let mut buf = vec![0; 256 * 1024];
    for index in 0..500_000 {
        if !cancel.hold_blocking() {
            return Ok(done);
        }
        let mut path = Vec::new();
        let kind = loop {
            let mut b = [0];
            if r.read(&mut b)? == 0 && path.is_empty() {
                break 3;
            }
            if b[0] <= 2 {
                break b[0];
            }
            if path.len() >= 260 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            path.push(b[0]);
        };
        if kind == 3 {
            break;
        }
        let key = String::from_utf8_lossy(&path)
            .replace('\\', "/")
            .to_ascii_lowercase();
        if kind == 2 || (kind == 0 && Path::new(&key).extension().is_none()) {
            continue;
        }
        let create = if kind == 0 { Some(word(&mut r)?) } else { None };
        word(&mut r)?; // Nexon CRC. Require the manifest SHA-256 instead.
        let file = if seen_keys.insert(key.clone()) {
            wanted.get(&key).copied()
        } else {
            // Duplicate record for the same target path: skip applying to prevent
            // disk I/O amplification from a crafted plain-HTTP WzPatch stream.
            None
        };
        if let (Some(f), Pass::Index(plan)) = (file, &mut pass) {
            plan.files += 1;
            plan.bytes = plan.bytes.saturating_add(f.size);
        }
        if let (Some(f), Pass::Apply(_), Some(t)) = (file, &pass, tracker) {
            t.set_current(&f.path);
        }
        let mut out = file
            .filter(|f| {
                matches!(pass, Pass::Apply(_))
                    && space::fits_patch(&jobs, &done, f, space::available(&root))
            })
            .map(|f| {
                NamedTempFile::new_in(&root).map(|file| Output {
                    file: BufWriter::new(file),
                    remaining: f.size,
                    until_check: space::RECHECK,
                    tracker,
                })
            })
            .transpose()?;
        let mut size = 0u64;
        let mut sources = HashMap::new();
        loop {
            let cmd = match create {
                Some(n) => n,
                None => word(&mut r)?,
            };
            if cmd == 0 {
                break;
            }
            let op = if create.is_some() { 8 } else { cmd >> 28 };
            let len = match op {
                8 if create.is_none() => cmd & 0xfffffff,
                12 => (cmd >> 8) & 0xfffff,
                _ => cmd,
            } as u64;
            size += len;
            if file.is_some_and(|f| size > f.size) {
                out = None
            }
            match op {
                8 => transfer(&mut r, len, out.as_mut(), cancel, &mut buf)?,
                12 => {
                    if out.is_some() {
                        transfer(io::repeat(cmd as u8), len, out.as_mut(), cancel, &mut buf)?
                    }
                }
                _ => {
                    let offset = word(&mut r)?;
                    let src = name(&mut r)?;
                    if let Pass::Index(plan) = &mut pass {
                        if file.is_some() && wanted.contains_key(&src) {
                            plan.last.insert(src, index);
                        }
                        continue;
                    }
                    if out.is_none() {
                        continue;
                    }
                    let source = sources.entry(src.clone()).or_insert_with(|| {
                        let rel_path = originals
                            .get(&src)
                            .map(|f| f.path.as_str())
                            .or_else(|| src.ends_with(".wz").then_some(src.as_str()))?;
                        safe_join(&root, rel_path)
                            .ok()
                            .and_then(|p| p.canonicalize().ok())
                            .filter(|p| p.starts_with(&root))
                            .and_then(|p| std::fs::File::open(p).ok())
                    });
                    if let Some(s) = source.as_mut() {
                        s.seek(SeekFrom::Start(offset as u64))?;
                        if transfer(s, len, out.as_mut(), cancel, &mut buf).is_err() {
                            out = None
                        }
                    } else {
                        out = None
                    }
                }
            }
            if create.is_some() {
                break;
            }
        }
        drop(sources);
        if let (Some(f), Some(w)) = (file, out) {
            let temp = w.file.into_inner().map_err(|e| e.into_error())?;
            if size == f.size && hash_file(temp.path())?.eq_ignore_ascii_case(&f.sha256) {
                let release = match pass {
                    Pass::Apply(Some(last)) => index.max(*last.get(&key).unwrap_or(&index)),
                    _ => usize::MAX,
                };
                staged.entry(release).or_default().push((&f.path, temp));
            }
        }
        if let (Some(_), Pass::Apply(_), Some(t)) = (file, &pass, tracker) {
            t.inc_files();
        }
        if let Some(ready) = staged.remove(&index) {
            commit(&root, ready, &mut done, cancel);
        }
    }
    // With ample space keep the single-pass path: publish only after all
    // patch records have been read and all source handles are closed.
    if let Some(ready) = staged.remove(&usize::MAX) {
        commit(&root, ready, &mut done, cancel);
    }
    Ok(done)
}

fn commit(
    root: &Path,
    ready: Vec<(&str, NamedTempFile)>,
    done: &mut HashSet<String>,
    cancel: &Control,
) {
    for (path, temp) in ready {
        if !cancel.hold_blocking() {
            break;
        }
        if let Ok(target) = safe_join(root, path) {
            if crate::utils::fs_guard::any_reparse_point_between(root, &target) {
                continue;
            }
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
                if !crate::utils::fs_guard::any_reparse_point_between(root, &target)
                    && parent
                        .canonicalize()
                        .ok()
                        .is_some_and(|p| p.starts_with(root))
                    && temp.persist(&target).is_ok()
                {
                    done.insert(path.to_owned());
                }
            }
        }
    }
}

fn eligible(f: &ManifestFile) -> bool {
    f.sha256.len() == 64 && f.path.to_ascii_lowercase().ends_with(".wz")
}

fn route(dir: &Path, m: &ClientManifest) -> Option<(String, String)> {
    let new = version_number(&m.version)?;
    let old = new.checked_sub(1)?;
    if read_wz_marker(dir)? != version_marker(old) || version_marker(new) == version_marker(old) {
        return None;
    }
    preload::location(new)
}
pub(super) async fn preview(dir: &Path, m: &ClientManifest, report: &ScanReport) -> Option<u64> {
    let (_, url) = route(dir, m)?;
    if preload::cached(m).is_some() {
        return Some(0);
    }
    let budget = report
        .files
        .iter()
        .zip(&m.files)
        .filter(|(row, f)| row.is_issue() && eligible(f))
        .map(|(_, f)| f.size)
        .sum::<u64>();
    if budget == 0 {
        return None;
    }
    let client = crate::services::system_proxy::SystemProxy::read()
        .apply(reqwest::Client::builder())
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .ok()?;
    let resp = client
        .head(url)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let n = resp
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .parse::<u64>()
        .ok()?;
    let jobs = space::plan(
        dir,
        report
            .files
            .iter()
            .zip(&m.files)
            .filter(|(row, _)| row.is_issue())
            .map(|(_, f)| f.clone())
            .collect(),
    );
    usable(dir, n, budget, space::peak(&jobs)).then_some(n)
}
fn usable(dir: &Path, n: u64, budget: u64, peak: u64) -> bool {
    n >= 18 && n < budget && space::available(dir) >= peak.saturating_add(n)
}

pub(super) async fn attempt(
    client: &reqwest::Client,
    dir: &Path,
    m: &ClientManifest,
    files: &[ManifestFile],
    cancel: &Cancel,
    p: &DownloadProgress,
) -> Option<HashSet<String>> {
    use tokio::io::AsyncWriteExt;
    let (label, url) = route(dir, m)?;
    let budget = files
        .iter()
        .filter(|f| eligible(f))
        .map(|f| f.size)
        .sum::<u64>();
    if budget == 0 || cancel.is_cancelled() {
        return None;
    }

    let peak = space::peak(&space::plan(dir, files.to_vec()));
    space::wait_for(dir, peak, cancel, p).await.ok()?;
    if cancel.is_cancelled() {
        return None;
    }
    let cached = match preload::cached(m) {
        Some(hit) => Some(hit),
        None => preload::resume_released(m, budget, dir, peak, cancel, p).await,
    };
    if cancel.is_cancelled() {
        return None;
    }
    let (mut response, n) = if let Some((_, size)) = &cached {
        if space::available(dir) < peak {
            tracing::warn!(
                "TMS patch: cached {label} skipped — insufficient space (available {}, peak {peak})",
                space::available(dir)
            );
            return None;
        }
        tracing::info!("TMS patch: applying preloaded {label} ({size} bytes)");
        (None, *size)
    } else {
        let resp =
            match tokio::time::timeout(std::time::Duration::from_secs(20), client.get(&url).send())
                .await
            {
                Ok(Ok(r)) => match r.error_for_status() {
                    Ok(ok) => ok,
                    Err(e) => {
                        tracing::warn!("TMS patch: {label} HTTP error: {e}");
                        return None;
                    }
                },
                Ok(Err(e)) => {
                    tracing::warn!("TMS patch: {label} request failed: {e}");
                    return None;
                }
                Err(_) => {
                    tracing::warn!("TMS patch: {label} initial request timed out");
                    return None;
                }
            };
        let Some(n) = resp.content_length() else {
            tracing::warn!("TMS patch: {label} missing Content-Length");
            return None;
        };
        if !usable(dir, n, budget, peak) {
            tracing::warn!(
                "TMS patch: {label} ({n} bytes) not usable (budget={budget}, peak={peak}, available={})",
                space::available(dir)
            );
            return None;
        }
        tracing::info!(
            "TMS patch: downloading {label} ({n} bytes) instead of {budget} bytes full WZ"
        );
        (Some(resp), n)
    };
    let counter = p.begin(&label, n);
    let result = async {
        let mut tmp = if let Some((path, _)) = cached {
            counter.store(n, Ordering::Relaxed);
            std::fs::File::open(path).ok()?
        } else {
            let mut tmp = match tempfile::tempfile_in(dir) {
                Ok(f) => tokio::fs::File::from_std(f),
                Err(e) => {
                    tracing::warn!("TMS patch: could not create temp file in {}: {e}", dir.display());
                    return None;
                }
            };
            let mut got = 0u64;
            let mut recheck = 0u64;
            let mut current_resp = response.take();
            const MAX_PATCH_RETRIES: u32 = 6;
            let mut retries = 0u32;

            while got < n {
                if !cancel.hold_async().await {
                    return None;
                }
                let mut resp = match current_resp.take() {
                    Some(r) => r,
                    None => {
                        let req = if got > 0 {
                            tracing::info!(
                                "TMS patch: resuming {label} from byte {got}/{n} (retry {retries}/{MAX_PATCH_RETRIES})"
                            );
                            client.get(&url).header(reqwest::header::RANGE, format!("bytes={got}-"))
                        } else {
                            client.get(&url)
                        };
                        match tokio::time::timeout(std::time::Duration::from_secs(20), req.send()).await {
                            Ok(Ok(r)) => {
                                let status = r.status();
                                if got > 0 && status != reqwest::StatusCode::PARTIAL_CONTENT {
                                    tracing::warn!("TMS patch: server ignored Range header (HTTP {status})");
                                    return None;
                                }
                                match r.error_for_status() {
                                    Ok(ok) => ok,
                                    Err(e) => {
                                        tracing::warn!("TMS patch: resume HTTP error: {e}");
                                        retries += 1;
                                        if retries > MAX_PATCH_RETRIES {
                                            return None;
                                        }
                                        tokio::time::sleep(std::time::Duration::from_secs(2 * retries as u64)).await;
                                        continue;
                                    }
                                }
                            }
                            Ok(Err(e)) => {
                                tracing::warn!("TMS patch: resume connection error: {e}");
                                retries += 1;
                                if retries > MAX_PATCH_RETRIES {
                                    return None;
                                }
                                tokio::time::sleep(std::time::Duration::from_secs(2 * retries as u64)).await;
                                continue;
                            }
                            Err(_) => {
                                tracing::warn!("TMS patch: resume timed out");
                                retries += 1;
                                if retries > MAX_PATCH_RETRIES {
                                    return None;
                                }
                                tokio::time::sleep(std::time::Duration::from_secs(2 * retries as u64)).await;
                                continue;
                            }
                        }
                    }
                };

                let mut stream_err = false;
                loop {
                    match tokio::time::timeout(std::time::Duration::from_secs(60), resp.chunk()).await {
                        Ok(Ok(Some(chunk))) => {
                            got += chunk.len() as u64;
                            if got > n || !cancel.hold_async().await {
                                return None;
                            }
                            if got > recheck {
                                if space::available(dir)
                                    < peak.saturating_add(n - got + chunk.len() as u64)
                                {
                                    tracing::warn!("TMS patch: ran out of disk space during {label} download");
                                    return None;
                                }
                                recheck = got.saturating_add(space::RECHECK);
                            }
                            if let Err(e) = tmp.write_all(&chunk).await {
                                tracing::warn!("TMS patch: temp write failed: {e}");
                                return None;
                            }
                            counter.store(got, Ordering::Relaxed);
                        }
                        Ok(Ok(None)) => break,
                        Ok(Err(e)) => {
                            tracing::warn!("TMS patch: chunk error at {got}/{n}: {e}");
                            stream_err = true;
                            break;
                        }
                        Err(_) => {
                            tracing::warn!("TMS patch: chunk timeout at {got}/{n}");
                            stream_err = true;
                            break;
                        }
                    }
                }

                if got < n {
                    retries += 1;
                    if retries > MAX_PATCH_RETRIES {
                        tracing::warn!(
                            "TMS patch: giving up on {label} after {MAX_PATCH_RETRIES} retries ({got}/{n} bytes)"
                        );
                        return None;
                    }
                    if !stream_err {
                        tracing::warn!("TMS patch: premature EOF at {got}/{n}, resuming");
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(2 * retries as u64)).await;
                }
            }
            if got != n {
                return None;
            }
            tmp.into_std().await
        };
        let available = m.files.clone();
        let requested_count = files.len();
        let eligible_count = files.iter().filter(|f| eligible(f)).count();
        let use_two_pass =
            files.len() > 16 || budget > (1 << 30) || space::available(dir) < budget;
        let tracker = p.begin_patch_apply(
            use_two_pass,
            eligible_count,
            if use_two_pass { n } else { budget },
            &label,
        );
        let (dir, files, cancel) = (dir.to_owned(), files.to_vec(), cancel.clone());
        let label_log = label.clone();
        let tracker_worker = tracker.clone();
        let max_decompressed = budget
            .saturating_mul(2)
            .clamp(2 * 1024 * 1024 * 1024, 32 * 1024 * 1024 * 1024);
        let apply_res = tokio::task::spawn_blocking(move || {
            tmp.rewind()?;
            let mut header = [0; 16];
            tmp.read_exact(&mut header)?;
            if &header[..8] != b"WzPatch\x1a" {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let done = if use_two_pass {
                let mut plan = IndexPlan::default();
                {
                    tmp.seek(SeekFrom::Start(16))?;
                    let reader = CountingReader {
                        inner: &mut tmp,
                        tracker: Some(tracker_worker.as_ref()),
                    };
                    let decoder = flate2::read::ZlibDecoder::new(reader);
                    rebuild(
                        &dir,
                        &files,
                        &available,
                        BufReader::new(decoder.take(max_decompressed)),
                        &cancel,
                        Pass::Index(&mut plan),
                        None,
                    )?;
                }
                let apply_files = if plan.files > 0 {
                    plan.files
                } else {
                    eligible_count
                };
                let apply_bytes = if plan.bytes > 0 { plan.bytes } else { budget };
                tracker_worker.set_phase(false, apply_files, apply_bytes, &label_log);
                tmp.seek(SeekFrom::Start(16))?;
                let decoder = flate2::read::ZlibDecoder::new(&mut tmp);
                rebuild(
                    &dir,
                    &files,
                    &available,
                    BufReader::new(decoder.take(max_decompressed)),
                    &cancel,
                    Pass::Apply(Some(&plan.last)),
                    Some(tracker_worker.as_ref()),
                )?
            } else {
                tmp.seek(SeekFrom::Start(16))?;
                let decoder = flate2::read::ZlibDecoder::new(&mut tmp);
                rebuild(
                    &dir,
                    &files,
                    &available,
                    BufReader::new(decoder.take(max_decompressed)),
                    &cancel,
                    Pass::Apply(None),
                    Some(tracker_worker.as_ref()),
                )?
            };
            tracing::info!(
                "TMS patch: {label_log} rebuilt {} / {requested_count} files",
                done.len()
            );
            Ok(done)
        })
        .await;
        p.end_patch_apply();
        apply_res
            .ok()?
            .map_err(|e: io::Error| tracing::warn!("TMS patch: {e}"))
            .ok()
    }
    .await;
    p.end_patch_apply();
    p.finish(&label);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(path: &str, bytes: &[u8]) -> ManifestFile {
        ManifestFile {
            path: path.into(),
            size: bytes.len() as u64,
            sha256: hex(&Sha256::digest(bytes)),
        }
    }
    fn fixture() -> Vec<u8> {
        let mut data = 0u32.to_le_bytes().to_vec();
        data.extend(b"a.wz\x01");
        for n in [0u32, 2, 1, 4] {
            data.extend(n.to_le_bytes())
        }
        data.extend(b"b.wz");
        data.extend(0x80000001u32.to_le_bytes());
        data.push(b'!');
        data.extend(0xc000022eu32.to_le_bytes());
        data.extend(0u32.to_le_bytes());
        data
    }
    #[test]
    fn cross_file_copy_literal_and_fill() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("b.wz"), b"ABC").unwrap();
        let files = [entry("a.wz", b"BC!.."), entry("b.wz", b"ABC")];
        let tracker = PatchApplyTracker::new(false, 1, 5, "patch");
        let done = rebuild(
            dir.path(),
            &files,
            &files,
            &fixture()[..],
            &Control::default(),
            Pass::Apply(None),
            Some(&tracker),
        )
        .unwrap();
        assert_eq!(done.len(), 1);
        assert_eq!(std::fs::read(dir.path().join("a.wz")).unwrap(), b"BC!..");
        let snap = tracker.snapshot();
        assert!(!snap.indexing);
        assert_eq!(snap.files_done, 1);
        assert_eq!(snap.bytes_done, 5);
        assert_eq!(snap.current, "a.wz");
    }
    #[test]
    fn tight_disk_keeps_original_until_last_cross_file_read() {
        let dir = tempfile::tempdir().unwrap();
        let b = dir.path().join("b.wz");
        std::fs::write(&b, b"ABC").unwrap();
        let files = [entry("a.wz", b"BC!.."), entry("b.wz", b"XYZ")];
        // The first record replaces B. The next record builds A from old B.
        let mut data = 0u32.to_le_bytes().to_vec();
        data.extend(b"b.wz\x00");
        data.extend(3u32.to_le_bytes());
        data.extend(0u32.to_le_bytes());
        data.extend(b"XYZ");
        data.extend(&fixture()[4..]);
        let cancel = Control::default();
        let mut plan = IndexPlan::default();
        rebuild(
            dir.path(),
            &files,
            &files,
            &data[..],
            &cancel,
            Pass::Index(&mut plan),
            None,
        )
        .unwrap();
        assert_eq!(plan.last["b.wz"], 1);
        assert_eq!(plan.files, 2);
        assert_eq!(plan.bytes, 8);
        assert_eq!(std::fs::read(&b).unwrap(), b"ABC");
        let tracker = PatchApplyTracker::new(false, plan.files, plan.bytes, "patch");
        let done = rebuild(
            dir.path(),
            &files,
            &files,
            &data[..],
            &cancel,
            Pass::Apply(Some(&plan.last)),
            Some(&tracker),
        )
        .unwrap();
        assert_eq!(done.len(), 2);
        assert_eq!(std::fs::read(b).unwrap(), b"XYZ");
        assert_eq!(std::fs::read(dir.path().join("a.wz")).unwrap(), b"BC!..");
        let snap = tracker.snapshot();
        assert_eq!(snap.files_done, 2);
        assert_eq!(snap.bytes_done, 8);
    }

    #[test]
    fn bad_hash_truncation_and_cancellation_preserve_original() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.wz");
        std::fs::write(&target, b"old").unwrap();
        std::fs::write(dir.path().join("b.wz"), b"ABC").unwrap();
        let files = [entry("a.wz", b"wrong"), entry("b.wz", b"ABC")];
        let c = Control::default();
        assert!(rebuild(
            dir.path(),
            &files,
            &files,
            &fixture()[..],
            &c,
            Pass::Apply(None),
            None,
        )
        .unwrap()
        .is_empty());
        assert!(rebuild(
            dir.path(),
            &files,
            &files,
            &fixture()[..15],
            &c,
            Pass::Apply(None),
            None,
        )
        .is_err());
        c.cancel();
        assert!(rebuild(
            dir.path(),
            &files,
            &files,
            &fixture()[..],
            &c,
            Pass::Apply(None),
            None,
        )
        .unwrap()
        .is_empty());
        assert_eq!(std::fs::read(target).unwrap(), b"old");
    }
}
