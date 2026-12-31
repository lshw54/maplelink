//! A loopback HTTP proxy that puts the webviews' traffic back inside this
//! process.
//!
//! WebView2 does its networking from its own `msedgewebview2.exe` children, not
//! from us. Chinese game accelerators hook by executable name — which is the
//! whole reason the app offers to rename itself to `Beanfun.exe` — so anything a
//! webview fetches (the GamaPass sign-in, reCAPTCHA, the member centre, the
//! Classic portal) travels outside the tunnel the user set up, while our own
//! `reqwest` calls travel inside it.
//!
//! Pointing WebView2 at `--proxy-server=127.0.0.1:<port>` fixes that: the
//! connection the accelerator sees is the one *this* process opens to beanfun.
//! `CONNECT` is tunnelled byte-for-byte, so TLS is never touched, terminated, or
//! inspected — we only move bytes.
//!
//! Scope, deliberately: the flag is per-WebView2-instance, so nothing outside
//! this app is affected — no system proxy, no registry, no other browser. What
//! loopback cannot do is tell processes apart, so anything else on the machine
//! can reach this listener too. Two limits follow from that, and from this
//! process running elevated:
//!
//! - It only listens while a window that uses it is being opened — a user who
//!   leaves the setting off never has a listener at all.
//! - It refuses to connect anywhere that isn't a public address, so it can't be
//!   borrowed to reach `127.0.0.1` or LAN-only services.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Mutex, OnceLock};

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Port of the running proxy (`0` when stopped).
static PROXY_PORT: AtomicU16 = AtomicU16::new(0);

/// Active background proxy handle (either the spawned `MapleStory.exe` helper
/// or an in-process fallback task).
static RUNNING_PROXY: OnceLock<tokio::sync::Mutex<Option<RunningProxy>>> = OnceLock::new();

/// Set while the real `MapleStory.exe` is launching or running so we never keep
/// a second unsigned `MapleStory.exe` helper alive alongside Nexon Game Security
/// (BlackCipher) / MapleStory's single-instance checks.
static HELPER_SUSPENDED: AtomicBool = AtomicBool::new(false);

/// PIDs of helper processes disguised as `MapleStory.exe` (`--vpn-proxy` and
/// `--client-vpn`), so game-running detection and `kill_game` never mistake
/// our own network helpers for the real game client.
static HELPER_PIDS: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();

struct RunningProxy {
    port: u16,
    kind: ProxyKind,
}

enum ProxyKind {
    Helper {
        pid: u32,
        _work: tempfile::TempDir,
        _stdin: tokio::process::ChildStdin,
        alive: std::sync::Arc<AtomicBool>,
        stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
        watcher: Option<tokio::task::JoinHandle<()>>,
    },
    InProcess {
        task: tokio::task::JoinHandle<()>,
    },
}

fn helper_pids() -> &'static Mutex<HashSet<u32>> {
    HELPER_PIDS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn register_helper_pid(pid: u32) {
    if let Ok(mut set) = helper_pids().lock() {
        set.insert(pid);
    }
}

pub fn unregister_helper_pid(pid: u32) {
    if let Ok(mut set) = helper_pids().lock() {
        set.remove(&pid);
    }
}

pub fn is_helper_pid(pid: u32) -> bool {
    helper_pids()
        .lock()
        .map(|set| set.contains(&pid))
        .unwrap_or(false)
}

/// Largest request head we'll buffer before giving up on a client.
const MAX_HEAD: usize = 32 * 1024;

/// The proxy's port, or `None` if it is not running.
pub fn port() -> Option<u16> {
    let p = PROXY_PORT.load(Ordering::Acquire);
    (p != 0).then_some(p)
}

