//! Client manager: compare a local install against beanfun's manifest and
//! fetch back what does not match (pure Rust, zero Tauri).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::models::app_state::AppState;
use crate::models::error::{ErrorCategory, ErrorDto};
use crate::runtime::{AppEvent, AppRuntime};
use crate::services::client_manager::{
    self, Cancel, ClientManifest, Control, DownloadProgress, DownloadReport, LocalVersion,
    NetworkStatus, RemoveReport, ScanMode, ScanReport,
};

const TICK: std::time::Duration = std::time::Duration::from_millis(250);

/// One scan or download at a time, plus the manifest they share.
#[derive(Default)]
pub struct ClientJobs {
    manifest: tokio::sync::RwLock<Option<Arc<ClientManifest>>>,
    cancel: std::sync::Mutex<Option<Cancel>>,
    busy: AtomicBool,
}

impl ClientJobs {
    fn start(&self) -> Result<JobGuard<'_>, ErrorDto> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(err(
                "CLIENT_BUSY",
                "another scan or download is already running",
                ErrorCategory::Process,
            ));
        }
        let cancel: Cancel = Arc::new(Control::default());
        *self.cancel.lock().expect("client job lock") = Some(cancel.clone());
        Ok(JobGuard { jobs: self, cancel })
    }
}

struct JobGuard<'a> {
    jobs: &'a ClientJobs,
    cancel: Cancel,
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        *self.jobs.cancel.lock().expect("client job lock") = None;
        self.jobs.busy.store(false, Ordering::SeqCst);
    }
}

fn err(code: &str, message: impl Into<String>, category: ErrorCategory) -> ErrorDto {
    ErrorDto {
        code: code.to_string(),
        message: message.into(),
        category,
        details: None,
    }
}

fn net(code: &str) -> impl Fn(String) -> ErrorDto + '_ {
    move |e| err(code, e, ErrorCategory::Network)
}

pub fn open_client_manager_window(rt: &AppRuntime) {
    rt.emit(AppEvent::OpenClientManager);
}

pub async fn client_load_manifest(
    vpn: Option<bool>,
    rt: Arc<AppRuntime>,
) -> Result<ClientManifest, ErrorDto> {
    let dir = rt.dirs.data_dir.clone();
    let rt_attempt = rt.clone();
    let manifest = if vpn.unwrap_or(false) {
        vpn::manifest(&rt, dir).await
    } else {
        client_manager::fetch_manifest(&dir, move |attempt| {
            rt_attempt.emit(AppEvent::ClientManifestAttempt(attempt));
        })
        .await
    }
    .map_err(net("CLIENT_MANIFEST_FAILED"))?;
    let shared = Arc::new(manifest.clone());
    *rt.client_jobs.manifest.write().await = Some(shared);
    Ok(manifest)
}

async fn manifest_of(jobs: &ClientJobs) -> Result<Arc<ClientManifest>, ErrorDto> {
    jobs.manifest.read().await.clone().ok_or_else(|| {
        err(
            "CLIENT_NO_MANIFEST",
            "load the manifest first",
            ErrorCategory::Process,
        )
    })
}

pub async fn client_scan(
    dir: String,
    mode: ScanMode,
    rt: Arc<AppRuntime>,
) -> Result<ScanReport, ErrorDto> {
    let jobs = &rt.client_jobs;
    let manifest = manifest_of(jobs).await?;
    let guard = jobs.start()?;
    let rt_prog = rt.clone();
    let report = client_manager::scan(
        PathBuf::from(&dir),
        manifest,
        mode,
        guard.cancel.clone(),
        move |p| {
            rt_prog.emit(AppEvent::ClientScanProgress(p));
        },
    )
    .await
    .map_err(|e| err("CLIENT_SCAN_FAILED", e, ErrorCategory::FileSystem))?;
    tracing::info!(
        "client scan of {dir}: {} ok, {} to fetch, {} extra, cancelled={}",
        report.ok_files,
        report.issue_count,
        report.extra_files.len(),
        report.cancelled
    );
    Ok(report)
}

pub async fn client_download(
    dir: String,
    paths: Vec<String>,
    concurrency: Option<usize>,
    preload: Option<bool>,
    vpn: Option<bool>,
    rt: Arc<AppRuntime>,
) -> Result<DownloadReport, ErrorDto> {
    let jobs = &rt.client_jobs;
    let manifest = manifest_of(jobs).await?;
    let guard = jobs.start()?;
    if vpn.unwrap_or(false) {
        return vpn::download(
            rt.clone(),
            dir,
            manifest,
            paths,
            concurrency.unwrap_or(0),
            preload.unwrap_or(false),
            guard.cancel.clone(),
        )
        .await
        .map_err(net("CLIENT_DOWNLOAD_FAILED"));
    }
    let progress = Arc::new(DownloadProgress::default());

    let ticker = {
        let progress = progress.clone();
        let rt_tick = rt.clone();
        let stop = guard.cancel.clone();
        tokio::spawn(async move {
            let mut timer = tokio::time::interval(TICK);
            loop {
                timer.tick().await;
                let snapshot = progress.snapshot();
                rt_tick.emit(AppEvent::ClientDownloadProgress(snapshot));
                if stop.is_cancelled() {
                    return;
                }
            }
        })
    };

    let at_once = concurrency.unwrap_or(0);
    let rt_file = rt.clone();
    let report = if preload.unwrap_or(false) {
        client_manager::preload::download(&manifest, guard.cancel.clone(), progress.clone()).await
    } else {
        client_manager::download(
            PathBuf::from(&dir),
            manifest,
            paths,
            at_once,
            guard.cancel.clone(),
            progress.clone(),
            move |e| {
                rt_file.emit(AppEvent::ClientDownloadFile(e));
            },
        )
        .await
    }
    .map_err(|e| err("CLIENT_DOWNLOAD_FAILED", e, ErrorCategory::Network));

    ticker.abort();
    rt.emit(AppEvent::ClientDownloadProgress(progress.snapshot()));

    let report = report?;
    tracing::info!(
        "client download into {dir} ({at_once} at once): {} of {} written, {} failed, cancelled={}",
        report.written,
        report.requested,
        report.failures.len(),
        report.cancelled
    );
    Ok(report)
}

