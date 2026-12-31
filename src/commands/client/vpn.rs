// Run manifest requests and transfers in a process that game accelerators recognise.
// Private stdin/stdout pipes keep the existing window and job controls in charge.
use super::*;
use client_manager::{FileEvent, ManifestFile, Progress};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

#[derive(Serialize, Deserialize)]
struct Job {
    dir: String,
    paths: Vec<String>,
    concurrency: usize,
    preload: bool,
    data: WireManifest,
}

#[derive(Serialize, Deserialize)]
struct WireManifest {
    // These fields are intentionally skipped in the frontend manifest DTO.
    manifest: ClientManifest,
    base: String,
    folder: String,
    files: Vec<ManifestFile>,
    patch: Option<String>,
}

#[derive(Serialize, Deserialize)]
enum Event {
    Progress(Progress),
    File(FileEvent),
    Finished(Result<DownloadReport, String>),
}

fn send(event: impl Serialize) {
    let mut pipe = io::stdout().lock();
    if serde_json::to_writer(&mut pipe, &event).is_ok() {
        let _ = pipe.write_all(b"\n");
        let _ = pipe.flush();
    }
}

pub(crate) fn worker() {
    let mut line = String::new();
    if io::stdin().read_line(&mut line).is_err() {
        return;
    }
    if let Ok(dir) = serde_json::from_str::<PathBuf>(&line) {
        let runtime = tokio::runtime::Runtime::new().expect("manifest runtime");
        let result = runtime.block_on(client_manager::fetch_manifest(&dir, |attempt| {
            send(ManifestEvent::Attempt(attempt))
        }));
        send(ManifestEvent::Result(Box::new(
            result.map(|m| WireManifest::pack(&m)),
        )));
        return;
    }
    let Ok(job) = serde_json::from_str::<Job>(&line) else {
        return;
    };
    let Ok(m) = job.data.unpack() else { return };
    let cancel = Cancel::default();
    let control = cancel.clone();
    std::thread::spawn(move || {
        for cmd in io::stdin().lock().lines() {
            match cmd.as_deref() {
                Ok("pause") => control.set_paused(true),
                Ok("resume") => control.set_paused(false),
                _ => break,
            }
        }
        control.cancel();
    });
    let runtime = tokio::runtime::Runtime::new().expect("download runtime");
    runtime.block_on(async move {
        let progress = Arc::new(DownloadProgress::default());
        let transfer = async {
            if job.preload {
                return client_manager::preload::download(&m, cancel, progress.clone()).await;
            }
            client_manager::download(
                job.dir.into(),
                Arc::new(m),
                job.paths,
                job.concurrency,
                cancel,
                progress.clone(),
                |e| send(Event::File(e)),
            )
            .await
        };
        tokio::pin!(transfer);
        let mut timer = tokio::time::interval(TICK);
        loop {
            tokio::select! {
            result=&mut transfer=>{
            send(Event::Progress(progress.snapshot()));
            send(Event::Finished(result));break
            },
            _=timer.tick()=>send(Event::Progress(progress.snapshot())),
            }
        }
    });
}

pub(super) async fn download(
    rt: Arc<crate::runtime::AppRuntime>,
    dir: String,
    m: Arc<ClientManifest>,
    paths: Vec<String>,
    concurrency: usize,
    preload: bool,
    cancel: Cancel,
) -> Result<DownloadReport, String> {
    let job = Job {
        dir,
        paths,
        concurrency,
        preload,
        data: WireManifest::pack(&m),
    };
    run(rt, job, cancel).await.map_err(|e| e.to_string())?
}

async fn run(
    rt: Arc<crate::runtime::AppRuntime>,
    job: Job,
    cancel: Cancel,
) -> io::Result<Result<DownloadReport, String>> {
    let mut worker = spawn().await?;
    let mut input = worker.child.stdin.take().unwrap();
    let mut lines = tokio::io::BufReader::new(worker.child.stdout.take().unwrap()).lines();
    let mut data = serde_json::to_vec(&job)?;
    data.push(b'\n');
    input.write_all(&data).await?;
    let mut timer = tokio::time::interval(std::time::Duration::from_millis(100));
    let mut state = "resume";
    let mut result = None;
    loop {
        tokio::select! {
        line=lines.next_line()=>{
        let Some(line)=line? else{break};
        match serde_json::from_str::<Event>(&line)?{
        Event::File(e)=>{rt.emit(crate::runtime::AppEvent::ClientDownloadFile(e));},
        Event::Progress(p)=>{rt.emit(crate::runtime::AppEvent::ClientDownloadProgress(p));},
        Event::Finished(r)=>{result=Some(r);break},
        }
        },
        _=timer.tick()=>{
        let next=if cancel.is_cancelled(){"cancel"}else if cancel.is_paused(){"pause"}else{"resume"};
        if state!=next{state=next;let _=input.write_all(format!("{state}\n").as_bytes()).await;}
        }
        }
    }
    drop(input);
    let status = worker.wait_and_unregister().await?;
    Ok(result.unwrap_or_else(|| Err(format!("VPN downloader exited ({status})"))))
}