/// Headless `--vpn-proxy` entrypoint run inside the temp `MapleStory.exe` copy.
///
/// Binds `127.0.0.1:0`, prints the bound port to stdout so the parent knows
/// where to connect, and exits automatically the moment the parent closes
/// stdin or terminates (zero orphan processes).
pub fn worker() {
    use std::io::{self, Read, Write};

    std::thread::spawn(|| {
        let mut buf = [0u8; 64];
        let mut stdin = io::stdin();
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => std::process::exit(0),
                Ok(_) => {}
            }
        }
    });

    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    else {
        return;
    };

    runtime.block_on(async move {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
            return;
        };
        let Ok(addr) = listener.local_addr() else {
            return;
        };
        {
            let mut out = io::stdout().lock();
            if writeln!(out, "{}", addr.port()).is_err() || out.flush().is_err() {
                return;
            }
        }
        accept_loop(listener).await;
    });
}

async fn accept_loop(listener: TcpListener) {
    loop {
        match listener.accept().await {
            Ok((client, _)) => {
                tokio::spawn(async move {
                    if let Err(e) = serve(client).await {
                        tracing::debug!("webview proxy: connection ended: {e}");
                    }
                });
            }
            Err(e) => {
                tracing::warn!("webview proxy: accept failed, stopping: {e}");
                break;
            }
        }
    }
}

fn cleanup_stale_temp_dirs() {
    let tmp = std::env::temp_dir();
    let Ok(entries) = std::fs::read_dir(&tmp) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(s) = name.to_str() else { continue };
        if s.starts_with("MapleLink-VPN-") {
            let _ = crate::utils::fs_guard::safe_remove_path(&entry.path());
        }
    }
}

async fn spawn_helper_proxy() -> std::io::Result<RunningProxy> {
    use std::process::Stdio;

    cleanup_stale_temp_dirs();
    let current_exe = std::env::current_exe()?;
    let expected_hash = crate::utils::fs_guard::sha256_file(&current_exe)?;
    let work = tempfile::Builder::new()
        .prefix("MapleLink-VPN-")
        .tempdir()?;
    let exe = work.path().join("MapleStory.exe");
    tokio::fs::copy(&current_exe, &exe).await?;
    let _exe_lock = crate::utils::fs_guard::open_locked_and_verify_sha256(&exe, &expected_hash)?;

    let mut cmd = tokio::process::Command::new(&exe);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    let mut child = cmd
        .arg("--vpn-proxy")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;

    let pid = child.id().unwrap_or(0);
    if pid != 0 {
        register_helper_pid(pid);
    }

    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| std::io::Error::other("missing helper stdin"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("missing helper stdout"))?;

    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let port_res: std::io::Result<u16> = async {
        let line = tokio::time::timeout(std::time::Duration::from_secs(6), lines.next_line())
            .await
            .map_err(|_| std::io::Error::other("timed out waiting for MapleStory.exe proxy port"))??
            .ok_or_else(|| std::io::Error::other("MapleStory.exe proxy exited before binding"))?;
        line.trim()
            .parse()
            .map_err(|_| std::io::Error::other(format!("invalid helper proxy port: {line}")))
    }
    .await;

    let port = match port_res {
        Ok(p) => p,
        Err(e) => {
            drop(stdin);
            let _ = child.kill().await;
            let _ = child.wait().await;
            if pid != 0 && !crate::services::process_service::is_process_running(pid) {
                unregister_helper_pid(pid);
            }
            return Err(e);
        }
    };

    let alive = std::sync::Arc::new(AtomicBool::new(true));
    let alive_watch = alive.clone();
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let watcher = tokio::spawn(async move {
        tokio::select! {
            _ = stop_rx => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                alive_watch.store(false, Ordering::Release);
                if pid != 0 {
                    unregister_helper_pid(pid);
                }
            }
            status = child.wait() => {
                alive_watch.store(false, Ordering::Release);
                // If the helper died unexpectedly, clear PROXY_PORT immediately so
                // dynamic clients fall back cleanly instead of hitting a dead port.
                let _ = PROXY_PORT.compare_exchange(port, 0, Ordering::AcqRel, Ordering::Acquire);
                if pid != 0 {
                    unregister_helper_pid(pid);
                }
                tracing::warn!(
                    pid,
                    port,
                    ?status,
                    "VPN helper proxy (MapleStory.exe) exited unexpectedly"
                );
            }
        }
    });

    Ok(RunningProxy {
        port,
        kind: ProxyKind::Helper {
            pid,
            _work: work,
            _stdin: stdin,
            alive,
            stop_tx: Some(stop_tx),
            watcher: Some(watcher),
        },
    })
}

