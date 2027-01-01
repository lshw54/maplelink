//! Native GPUI Client Manager window (`980×680`, resizable),
//! faithfully matching `ClientManagerApp.tsx`, `VerifyPanel.tsx`, and `DownloadPanel.tsx`
//! with 100% localized UI strings and zero clipped buttons.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{
    div, prelude::*, px, rgb, ClipboardItem, Context, Entity, SharedString, Window,
    WindowControlArea,
};

use crate::commands::client as client_cmd;
use crate::commands::system as sys_cmd;
use crate::i18n::{t, tf};
use crate::models::config::AppConfig;
use crate::runtime::{AppEvent, AppRuntime};
use crate::services::client_manager::{
    ClientManifest, DownloadReport, IssueKind, LocalVersion, NetworkStatus, Progress, ScanMode,
    ScanReport,
};
use crate::services::game_download::{
    FullClientInfo, GameDownloadItem, ManifestSource, SourceTests,
};
use crate::ui::icons;
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::theme::Palette;
use crate::ui::widgets;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManagerTab {
    Verify,
    Download,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileFilter {
    All,
    Issues,
    Ok,
    Failed,
    Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileViewMode {
    List,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManagerPhase {
    Loading,
    Idle,
    Scanning,
    Scanned,
    Downloading,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProgressTone {
    Busy,
    Ok,
    Warn,
}

#[derive(Default)]
struct FolderTreeNode {
    name: String,
    path: String,
    dirs: std::collections::BTreeMap<String, FolderTreeNode>,
    files: Vec<usize>,
    total: usize,
    issues: usize,
}

impl FolderTreeNode {
    fn insert(&mut self, full_path: &str, row_idx: usize, is_issue: bool) {
        let normalized = full_path.replace('\\', "/");
        let parts: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
        self.total += 1;
        if is_issue {
            self.issues += 1;
        }
        if parts.len() <= 1 {
            self.files.push(row_idx);
            return;
        }
        let mut cur = self;
        let mut acc = String::new();
        for seg in &parts[..parts.len() - 1] {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            let child_path = acc.clone();
            cur = cur
                .dirs
                .entry((*seg).to_string())
                .or_insert_with(|| FolderTreeNode {
                    name: (*seg).to_string(),
                    path: child_path,
                    ..Default::default()
                });
            cur.total += 1;
            if is_issue {
                cur.issues += 1;
            }
        }
        cur.files.push(row_idx);
    }

    fn collect_dir_paths(&self, out: &mut HashSet<String>) {
        for child in self.dirs.values() {
            out.insert(child.path.clone());
            child.collect_dir_paths(out);
        }
    }
}

enum FlatTreeRow {
    Folder {
        path: String,
        name: String,
        depth: usize,
        open: bool,
        total: usize,
        issues: usize,
    },
    File {
        row_idx: usize,
        depth: usize,
    },
}

fn flatten_tree(
    node: &FolderTreeNode,
    depth: usize,
    expanded: &HashSet<String>,
    out: &mut Vec<FlatTreeRow>,
) {
    for child in node.dirs.values() {
        let open = expanded.contains(&child.path);
        out.push(FlatTreeRow::Folder {
            path: child.path.clone(),
            name: child.name.clone(),
            depth,
            open,
            total: child.total,
            issues: child.issues,
        });
        if open {
            flatten_tree(child, depth + 1, expanded, out);
        }
    }
    for &row_idx in &node.files {
        out.push(FlatTreeRow::File { row_idx, depth });
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum RateMode {
    #[default]
    Normal,
    PatchDownload,
    PatchIndex,
    PatchApply,
}

pub struct ClientManagerView {
    rt: Arc<AppRuntime>,
    config: AppConfig,
    tab: ManagerTab,
    filter: FileFilter,
    view_mode: FileViewMode,
    expanded_dirs: HashSet<String>,
    dir: String,
    manifest: Option<ClientManifest>,
    manifest_mode: String,
    manifest_menu_open: bool,
    manifest_loading: bool,
    manifest_error: Option<String>,
    manifest_attempt: Option<String>,
    local_version: Option<LocalVersion>,
    free_space: Option<u64>,
    network: Option<NetworkStatus>,
    net_testing: bool,
    source_tests: Option<SourceTests>,
    testing_sources: bool,
    scan_mode: ScanMode,
    scan_report: Option<ScanReport>,
    selected_paths: HashSet<String>,
    selected_extra: HashSet<String>,
    live_file_states: HashMap<String, String>,
    failed_paths: HashSet<String>,
    progress: Option<Progress>,
    rate_sample: Option<(std::time::Instant, u64)>,
    rate_bps: f64,
    rate_mode: RateMode,
    count_sample: Option<(std::time::Instant, usize)>,
    count_rate: f64,
    busy: bool,
    paused: bool,
    phase: ManagerPhase,
    preloading: bool,
    download_outcome: Option<DownloadReport>,
    status_line: String,
    vpn_enabled: bool,
    auto_check: bool,
    auto_check_ran: bool,
    concurrency: usize,
    concurrency_menu_open: bool,
    launch_after_update: bool,
    search_input: Entity<TextInput>,
    search_query: String,
    download_list: Vec<GameDownloadItem>,
    full_client_info: Option<FullClientInfo>,
    show_dl_steps: bool,
    show_dl_why: bool,
    confirm_reset_net: bool,
    confirm_remove_extra: bool,
    banner_msg: Option<String>,
}

fn format_bytes(b: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let f = b as f64;
    if f >= GB {
        format!("{:.2} GB", f / GB)
    } else if f >= MB {
        format!("{:.1} MB", f / MB)
    } else if f >= KB {
        format!("{:.1} KB", f / KB)
    } else {
        format!("{b} B")
    }
}

fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return String::new();
    }
    let s = seconds.round() as u64;
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let rest = s % 60;
    if h > 0 {
        format!("{h}:{m:02}:{rest:02}")
    } else {
        format!("{m}:{rest:02}")
    }
}

impl ClientManagerView {
    pub fn new(rt: Arc<AppRuntime>, cx: &mut Context<Self>) -> Self {
        let config = rt
            .state
            .config
            .try_read()
            .map(|c| c.clone())
            .unwrap_or_default();
        let palette = Palette::resolve(&config.theme, &config.accent_color, &config.font_size);

        let vpn_enabled = config.webview_via_proxy
            || client_cmd::pref_get("client.gaming_vpn", &rt).as_deref() == Some("1");
        let manifest_mode = match client_cmd::pref_get("client.manifest_mode", &rt).as_deref() {
            Some("beanfun") => "beanfun".to_string(),
            Some("catalog") => "catalog".to_string(),
            _ => "auto".to_string(),
        };
        let auto_check = matches!(
            client_cmd::pref_get("client.auto_check", &rt).as_deref(),
            Some("1") | Some("on")
        );
        let concurrency = client_cmd::pref_get("client.concurrency", &rt)
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| [1, 2, 4, 6, 8].contains(n))
            .unwrap_or(6);
        let launch_after_update = matches!(
            client_cmd::pref_get("client.launch_after_update", &rt).as_deref(),
            Some("1") | Some("on")
        );

        let search_placeholder = t(&config.language, "client.search");
        let search_input = cx.new(|cx| {
            let mut inp = TextInput::new(search_placeholder, false, cx);
            inp.apply_palette(&palette);
            inp.font_size = 11.5;
            inp
        });
        cx.subscribe(&search_input, |this, _, ev: &TextInputEvent, cx| {
            if let TextInputEvent::Changed(q) = ev {
                this.search_query = q.to_lowercase();
                cx.notify();
            }
        })
        .detach();

        let mut view = Self {
            rt: rt.clone(),
            config,
            tab: ManagerTab::Verify,
            filter: FileFilter::All,
            view_mode: FileViewMode::List,
            expanded_dirs: HashSet::new(),
            dir: String::new(),
            manifest: None,
            manifest_mode,
            manifest_menu_open: false,
            manifest_loading: true,
            manifest_error: None,
            manifest_attempt: None,
            local_version: None,
            free_space: None,
            network: None,
            net_testing: false,
            source_tests: None,
            testing_sources: false,
            scan_mode: ScanMode::Quick,
            scan_report: None,
            selected_paths: HashSet::new(),
            selected_extra: HashSet::new(),
            live_file_states: HashMap::new(),
            failed_paths: HashSet::new(),
            progress: None,
            rate_sample: None,
            rate_bps: 0.0,
            rate_mode: RateMode::Normal,
            count_sample: None,
            count_rate: 0.0,
            busy: false,
            paused: false,
            phase: ManagerPhase::Loading,
            preloading: false,
            download_outcome: None,
            status_line: String::new(),
            vpn_enabled,
            auto_check,
            auto_check_ran: false,
            concurrency,
            concurrency_menu_open: false,
            launch_after_update,
            search_input,
            search_query: String::new(),
            download_list: Vec::new(),
            full_client_info: None,
            show_dl_steps: false,
            show_dl_why: false,
            confirm_reset_net: false,
            confirm_remove_extra: false,
            banner_msg: None,
        };

        let mut rx = rt.subscribe();
        cx.spawn(async move |this, cx| loop {
            match rx.recv().await {
                Ok(AppEvent::ClientScanProgress(p)) | Ok(AppEvent::ClientDownloadProgress(p)) => {
                    if this
                        .update(cx, |v, cx| {
                            v.record_progress_sample(&p);
                            v.progress = Some(p);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                Ok(AppEvent::ClientDownloadFile(fe)) => {
                    if this
                        .update(cx, |v, cx| {
                            match fe.state {
                                crate::services::client_manager::FileState::Downloading => {
                                    v.live_file_states.insert(fe.path, "downloading".into());
                                }
                                crate::services::client_manager::FileState::Done => {
                                    v.live_file_states.insert(fe.path.clone(), "done".into());
                                    v.apply_file_repaired(&fe.path);
                                }
                                crate::services::client_manager::FileState::Failed => {
                                    let err = fe.error.unwrap_or_default();
                                    v.live_file_states
                                        .insert(fe.path.clone(), format!("failed:{err}"));
                                    v.failed_paths.insert(fe.path);
                                }
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                Ok(AppEvent::ClientManifestAttempt(att)) => {
                    let _ = this.update(cx, |v, cx| {
                        let src_key = match att.source {
                            ManifestSource::Beanfun => "client.manifest_source_beanfun",
                            ManifestSource::Catalog => "client.manifest_source_catalog",
                        };
                        let src_name = t(&v.config.language, src_key);
                        v.manifest_attempt = Some(tf(
                            &v.config.language,
                            "client.loading_manifest_via",
                            &[
                                ("source", &src_name),
                                ("attempt", &att.attempt.to_string()),
                                ("attempts", &att.attempts.to_string()),
                            ],
                        ));
                        cx.notify();
                    });
                }
                Ok(AppEvent::ConfigChanged(_)) => {
                    let rt_c = this.read_with(cx, |v, _| v.rt.clone()).ok();
                    if let Some(rt_c) = rt_c {
                        let cfg = rt_c
                            .tokio
                            .block_on(async { rt_c.state.config.read().await.clone() });
                        let _ = this.update(cx, |v, cx| {
                            let pal =
                                Palette::resolve(&cfg.theme, &cfg.accent_color, &cfg.font_size);
                            v.search_input.update(cx, |inp, cx| {
                                inp.apply_palette(&pal);
                                cx.notify();
                            });
                            v.vpn_enabled = cfg.webview_via_proxy;
                            v.config = cfg;
                            cx.notify();
                        });
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
                _ => {}
            }
        })
        .detach();

        #[cfg(debug_assertions)]
        match std::env::var("MAPLELINK_DEV_PREVIEW").ok().as_deref() {
            Some("client_manager_download") => {
                view.tab = ManagerTab::Download;
                view.show_dl_steps = true;
            }
            Some("client_manager_ok") => {
                view.phase = ManagerPhase::Scanned;
                view.manifest_loading = false;
                view.scan_report = Some(ScanReport {
                    total_files: 1263,
                    ok_files: 1263,
                    files: vec![],
                    issue_count: 0,
                    bytes_to_fetch: 0,
                    patch_bytes: None,
                    extra_files: vec![],
                    cancelled: false,
                });
                view.progress = Some(Progress {
                    done: 1263,
                    total: 1263,
                    bytes_done: 71_940_702_208,
                    bytes_total: 71_940_702_208,
                    current: String::new(),
                    active: vec![],
                    space_limited: false,
                    space_shortfall: 0,
                    patch_apply: None,
                });
            }
            Some("client_manager_warn") => {
                view.phase = ManagerPhase::Scanned;
                view.manifest_loading = false;
                let files = vec![
                    crate::services::client_manager::CheckedFile {
                        path: "Data/Base/Base_000.wz".into(),
                        kind: Some(IssueKind::HashMismatch),
                        expected_size: 48_234_496,
                        local_size: Some(48_234_496),
                    },
                    crate::services::client_manager::CheckedFile {
                        path: "MapleStory.exe".into(),
                        kind: Some(IssueKind::Outdated),
                        expected_size: 74_448_896,
                        local_size: Some(74_440_120),
                    },
                ];
                view.selected_paths = files.iter().map(|f| f.path.clone()).collect();
                view.filter = FileFilter::Issues;
                view.local_version = Some(LocalVersion {
                    marker: 283,
                    matches_official: false,
                    candidates: vec![283, 204, 300, 508, 587],
                });
                view.scan_report = Some(ScanReport {
                    total_files: 1334,
                    ok_files: 272,
                    files,
                    issue_count: 2,
                    bytes_to_fetch: 81_507_741_696,   // 75.91 GB
                    patch_bytes: Some(8_787_780_020), // 8.18 GB
                    extra_files: vec![],
                    cancelled: false,
                });
                return view;
            }
            _ => {}
        }

        view.bootstrap(cx);
        view
    }

    fn bootstrap(&mut self, cx: &mut Context<Self>) {
        let rt = self.rt.clone();
        let vpn = self.vpn_enabled;
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let (default_dir, manifest_res, dl_list, full_info) = rt
                .spawn(async move {
                    let dir = client_cmd::client_default_folder(&rt2.state)
                        .await
                        .unwrap_or_default();
                    let manifest = client_cmd::client_load_manifest(Some(vpn), rt2.clone()).await;
                    let dl = sys_cmd::get_game_download_list().await.unwrap_or_default();
                    let full = sys_cmd::get_game_full_client_info(&rt2).await.ok();
                    (dir, manifest, dl, full)
                })
                .await
                .unwrap_or_else(|e| {
                    (
                        String::new(),
                        Err(crate::models::error::ErrorDto {
                            code: "CLIENT_INIT".into(),
                            message: e.to_string(),
                            category: crate::models::error::ErrorCategory::Process,
                            details: None,
                        }),
                        vec![],
                        None,
                    )
                });

            let _ = this.update(cx, |v, cx| {
                if !default_dir.is_empty() && v.dir.is_empty() {
                    v.dir = default_dir.clone();
                    v.free_space = client_cmd::client_free_space(&default_dir);
                }
                v.manifest_loading = false;
                v.manifest_attempt = None;
                if v.phase == ManagerPhase::Loading {
                    v.phase = ManagerPhase::Idle;
                }
                v.download_list = dl_list;
                v.full_client_info = full_info;
                match manifest_res {
                    Ok(m) => {
                        v.manifest = Some(m);
                        v.manifest_error = None;
                        v.refresh_local_and_network(cx);
                        if v.auto_check && !v.auto_check_ran && !v.dir.is_empty() && !v.busy {
                            v.auto_check_ran = true;
                            v.start_scan(cx);
                        }
                    }
                    Err(e) => {
                        v.manifest_error =
                            Some(crate::i18n::localize_error(&v.config.language, &e));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reload_manifest(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.manifest_loading = true;
        self.manifest_error = None;
        self.manifest_attempt = None;
        cx.notify();

        let rt = self.rt.clone();
        let vpn = self.vpn_enabled;
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let (manifest_res, full_info) = rt
                .spawn(async move {
                    let m = client_cmd::client_load_manifest(Some(vpn), rt2.clone()).await;
                    let full = sys_cmd::get_game_full_client_info(&rt2).await.ok();
                    (m, full)
                })
                .await
                .unwrap_or_else(|e| {
                    (
                        Err(crate::models::error::ErrorDto {
                            code: "CLIENT_RELOAD".into(),
                            message: e.to_string(),
                            category: crate::models::error::ErrorCategory::Network,
                            details: None,
                        }),
                        None,
                    )
                });
            let _ = this.update(cx, |v, cx| {
                v.manifest_loading = false;
                v.manifest_attempt = None;
                if full_info.is_some() {
                    v.full_client_info = full_info;
                }
                match manifest_res {
                    Ok(m) => {
                        let changed = v
                            .manifest
                            .as_ref()
                            .is_some_and(|prev| prev.version != m.version);
                        if changed {
                            v.scan_report = None;
                            v.selected_paths.clear();
                            v.download_outcome = None;
                            v.phase = ManagerPhase::Idle;
                        }
                        v.manifest = Some(m);
                        v.manifest_error = None;
                        v.refresh_local_and_network(cx);
                    }
                    Err(e) => {
                        v.manifest_error =
                            Some(crate::i18n::localize_error(&v.config.language, &e));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn retest_network(&mut self, cx: &mut Context<Self>) {
        if self.net_testing || self.manifest.is_none() {
            return;
        }
        self.net_testing = true;
        cx.notify();
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let ns = rt
                .spawn(async move {
                    client_cmd::client_network_status(&rt2.client_jobs)
                        .await
                        .ok()
                })
                .await
                .ok()
                .flatten();
            let _ = this.update(cx, |v, cx| {
                v.net_testing = false;
                if ns.is_some() {
                    v.network = ns;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_auto_install(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.manifest.is_none() {
            return;
        }
        let rt = self.rt.clone();
        let cur = (!self.dir.is_empty()).then(|| self.dir.clone());
        let title = t(&self.config.language, "client.browse");
        cx.spawn(async move |this, cx| {
            let picked = rt
                .spawn(async move { client_cmd::client_pick_folder(cur, Some(title)).await })
                .await
                .ok()
                .flatten();
            let Some(picked_dir) = picked else {
                return;
            };
            let _ = this.update(cx, |v, cx| {
                v.dir = picked_dir.clone();
                v.free_space = client_cmd::client_free_space(&picked_dir);
                v.tab = ManagerTab::Verify;
                v.scan_mode = ScanMode::Quick;
                v.busy = true;
                v.paused = false;
                v.phase = ManagerPhase::Scanning;
                v.preloading = false;
                v.download_outcome = None;
                v.progress = None;
                v.reset_rate_samples();
                v.status_line = t(&v.config.language, "client.scanning");
                cx.notify();
            });
            let rt2 = rt.clone();
            let dir_scan = picked_dir.clone();
            let scan_res = rt
                .spawn(async move { client_cmd::client_scan(dir_scan, ScanMode::Quick, rt2).await })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.busy = false;
                let lang = &v.config.language;
                match scan_res {
                    Ok(Ok(report)) => {
                        v.phase = ManagerPhase::Scanned;
                        let issue_paths: HashSet<String> = report
                            .files
                            .iter()
                            .filter(|f| f.is_issue())
                            .map(|f| f.path.clone())
                            .collect();
                        let should_download = !report.cancelled && !issue_paths.is_empty();
                        v.selected_paths = issue_paths;
                        v.filter = if report.issue_count > 0 {
                            FileFilter::Issues
                        } else {
                            FileFilter::All
                        };
                        v.status_line = if report.issue_count == 0 {
                            t(lang, "client.all_good")
                        } else {
                            tf(
                                lang,
                                "client.needs_repair",
                                &[("count", &report.issue_count.to_string())],
                            )
                        };
                        v.scan_report = Some(report);
                        if should_download {
                            v.start_download(false, cx);
                        }
                    }
                    Ok(Err(e)) => {
                        v.phase = ManagerPhase::Idle;
                        v.status_line = crate::i18n::localize_error(&v.config.language, &e);
                    }
                    Err(e) => {
                        v.phase = ManagerPhase::Idle;
                        v.status_line =
                            crate::i18n::localize_error_text(&v.config.language, &e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_local_and_network(&mut self, cx: &mut Context<Self>) {
        let rt = self.rt.clone();
        let dir = self.dir.clone();
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let (local_ver, net_status) = rt
                .spawn(async move {
                    let lv = if !dir.is_empty() {
                        client_cmd::client_local_version(dir, &rt2.client_jobs)
                            .await
                            .ok()
                            .flatten()
                    } else {
                        None
                    };
                    let ns = client_cmd::client_network_status(&rt2.client_jobs)
                        .await
                        .ok();
                    (lv, ns)
                })
                .await
                .unwrap_or((None, None));
            let _ = this.update(cx, |v, cx| {
                v.local_version = local_ver;
                v.network = net_status;
                if !v.dir.is_empty() {
                    v.free_space = client_cmd::client_free_space(&v.dir);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reset_rate_samples(&mut self) {
        self.rate_sample = None;
        self.rate_bps = 0.0;
        self.rate_mode = RateMode::Normal;
        self.count_sample = None;
        self.count_rate = 0.0;
    }

    fn record_progress_sample(&mut self, p: &Progress) {
        if self.paused {
            self.reset_rate_samples();
            return;
        }
        let now = std::time::Instant::now();
        self.record_progress_sample_at(p, now);
    }

    fn record_byte_rate(&mut self, mode: RateMode, done: u64, now: std::time::Instant) {
        if self.rate_mode != mode {
            self.rate_sample = None;
            self.rate_bps = 0.0;
            self.rate_mode = mode;
        }
        if let Some((prev_t, prev_b)) = self.rate_sample {
            if done < prev_b {
                self.rate_sample = Some((now, done));
            } else {
                let dt = now.duration_since(prev_t).as_secs_f64();
                if dt >= 0.35 {
                    let inst = (done - prev_b) as f64 / dt;
                    self.rate_bps = if self.rate_bps > 0.0 {
                        self.rate_bps * 0.65 + inst * 0.35
                    } else {
                        inst
                    };
                    self.rate_sample = Some((now, done));
                }
            }
        } else {
            self.rate_sample = Some((now, done));
        }
    }

    fn record_progress_sample_at(&mut self, p: &Progress, now: std::time::Instant) {
        if let Some(pa) = &p.patch_apply {
            let mode = if pa.indexing {
                RateMode::PatchIndex
            } else {
                RateMode::PatchApply
            };
            if pa.bytes_total > 0 {
                self.record_byte_rate(mode, pa.bytes_done.min(pa.bytes_total), now);
            } else if self.rate_mode != mode {
                self.rate_sample = None;
                self.rate_bps = 0.0;
                self.rate_mode = mode;
            }
            return;
        }
        if let Some(pa) = p.active.iter().find(|f| f.path.ends_with(".patch")) {
            if pa.total > 0 && pa.done < pa.total {
                self.record_byte_rate(RateMode::PatchDownload, pa.done, now);
            } else {
                self.rate_mode = RateMode::PatchDownload;
                self.rate_sample = None;
                self.rate_bps = 0.0;
            }
            return;
        }
        if p.bytes_total > 0 {
            self.record_byte_rate(RateMode::Normal, p.bytes_done, now);
        } else if p.total > 0 {
            if self.rate_mode != RateMode::Normal {
                self.rate_sample = None;
                self.rate_bps = 0.0;
                self.rate_mode = RateMode::Normal;
            }
            if let Some((prev_t, prev_d)) = self.count_sample {
                if p.done < prev_d {
                    self.count_sample = Some((now, p.done));
                } else {
                    let dt = now.duration_since(prev_t).as_secs_f64();
                    if dt >= 0.25 {
                        let inst = (p.done - prev_d) as f64 / dt;
                        self.count_rate = if self.count_rate > 0.0 {
                            self.count_rate * 0.65 + inst * 0.35
                        } else {
                            inst
                        };
                        self.count_sample = Some((now, p.done));
                    }
                }
            } else {
                self.count_sample = Some((now, p.done));
            }
        }
    }

    fn apply_file_repaired(&mut self, path: &str) {
        self.failed_paths.remove(path);
        self.selected_paths.remove(path);
        if let Some(report) = self.scan_report.as_mut() {
            if let Some(entry) = report.files.iter_mut().find(|f| f.path == path) {
                entry.kind = None;
                entry.local_size = Some(entry.expected_size);
            }
            Self::recompute_report_counts(report);
        }
    }

    fn recompute_report_counts(report: &mut ScanReport) {
        let mut ok = 0usize;
        let mut issues = 0usize;
        let mut bytes_to_fetch = 0u64;
        for f in &report.files {
            if f.is_issue() {
                issues += 1;
                bytes_to_fetch = bytes_to_fetch.saturating_add(f.expected_size);
            } else {
                ok += 1;
            }
        }
        report.ok_files = ok;
        report.issue_count = issues;
        report.bytes_to_fetch = bytes_to_fetch;
    }

    /// Silent fast verification scan after download/patch finishes so the file
    /// list, local version badge, and disk space match disk truth immediately.
    fn start_post_repair_rescan(&mut self, keep_status: String, cx: &mut Context<Self>) {
        if self.busy || self.dir.is_empty() || self.manifest.is_none() {
            return;
        }
        let rt = self.rt.clone();
        let dir = self.dir.clone();
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let res = rt
                .spawn(async move { client_cmd::client_scan(dir, ScanMode::Quick, rt2).await })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Ok(Ok(report)) = res {
                    v.selected_paths = report
                        .files
                        .iter()
                        .filter(|f| f.is_issue())
                        .map(|f| f.path.clone())
                        .collect();
                    if report.issue_count == 0 && v.filter == FileFilter::Issues {
                        v.filter = FileFilter::All;
                    }
                    v.live_file_states.clear();
                    v.scan_report = Some(report);
                    v.status_line = keep_status;
                    v.refresh_local_and_network(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.dir.is_empty() || self.manifest.is_none() {
            return;
        }
        self.busy = true;
        self.paused = false;
        self.phase = ManagerPhase::Scanning;
        self.preloading = false;
        self.download_outcome = None;
        self.progress = None;
        self.reset_rate_samples();
        self.status_line = t(&self.config.language, "client.scanning");
        cx.notify();

        let rt = self.rt.clone();
        let dir = self.dir.clone();
        let mode = self.scan_mode;
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let res = rt
                .spawn(async move { client_cmd::client_scan(dir, mode, rt2).await })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.busy = false;
                let lang = &v.config.language;
                match res {
                    Ok(Ok(report)) => {
                        v.phase = ManagerPhase::Scanned;
                        v.selected_paths = report
                            .files
                            .iter()
                            .filter(|f| f.is_issue())
                            .map(|f| f.path.clone())
                            .collect();
                        v.selected_extra.clear();
                        v.filter = if report.issue_count > 0 {
                            FileFilter::Issues
                        } else {
                            FileFilter::All
                        };
                        v.status_line = if report.issue_count == 0 {
                            t(lang, "client.all_good")
                        } else {
                            tf(
                                lang,
                                "client.needs_repair",
                                &[("count", &report.issue_count.to_string())],
                            )
                        };
                        v.scan_report = Some(report);
                    }
                    Ok(Err(e)) => {
                        v.phase = if v.scan_report.is_some() {
                            ManagerPhase::Scanned
                        } else {
                            ManagerPhase::Idle
                        };
                        v.status_line = crate::i18n::localize_error(&v.config.language, &e);
                    }
                    Err(e) => {
                        v.phase = if v.scan_report.is_some() {
                            ManagerPhase::Scanned
                        } else {
                            ManagerPhase::Idle
                        };
                        v.status_line =
                            crate::i18n::localize_error_text(&v.config.language, &e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_download(&mut self, preload: bool, cx: &mut Context<Self>) {
        if self.busy || self.manifest.is_none() {
            return;
        }
        let paths: Vec<String> = if preload {
            vec![]
        } else {
            self.selected_paths.iter().cloned().collect()
        };
        if !preload && paths.is_empty() {
            return;
        }
        self.busy = true;
        self.paused = false;
        self.preloading = preload;
        if !preload {
            self.phase = ManagerPhase::Downloading;
            self.download_outcome = None;
        }
        self.progress = None;
        self.reset_rate_samples();
        self.live_file_states.clear();
        self.failed_paths.clear();
        self.status_line = t(
            &self.config.language,
            if preload {
                "client.preload"
            } else {
                "client.downloading"
            },
        );
        cx.notify();

        let rt = self.rt.clone();
        let dir = self.dir.clone();
        let requested_paths = paths.clone();
        let conc = self.concurrency;
        let vpn = self.vpn_enabled;
        let auto_launch = self.launch_after_update;
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let res = rt
                .spawn(async move {
                    let r = client_cmd::client_download(
                        dir.clone(),
                        paths,
                        Some(conc),
                        Some(preload),
                        Some(vpn),
                        rt2.clone(),
                    )
                    .await;
                    if let Ok(ref rep) = r {
                        if !preload && auto_launch && !rep.cancelled && rep.failures.is_empty() {
                            let _ = crate::commands::launcher::launch_game_direct(
                                Some(dir),
                                rt2.clone(),
                            )
                            .await;
                        }
                    }
                    r
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.busy = false;
                v.paused = false;
                v.preloading = false;
                v.reset_rate_samples();
                let lang = &v.config.language;
                match res {
                    Ok(Ok(rep)) => {
                        if preload {
                            v.progress = None;
                            if !rep.cancelled && rep.written == 1 {
                                if let Some(m) = v.manifest.as_mut() {
                                    if let Some(offer) = m.preload.as_mut() {
                                        offer.saved = offer.size;
                                    }
                                }
                            } else {
                                v.reload_manifest(cx);
                            }
                            cx.notify();
                            return;
                        }
                        let failed_set: HashSet<String> =
                            rep.failures.iter().map(|f| f.path.clone()).collect();
                        for f in &rep.failures {
                            v.failed_paths.insert(f.path.clone());
                        }
                        if let Some(report) = v.scan_report.as_mut() {
                            for path in &requested_paths {
                                let done_live =
                                    v.live_file_states.get(path).is_some_and(|s| s == "done");
                                let succeeded =
                                    (!rep.cancelled && !failed_set.contains(path)) || done_live;
                                if succeeded {
                                    v.selected_paths.remove(path);
                                    v.failed_paths.remove(path);
                                    if let Some(entry) =
                                        report.files.iter_mut().find(|f| &f.path == path)
                                    {
                                        entry.kind = None;
                                        entry.local_size = Some(entry.expected_size);
                                    }
                                }
                            }
                            Self::recompute_report_counts(report);
                            if report.issue_count == 0 && v.filter == FileFilter::Issues {
                                v.filter = FileFilter::All;
                            }
                        }

                        let cancelled = rep.cancelled;
                        let done_status = if rep.cancelled {
                            tf(
                                lang,
                                "client.download_stopped",
                                &[
                                    ("written", &rep.written.to_string()),
                                    ("total", &rep.requested.to_string()),
                                ],
                            )
                        } else if rep.failures.is_empty() {
                            tf(
                                lang,
                                "client.download_done",
                                &[("count", &rep.written.to_string())],
                            )
                        } else {
                            tf(
                                lang,
                                "client.download_failed_some",
                                &[
                                    ("written", &rep.written.to_string()),
                                    ("failed", &rep.failures.len().to_string()),
                                ],
                            )
                        };
                        v.download_outcome = Some(rep);
                        v.phase = ManagerPhase::Done;
                        v.status_line = done_status.clone();
                        v.refresh_local_and_network(cx);
                        if !cancelled {
                            v.start_post_repair_rescan(done_status, cx);
                        }
                    }
                    Ok(Err(e)) => {
                        if !preload {
                            v.phase = if v.scan_report.is_some() {
                                ManagerPhase::Scanned
                            } else {
                                ManagerPhase::Idle
                            };
                        }
                        v.status_line = crate::i18n::localize_error(&v.config.language, &e);
                    }
                    Err(e) => {
                        if !preload {
                            v.phase = if v.scan_report.is_some() {
                                ManagerPhase::Scanned
                            } else {
                                ManagerPhase::Idle
                            };
                        }
                        v.status_line =
                            crate::i18n::localize_error_text(&v.config.language, &e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for ClientManagerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::resolve(
            &self.config.theme,
            &self.config.accent_color,
            &self.config.font_size,
        );
        let lang = &self.config.language;

        let official_caption = self
            .manifest
            .as_ref()
            .map(|m| m.product_name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| t(lang, "client.official_version"));
        let official_ver = self
            .manifest
            .as_ref()
            .map(|m| m.full_version.clone().unwrap_or_else(|| m.version.clone()))
            .unwrap_or_else(|| {
                if self.manifest_loading {
                    t(lang, "client.loading_manifest")
                } else {
                    "—".to_string()
                }
            });
        let official_sub = self
            .manifest
            .as_ref()
            .map(|m| {
                let mut parts = Vec::new();
                if !m.publish_date.is_empty() {
                    parts.push(tf(lang, "client.published", &[("date", &m.publish_date)]));
                }
                parts.push(format!(
                    "{}: {} · {}",
                    t(lang, "client.stat_files"),
                    m.file_count,
                    format_bytes(m.total_bytes)
                ));
                parts.join(" · ")
            })
            .unwrap_or_else(|| self.manifest_attempt.clone().unwrap_or_default());

        let (local_label, local_color) = match &self.local_version {
            Some(lv) if lv.matches_official => (t(lang, "client.up_to_date"), p.success),
            Some(_) => (t(lang, "client.update_available"), p.warning),
            None => (t(lang, "client.local_none"), p.text_faint),
        };
        let local_sub =
            if let Some(lv) = self.local_version.as_ref().filter(|l| !l.matches_official) {
                let cands = if lv.candidates.is_empty() {
                    lv.marker.to_string()
                } else {
                    let shown: Vec<String> = lv
                        .candidates
                        .iter()
                        .take(3)
                        .map(|v| format!("V{v}"))
                        .collect();
                    if lv.candidates.len() > 3 {
                        format!("{} ...", shown.join(" / "))
                    } else {
                        shown.join(" / ")
                    }
                };
                tf(lang, "client.local_candidates", &[("candidates", &cands)])
            } else if let Some(r) = &self.scan_report {
                tf(
                    lang,
                    "client.local_files_ok",
                    &[
                        ("ok", &r.ok_files.to_string()),
                        ("total", &r.total_files.to_string()),
                    ],
                )
            } else {
                t(lang, "client.local_not_checked")
            };

        let disk_caption = if self.dir.len() >= 2
            && self.dir.as_bytes()[0].is_ascii_alphabetic()
            && self.dir.as_bytes()[1] == b':'
        {
            format!(
                "{} · {}",
                t(lang, "client.stat_disk"),
                self.dir[..2].to_uppercase()
            )
        } else {
            t(lang, "client.stat_disk")
        };
        let disk_label = self
            .free_space
            .map(|b| tf(lang, "client.disk_free", &[("size", &format_bytes(b))]))
            .unwrap_or_else(|| "—".into());
        let selected_bytes_all: u64 = self
            .scan_report
            .as_ref()
            .map(|r| {
                r.files
                    .iter()
                    .filter(|f| self.selected_paths.contains(&f.path))
                    .map(|f| f.expected_size)
                    .sum()
            })
            .unwrap_or(0);
        let active_patch_bytes = self
            .scan_report
            .as_ref()
            .filter(|r| r.issue_count > 0 && self.selected_paths.len() == r.issue_count)
            .and_then(|r| r.patch_bytes)
            .filter(|&b| b > 0);
        let disk_sub = if let Some(pb) = active_patch_bytes {
            tf(
                lang,
                "client.disk_need_repair",
                &[("size", &format!("~{}", format_bytes(pb)))],
            )
        } else if self.scan_report.as_ref().is_some_and(|r| r.issue_count > 0) {
            tf(
                lang,
                "client.disk_need_repair",
                &[("size", &format_bytes(selected_bytes_all))],
            )
        } else if let Some(m) = &self.manifest {
            tf(
                lang,
                "client.disk_need_full",
                &[("size", &format_bytes(m.total_bytes))],
            )
        } else {
            String::new()
        };

        let (net_label, net_color) = if self.net_testing || self.network.is_none() {
            (t(lang, "client.net_testing"), p.text_faint)
        } else if let Some(n) = &self.network {
            let cc = n
                .country
                .clone()
                .unwrap_or_else(|| t(lang, "client.net_region_unknown"));
            let (ms, col) = match n.latency_ms {
                Some(m) if m < 80 => (format!("{m} ms"), p.success),
                Some(m) if m < 200 => (format!("{m} ms"), p.warning),
                Some(m) => (format!("{m} ms"), p.danger),
                None => (t(lang, "client.net_unreachable"), p.danger),
            };
            (format!("{cc} · {ms}"), col)
        } else {
            (t(lang, "client.net_testing"), p.text_faint)
        };

        let net_sub = self
            .network
            .as_ref()
            .map(|n| {
                if let Some(proxy) = &n.proxy {
                    tf(lang, "client.net_via_proxy", &[("proxy", proxy)])
                } else {
                    t(lang, "client.net_no_proxy")
                }
            })
            .unwrap_or_default();

        let offline_cached_at = self.manifest.as_ref().and_then(|m| m.cached_at.clone());

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .font_family(crate::ui::theme::ui_font_family(lang))
            .bg(p.bg)
            .text_color(p.text)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.manifest_menu_open || this.concurrency_menu_open {
                        this.manifest_menu_open = false;
                        this.concurrency_menu_open = false;
                        cx.notify();
                    }
                }),
            )
            // Custom draggable titlebar
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .h(px(34.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_1()
                            .h_full()
                            .px(px(16.0))
                            .window_control_area(WindowControlArea::Drag)
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(p.text_faint)
                            .child(t(lang, "client.title")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .id("cm-min")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(34.0))
                                    .h(px(34.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.surface_hover))
                                    .on_click(|_, window, _| window.minimize_window())
                                    .child(icons::icon("minus", 11.0).text_color(p.text_dim)),
                            )
                            .child(
                                div()
                                    .id("cm-close")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(34.0))
                                    .h(px(34.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.danger))
                                    .on_click(cx.listener(|this, _, window, _| {
                                        client_cmd::client_cancel(&this.rt.client_jobs);
                                        window.remove_window();
                                    }))
                                    .child(icons::icon("close", 11.0).text_color(p.text_dim)),
                            ),
                    ),
            )
            // Main body
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .p(px(16.0))
                    .gap(px(12.0))
                    // 4 Stat tiles
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(stat_tile_colored(
                                official_caption,
                                official_ver,
                                p.text,
                                official_sub,
                                &p,
                            ))
                            .child(stat_tile_colored(
                                t(lang, "client.stat_local"),
                                local_label,
                                local_color,
                                local_sub,
                                &p,
                            ))
                            .child(stat_tile_colored(
                                disk_caption,
                                disk_label,
                                p.text,
                                disk_sub,
                                &p,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .p(px(10.0))
                                    .gap(px(2.0))
                                    .rounded(px(10.0))
                                    .bg(p.tb_card)
                                    .border_1()
                                    .border_color(p.tb_border)
                                    .child(
                                        div()
                                            .whitespace_nowrap()
                                            .text_size(px(10.0))
                                            .text_color(p.text_faint)
                                            .child(t(lang, "client.stat_network")),
                                    )
                                    .child(
                                        div()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_size(px(13.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(net_color)
                                            .child(net_label),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_size(px(10.0))
                                                    .text_color(p.text_dim)
                                                    .child(net_sub),
                                            )
                                            .child(
                                                div()
                                                    .id("cm-net-retest")
                                                    .flex_shrink_0()
                                                    .whitespace_nowrap()
                                                    .text_size(px(10.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(if self.net_testing {
                                                        p.text_faint
                                                    } else {
                                                        p.accent
                                                    })
                                                    .cursor_pointer()
                                                    .hover(|s| s.opacity(0.8))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.retest_network(cx);
                                                    }))
                                                    .child(t(lang, "client.net_retest")),
                                            ),
                                    ),
                            ),
                    )
                    // Underline Tab strip + VPN & Reset network checkboxes (exact `ClientManagerApp.tsx`)
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(4.0))
                            .border_b_1()
                            .border_color(p.tb_border)
                            .child(
                                div()
                                    .id("cm-tab-verify")
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .border_b_2()
                                    .border_color(if self.tab == ManagerTab::Verify {
                                        p.accent
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if self.tab == ManagerTab::Verify {
                                        p.text
                                    } else {
                                        p.text_dim
                                    })
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(p.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if !this.preloading {
                                            this.tab = ManagerTab::Verify;
                                            cx.notify();
                                        }
                                    }))
                                    .child(t(lang, "client.tab_verify")),
                            )
                            .child(
                                div()
                                    .id("cm-tab-download")
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .border_b_2()
                                    .border_color(if self.tab == ManagerTab::Download {
                                        p.accent
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if self.tab == ManagerTab::Download {
                                        p.text
                                    } else {
                                        p.text_dim
                                    })
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(p.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if !this.preloading {
                                            this.tab = ManagerTab::Download;
                                            cx.notify();
                                        }
                                    }))
                                    .child(t(lang, "client.tab_download")),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(14.0))
                                    .pb(px(3.0))
                                    .child(
                                        widgets::checkbox(
                                            "cm-vpn",
                                            t(lang, "client.vpn"),
                                            self.vpn_enabled,
                                            &p,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                if this.busy || this.manifest_loading {
                                                    return;
                                                }
                                                let next = !this.vpn_enabled;
                                                this.vpn_enabled = next;
                                                this.config.webview_via_proxy = next;
                                                let _ = client_cmd::pref_set(
                                                    "client.gaming_vpn",
                                                    if next { "1" } else { "0" },
                                                    &this.rt,
                                                );
                                                let rt = this.rt.clone();
                                                let rt2 = rt.clone();
                                                rt.spawn(async move {
                                                    let _ = crate::commands::config::set_config(
                                                        "webviewViaProxy".to_string(),
                                                        if next { "true" } else { "false" }
                                                            .to_string(),
                                                        &rt2,
                                                    )
                                                    .await;
                                                });
                                                this.reload_manifest(cx);
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        widgets::checkbox(
                                            "cm-reset-net",
                                            t(lang, "client.reset"),
                                            self.confirm_reset_net,
                                            &p,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                if !this.busy && !this.manifest_loading {
                                                    this.confirm_reset_net =
                                                        !this.confirm_reset_net;
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    // Optional offline cached manifest notice (`ClientManagerApp.tsx`)
                    .when_some(offline_cached_at, |d, ts| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(8.0))
                                .bg(gpui::rgba(0xeab3081a))
                                .border_1()
                                .border_color(gpui::rgba(0xeab30855))
                                .text_size(px(11.0))
                                .text_color(p.warning)
                                .child(div().flex_1().min_w_0().child(tf(
                                    lang,
                                    "client.offline_manifest",
                                    &[("at", &ts)],
                                )))
                                .child(
                                    widgets::row_button(
                                        "cm-offline-refresh",
                                        t(lang, "client.manifest_refresh"),
                                        false,
                                        self.manifest_loading || self.busy,
                                        &p,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.reload_manifest(cx);
                                        },
                                    )),
                                ),
                        )
                    })
                    // Optional error / banner
                    .when_some(self.manifest_error.clone(), |d, err| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .bg(p.danger_soft)
                                .border_1()
                                .border_color(p.danger)
                                .text_size(px(11.5))
                                .text_color(p.danger)
                                .child(div().flex_1().min_w_0().child(err))
                                .child(
                                    widgets::row_button(
                                        "cm-retry-manifest",
                                        t(lang, "client.manifest_refresh"),
                                        true,
                                        false,
                                        &p,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.manifest_loading = true;
                                            this.manifest_error = None;
                                            this.bootstrap(cx);
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                    })
                    .when_some(self.banner_msg.clone(), |d, msg| {
                        d.child(
                            div()
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .bg(p.accent_soft)
                                .border_1()
                                .border_color(p.accent_border)
                                .text_size(px(11.5))
                                .text_color(p.accent)
                                .child(msg),
                        )
                    })
                    // Active tab content
                    .child(if self.tab == ManagerTab::Verify {
                        self.render_verify_tab(&p, cx).into_any_element()
                    } else {
                        self.render_download_tab(&p, cx).into_any_element()
                    }),
            )
            // Reset network confirm modal (`ClientManagerApp.tsx`)
            .when(self.confirm_reset_net, |d| {
                d.child(
                    widgets::modal_backdrop("cm-reset-net-modal").child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(400.0))
                            .p(px(18.0))
                            .gap(px(12.0))
                            .rounded(px(12.0))
                            .bg(p.tb_card)
                            .border_1()
                            .border_color(p.tb_border)
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(t(lang, "client.reset")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.text_dim)
                                    .child(t(lang, "client.reset_info")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap(px(8.0))
                                    .child(
                                        widgets::secondary_btn(
                                            "cm-rn-cancel",
                                            t(lang, "client.cancel"),
                                            &p,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.confirm_reset_net = false;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        widgets::danger_btn(
                                            "cm-rn-ok",
                                            t(lang, "client.reset_yes"),
                                            &p,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.confirm_reset_net = false;
                                                let rt = this.rt.clone();
                                                cx.spawn(async move |this, cx| {
                                                    let rt2 = rt.clone();
                                                    let r = rt
                                                        .spawn(async move {
                                                            client_cmd::client_reset_network(
                                                                &rt2.client_jobs,
                                                            )
                                                            .await
                                                        })
                                                        .await;
                                                    let _ = this.update(cx, |v, cx| {
                                                        let l = &v.config.language;
                                                        v.banner_msg = Some(match r {
                                                            Ok(Ok(())) => t(l, "client.reset_ok"),
                                                            Ok(Err(e)) => e.to_string(),
                                                            Err(e) => e.to_string(),
                                                        });
                                                        cx.notify();
                                                    });
                                                })
                                                .detach();
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            ),
                    ),
                )
            })
            // Remove extra files confirm modal (`ClientManagerApp.tsx`)
            .when(self.confirm_remove_extra, |d| {
                let count = self.selected_extra.len().to_string();
                d.child(
                    widgets::modal_backdrop("cm-rm-extra-modal").child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(400.0))
                            .p(px(18.0))
                            .gap(px(12.0))
                            .rounded(px(12.0))
                            .bg(p.tb_card)
                            .border_1()
                            .border_color(p.tb_border)
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(tf(
                                        lang,
                                        "client.extra_confirm_title",
                                        &[("count", &count)],
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.text_dim)
                                    .child(t(lang, "client.extra_confirm_body")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap(px(8.0))
                                    .child(
                                        widgets::secondary_btn(
                                            "cm-rm-cancel",
                                            t(lang, "common.cancel"),
                                            &p,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.confirm_remove_extra = false;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        widgets::danger_btn(
                                            "cm-rm-ok",
                                            t(lang, "client.extra_confirm_yes"),
                                            &p,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.confirm_remove_extra = false;
                                                let rt = this.rt.clone();
                                                let dir = this.dir.clone();
                                                let paths: Vec<String> =
                                                    this.selected_extra.iter().cloned().collect();
                                                cx.spawn(async move |this, cx| {
                                                    let rt2 = rt.clone();
                                                    let res = rt
                                                        .spawn(async move {
                                                            client_cmd::client_remove_extra(
                                                                dir,
                                                                paths,
                                                                &rt2.client_jobs,
                                                            )
                                                            .await
                                                        })
                                                        .await;
                                                    let _ = this.update(cx, |v, cx| {
                                                        if let Ok(Ok(rep)) = res {
                                                            v.banner_msg = Some(tf(
                                                                &v.config.language,
                                                                "client.extra_removed",
                                                                &[
                                                                    (
                                                                        "count",
                                                                        &rep.removed
                                                                            .len()
                                                                            .to_string(),
                                                                    ),
                                                                    (
                                                                        "size",
                                                                        &format_bytes(rep.bytes),
                                                                    ),
                                                                ],
                                                            ));
                                                            v.selected_extra.clear();
                                                            v.start_scan(cx);
                                                        }
                                                        cx.notify();
                                                    });
                                                })
                                                .detach();
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            ),
                    ),
                )
            })
    }
}

impl ClientManagerView {
    fn render_verify_tab(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let outdated = self
            .local_version
            .as_ref()
            .is_some_and(|lv| !lv.matches_official);
        let shortfall = if self.phase == ManagerPhase::Downloading {
            self.progress
                .as_ref()
                .map(|pr| pr.space_shortfall)
                .unwrap_or(0)
        } else {
            0
        };
        let patch_apply = if self.phase == ManagerPhase::Downloading {
            self.progress
                .as_ref()
                .and_then(|pr| pr.patch_apply.as_ref())
        } else {
            None
        };
        let patch = if self.phase == ManagerPhase::Downloading {
            self.progress
                .as_ref()
                .and_then(|pr| pr.active.iter().find(|f| f.path.ends_with(".patch")))
        } else {
            None
        };

        let format_byte_speed_eta = |done: u64, total: u64| -> String {
            if self.busy && !self.paused && total > 0 && self.rate_bps > 1.0 {
                let rate_str = tf(
                    lang,
                    "client.rate",
                    &[("rate", &format_bytes(self.rate_bps as u64))],
                );
                let left = total.saturating_sub(done);
                if left > 0 {
                    let eta = format_duration(left as f64 / self.rate_bps);
                    format!(
                        " · {rate_str} · {}",
                        tf(lang, "client.eta", &[("time", &eta)])
                    )
                } else {
                    format!(" · {rate_str}")
                }
            } else {
                String::new()
            }
        };

        let counted = self
            .progress
            .as_ref()
            .map(|pr| {
                let speed_eta = if self.busy && !self.paused {
                    if pr.bytes_total > 0 && self.rate_bps > 1.0 {
                        format_byte_speed_eta(pr.bytes_done, pr.bytes_total)
                    } else if pr.bytes_total == 0 && pr.total > pr.done && self.count_rate > 0.5 {
                        let left = pr.total - pr.done;
                        let eta = format_duration(left as f64 / self.count_rate);
                        format!(" · {}", tf(lang, "client.eta", &[("time", &eta)]))
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };
                if pr.bytes_total > 0 {
                    format!(
                        "{} / {} · {} / {}{}",
                        pr.done,
                        pr.total,
                        format_bytes(pr.bytes_done),
                        format_bytes(pr.bytes_total),
                        speed_eta
                    )
                } else {
                    format!("{} / {}{}", pr.done, pr.total, speed_eta)
                }
            })
            .unwrap_or_default();

        let (prog_headline, prog_detail, prog_tone, prog_file): (
            String,
            String,
            ProgressTone,
            Option<String>,
        ) = if self.phase == ManagerPhase::Loading
            || (self.manifest_loading && self.manifest_attempt.is_some())
        {
            (
                self.manifest_attempt
                    .clone()
                    .unwrap_or_else(|| t(lang, "client.loading_manifest")),
                String::new(),
                ProgressTone::Busy,
                None,
            )
        } else if self.busy && self.paused {
            let (detail, file) = if let Some(pa) = patch_apply {
                let shown_bytes = pa.bytes_done.min(pa.bytes_total);
                let shown_files = pa.files_done.min(pa.files_total);
                let d = if pa.indexing || pa.files_total == 0 {
                    format!(
                        "{} / {}",
                        format_bytes(shown_bytes),
                        format_bytes(pa.bytes_total)
                    )
                } else {
                    format!(
                        "{} / {} · {} / {}",
                        shown_files,
                        pa.files_total,
                        format_bytes(shown_bytes),
                        format_bytes(pa.bytes_total)
                    )
                };
                (d, (!pa.current.is_empty()).then(|| pa.current.clone()))
            } else if let Some(pa) = patch {
                (
                    format!("{} / {}", format_bytes(pa.done), format_bytes(pa.total)),
                    self.progress
                        .as_ref()
                        .map(|pr| pr.current.clone())
                        .filter(|s| !s.is_empty()),
                )
            } else {
                (
                    counted.clone(),
                    self.progress
                        .as_ref()
                        .map(|pr| pr.current.clone())
                        .filter(|s| !s.is_empty()),
                )
            };
            (t(lang, "client.paused"), detail, ProgressTone::Warn, file)
        } else if self.preloading {
            (
                t(lang, "client.preload"),
                counted.clone(),
                ProgressTone::Busy,
                None,
            )
        } else if self.phase == ManagerPhase::Scanning {
            (
                t(lang, "client.scanning"),
                counted.clone(),
                ProgressTone::Busy,
                self.progress
                    .as_ref()
                    .map(|pr| pr.current.clone())
                    .filter(|s| !s.is_empty()),
            )
        } else if self.phase == ManagerPhase::Downloading {
            if shortfall > 0 {
                (
                    tf(
                        lang,
                        "client.space_waiting",
                        &[("size", &format_bytes(shortfall))],
                    ),
                    t(lang, "client.space_resume"),
                    ProgressTone::Warn,
                    None,
                )
            } else {
                let space_limited = self.progress.as_ref().is_some_and(|pr| pr.space_limited);
                let active_len = self
                    .progress
                    .as_ref()
                    .map(|pr| pr.active.len())
                    .unwrap_or(0);
                let headline = if space_limited {
                    tf(
                        lang,
                        "client.space_limited",
                        &[
                            ("count", &active_len.to_string()),
                            ("max", &self.concurrency.to_string()),
                        ],
                    )
                } else if let Some(pa) = patch_apply {
                    if pa.indexing {
                        t(lang, "client.indexing_patch")
                    } else {
                        t(lang, "client.applying")
                    }
                } else if patch.is_some_and(|pa| pa.total > 0 && pa.done == pa.total) {
                    t(lang, "client.applying")
                } else {
                    t(lang, "client.downloading")
                };
                let (detail, file) = if let Some(pa) = patch_apply {
                    let shown_bytes = pa.bytes_done.min(pa.bytes_total);
                    let shown_files = pa.files_done.min(pa.files_total);
                    let speed_eta = if pa.bytes_total > 0 && shown_bytes < pa.bytes_total {
                        format_byte_speed_eta(shown_bytes, pa.bytes_total)
                    } else {
                        String::new()
                    };
                    let d = if pa.indexing || pa.files_total == 0 {
                        format!(
                            "{} / {}{}",
                            format_bytes(shown_bytes),
                            format_bytes(pa.bytes_total),
                            speed_eta
                        )
                    } else {
                        format!(
                            "{} / {} · {} / {}{}",
                            shown_files,
                            pa.files_total,
                            format_bytes(shown_bytes),
                            format_bytes(pa.bytes_total),
                            speed_eta
                        )
                    };
                    (d, (!pa.current.is_empty()).then(|| pa.current.clone()))
                } else if let Some(pa) = patch {
                    let speed_eta = if pa.total > 0 && pa.done < pa.total {
                        format_byte_speed_eta(pa.done, pa.total)
                    } else {
                        String::new()
                    };
                    (
                        format!(
                            "{} / {}{}",
                            format_bytes(pa.done),
                            format_bytes(pa.total),
                            speed_eta
                        ),
                        self.progress
                            .as_ref()
                            .map(|pr| pr.current.clone())
                            .filter(|s| !s.is_empty()),
                    )
                } else {
                    (
                        counted.clone(),
                        self.progress
                            .as_ref()
                            .map(|pr| pr.current.clone())
                            .filter(|s| !s.is_empty()),
                    )
                };
                (headline, detail, ProgressTone::Busy, file)
            }
        } else if let Some(ref outcome) = self.download_outcome {
            if outcome.cancelled {
                (
                    tf(
                        lang,
                        "client.download_stopped",
                        &[
                            ("written", &outcome.written.to_string()),
                            ("total", &outcome.requested.to_string()),
                        ],
                    ),
                    t(lang, "client.rescan_hint"),
                    ProgressTone::Warn,
                    None,
                )
            } else if outcome.failures.is_empty() {
                (
                    tf(
                        lang,
                        "client.download_done",
                        &[("count", &outcome.written.to_string())],
                    ),
                    t(lang, "client.rescan_hint"),
                    ProgressTone::Ok,
                    None,
                )
            } else {
                (
                    tf(
                        lang,
                        "client.download_failed_some",
                        &[
                            ("written", &outcome.written.to_string()),
                            ("failed", &outcome.failures.len().to_string()),
                        ],
                    ),
                    outcome
                        .failures
                        .first()
                        .map(|f| f.error.clone())
                        .unwrap_or_default(),
                    ProgressTone::Warn,
                    None,
                )
            }
        } else if let Some(ref rep) = self.scan_report {
            if rep.cancelled {
                (
                    t(lang, "client.scan_cancelled_title"),
                    tf(
                        lang,
                        "client.scan_cancelled_body",
                        &[
                            ("done", &rep.files.len().to_string()),
                            ("total", &rep.total_files.to_string()),
                        ],
                    ),
                    ProgressTone::Warn,
                    None,
                )
            } else if rep.issue_count == 0 {
                (
                    t(lang, "client.all_good"),
                    counted.clone(),
                    ProgressTone::Ok,
                    None,
                )
            } else {
                let detail = if rep.patch_bytes == Some(0)
                    && self
                        .manifest
                        .as_ref()
                        .and_then(|m| m.cached_patch)
                        .is_some()
                {
                    let sz = self
                        .manifest
                        .as_ref()
                        .and_then(|m| m.cached_patch)
                        .unwrap_or(0);
                    tf(lang, "client.preload_apply", &[("size", &format_bytes(sz))])
                } else if let Some(pb) = rep
                    .patch_bytes
                    .filter(|&b| b > 0 && self.selected_paths.len() == rep.issue_count)
                {
                    tf(
                        lang,
                        "client.patch_plan",
                        &[
                            ("patch", &format_bytes(pb)),
                            ("size", &format_bytes(rep.bytes_to_fetch)),
                        ],
                    )
                } else {
                    let ver = self
                        .manifest
                        .as_ref()
                        .map(|m| m.full_version.clone().unwrap_or_else(|| m.version.clone()))
                        .unwrap_or_default();
                    tf(
                        lang,
                        "client.what_changed",
                        &[
                            ("count", &rep.issue_count.to_string()),
                            ("size", &format_bytes(rep.bytes_to_fetch)),
                            ("version", &ver),
                        ],
                    )
                };
                (
                    tf(
                        lang,
                        "client.needs_repair",
                        &[("count", &rep.issue_count.to_string())],
                    ),
                    detail,
                    ProgressTone::Warn,
                    None,
                )
            }
        } else {
            (
                t(lang, "client.ready"),
                t(lang, "client.ready_hint"),
                ProgressTone::Busy,
                None,
            )
        };

        let fraction: f32 = if self.preloading {
            self.progress
                .as_ref()
                .filter(|pr| pr.bytes_total > 0)
                .map(|pr| (pr.bytes_done as f64 / pr.bytes_total as f64) as f32)
                .unwrap_or(0.0)
        } else if let Some(pa) = patch_apply {
            if pa.bytes_total > 0 {
                (pa.bytes_done.min(pa.bytes_total) as f64 / pa.bytes_total as f64) as f32
            } else if pa.files_total > 0 {
                (pa.files_done.min(pa.files_total) as f64 / pa.files_total as f64) as f32
            } else {
                0.0
            }
        } else if let Some(pa) = patch {
            if pa.total > 0 {
                (pa.done as f64 / pa.total as f64) as f32
            } else {
                0.0
            }
        } else if self.phase == ManagerPhase::Scanned || self.phase == ManagerPhase::Done {
            1.0
        } else if let Some(pr) = &self.progress {
            if pr.bytes_total > 0 {
                (pr.bytes_done as f64 / pr.bytes_total as f64) as f32
            } else if pr.total > 0 {
                (pr.done as f64 / pr.total as f64) as f32
            } else {
                0.0
            }
        } else {
            0.0
        };
        let pct = (fraction * 100.0).clamp(0.0, 100.0);
        let prog_bar_fill = match prog_tone {
            ProgressTone::Busy => p.accent_gradient(),
            ProgressTone::Ok => gpui::linear_gradient(
                90.0,
                gpui::linear_color_stop(rgb(0x22c55e), 0.0),
                gpui::linear_color_stop(rgb(0x16a34a), 1.0),
            ),
            ProgressTone::Warn => gpui::linear_gradient(
                90.0,
                gpui::linear_color_stop(rgb(0xeab308), 0.0),
                gpui::linear_color_stop(rgb(0xca8a04), 1.0),
            ),
        };

        let (all_cnt, issue_cnt, ok_cnt, extra_cnt) = self
            .scan_report
            .as_ref()
            .map(|r| {
                (
                    r.total_files,
                    r.issue_count,
                    r.ok_files,
                    r.extra_files.len(),
                )
            })
            .unwrap_or((0, 0, 0, 0));
        let failed_cnt = self.failed_paths.len();

        let selected_bytes: u64 = self
            .scan_report
            .as_ref()
            .map(|r| {
                r.files
                    .iter()
                    .filter(|f| self.selected_paths.contains(&f.path))
                    .map(|f| f.expected_size)
                    .sum()
            })
            .unwrap_or(0);
        let has_work = issue_cnt > 0;

        let rows: Vec<(String, String, u64, bool, bool, bool)> =
            match (&self.scan_report, self.filter) {
                (Some(rep), FileFilter::Extra) => rep
                    .extra_files
                    .iter()
                    .filter(|f| {
                        self.search_query.is_empty()
                            || f.to_lowercase().contains(&self.search_query)
                    })
                    .take(300)
                    .map(|f| {
                        (
                            f.clone(),
                            t(lang, "client.filter_extra"),
                            0u64,
                            self.selected_extra.contains(f),
                            true,
                            false,
                        )
                    })
                    .collect(),
                (Some(rep), filter) => rep
                    .files
                    .iter()
                    .filter(|f| match filter {
                        FileFilter::All => true,
                        FileFilter::Issues => f.is_issue(),
                        FileFilter::Ok => !f.is_issue(),
                        FileFilter::Failed => self.failed_paths.contains(&f.path),
                        FileFilter::Extra => false,
                    })
                    .filter(|f| {
                        self.search_query.is_empty()
                            || f.path.to_lowercase().contains(&self.search_query)
                    })
                    .take(300)
                    .map(|f| {
                        let (st, is_err) = if let Some(live) = self.live_file_states.get(&f.path) {
                            if live == "downloading" {
                                (t(lang, "client.status_downloading"), false)
                            } else if live == "done" {
                                (t(lang, "client.status_repaired"), false)
                            } else {
                                (t(lang, "client.status_failed"), true)
                            }
                        } else {
                            match f.kind {
                                None => (format!("✓ {}", t(lang, "client.status_ok")), false),
                                Some(IssueKind::Missing) => (t(lang, "client.issue_missing"), true),
                                Some(IssueKind::Unreadable) => {
                                    (t(lang, "client.issue_unreadable"), true)
                                }
                                Some(IssueKind::Outdated) => {
                                    (t(lang, "client.issue_outdated"), true)
                                }
                                Some(IssueKind::SizeMismatch) | Some(IssueKind::HashMismatch) => (
                                    t(
                                        lang,
                                        if outdated {
                                            "client.issue_outdated"
                                        } else {
                                            "client.issue_damaged"
                                        },
                                    ),
                                    true,
                                ),
                            }
                        };
                        (
                            f.path.clone(),
                            st,
                            f.expected_size,
                            self.selected_paths.contains(&f.path),
                            f.is_issue(),
                            is_err,
                        )
                    })
                    .collect(),
                (None, _) => vec![],
            };

        let preload_offer = self.manifest.as_ref().and_then(|m| m.preload.clone());
        let manifest_url = self
            .manifest
            .as_ref()
            .map(|m| m.manifest_url.clone())
            .filter(|u| !u.is_empty());
        let has_non_missing_issue = self.scan_report.as_ref().is_some_and(|r| {
            r.issue_count > 0
                && r.files
                    .iter()
                    .any(|f| matches!(f.kind, Some(k) if k != IssueKind::Missing))
        });

        // Build folder tree & visible selectable paths for List / Folder views + Select All
        let selectable_visible: Vec<String> = rows
            .iter()
            .filter(|(_, _, _, _, sel, _)| *sel)
            .map(|(p, _, _, _, _, _)| p.clone())
            .collect();
        let all_visible_selected = !selectable_visible.is_empty()
            && selectable_visible.iter().all(|path| {
                if self.filter == FileFilter::Extra {
                    self.selected_extra.contains(path)
                } else {
                    self.selected_paths.contains(path)
                }
            });

        let mut tree_root = FolderTreeNode::default();
        let mut all_tree_dirs = HashSet::new();
        let mut flat_tree: Vec<FlatTreeRow> = Vec::new();
        if self.view_mode == FileViewMode::Folder {
            for (i, (path, _, _, _, _, is_err)) in rows.iter().enumerate() {
                tree_root.insert(path, i, *is_err);
            }
            tree_root.collect_dir_paths(&mut all_tree_dirs);
            flatten_tree(&tree_root, 0, &self.expanded_dirs, &mut flat_tree);
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(10.0))
            // Folder picker row (`ClientManagerApp.tsx`)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.text_dim)
                                    .child(t(lang, "client.folder_label")),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(8.0))
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.tb_border)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .font_family("Consolas")
                                    .text_size(px(11.0))
                                    .text_color(if self.dir.is_empty() {
                                        p.text_faint
                                    } else {
                                        p.text_dim
                                    })
                                    .child(if self.dir.is_empty() {
                                        t(lang, "client.folder_hint")
                                    } else {
                                        self.dir.clone()
                                    }),
                            )
                            .child(
                                widgets::row_button(
                                    "cm-browse",
                                    t(lang, "client.browse"),
                                    false,
                                    self.busy,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.busy {
                                        return;
                                    }
                                    let rt = this.rt.clone();
                                    let cur = (!this.dir.is_empty()).then(|| this.dir.clone());
                                    cx.spawn(async move |this, cx| {
                                        let picked = rt
                                            .spawn(async move {
                                                client_cmd::client_pick_folder(cur, None).await
                                            })
                                            .await
                                            .ok()
                                            .flatten();
                                        if let Some(dir) = picked {
                                            let _ = this.update(cx, |v, cx| {
                                                v.dir = dir;
                                                v.refresh_local_and_network(cx);
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .detach();
                                })),
                            ),
                    )
                    // Sub-row right beneath folder bar (exact `ClientManagerApp.tsx`: note + small dropdown + 10px underline links)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(10.0))
                                    .text_color(p.text_faint)
                                    .child(t(
                                        lang,
                                        if outdated {
                                            "client.major"
                                        } else {
                                            "client.folder_note"
                                        },
                                    )),
                            )
                            // Compact manifest source dropdown (`size="sm"`)
                            .child(
                                div()
                                    .relative()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .whitespace_nowrap()
                                            .text_size(px(10.0))
                                            .text_color(p.text_faint)
                                            .child(t(lang, "client.manifest_source")),
                                    )
                                    .child(
                                        div()
                                            .id("cm-src-dropdown")
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .h(px(21.0))
                                            .px(px(7.0))
                                            .rounded(px(5.0))
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(if self.manifest_menu_open {
                                                p.accent
                                            } else {
                                                p.tb_border
                                            })
                                            .text_size(px(10.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(p.text_dim)
                                            .when(!(self.busy || self.manifest_loading), |d| {
                                                d.cursor_pointer()
                                                    .hover(|s| s.bg(p.surface_hover).text_color(p.text))
                                            })
                                            .when(self.busy || self.manifest_loading, |d| {
                                                d.opacity(0.5)
                                            })
                                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if !(this.busy || this.manifest_loading) {
                                                    this.manifest_menu_open =
                                                        !this.manifest_menu_open;
                                                    this.concurrency_menu_open = false;
                                                    cx.notify();
                                                }
                                            }))
                                            .child(t(
                                                lang,
                                                match self.manifest_mode.as_str() {
                                                    "beanfun" => "client.manifest_source_beanfun",
                                                    "catalog" => "client.manifest_source_catalog",
                                                    _ => "client.manifest_source_auto",
                                                },
                                            ))
                                            .child(
                                                icons::icon("chevron-down", 9.0)
                                                    .text_color(p.text_faint),
                                            ),
                                    )
                                    .when(self.manifest_menu_open, |d| {
                                        d.child(
                                            gpui::deferred(
                                                div()
                                                    .absolute()
                                                    .top(px(24.0))
                                                    .right_0()
                                                    .min_w(px(110.0))
                                                    .py(px(3.0))
                                                    .rounded(px(7.0))
                                                    .bg(p.tb_card)
                                                    .border_1()
                                                    .border_color(p.tb_border)
                                                    .shadow_lg()
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        |_, _, cx| cx.stop_propagation(),
                                                    )
                                                    .children(
                                                        [
                                                            ("auto", "client.manifest_source_auto"),
                                                            (
                                                                "beanfun",
                                                                "client.manifest_source_beanfun",
                                                            ),
                                                            (
                                                                "catalog",
                                                                "client.manifest_source_catalog",
                                                            ),
                                                        ]
                                                        .into_iter()
                                                        .map(|(val, key)| {
                                                            let active = self.manifest_mode == val;
                                                            let val_s = val.to_string();
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "cm-src-opt-{val}"
                                                                )))
                                                                .flex()
                                                                .items_center()
                                                                .justify_between()
                                                                .gap(px(8.0))
                                                                .px(px(9.0))
                                                                .py(px(5.0))
                                                                .text_size(px(10.5))
                                                                .font_weight(if active {
                                                                    gpui::FontWeight::SEMIBOLD
                                                                } else {
                                                                    gpui::FontWeight::NORMAL
                                                                })
                                                                .text_color(if active {
                                                                    p.accent
                                                                } else {
                                                                    p.text_dim
                                                                })
                                                                .cursor_pointer()
                                                                .hover(|s| {
                                                                    s.bg(p.surface_hover)
                                                                        .text_color(p.text)
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.manifest_menu_open =
                                                                            false;
                                                                        if this.manifest_mode
                                                                            != val_s
                                                                        {
                                                                            this.manifest_mode =
                                                                                val_s.clone();
                                                                            let _ = client_cmd::pref_set(
                                                                                "client.manifest_mode",
                                                                                &val_s,
                                                                                &this.rt,
                                                                            );
                                                                            this.reload_manifest(
                                                                                cx,
                                                                            );
                                                                        }
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child(t(lang, key))
                                                                .when(active, |d| {
                                                                    d.child(
                                                                        icons::icon("check", 10.0)
                                                                            .text_color(p.accent),
                                                                    )
                                                                })
                                                        }),
                                                    ),
                                            )
                                            .with_priority(20),
                                        )
                                    }),
                            )
                            // Compact 10px underline text link: 測試來源 (exact `ClientManagerApp.tsx`)
                            .child(
                                div()
                                    .id("cm-test-src")
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(4.0))
                                    .pb(px(1.0))
                                    .border_b_1()
                                    .border_color(if self.testing_sources || self.busy {
                                        gpui::transparent_black()
                                    } else {
                                        p.text_faint
                                    })
                                    .whitespace_nowrap()
                                    .text_size(px(10.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.text_dim)
                                    .when(!(self.busy || self.testing_sources), |d| {
                                        d.cursor_pointer()
                                            .hover(|s| s.text_color(p.accent).border_color(p.accent))
                                    })
                                    .when(self.busy || self.testing_sources, |d| d.opacity(0.55))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.busy || this.testing_sources {
                                            return;
                                        }
                                        this.testing_sources = true;
                                        let rt = this.rt.clone();
                                        cx.spawn(async move |this, cx| {
                                            let rt2 = rt.clone();
                                            let res = rt
                                                .spawn(async move {
                                                    client_cmd::client_test_sources(&rt2).await
                                                })
                                                .await;
                                            let _ = this.update(cx, |v, cx| {
                                                v.testing_sources = false;
                                                if let Ok(Ok(st)) = res {
                                                    let any_ok = st.results.iter().any(|r| r.ok);
                                                    let need_reload = v.manifest.is_none()
                                                        || v.manifest
                                                            .as_ref()
                                                            .is_some_and(|m| m.cached_at.is_some());
                                                    v.source_tests = Some(st);
                                                    if any_ok && need_reload {
                                                        v.reload_manifest(cx);
                                                    }
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                        cx.notify();
                                    }))
                                    .when(self.testing_sources, |d| {
                                        d.child(crate::ui::anim::spinner(
                                            "cm-test-src-spin",
                                            9.5,
                                            p.accent,
                                        ))
                                    })
                                    .child(if self.testing_sources {
                                        t(lang, "client.source_testing")
                                    } else {
                                        t(lang, "client.source_test")
                                    }),
                            )
                            // Compact 10px underline text link: 開啟清單 (exact `ClientManagerApp.tsx`)
                            .when_some(manifest_url, |d, url| {
                                d.child(
                                    div()
                                        .id("cm-open-manifest")
                                        .flex_shrink_0()
                                        .pb(px(1.0))
                                        .border_b_1()
                                        .border_color(p.text_faint)
                                        .whitespace_nowrap()
                                        .text_size(px(10.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(p.text_dim)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(p.accent).border_color(p.accent))
                                        .on_click(move |_, _, _| {
                                            let _ = sys_cmd::open_external(&url);
                                        })
                                        .child(t(lang, "client.manifest_open")),
                                )
                            }),
                    )
                    .when_some(self.source_tests.as_ref(), |d, st| {
                        let mut parts: Vec<String> = st
                            .results
                            .iter()
                            .map(|r| {
                                let src = t(
                                    lang,
                                    match r.source {
                                        ManifestSource::Beanfun => "client.manifest_source_beanfun",
                                        ManifestSource::Catalog => "client.manifest_source_catalog",
                                    },
                                );
                                if r.ok {
                                    let sec = format!("{:.1}", r.millis as f64 / 1000.0);
                                    format!(
                                        "{src} ✓ {}",
                                        tf(lang, "client.source_seconds", &[("seconds", &sec)])
                                    )
                                } else {
                                    format!("{src} ✗ {}", t(lang, "client.source_failed"))
                                }
                            })
                            .collect();
                        if self.manifest_mode == "auto" {
                            let first_src = t(
                                lang,
                                match st.first {
                                    ManifestSource::Beanfun => "client.manifest_source_beanfun",
                                    ManifestSource::Catalog => "client.manifest_source_catalog",
                                },
                            );
                            parts.push(tf(lang, "client.source_first", &[("source", &first_src)]));
                        }
                        d.child(
                            div()
                                .flex()
                                .justify_end()
                                .text_size(px(10.0))
                                .text_color(p.text_dim)
                                .child(parts.join(" · ")),
                        )
                    }),
            )
            // Preload banner if available (ready / resume / download states)
            .when_some(preload_offer, |d, offer| {
                let staged = offer.saved >= offer.size && offer.size > 0;
                let msg = tf(
                    lang,
                    if staged {
                        "client.preload_ready"
                    } else {
                        "client.preload_hint"
                    },
                    &[
                        ("version", &offer.target.to_string()),
                        ("size", &format_bytes(offer.size)),
                    ],
                );
                let btn_label = if offer.saved > 0 {
                    format!(
                        "{} · {} / {}",
                        t(lang, "client.resume"),
                        format_bytes(offer.saved),
                        format_bytes(offer.size)
                    )
                } else {
                    t(lang, "client.preload")
                };
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.tb_border)
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(11.0))
                                .text_color(if staged { p.success } else { p.text })
                                .child(msg),
                        )
                        .when(!staged, |d| {
                            d.child(
                                widgets::primary_btn("cm-preload", btn_label, p, self.busy)
                                    .h(px(28.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_download(true, cx);
                                    })),
                            )
                        }),
                )
            })
            // Prominent Official Delta Patch callout card — makes it unmistakable
            // that upgrading an older client downloads ONLY the small official patch
            // instead of re-downloading the full ~76 GB game.
            .when_some(
                self.scan_report
                    .as_ref()
                    .filter(|r| {
                        !self.busy
                            && !r.cancelled
                            && r.issue_count > 0
                            && self.selected_paths.len() == r.issue_count
                    })
                    .and_then(|r| {
                        if r.patch_bytes == Some(0) {
                            self.manifest
                                .as_ref()
                                .and_then(|m| m.cached_patch)
                                .map(|sz| (sz, r.bytes_to_fetch, true))
                        } else {
                            r.patch_bytes
                                .filter(|&b| b > 0)
                                .map(|pb| (pb, r.bytes_to_fetch, false))
                        }
                    }),
                |d, (patch_sz, total_sz, is_cached)| {
                    let saved = total_sz.saturating_sub(patch_sz);
                    let patch_str = format_bytes(patch_sz);
                    let total_str = format_bytes(total_sz);
                    let saved_str = format_bytes(saved);
                    let pill = if is_cached {
                        tf(lang, "client.patch_banner_cached_pill", &[("patch", &patch_str)])
                    } else {
                        tf(
                            lang,
                            "client.patch_banner_pill",
                            &[("patch", &patch_str), ("saved", &saved_str)],
                        )
                    };
                    let body = if is_cached {
                        tf(
                            lang,
                            "client.patch_banner_cached_body",
                            &[("patch", &patch_str), ("total", &total_str)],
                        )
                    } else {
                        tf(
                            lang,
                            "client.patch_banner_body",
                            &[("patch", &patch_str), ("total", &total_str)],
                        )
                    };
                    d.child(
                        div()
                            .flex()
                            .items_stretch()
                            .gap(px(12.0))
                            .px(px(14.0))
                            .py(px(11.0))
                            .rounded(px(10.0))
                            .bg(gpui::rgba(0x22c55e16))
                            .border_1()
                            .border_color(gpui::rgba(0x22c55e55))
                            .child(
                                div()
                                    .w(px(3.5))
                                    .flex_shrink_0()
                                    .rounded(px(99.0))
                                    .bg(rgb(0x22c55e)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        icons::icon("check", 14.0)
                                                            .text_color(rgb(0x22c55e)),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .font_weight(gpui::FontWeight::BOLD)
                                                            .text_color(p.text)
                                                            .child(t(
                                                                lang,
                                                                "client.patch_banner_title",
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px(px(9.0))
                                                    .py(px(3.0))
                                                    .rounded(px(99.0))
                                                    .bg(gpui::rgba(0x22c55e28))
                                                    .border_1()
                                                    .border_color(gpui::rgba(0x22c55e66))
                                                    .font_family("Consolas")
                                                    .text_size(px(11.0))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(rgb(0x22c55e))
                                                    .child(pill),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .line_height(px(17.0))
                                            .text_color(p.text_dim)
                                            .child(body),
                                    ),
                            ),
                    )
                },
            )
            // Progress bar (matches original `ClientManagerApp.tsx` `Progress` component)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(prog_headline),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_family("Consolas")
                                    .text_size(px(11.0))
                                    .text_color(p.text_dim)
                                    .child(format!("{pct:.0}%")),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.0))
                            .rounded(px(99.0))
                            .bg(p.surface_hover)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(pct / 100.0))
                                    .bg(prog_bar_fill)
                                    .rounded(px(99.0)),
                            ),
                    )
                    .child(
                        div()
                            .h(px(16.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_family("Consolas")
                            .text_size(px(10.0))
                            .text_color(p.text_faint)
                            .child(prog_detail),
                    )
                    .when_some(prog_file, |d, path| {
                        let split_idx = path.rfind(['/', '\\']).map(|i| i + 1).unwrap_or(0);
                        let (dir_part, name_part) = path.split_at(split_idx);
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .h(px(16.0))
                                .overflow_hidden()
                                .font_family("Consolas")
                                .text_size(px(10.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_color(p.text_faint)
                                        .child(dir_part.to_string()),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(p.text_dim)
                                        .child(name_part.to_string()),
                                ),
                        )
                    }),
            )
            // Blue mismatch tip (`ClientManagerApp.tsx`)
            .when(has_non_missing_issue, |d| {
                d.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(0x60a5fa))
                        .child(t(lang, "client.mismatch_note")),
                )
            })
            // Filter chips + Search
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                filter_chip(
                                    "flt-all",
                                    format!("{} ({all_cnt})", t(lang, "client.filter_all")),
                                    self.filter == FileFilter::All,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.filter = FileFilter::All;
                                    cx.notify();
                                })),
                            )
                            .child(
                                filter_chip(
                                    "flt-iss",
                                    format!("{} ({issue_cnt})", t(lang, "client.filter_issues")),
                                    self.filter == FileFilter::Issues,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.filter = FileFilter::Issues;
                                    cx.notify();
                                })),
                            )
                            .child(
                                filter_chip(
                                    "flt-ok",
                                    format!("{} ({ok_cnt})", t(lang, "client.filter_ok")),
                                    self.filter == FileFilter::Ok,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.filter = FileFilter::Ok;
                                    cx.notify();
                                })),
                            )
                            .when(failed_cnt > 0, |d| {
                                d.child(
                                    filter_chip(
                                        "flt-fail",
                                        format!("{} ({failed_cnt})", t(lang, "client.filter_failed")),
                                        self.filter == FileFilter::Failed,
                                        p,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.filter = FileFilter::Failed;
                                        cx.notify();
                                    })),
                                )
                            })
                            .child(
                                filter_chip(
                                    "flt-ext",
                                    format!("{} ({extra_cnt})", t(lang, "client.filter_extra")),
                                    self.filter == FileFilter::Extra,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.filter = FileFilter::Extra;
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(6.0))
                            .when(!selectable_visible.is_empty(), |d| {
                                let sel_vis = selectable_visible.clone();
                                let is_extra_mode = self.filter == FileFilter::Extra;
                                d.child(
                                    widgets::row_button(
                                        "cm-select-all",
                                        t(lang, "client.select_all"),
                                        all_visible_selected,
                                        self.busy,
                                        p,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let set = if is_extra_mode {
                                            &mut this.selected_extra
                                        } else {
                                            &mut this.selected_paths
                                        };
                                        if all_visible_selected {
                                            for path in &sel_vis {
                                                set.remove(path);
                                            }
                                        } else {
                                            for path in &sel_vis {
                                                set.insert(path.clone());
                                            }
                                        }
                                        cx.notify();
                                    })),
                                )
                            })
                            .when(
                                self.filter == FileFilter::Extra && !self.selected_extra.is_empty(),
                                |d| {
                                    d.child(
                                        widgets::danger_btn(
                                            "cm-del-extra",
                                            tf(
                                                lang,
                                                "client.extra_remove",
                                                &[("count", &self.selected_extra.len().to_string())],
                                            ),
                                            p,
                                        )
                                        .h(px(28.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm_remove_extra = true;
                                            cx.notify();
                                        })),
                                    )
                                },
                            )
                            // List / Folder view mode toggle (`VerifyPanel.tsx`)
                            .child(widgets::segmented_box(
                                p,
                                vec![
                                    widgets::segmented_item(
                                        "cm-view-list",
                                        t(lang, "client.view_list"),
                                        self.view_mode == FileViewMode::List,
                                        true,
                                        p,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.view_mode = FileViewMode::List;
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                                    widgets::segmented_item(
                                        "cm-view-folder",
                                        t(lang, "client.view_folder"),
                                        self.view_mode == FileViewMode::Folder,
                                        false,
                                        p,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.view_mode = FileViewMode::Folder;
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                                ],
                            ))
                            .when(
                                self.view_mode == FileViewMode::Folder && !all_tree_dirs.is_empty(),
                                |d| {
                                    let all_dirs_c = all_tree_dirs.clone();
                                    let any_collapsed =
                                        all_dirs_c.iter().any(|d| !self.expanded_dirs.contains(d));
                                    d.child(
                                        widgets::row_button(
                                            "cm-expand-toggle",
                                            t(
                                                lang,
                                                if any_collapsed {
                                                    "client.expand_all"
                                                } else {
                                                    "client.collapse_all"
                                                },
                                            ),
                                            false,
                                            false,
                                            p,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if any_collapsed {
                                                this.expanded_dirs = all_dirs_c.clone();
                                            } else {
                                                this.expanded_dirs.clear();
                                            }
                                            cx.notify();
                                        })),
                                    )
                                },
                            )
                            .child(div().w(px(176.0)).child(self.search_input.clone())),
                    ),
            )
            // File rows list (List or collapsible Folder tree)
            .child(
                div()
                    .id("cm-file-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .rounded(px(10.0))
                    .bg(p.tb_card)
                    .border_1()
                    .border_color(p.tb_border)
                    .when(rows.is_empty(), |d| {
                        d.child(
                            div()
                                .py(px(32.0))
                                .flex()
                                .justify_center()
                                .text_size(px(11.5))
                                .text_color(p.text_faint)
                                .child(if self.scan_report.is_some() {
                                    t(lang, "client.nothing_here")
                                } else {
                                    t(lang, "client.warn_overwrite")
                                }),
                        )
                    })
                    .when(self.view_mode == FileViewMode::Folder && !rows.is_empty(), |d| {
                        let is_extra = self.filter == FileFilter::Extra;
                        d.children(flat_tree.into_iter().enumerate().map(|(ti, item)| match item {
                            FlatTreeRow::Folder {
                                path,
                                name,
                                depth,
                                open,
                                total,
                                issues,
                            } => {
                                let dir_key = path.clone();
                                div()
                                    .id(SharedString::from(format!("cm-dir-{ti}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .pl(px(10.0 + depth as f32 * 16.0))
                                    .pr(px(12.0))
                                    .h(px(30.0))
                                    .flex_shrink_0()
                                    .border_b_1()
                                    .border_color(p.tb_border)
                                    .bg(p.surface)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.surface_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.expanded_dirs.remove(&dir_key) {
                                            this.expanded_dirs.insert(dir_key.clone());
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .w(px(12.0))
                                            .text_size(px(10.0))
                                            .text_color(p.text_dim)
                                            .child(if open { "▾" } else { "▸" }),
                                    )
                                    .child(
                                        icons::icon("folder", 12.0).text_color(p.text_dim),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_size(px(11.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(p.text)
                                            .child(name),
                                    )
                                    .when(issues > 0, |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .whitespace_nowrap()
                                                .text_size(px(10.0))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(p.warning)
                                                .child(tf(
                                                    lang,
                                                    "client.folder_issues",
                                                    &[("count", &issues.to_string())],
                                                )),
                                        )
                                    })
                                    .child(
                                        div()
                                            .w(px(64.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .justify_end()
                                            .whitespace_nowrap()
                                            .text_size(px(10.0))
                                            .text_color(p.text_faint)
                                            .child(tf(
                                                lang,
                                                "client.folder_files",
                                                &[("count", &total.to_string())],
                                            )),
                                    )
                                    .into_any_element()
                            }
                            FlatTreeRow::File { row_idx, depth } => {
                                let (path, st, sz, checked, selectable, is_err) = &rows[row_idx];
                                let path_c = path.clone();
                                let label = path
                                    .rsplit(&['/', '\\'][..])
                                    .next()
                                    .unwrap_or(path)
                                    .to_string();
                                let st = st.clone();
                                let sz = *sz;
                                let checked = *checked;
                                let selectable = *selectable;
                                let is_err = *is_err;
                                div()
                                    .id(SharedString::from(format!("cm-trow-{ti}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .pl(px(10.0 + (depth + 1) as f32 * 16.0))
                                    .pr(px(12.0))
                                    .h(px(30.0))
                                    .flex_shrink_0()
                                    .border_b_1()
                                    .border_color(p.tb_border)
                                    .text_size(px(11.0))
                                    .hover(|s| s.bg(p.surface_hover))
                                    .when(selectable, |d| {
                                        d.cursor_pointer().on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                let set = if is_extra {
                                                    &mut this.selected_extra
                                                } else {
                                                    &mut this.selected_paths
                                                };
                                                if !set.remove(&path_c) {
                                                    set.insert(path_c.clone());
                                                }
                                                cx.notify();
                                            },
                                        ))
                                    })
                                    .child(
                                        div()
                                            .w(px(16.0))
                                            .flex_shrink_0()
                                            .text_color(if checked { p.accent } else { p.text_faint })
                                            .child(if selectable {
                                                if checked { "☑" } else { "☐" }
                                            } else {
                                                "✓"
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_color(p.text)
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .text_color(if is_err { p.warning } else { p.text_dim })
                                            .child(st),
                                    )
                                    .child(
                                        div()
                                            .w(px(74.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .justify_end()
                                            .whitespace_nowrap()
                                            .text_color(p.text_faint)
                                            .child(if sz > 0 {
                                                format_bytes(sz)
                                            } else {
                                                String::new()
                                            }),
                                    )
                                    .into_any_element()
                            }
                        }))
                    })
                    .when(self.view_mode == FileViewMode::List && !rows.is_empty(), |d| {
                        let is_extra = self.filter == FileFilter::Extra;
                        d.children(rows.into_iter().enumerate().map(
                            |(idx, (path, st, sz, checked, selectable, is_err))| {
                                let path_c = path.clone();
                                div()
                                    .id(SharedString::from(format!("cm-row-{idx}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .px(px(12.0))
                                    .h(px(30.0))
                                    .flex_shrink_0()
                                    .border_b_1()
                                    .border_color(p.tb_border)
                                    .text_size(px(11.0))
                                    .hover(|s| s.bg(p.surface_hover))
                                    .when(selectable, |d| {
                                        d.cursor_pointer().on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                let set = if is_extra {
                                                    &mut this.selected_extra
                                                } else {
                                                    &mut this.selected_paths
                                                };
                                                if !set.remove(&path_c) {
                                                    set.insert(path_c.clone());
                                                }
                                                cx.notify();
                                            },
                                        ))
                                    })
                                    .child(
                                        div()
                                            .w(px(16.0))
                                            .flex_shrink_0()
                                            .text_color(if checked { p.accent } else { p.text_faint })
                                            .child(if selectable {
                                                if checked { "☑" } else { "☐" }
                                            } else {
                                                "✓"
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_color(p.text)
                                            .child(path),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .text_color(if is_err { p.warning } else { p.text_dim })
                                            .child(st),
                                    )
                                    .child(
                                        div()
                                            .w(px(74.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .justify_end()
                                            .whitespace_nowrap()
                                            .text_color(p.text_faint)
                                            .child(if sz > 0 {
                                                format_bytes(sz)
                                            } else {
                                                String::new()
                                            }),
                                    )
                            },
                        ))
                    }),
            )
            // Bottom action bar (`ClientManagerApp.tsx`)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(p.tb_border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(10.0))
                                    // Mode group
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .whitespace_nowrap()
                                                    .text_size(px(10.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(p.text_faint)
                                                    .child(t(lang, "client.group_mode")),
                                            )
                                            .child(widgets::segmented_box(
                                                p,
                                                vec![
                                                    widgets::segmented_item(
                                                        "cm-mode-quick",
                                                        t(lang, "client.mode_quick"),
                                                        self.scan_mode == ScanMode::Quick,
                                                        true,
                                                        p,
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if !this.busy {
                                                            this.scan_mode = ScanMode::Quick;
                                                            cx.notify();
                                                        }
                                                    }))
                                                    .into_any_element(),
                                                    widgets::segmented_item(
                                                        "cm-mode-full",
                                                        t(lang, "client.mode_full"),
                                                        self.scan_mode == ScanMode::Full,
                                                        false,
                                                        p,
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if !this.busy {
                                                            this.scan_mode = ScanMode::Full;
                                                            cx.notify();
                                                        }
                                                    }))
                                                    .into_any_element(),
                                                ],
                                            )),
                                    )
                                    .child(div().w(px(1.0)).h(px(16.0)).bg(p.tb_border))
                                    // Options group
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .whitespace_nowrap()
                                                    .text_size(px(10.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(p.text_faint)
                                                    .child(t(lang, "client.group_options")),
                                            )
                                            .child(
                                                widgets::checkbox(
                                                    "cm-auto-check",
                                                    t(lang, "client.auto_check_toggle"),
                                                    self.auto_check,
                                                    p,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if this.busy {
                                                        return;
                                                    }
                                                    this.auto_check = !this.auto_check;
                                                    let _ = client_cmd::pref_set(
                                                        "client.auto_check",
                                                        if this.auto_check { "on" } else { "off" },
                                                        &this.rt,
                                                    );
                                                    if this.auto_check
                                                        && !this.dir.is_empty()
                                                        && this.manifest.is_some()
                                                        && this.scan_report.is_none()
                                                    {
                                                        this.start_scan(cx);
                                                    }
                                                    cx.notify();
                                                })),
                                            )
                                            .child(
                                                widgets::checkbox(
                                                    "cm-launch-after",
                                                    t(lang, "client.launch_after_update"),
                                                    self.launch_after_update,
                                                    p,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if this.busy {
                                                        return;
                                                    }
                                                    this.launch_after_update =
                                                        !this.launch_after_update;
                                                    let _ = client_cmd::pref_set(
                                                        "client.launch_after_update",
                                                        if this.launch_after_update {
                                                            "on"
                                                        } else {
                                                            "off"
                                                        },
                                                        &this.rt,
                                                    );
                                                    cx.notify();
                                                })),
                                            )
                                            // Compact concurrency dropdown (`size="sm"`, opens upward from footer)
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_shrink_0()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .child(
                                                        div()
                                                            .whitespace_nowrap()
                                                            .text_size(px(11.0))
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .text_color(p.text_dim)
                                                            .child(t(lang, "client.concurrency")),
                                                    )
                                                    .child(
                                                        div()
                                                            .relative()
                                                            .child(
                                                                div()
                                                                    .id("cm-conc-dropdown")
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(5.0))
                                                                    .h(px(22.0))
                                                                    .px(px(8.0))
                                                                    .rounded(px(5.0))
                                                                    .bg(p.surface)
                                                                    .border_1()
                                                                    .border_color(
                                                                        if self.concurrency_menu_open
                                                                            && !self.busy
                                                                        {
                                                                            p.accent
                                                                        } else {
                                                                            p.tb_border
                                                                        },
                                                                    )
                                                                    .text_size(px(11.0))
                                                                    .font_weight(
                                                                        gpui::FontWeight::MEDIUM,
                                                                    )
                                                                    .text_color(p.text_dim)
                                                                    .when(!self.busy, |d| {
                                                                        d.cursor_pointer().hover(
                                                                            |s| {
                                                                                s.bg(
                                                                                    p.surface_hover,
                                                                                )
                                                                                .text_color(p.text)
                                                                            },
                                                                        )
                                                                    })
                                                                    .when(self.busy, |d| {
                                                                        d.opacity(0.5)
                                                                    })
                                                                    .on_mouse_down(
                                                                        gpui::MouseButton::Left,
                                                                        |_, _, cx| {
                                                                            cx.stop_propagation();
                                                                        },
                                                                    )
                                                                    .on_click(cx.listener(
                                                                        |this, _, _, cx| {
                                                                            if !this.busy {
                                                                                this.concurrency_menu_open =
                                                                                    !this.concurrency_menu_open;
                                                                                this.manifest_menu_open =
                                                                                    false;
                                                                                cx.notify();
                                                                            }
                                                                        },
                                                                    ))
                                                                    .child(
                                                                        self.concurrency
                                                                            .to_string(),
                                                                    )
                                                                    .child(
                                                                        icons::icon(
                                                                            "chevron-down",
                                                                            9.0,
                                                                        )
                                                                        .text_color(p.text_faint),
                                                                    ),
                                                            )
                                                            .when(
                                                                self.concurrency_menu_open
                                                                    && !self.busy,
                                                                |d| {
                                                                    d.child(
                                                                        gpui::deferred(
                                                                            div()
                                                                                .absolute()
                                                                                .bottom(px(26.0))
                                                                                .left_0()
                                                                                .min_w(px(72.0))
                                                                                .py(px(3.0))
                                                                                .rounded(px(7.0))
                                                                                .bg(p.tb_card)
                                                                                .border_1()
                                                                                .border_color(
                                                                                    p.tb_border,
                                                                                )
                                                                                .shadow_lg()
                                                                                .on_mouse_down(
                                                                                    gpui::MouseButton::Left,
                                                                                    |_, _, cx| {
                                                                                        cx.stop_propagation();
                                                                                    },
                                                                                )
                                                                                .children(
                                                                                    [1usize, 2, 4, 6, 8]
                                                                                        .into_iter()
                                                                                        .map(|n| {
                                                                                            let active =
                                                                                                self.concurrency
                                                                                                    == n;
                                                                                            div()
                                                                                                .id(
                                                                                                    SharedString::from(
                                                                                                        format!(
                                                                                                            "cm-conc-opt-{n}"
                                                                                                        ),
                                                                                                    ),
                                                                                                )
                                                                                                .flex()
                                                                                                .items_center()
                                                                                                .justify_between()
                                                                                                .gap(px(8.0))
                                                                                                .px(px(9.0))
                                                                                                .py(px(5.0))
                                                                                                .text_size(px(11.0))
                                                                                                .font_weight(
                                                                                                    if active {
                                                                                                        gpui::FontWeight::SEMIBOLD
                                                                                                    } else {
                                                                                                        gpui::FontWeight::NORMAL
                                                                                                    },
                                                                                                )
                                                                                                .text_color(
                                                                                                    if active {
                                                                                                        p.accent
                                                                                                    } else {
                                                                                                        p.text_dim
                                                                                                    },
                                                                                                )
                                                                                                .cursor_pointer()
                                                                                                .hover(|s| {
                                                                                                    s.bg(
                                                                                                        p.surface_hover,
                                                                                                    )
                                                                                                    .text_color(
                                                                                                        p.text,
                                                                                                    )
                                                                                                })
                                                                                                .on_click(cx.listener(
                                                                                                    move |this, _, _, cx| {
                                                                                                        this.concurrency_menu_open =
                                                                                                            false;
                                                                                                        if this.concurrency != n {
                                                                                                            this.concurrency = n;
                                                                                                            let _ = client_cmd::pref_set(
                                                                                                                "client.concurrency",
                                                                                                                &n.to_string(),
                                                                                                                &this.rt,
                                                                                                            );
                                                                                                        }
                                                                                                        cx.notify();
                                                                                                    },
                                                                                                ))
                                                                                                .child(n.to_string())
                                                                                                .when(active, |d| {
                                                                                                    d.child(
                                                                                                        icons::icon(
                                                                                                            "check",
                                                                                                            10.0,
                                                                                                        )
                                                                                                        .text_color(p.accent),
                                                                                                    )
                                                                                                })
                                                                                        }),
                                                                                ),
                                                                        )
                                                                        .with_priority(20),
                                                                    )
                                                                },
                                                            ),
                                                    ),
                                            ),
                                    ),
                            )
                            .when(has_work, |d| {
                                let display_bytes = self
                                    .scan_report
                                    .as_ref()
                                    .filter(|r| {
                                        r.issue_count > 0
                                            && self.selected_paths.len() == r.issue_count
                                    })
                                    .and_then(|r| r.patch_bytes)
                                    .filter(|&b| b > 0)
                                    .map(|pb| format!("~{}", format_bytes(pb)))
                                    .unwrap_or_else(|| format_bytes(selected_bytes));
                                let sel_txt = tf(
                                    lang,
                                    "client.selected",
                                    &[
                                        ("count", &self.selected_paths.len().to_string()),
                                        ("size", &display_bytes),
                                    ],
                                );
                                let full_txt = if let Some(free) = self.free_space {
                                    format!(
                                        "{sel_txt} · {}",
                                        tf(lang, "client.free_space", &[("size", &format_bytes(free))])
                                    )
                                } else {
                                    sel_txt
                                };
                                d.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(p.text_faint)
                                        .child(full_txt),
                                )
                            }),
                    )
                    // Right CTA buttons
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(8.0))
                            .when(self.busy, |d| {
                                d.child(
                                    widgets::secondary_btn(
                                        "cm-pause",
                                        t(
                                            lang,
                                            if self.paused {
                                                "client.resume"
                                            } else {
                                                "client.pause"
                                            },
                                        ),
                                        p,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.paused = !this.paused;
                                        this.reset_rate_samples();
                                        client_cmd::client_set_paused(
                                            this.paused,
                                            &this.rt.client_jobs,
                                        );
                                        cx.notify();
                                    })),
                                )
                                .child(
                                    widgets::danger_btn("cm-cancel", t(lang, "client.cancel"), p)
                                        .on_click(cx.listener(|this, _, _, _| {
                                            client_cmd::client_cancel(&this.rt.client_jobs);
                                        })),
                                )
                            })
                            .when(!self.busy, |d| {
                                let scan_label = t(
                                    lang,
                                    if self.scan_report.is_some() {
                                        "client.rescan"
                                    } else {
                                        "client.scan"
                                    },
                                );
                                let can_scan = !self.dir.is_empty() && self.manifest.is_some();
                                let d = if has_work {
                                    d.child(
                                        widgets::secondary_btn("cm-scan", scan_label, p)
                                            .h(px(36.0))
                                            .px(px(18.0))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.start_scan(cx);
                                            })),
                                    )
                                } else {
                                    d.child(
                                        widgets::primary_btn("cm-scan", scan_label, p, !can_scan)
                                            .px(px(20.0))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.start_scan(cx);
                                            })),
                                    )
                                };
                                d.when(has_work, |d| {
                                    d.child(
                                        widgets::primary_btn(
                                            "cm-download",
                                            t(lang, "client.download"),
                                            p,
                                            self.selected_paths.is_empty(),
                                        )
                                        .px(px(22.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.start_download(false, cx);
                                        })),
                                    )
                                })
                            }),
                    ),
            )
    }

    fn render_download_tab(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let games: Vec<&GameDownloadItem> = self
            .download_list
            .iter()
            .filter(|i| i.kind.eq_ignore_ascii_case("game") || i.kind.eq_ignore_ascii_case("full"))
            .collect();
        let patches: Vec<&GameDownloadItem> = self
            .download_list
            .iter()
            .filter(|i| {
                !i.kind.eq_ignore_ascii_case("game") && !i.kind.eq_ignore_ascii_case("full")
            })
            .collect();

        div()
            .id("cm-dl-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(14.0))
            // Full Client Torrent Section (`DownloadPanel.tsx`)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(14.0))
                    .rounded(px(10.0))
                    .bg(p.tb_card)
                    .border_1()
                    .border_color(p.tb_border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(p.text)
                                            .child(t(lang, "toolbox.download.full.title")),
                                    )
                                    .when_some(self.full_client_info.clone(), |d, info| {
                                        let gb = format!(
                                            "{:.1}",
                                            (info.size_bytes.max(0) as f64)
                                                / (1024.0 * 1024.0 * 1024.0)
                                        );
                                        d.child(
                                            div().text_size(px(11.0)).text_color(p.text_dim).child(
                                                format!(
                                                    "{} · {}",
                                                    tf(
                                                        lang,
                                                        "toolbox.download.full.version",
                                                        &[("version", &info.version)],
                                                    ),
                                                    tf(
                                                        lang,
                                                        "toolbox.download.full.size",
                                                        &[
                                                            ("gb", &gb),
                                                            ("count", &info.file_count.to_string()),
                                                        ],
                                                    ),
                                                ),
                                            ),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        widgets::secondary_btn(
                                            "cm-save-torrent",
                                            t(lang, "toolbox.download.full.save_torrent"),
                                            p,
                                        )
                                        .h(px(32.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                if this.full_client_info.is_none() {
                                                    return;
                                                }
                                                let rt = this.rt.clone();
                                                cx.spawn(async move |this, cx| {
                                                    let rt2 = rt.clone();
                                                    let r = rt
                                                        .spawn(async move {
                                                            sys_cmd::save_game_full_client_torrent(
                                                                &rt2,
                                                            )
                                                            .await
                                                        })
                                                        .await;
                                                    if let Ok(Ok(true)) = r {
                                                        let _ = this.update(cx, |v, cx| {
                                                            v.banner_msg = Some(t(
                                                                &v.config.language,
                                                                "toolbox.download.full.saved",
                                                            ));
                                                            cx.notify();
                                                        });
                                                    }
                                                })
                                                .detach();
                                            }),
                                        ),
                                    )
                                    .child(
                                        widgets::primary_btn(
                                            "cm-auto-install",
                                            t(lang, "client.auto_install"),
                                            p,
                                            self.busy || self.manifest.is_none(),
                                        )
                                        .h(px(32.0))
                                        .px(px(14.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.start_auto_install(cx);
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(p.text_dim)
                            .child(t(lang, "toolbox.download.full.intro")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .text_size(px(11.0))
                            .text_color(p.text_dim)
                            .child(format!(
                                "• {} — {}",
                                t(lang, "client.manual_install"),
                                t(lang, "client.manual_install_hint")
                            ))
                            .child(format!(
                                "• {} — {}",
                                t(lang, "client.auto_install"),
                                t(lang, "client.auto_install_hint")
                            )),
                    )
                    // Collapsible "使用方式" (steps 1–4) matching DownloadPanel.tsx
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .id("cm-dl-steps-toggle")
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_dl_steps = !this.show_dl_steps;
                                        cx.notify();
                                    }))
                                    .child(if self.show_dl_steps { "▾" } else { "▸" })
                                    .child(t(lang, "toolbox.download.full.steps_title")),
                            )
                            .when(self.show_dl_steps, |d| {
                                let ver = self
                                    .full_client_info
                                    .as_ref()
                                    .map(|i| i.version.as_str())
                                    .unwrap_or("");
                                let exe = self
                                    .full_client_info
                                    .as_ref()
                                    .map(|i| i.exe_name.as_str())
                                    .unwrap_or("MapleStory.exe");
                                d.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .pl(px(16.0))
                                        .gap(px(3.0))
                                        .text_size(px(11.0))
                                        .text_color(p.text_dim)
                                        .child(format!(
                                            "1. {}",
                                            t(lang, "toolbox.download.full.step_1")
                                        ))
                                        .child(format!(
                                            "2. {}",
                                            t(lang, "toolbox.download.full.step_2")
                                        ))
                                        .child(format!(
                                            "3. {}",
                                            tf(
                                                lang,
                                                "toolbox.download.full.step_3",
                                                &[("version", ver)]
                                            )
                                        ))
                                        .child(format!(
                                            "4. {}",
                                            tf(
                                                lang,
                                                "toolbox.download.full.step_4",
                                                &[("exe", exe)]
                                            )
                                        )),
                                )
                            }),
                    )
                    // Collapsible "為什麼要由 MapleLink 產生種子檔？" matching DownloadPanel.tsx
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .id("cm-dl-why-toggle")
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_dl_why = !this.show_dl_why;
                                        cx.notify();
                                    }))
                                    .child(if self.show_dl_why { "▾" } else { "▸" })
                                    .child(t(lang, "toolbox.download.full.why_title")),
                            )
                            .when(self.show_dl_why, |d| {
                                d.child(
                                    div()
                                        .pl(px(16.0))
                                        .text_size(px(11.0))
                                        .text_color(p.text_dim)
                                        .child(t(lang, "toolbox.download.full.why_body")),
                                )
                            }),
                    )
                    // Public manifest checkable link (`DownloadPanel.tsx`)
                    .when_some(
                        self.full_client_info
                            .as_ref()
                            .map(|i| i.manifest_url.clone())
                            .filter(|u| !u.is_empty()),
                        |d, url| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .pt(px(2.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(11.0))
                                            .text_color(p.text_dim)
                                            .child(t(lang, "client.manifest_hint")),
                                    )
                                    .child(
                                        widgets::row_button(
                                            "cm-dl-open-manifest",
                                            t(lang, "client.manifest_open"),
                                            false,
                                            false,
                                            p,
                                        )
                                        .on_click(
                                            move |_, _, _| {
                                                let _ = sys_cmd::open_external(&url);
                                            },
                                        ),
                                    ),
                            )
                        },
                    ),
            )
            // Official beanfun installer & patch links (`DownloadPanel.tsx`)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(p.text)
                            .child(t(lang, "toolbox.download.title")),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0x60a5fa))
                            .child(t(lang, "toolbox.download.intro")),
                    )
                    .when(!games.is_empty(), |d| {
                        d.child(widgets::section_card(
                            t(lang, "toolbox.download.group_game"),
                            p,
                            games
                                .iter()
                                .enumerate()
                                .map(|(i, item)| {
                                    download_item_row(format!("g-{i}"), item, i > 0, lang, p)
                                        .into_any_element()
                                })
                                .collect(),
                        ))
                    })
                    .when(!patches.is_empty(), |d| {
                        d.child(widgets::section_card(
                            t(lang, "toolbox.download.group_patch"),
                            p,
                            patches
                                .iter()
                                .enumerate()
                                .map(|(i, item)| {
                                    download_item_row(format!("p-{i}"), item, i > 0, lang, p)
                                        .into_any_element()
                                })
                                .collect(),
                        ))
                    })
                    .when(self.download_list.is_empty(), |d| {
                        d.child(
                            div()
                                .py(px(12.0))
                                .text_size(px(11.5))
                                .text_color(p.text_dim)
                                .child(t(lang, "toolbox.download.empty")),
                        )
                    }),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(p.text_faint)
                    .child(t(lang, "client.download_tab_hint")),
            )
    }
}