pub async fn client_test_sources(
    rt: &AppRuntime,
) -> Result<crate::services::game_download::SourceTests, ErrorDto> {
    crate::services::game_download::test_sources(&rt.dirs.data_dir)
        .await
        .map_err(net("CLIENT_SOURCE_TEST_FAILED"))
}

pub async fn client_network_status(jobs: &ClientJobs) -> Result<NetworkStatus, ErrorDto> {
    let manifest = manifest_of(jobs).await?;
    Ok(client_manager::network_status(&manifest).await)
}

pub async fn client_remove_extra(
    dir: String,
    paths: Vec<String>,
    jobs: &ClientJobs,
) -> Result<RemoveReport, ErrorDto> {
    let manifest = manifest_of(jobs).await?;
    let _guard = jobs.start()?;
    let root = PathBuf::from(&dir);
    let report = tokio::task::spawn_blocking(move || {
        client_manager::remove_extra_files(&root, &manifest, &paths)
    })
    .await
    .map_err(|e| {
        err(
            "CLIENT_REMOVE_FAILED",
            format!("clean-up task failed: {e}"),
            ErrorCategory::FileSystem,
        )
    })?;
    Ok(report)
}

pub fn client_cancel(jobs: &ClientJobs) {
    if let Some(cancel) = jobs.cancel.lock().expect("client job lock").as_ref() {
        cancel.cancel();
    }
}

pub fn client_set_paused(paused: bool, jobs: &ClientJobs) {
    if let Some(cancel) = jobs.cancel.lock().expect("client job lock").as_ref() {
        cancel.set_paused(paused);
    }
}

pub fn client_free_space(dir: &str) -> Option<u64> {
    client_manager::free_space(std::path::Path::new(dir))
}

pub async fn client_pick_folder(
    start_in: Option<String>,
    title: Option<String>,
) -> Option<String> {
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title(title.as_deref().unwrap_or("Select the game folder"));
    if let Some(dir) = start_in.filter(|d| !d.is_empty()) {
        dialog = dialog.set_directory(dir);
    }
    dialog
        .pick_folder()
        .await
        .map(|h| h.path().to_string_lossy().into_owned())
}

pub async fn client_default_folder(state: &AppState) -> Option<String> {
    let configured_path = state.config.read().await.game_path.clone();
    let path = if configured_path.trim().is_empty() {
        crate::services::game_env_service::resolve_game_path(&configured_path).ok()
    } else {
        Some(configured_path)
    };
    path.as_deref().and_then(|path| {
        std::path::Path::new(path)
            .parent()
            .map(|dir| dir.to_string_lossy().into_owned())
    })
}

pub async fn client_local_version(
    dir: String,
    jobs: &ClientJobs,
) -> Result<Option<LocalVersion>, ErrorDto> {
    let manifest = manifest_of(jobs).await?;
    Ok(client_manager::local_version(
        std::path::Path::new(&dir),
        &manifest.version,
    ))
}

pub fn pref_get(key: &str, rt: &AppRuntime) -> Option<String> {
    crate::services::prefs::get(&rt.dirs.data_dir, key)
}

pub fn pref_set(key: &str, value: &str, rt: &AppRuntime) -> Result<(), ErrorDto> {
    crate::services::prefs::set(&rt.dirs.data_dir, key, value)
        .map_err(|e| err("SYS_PREF_SAVE_FAILED", e, ErrorCategory::FileSystem))
}

pub(crate) mod vpn;

pub async fn client_reset_network(jobs: &ClientJobs) -> Result<(), String> {
    let _guard = jobs.start().map_err(|e| e.message)?;
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            if !crate::is_elevated() {
                return Err(std::io::Error::other("Restart MapleLink as administrator"));
            }
            let system = std::path::PathBuf::from(
                std::env::var_os("SystemRoot").ok_or(std::io::ErrorKind::NotFound)?,
            )
            .join("System32");
            let mut failed = Vec::new();
            for (exe, args) in [
                ("ipconfig.exe", &["/release"][..]),
                ("ipconfig.exe", &["/flushdns"]),
                ("ipconfig.exe", &["/renew"]),
                ("netsh.exe", &["int", "ip", "reset"]),
                ("netsh.exe", &["winsock", "reset"]),
            ] {
                if !std::process::Command::new(system.join(exe))
                    .args(args)
                    .creation_flags(0x08000000)
                    .status()
                    .is_ok_and(|s| s.success())
                {
                    failed.push(format!("{exe} {}", args.join(" ")))
                }
            }
            if failed.is_empty() {
                Ok(())
            } else {
                Err(std::io::Error::other(failed.join(", ")))
            }
        }
        #[cfg(not(windows))]
        Err(std::io::ErrorKind::Unsupported.into())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}