/// Start the unified VPN/accelerator loopback proxy.
///
/// Spawns a headless `MapleStory.exe --vpn-proxy` helper so gaming accelerators
/// (UU, 雷神, ExitLag, etc.) automatically route both Beanfun HTTP calls and
/// WebView2 traffic through the game tunnel without renaming `MapleLink.exe`.
/// Falls back to an in-process loopback listener if spawning the helper fails.
pub async fn start() -> Option<u16> {
    let slot = RUNNING_PROXY.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut guard = slot.lock().await;

    if let Some(running) = guard.as_mut() {
        let alive = match &mut running.kind {
            ProxyKind::Helper { alive, .. } => alive.load(Ordering::Acquire),
            ProxyKind::InProcess { task } => !task.is_finished(),
        };
        if alive {
            PROXY_PORT.store(running.port, Ordering::Release);
            return Some(running.port);
        }
        if let Some(old) = guard.take() {
            cleanup_running(old).await;
        }
    }

    if !HELPER_SUSPENDED.load(Ordering::Acquire) {
        match spawn_helper_proxy().await {
            Ok(running) => {
                let port = running.port;
                PROXY_PORT.store(port, Ordering::Release);
                *guard = Some(running);
                tracing::info!("VPN helper proxy (MapleStory.exe) listening on 127.0.0.1:{port}");
                return Some(port);
            }
            Err(e) => {
                tracing::warn!(
                    "VPN helper proxy spawn failed ({e}); falling back to in-process loopback proxy"
                );
            }
        }
    }

    let listener = match TcpListener::bind("127.0.0.1:0").await {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("webview proxy: could not bind: {e}");
            return None;
        }
    };
    let bound = listener.local_addr().ok()?.port();
    let task = tokio::spawn(accept_loop(listener));
    PROXY_PORT.store(bound, Ordering::Release);
    *guard = Some(RunningProxy {
        port: bound,
        kind: ProxyKind::InProcess { task },
    });
    tracing::info!("in-process loopback proxy listening on 127.0.0.1:{bound}");
    Some(bound)
}

/// Temporarily stop the disguised `MapleStory.exe --vpn-proxy` helper before
/// launching the real game client so Nexon Game Security (BlackCipher) and
/// MapleStory's own process checks never see a second unsigned `MapleStory.exe`.
///
/// Keeps an in-process loopback proxy running if VPN mode was active.
pub async fn suspend_helper_for_game() {
    HELPER_SUSPENDED.store(true, Ordering::Release);
    let Some(slot) = RUNNING_PROXY.get() else {
        return;
    };
    let mut guard = slot.lock().await;
    let is_helper = matches!(
        guard.as_ref().map(|r| &r.kind),
        Some(ProxyKind::Helper { .. })
    );
    if !is_helper {
        return;
    }
    if let Some(old) = guard.take() {
        PROXY_PORT.store(0, Ordering::Release);
        cleanup_running(old).await;
    }
    // Keep loopback proxy alive in-process while the real game is running.
    if let Ok(listener) = TcpListener::bind("127.0.0.1:0").await {
        if let Ok(addr) = listener.local_addr() {
            let bound = addr.port();
            let task = tokio::spawn(accept_loop(listener));
            PROXY_PORT.store(bound, Ordering::Release);
            *guard = Some(RunningProxy {
                port: bound,
                kind: ProxyKind::InProcess { task },
            });
            tracing::info!(
                "VPN helper (MapleStory.exe) suspended for game launch; switched to in-process proxy on 127.0.0.1:{bound}"
            );
        }
    }
}

