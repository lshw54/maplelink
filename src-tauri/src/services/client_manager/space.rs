//! Space for verified replacements. The old file stays until the rename succeeds.
use super::*;

pub(super) const LOW: &str = "INSUFFICIENT_DISK_SPACE";
pub(super) const RESERVE: u64 = 1 << 30;

/// Also check during large writes in case another process consumes the space.
pub(super) const RECHECK: u64 = 4 << 20;

#[cfg(test)]
tokio::task_local! {
    pub(super) static TEST_FREE: std::cell::Cell<u64>;
}

pub(super) fn available(dir: &Path) -> u64 {
    #[cfg(test)]
    if let Ok(bytes) = TEST_FREE.try_with(std::cell::Cell::get) {
        return bytes.saturating_sub(RESERVE);
    }
    match free_space(dir) {
        Some(bytes) => bytes.saturating_sub(RESERVE),
        None if cfg!(windows) => 0,
        None => u64::MAX, // No disk query on non-Windows test hosts.
    }
}

/// Wait before choosing the patch or starting another wave of ordinary
/// replacements. A temporary shortage must not discard a usable patch.
pub(super) async fn wait_for(
    dir: &Path,
    required: u64,
    cancel: &Control,
    progress: &DownloadProgress,
) -> Result<u64, String> {
    while cancel.hold_async().await {
        let room = available(dir);
        if cfg!(windows) && room == 0 && free_space(dir).is_none() {
            progress.space_shortfall.store(0, Ordering::Relaxed);
            return Err("DISK_SPACE_UNAVAILABLE".into());
        }
        let missing = required.saturating_sub(room);
        progress.space_shortfall.store(missing, Ordering::Relaxed);
        if missing == 0 {
            return Ok(room);
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    progress.space_shortfall.store(0, Ordering::Relaxed);
    Ok(0)
}

#[derive(Debug)]
pub(super) struct Job {
    pub file: ManifestFile,
    pub old: u64,
}

pub(super) fn plan(dir: &Path, files: Vec<ManifestFile>) -> Vec<Job> {
    let mut jobs: Vec<_> = files
        .into_iter()
        .map(|file| {
            let old = safe_join(dir, &file.path)
                .ok()
                .and_then(|p| p.symlink_metadata().ok())
                .filter(|m| m.is_file())
                .map_or(0, |m| m.len());
            Job { file, old }
        })
        .collect();
    // Do space-releasing replacements first, cheapest to start first.
    // For growing files, release larger originals before smaller originals.
    jobs.sort_by_key(|j| {
        if j.old >= j.file.size {
            (false, j.file.size, 0)
        } else {
            (true, u64::MAX - j.old, j.file.size)
        }
    });
    jobs
}

/// Minimum free bytes to finish serially in this order. To leave R bytes for
/// the suffix we need the entire temporary file plus any part of R that the
/// old file won't cover when it is replaced.
pub(super) fn peak(jobs: &[Job]) -> u64 {
    required(jobs.iter())
}

fn required<'a>(jobs: impl DoubleEndedIterator<Item = &'a Job>) -> u64 {
    jobs.rev().fold(0u64, |rest, j| {
        j.file.size.saturating_add(rest.saturating_sub(j.old))
    })
}

/// Patch records arrive in a fixed order. Defer a growing file to normal
/// repair if replacing it now would strand a larger replacement later.
pub(super) fn fits_patch(
    jobs: &[Job],
    done: &std::collections::HashSet<String>,
    file: &ManifestFile,
    room: u64,
) -> bool {
    if room < file.size {
        return false;
    }
    let Some(job) = jobs.iter().find(|j| j.file.path == file.path) else {
        return true;
    };
    if job.old >= file.size {
        return true;
    }
    let rest = jobs
        .iter()
        .filter(|j| j.file.path != file.path && !done.contains(&j.file.path));
    room - (file.size - job.old) >= required(rest)
}

/// Do not count a release until the rename actually happened. The OS has
/// already charged bytes written to partial files, so reserve just the rest.
pub(super) fn remaining(active: &[InFlight]) -> u64 {
    active.iter().fold(0u64, |sum, f| {
        sum.saturating_add(f.total.saturating_sub(f.done.load(Ordering::Relaxed)))
    })
}

/// Fill spare slots with smaller jobs if they can run without consuming
/// space needed by a larger replacement still waiting at the front.
pub(super) fn batch(
    pending: &mut Vec<Job>,
    slots: usize,
    mut room: u64,
    mut releasing: u64,
) -> Vec<Job> {
    let mut jobs = Vec::with_capacity(slots);
    while jobs.len() < slots {
        let Some(index) = next(pending, room, releasing) else {
            break;
        };
        let job = pending.remove(index);
        room -= job.file.size;
        releasing = releasing.saturating_add(job.old);
        jobs.push(job);
    }
    jobs
}

fn next(jobs: &[Job], room: u64, releasing: u64) -> Option<usize> {
    if jobs.first()?.file.size <= room {
        return Some(0);
    }
    let spare = room.saturating_add(releasing).saturating_sub(peak(jobs));
    jobs.iter()
        .position(|j| j.file.size <= room && j.file.size.saturating_sub(j.old) <= spare)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(old: u64, size: u64) -> Job {
        Job {
            old,
            file: ManifestFile {
                path: String::new(),
                size,
                sha256: String::new(),
            },
        }
    }

    #[test]
    fn adapts_to_available_space_without_changing_the_limit() {
        let mut jobs = (0..30).map(|_| job(500, 500)).collect();
        assert_eq!(batch(&mut jobs, 8, 4200, 0).len(), 8);
        assert_eq!(batch(&mut jobs, 8, 1640, 0).len(), 3);
        assert_eq!(batch(&mut jobs, 8, 4000, 0).len(), 8);
        assert_eq!(batch(&mut jobs, 2, 4000, 0).len(), 2);
        assert!(batch(&mut jobs, 8, 499, 0).is_empty());
    }

    #[test]
    fn accounts_for_growth_and_space_freed_by_verified_replacements() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Vec::new();
        for (path, old, size) in [("new", 0, 12), ("grow", 7, 10), ("shrink", 9, 4)] {
            if old != 0 {
                std::fs::write(dir.path().join(path), vec![0; old]).unwrap();
            }
            files.push(ManifestFile {
                path: path.into(),
                size,
                sha256: String::new(),
            });
        }
        let jobs = plan(dir.path(), files);
        assert_eq!(jobs[0].file.path, "shrink");
        assert_eq!(jobs[1].file.path, "grow");
        assert_eq!(peak(&jobs), 10);
        assert_eq!(peak(&[job(5, 5), job(5, 5)]), 5);
        assert_eq!(peak(&[job(0, 5), job(0, 5)]), 10);
    }

    #[test]
    fn patch_growth_waits_for_larger_replacements_when_necessary() {
        let mut jobs = [job(10, 10), job(0, 1)];
        jobs[0].file.path = "large.wz".into();
        jobs[1].file.path = "new.wz".into();
        let mut done = std::collections::HashSet::new();
        assert!(!fits_patch(&jobs, &done, &jobs[1].file, 10));
        assert!(fits_patch(&jobs, &done, &jobs[1].file, 11));
        done.insert("large.wz".into());
        assert!(fits_patch(&jobs, &done, &jobs[1].file, 10));
    }

    #[test]
    fn only_unwritten_bytes_count_against_live_free_space() {
        let progress = DownloadProgress::default();
        let first = progress.begin("a", 750);
        first.store(500, Ordering::Relaxed);
        progress.begin("b", 300);
        let reserved = remaining(&progress.active.lock().unwrap());
        assert_eq!(reserved, 550);
        let mut jobs = vec![job(450, 450), job(100, 100)];
        assert_eq!(batch(&mut jobs, 6, 1000 - reserved, 0).len(), 1);
        first.store(0, Ordering::Relaxed); // retry
        assert_eq!(remaining(&progress.active.lock().unwrap()), 1050);
    }

    #[test]
    fn smaller_jobs_can_fill_unused_room_without_stranding_the_next_file() {
        let mut jobs = vec![job(900, 1000), job(0, 150)];
        assert!(batch(&mut jobs, 7, 200, 800).is_empty());
        let batch = batch(&mut jobs, 7, 200, 950);
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].file.size, 150);
    }
}