impl WireManifest {
    fn pack(m: &ClientManifest) -> Self {
        Self {
            manifest: (*m).clone(),
            base: m.base_url.clone(),
            folder: m.folder_name.clone(),
            files: m.files.clone(),
            patch: m.exe_patch_url.clone(),
        }
    }
    fn unpack(self) -> Result<ClientManifest, String> {
        let mut m = self.manifest;
        if crate::services::game_download::check_cdn_base(&self.base).is_err()
            || self
                .patch
                .as_ref()
                .is_some_and(|p| Some(p) != client_manager::exe_patch_url(&m.version).as_ref())
        {
            return Err("Invalid VPN manifest source".into());
        }
        m.base_url = self.base;
        m.folder_name = self.folder;
        m.files = self.files;
        m.exe_patch_url = self.patch;

        Ok(m)
    }
}

struct HelperChild {
    _work: tempfile::TempDir,
    child: tokio::process::Child,
    pid: u32,
}

impl HelperChild {
    async fn wait_and_unregister(mut self) -> io::Result<std::process::ExitStatus> {
        let status = self.child.wait().await?;
        if self.pid != 0 {
            crate::services::local_proxy::unregister_helper_pid(self.pid);
            self.pid = 0;
        }
        Ok(status)
    }
}

impl Drop for HelperChild {
    fn drop(&mut self) {
        if self.pid != 0 {
            let _ = self.child.start_kill();
            // Only unregister immediately if already exited; otherwise path/PE
            // checks and HELPER_PIDS both continue excluding it until exit.
            if !crate::services::process_service::is_process_running(self.pid) {
                crate::services::local_proxy::unregister_helper_pid(self.pid);
            }
            self.pid = 0;
        }
    }
}

async fn spawn() -> io::Result<HelperChild> {
    use std::process::Stdio;
    let current_exe = std::env::current_exe()?;
    let expected_hash = crate::utils::fs_guard::sha256_file(&current_exe)?;
    let work = tempfile::Builder::new()
        .prefix("MapleLink-VPN-Client-")
        .tempdir()?;
    let exe = work.path().join("MapleStory.exe");
    tokio::fs::copy(&current_exe, &exe).await?;
    let _exe_lock = crate::utils::fs_guard::open_locked_and_verify_sha256(&exe, &expected_hash)?;
    let mut cmd = tokio::process::Command::new(exe);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let child = cmd
        .arg("--client-vpn")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let pid = child.id().unwrap_or(0);
    if pid != 0 {
        crate::services::local_proxy::register_helper_pid(pid);
    }

    Ok(HelperChild {
        _work: work,
        child,
        pid,
    })
}

#[derive(Serialize, Deserialize)]
enum ManifestEvent {
    Attempt(crate::services::game_download::ManifestAttempt),
    Result(Box<Result<WireManifest, String>>),
}

pub(super) async fn manifest(
    rt: &crate::runtime::AppRuntime,
    dir: PathBuf,
) -> Result<ClientManifest, String> {
    fetch(rt, dir)
        .await
        .map_err(|e| format!("VPN manifest: {e}"))?
        .unpack()
}

async fn fetch(rt: &crate::runtime::AppRuntime, dir: PathBuf) -> io::Result<WireManifest> {
    let mut worker = spawn().await?;
    let mut input = worker.child.stdin.take().unwrap();
    let mut data = serde_json::to_vec(&dir)?;
    data.push(b'\n');
    input.write_all(&data).await?;
    drop(input);
    let mut lines = tokio::io::BufReader::new(worker.child.stdout.take().unwrap()).lines();
    while let Some(line) = lines.next_line().await? {
        match serde_json::from_str::<ManifestEvent>(&line)? {
            ManifestEvent::Attempt(attempt) => {
                rt.emit(crate::runtime::AppEvent::ClientManifestAttempt(attempt));
            }
            ManifestEvent::Result(result) => {
                let _ = worker.wait_and_unregister().await;
                return (*result).map_err(io::Error::other);
            }
        }
    }
    let status = worker.wait_and_unregister().await?;
    Err(io::Error::other(format!("VPN worker exited ({status})")))
}