/// Re-enable the `MapleStory.exe --vpn-proxy` helper after the real game exits
/// (only if the proxy is still active in suspended in-process mode).
pub async fn resume_helper_after_game() {
    HELPER_SUSPENDED.store(false, Ordering::Release);
    let should_restart = {
        let Some(slot) = RUNNING_PROXY.get() else {
            return;
        };
        let mut guard = slot.lock().await;
        if matches!(
            guard.as_ref().map(|r| &r.kind),
            Some(ProxyKind::InProcess { .. })
        ) {
            if let Some(old) = guard.take() {
                PROXY_PORT.store(0, Ordering::Release);
                cleanup_running(old).await;
            }
            true
        } else {
            false
        }
    };
    if should_restart {
        let _ = start().await;
    }
}

/// Stop the running VPN/accelerator helper proxy (if any) and clean up its temp
/// `MapleStory.exe` copy.
pub async fn stop() {
    PROXY_PORT.store(0, Ordering::Release);
    if let Some(slot) = RUNNING_PROXY.get() {
        let old = slot.lock().await.take();
        if let Some(running) = old {
            cleanup_running(running).await;
        }
    }
}

async fn cleanup_running(running: RunningProxy) {
    match running.kind {
        ProxyKind::Helper {
            pid,
            _stdin,
            alive,
            mut stop_tx,
            mut watcher,
            _work,
        } => {
            alive.store(false, Ordering::Release);
            drop(_stdin);
            if let Some(tx) = stop_tx.take() {
                let _ = tx.send(());
            }
            // Wait for the helper process to exit before unregistering its PID
            // and removing the temp dir, preventing a teardown race where
            // game-running checks could observe an exiting MapleStory.exe helper.
            if let Some(handle) = watcher.take() {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(2), handle).await;
            }
            if pid != 0 && !crate::services::process_service::is_process_running(pid) {
                unregister_helper_pid(pid);
            }
            drop(_work);
            tracing::info!("VPN helper proxy (MapleStory.exe, pid={pid}) stopped");
        }
        ProxyKind::InProcess { task } => {
            task.abort();
            tracing::info!("in-process loopback proxy stopped");
        }
    }
}

/// Turn the proxy on by itself for users who are behind an accelerator.
///
/// The webviews only fall outside a tunnel for people using a per-process
/// accelerator, which in practice means mainland China — the same population the
/// `Beanfun.exe` rename exists for. Rather than expect them to find a setting
/// whose need isn't visible from the symptom, switch it on when the IP says so.
///
/// Once only, recorded separately from the setting itself: someone who turns it
/// back off is making a choice, and it shouldn't be undone on the next launch.
pub async fn enable_for_china_once(state: &crate::models::app_state::AppState) {
    {
        let config = state.config.read().await;
        if config.webview_proxy_auto_applied || config.webview_via_proxy {
            return;
        }
    }

    let (_ip, country) =
        crate::services::network_service::geo_lookup_cached(&state.http_client).await;
    if country != "CN" {
        return; // no marker: they may be on a Chinese connection next time
    }

    {
        let mut config = state.config.write().await;
        config.webview_via_proxy = true;
        config.webview_proxy_auto_applied = true;
    }
    let snapshot = state.config.read().await.clone();
    if let Err(e) =
        crate::services::config_service::save_config(&state.config_path, &snapshot).await
    {
        tracing::warn!("webview proxy: could not persist the automatic enable: {e}");
        return;
    }
    tracing::info!("webview proxy: enabled automatically for a mainland-China address");
}