fn download_item_row(
    id_prefix: String,
    item: &GameDownloadItem,
    border_top: bool,
    lang: &crate::models::config::Language,
    p: &Palette,
) -> gpui::Div {
    let url_copy = item.url.clone();
    let url_open = item.url.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .px(px(14.0))
        .py(px(10.0))
        .when(border_top, |d| d.border_t_1().border_color(p.tb_border))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(p.text)
                                        .child(item.name.clone()),
                                )
                                .when(item.manager, |d| {
                                    d.child(widgets::pill_badge(
                                        t(lang, "toolbox.download.manager_badge"),
                                        gpui::rgba(0xeab30824).into(),
                                        p.warning,
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(p.text_faint)
                                .child(item.size.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            widgets::row_button(
                                format!("dl-copy-{id_prefix}"),
                                t(lang, "toolbox.download.copy"),
                                false,
                                false,
                                p,
                            )
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(url_copy.clone()));
                            }),
                        )
                        .child(
                            widgets::primary_btn(
                                format!("dl-open-{id_prefix}"),
                                t(lang, "toolbox.download.download"),
                                p,
                                false,
                            )
                            .h(px(28.0))
                            .px(px(12.0))
                            .on_click(move |_, _, _| {
                                let _ = sys_cmd::open_external(&url_open);
                            }),
                        ),
                ),
        )
        .when(item.manager, |d| {
            d.child(
                div()
                    .text_size(px(11.0))
                    .text_color(p.text_dim)
                    .child(t(lang, "toolbox.download.manager_why")),
            )
        })
}

fn stat_tile_colored(
    label: String,
    value: String,
    value_color: gpui::Hsla,
    sub: String,
    p: &Palette,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .p(px(10.0))
        .gap(px(2.0))
        .rounded(px(10.0))
        .bg(p.tb_card)
        .border_1()
        .border_color(p.tb_border)
        .child(
            div()
                .whitespace_nowrap()
                .text_size(px(10.0))
                .text_color(p.text_faint)
                .child(label),
        )
        .child(
            div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(px(13.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(value_color)
                .child(value),
        )
        .child(
            div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(px(10.0))
                .text_color(p.text_dim)
                .child(sub),
        )
}

fn filter_chip(id: &str, label: String, active: bool, p: &Palette) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.to_string()))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .px(px(9.0))
        .py(px(4.5))
        .rounded(px(6.0))
        .whitespace_nowrap()
        .text_size(px(11.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .cursor_pointer()
        .bg(if active { p.accent_soft } else { p.surface })
        .border_1()
        .border_color(if active { p.accent_border } else { p.border })
        .text_color(if active { p.accent } else { p.text_dim })
        .hover(|s| s.bg(p.surface_hover))
        .child(label)
}