/// Serve one client connection: a `CONNECT` tunnel, or a plain HTTP request in
/// absolute-form.
async fn serve(mut client: TcpStream) -> std::io::Result<()> {
    let mut head = Vec::with_capacity(1024);
    let mut buf = [0u8; 4096];

    let head_end = loop {
        let read = client.read(&mut buf).await?;
        if read == 0 {
            return Ok(()); // client hung up before finishing a request
        }
        head.extend_from_slice(&buf[..read]);
        if let Some(end) = find_head_end(&head) {
            break end;
        }
        if head.len() > MAX_HEAD {
            return Ok(());
        }
    };

    let text = String::from_utf8_lossy(&head[..head_end]).into_owned();
    let Some((method, target)) = request_line(&text) else {
        return Ok(());
    };

    if method.eq_ignore_ascii_case("CONNECT") {
        // Tunnel: reply, then shuttle bytes in both directions untouched.
        let addr = with_default_port(target, 443);
        let mut server = match connect_upstream(&addr, true).await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("webview proxy: CONNECT {addr} failed: {e}");
                let _ = client
                    .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                    .await;
                return Err(e);
            }
        };
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await?;
        tokio::io::copy_bidirectional(&mut client, &mut server).await?;
        return Ok(());
    }

    // Plain HTTP arrives in absolute-form (`GET http://host/path`); origin
    // servers want the path alone.
    let Some((authority, path)) = split_absolute_url(target) else {
        return Ok(());
    };
    let addr = with_default_port(&authority, 80);
    let mut server = match connect_upstream(&addr, false).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("webview proxy: HTTP {addr} failed: {e}");
            let _ = client
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                .await;
            return Err(e);
        }
    };
    let rewritten = text.replacen(target, &path, 1);
    server.write_all(rewritten.as_bytes()).await?;
    server.write_all(b"\r\n\r\n").await?;
    // Anything already read past the head belongs to the body.
    if head.len() > head_end + 4 {
        server.write_all(&head[head_end + 4..]).await?;
    }
    tokio::io::copy_bidirectional(&mut client, &mut server).await?;
    Ok(())
}

/// Connect to `authority` either via the Windows system HTTP proxy (if one is
/// active and isn't ourselves) or directly to a verified public IP.
///
/// Chaining to a configured system proxy (e.g. Clash/V2Ray `127.0.0.1:7890`)
/// ensures turning on VPN/accelerator mode doesn't break users who already use
/// a system HTTP proxy, while gaming accelerators (which don't set a Windows
/// proxy) continue taking the direct `connect_public` path through the
/// `MapleStory.exe` helper socket.
fn host_part(authority: &str) -> &str {
    // Strip any userinfo (`user@host`) and trailing DNS root dot (`localhost.`).
    let no_user = authority.rsplit('@').next().unwrap_or(authority);
    let raw = if let Some(rest) = no_user.strip_prefix('[') {
        rest.split(']').next().unwrap_or(no_user)
    } else {
        no_user.split(':').next().unwrap_or(no_user)
    };
    raw.trim_end_matches('.')
}

async fn connect_upstream(authority: &str, is_connect: bool) -> std::io::Result<TcpStream> {
    if authority.contains('@') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "refusing authority with userinfo",
        ));
    }
    let host = host_part(authority);
    let lower = host.to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| !is_public(&ip))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "refusing non-public target",
        ));
    }
    // Resolve DNS and confirm every address is public BEFORE chaining to any
    // configured SystemProxy so internal/loopback names cannot bypass is_public().
    if let Ok(addrs) = tokio::net::lookup_host(authority).await {
        for addr in addrs {
            if !is_public(&addr.ip()) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "refusing hostname resolving to non-public IP",
                ));
            }
        }
    }
    let sys = crate::services::system_proxy::SystemProxy::read();
    let probe_scheme = if is_connect { "https" } else { "http" };
    if let Ok(url) = reqwest::Url::parse(&format!("{probe_scheme}://{authority}/")) {
        if let Some(upstream_url) = sys.route(&url) {
            let upstream_addr = upstream_url
                .strip_prefix("http://")
                .or_else(|| upstream_url.strip_prefix("https://"))
                .unwrap_or(&upstream_url);
            let self_port = port();
            let is_self = self_port.is_some_and(|p| {
                upstream_addr == format!("127.0.0.1:{p}")
                    || upstream_addr.eq_ignore_ascii_case(&format!("localhost:{p}"))
            });
            if !is_self {
                if let Ok(stream) = connect_via_http_proxy(upstream_addr, authority).await {
                    return Ok(stream);
                }
            }
        }
    }
    connect_public(authority).await
}

async fn connect_via_http_proxy(proxy_addr: &str, target: &str) -> std::io::Result<TcpStream> {
    use std::io::{Error, ErrorKind};
    let mut stream = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        TcpStream::connect(proxy_addr),
    )
    .await
    .map_err(|_| Error::new(ErrorKind::TimedOut, "upstream proxy connect timed out"))??;

    let req = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n");
    stream.write_all(req.as_bytes()).await?;

    let mut head = Vec::with_capacity(256);
    let mut buf = [0u8; 256];
    let head_end = loop {
        let n = tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut buf))
            .await
            .map_err(|_| Error::new(ErrorKind::TimedOut, "upstream proxy handshake timed out"))??;
        if n == 0 {
            return Err(Error::new(
                ErrorKind::UnexpectedEof,
                "upstream proxy closed during CONNECT",
            ));
        }
        head.extend_from_slice(&buf[..n]);
        if let Some(end) = find_head_end(&head) {
            break end;
        }
        if head.len() > 8192 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "upstream proxy header too large",
            ));
        }
    };
    let status_line = String::from_utf8_lossy(&head[..head_end]);
    let ok = status_line
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .is_some_and(|code| code.starts_with('2'));
    if !ok {
        return Err(Error::other(format!(
            "upstream proxy refused CONNECT {target}: {}",
            status_line.lines().next().unwrap_or("")
        )));
    }
    Ok(stream)
}

/// Connect to `authority`, but only over a public address.
///
/// The proxy is reachable by anything on this machine, so without this it could
/// be asked to reach loopback or LAN services on the caller's behalf — with our
/// privileges rather than theirs.
async fn connect_public(authority: &str) -> std::io::Result<TcpStream> {
    use std::io::{Error, ErrorKind};

    let mut addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host(authority).await?.collect();
    // Try IPv4 ahead of IPv6 so broken IPv6 routes don't stall for 20+ seconds.
    addrs.sort_by_key(|a| a.is_ipv6());

    let mut last = None;
    for addr in addrs {
        if !is_public(&addr.ip()) {
            tracing::warn!("webview proxy: refusing non-public target {authority}");
            continue;
        }
        match tokio::time::timeout(std::time::Duration::from_secs(6), TcpStream::connect(addr))
            .await
        {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(e)) => last = Some(e),
            Err(_) => last = Some(Error::new(ErrorKind::TimedOut, "connect timed out")),
        }
    }
    Err(last.unwrap_or_else(|| Error::new(ErrorKind::PermissionDenied, "no public address")))
}

/// Whether an address is out on the internet, rather than this machine or the
/// local network. `IpAddr::is_global` is still unstable, hence the long hand.
fn is_public(ip: &std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                // 100.64.0.0/10, carrier-grade NAT
                || (o[0] == 100 && (64..128).contains(&o[1]))
                // 198.18.0.0/15 benchmarking, 240.0.0.0/4 reserved, 0.0.0.0/8
                || (o[0] == 198 && (18..=19).contains(&o[1]))
                || o[0] >= 240
                || o[0] == 0)
        }
        std::net::IpAddr::V6(v6) => {
            let s = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // fc00::/7 unique-local, fe80::/10 link-local, fec0::/10 site-local
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] & 0xffc0) == 0xfec0
                // 2001:db8::/32 documentation, 64:ff9b::/96 NAT64, 2002::/16 6to4
                || (s[0] == 0x2001 && s[1] == 0x0db8)
                || (s[0] == 0x0064 && s[1] == 0xff9b)
                || s[0] == 0x2002
                // IPv4-mapped and IPv4-compatible addresses get judged as IPv4
                || v6.to_ipv4_mapped().is_some_and(|m| !is_public(&m.into()))
                || v6.to_ipv4().is_some_and(|m| !is_public(&m.into())))
        }
    }
}

/// Offset of the blank line ending the request head, if it has arrived.
fn find_head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// Method and target from a request head.
fn request_line(head: &str) -> Option<(&str, &str)> {
    let first = head.lines().next()?;
    let mut parts = first.split_whitespace();
    Some((parts.next()?, parts.next()?))
}

/// Add a default port when the authority carries none. IPv6 literals already
/// bring their own brackets, and a port always follows the closing one.
fn with_default_port(authority: &str, default: u16) -> String {
    let has_port = match authority.rfind(']') {
        Some(bracket) => authority[bracket..].contains(':'),
        None => authority.contains(':'),
    };
    if has_port {
        authority.to_string()
    } else {
        format!("{authority}:{default}")
    }
}

/// Split `http://host[:port]/path` into its authority and path.
fn split_absolute_url(url: &str) -> Option<(String, String)> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    match rest.find('/') {
        Some(slash) => Some((rest[..slash].to_string(), rest[slash..].to_string())),
        None => Some((rest.to_string(), "/".to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_head_boundary_only_once_complete() {
        assert_eq!(find_head_end(b"GET / HTTP/1.1\r\nHost: x\r\n"), None);
        assert_eq!(
            find_head_end(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n"),
            Some(23)
        );
    }

    #[test]
    fn reads_method_and_target() {
        let (method, target) = request_line("CONNECT beanfun.com:443 HTTP/1.1\r\nHost: x").unwrap();
        assert_eq!(method, "CONNECT");
        assert_eq!(target, "beanfun.com:443");
        assert!(request_line("").is_none());
    }

    #[test]
    fn adds_a_port_only_when_one_is_missing() {
        assert_eq!(with_default_port("beanfun.com", 443), "beanfun.com:443");
        assert_eq!(
            with_default_port("beanfun.com:8443", 443),
            "beanfun.com:8443"
        );
        // An IPv6 literal's own colons must not read as a port.
        assert_eq!(with_default_port("[::1]", 80), "[::1]:80");
        assert_eq!(with_default_port("[::1]:8080", 80), "[::1]:8080");
    }

    #[test]
    fn only_public_addresses_count_as_reachable() {
        for blocked in [
            "127.0.0.1",
            "10.0.0.5",
            "192.168.1.1",
            "172.16.0.1",
            "169.254.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fd00::1",
            // An IPv4 loopback wearing an IPv6 costume is still loopback.
            "::ffff:127.0.0.1",
        ] {
            assert!(!is_public(&blocked.parse().unwrap()), "{blocked}");
        }
        for allowed in ["1.1.1.1", "8.8.8.8", "104.16.0.1", "2606:4700::1111"] {
            assert!(is_public(&allowed.parse().unwrap()), "{allowed}");
        }
    }

    #[test]
    fn splits_absolute_urls_into_authority_and_path() {
        assert_eq!(
            split_absolute_url("http://tw.beanfun.com/a/b?c=1"),
            Some(("tw.beanfun.com".into(), "/a/b?c=1".into()))
        );
        // No path at all still addresses the root.
        assert_eq!(
            split_absolute_url("http://tw.beanfun.com"),
            Some(("tw.beanfun.com".into(), "/".into()))
        );
        assert_eq!(split_absolute_url("/relative"), None);
    }

    #[test]
    fn helper_pid_registry_tracks_and_clears_entries() {
        let fake_pid = 999_991;
        assert!(!is_helper_pid(fake_pid));
        register_helper_pid(fake_pid);
        assert!(is_helper_pid(fake_pid));
        unregister_helper_pid(fake_pid);
        assert!(!is_helper_pid(fake_pid));
    }
}
