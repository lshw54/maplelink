//! Tauri commands for game launching and process monitoring.
//!
//! Thin wrappers: validate inputs, delegate to core/service, map errors to [`ErrorDto`].

use std::sync::Arc;

use crate::core::auth;
use crate::core::error::to_dto;
use crate::core::game_launcher;
use crate::models::app_state::AppState;
use crate::models::error::ErrorDto;
use crate::models::game_account::GameCredentials;
use crate::runtime::AppRuntime;
use crate::services::{
    beanfun_service, game_env_service, game_launch_service, lr_service, process_service,
};

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// Launch the game for a given account (Req 3.6, 4.1, 4.3, 4.4).
///
/// Flow:
/// 1. Validate account_id input
/// 2. Require valid session
/// 3. Read config, validate game path exists on disk
/// 4. Retrieve game credentials from Beanfun
/// 5. Build launch command (executable, working_dir, args)
/// 6. Auto-detect system locale; if not zh-TW/zh-HK, launch via Locale Remulator
/// 7. Otherwise: launch game directly
/// 8. Record PID
pub async fn launch_game(
    rt: Arc<AppRuntime>,
    session_id: String,
    account_id: String,
    otp: Option<String>,
) -> Result<u32, ErrorDto> {
    let state = &rt.state;
    // 1. Validate input
    auth::validate_input("account_id", &account_id).map_err(to_dto)?;

    // 2. Require valid session
    let ss = state.require_session(&session_id).await?;
    let session_guard = ss.session.read().await;
    let session = auth::require_valid_session(&session_guard).map_err(to_dto)?;

    // 3. Resolve the game path before requesting credentials.
    let mut config = state.config.read().await.clone();
    config.game_path =
        game_env_service::resolve_game_path(&config.game_path).map_err(ErrorDto::from)?;

    // 4. Get game credentials — skip HTTP if OTP was provided by the frontend.
    let credentials = if let Some(otp_value) = otp {
        tracing::info!("using pre-fetched OTP, skipping credential HTTP request");
        drop(session_guard);
        GameCredentials {
            account_id: account_id.clone(),
            otp: otp_value,
            retrieved_at: chrono::Utc::now(),
            command_line_template: None,
        }
    } else {
        let _bf_lock = ss.bf_client_lock.lock().await;

        let creds = beanfun_service::get_game_credentials(
            &ss.http_client,
            session,
            &account_id,
            &ss.cookie_jar,
            &ss.game_accounts.read().await,
        )
        .await
        .map_err(to_dto)?;
        drop(session_guard);
        drop(_bf_lock);
        creds
    };

    // 5. Build launch command
    let launch_cmd = game_launcher::build_launch_command(&config, &credentials).map_err(to_dto)?;

    // 6–7. Launch with LR or directly
    // Auto mode: detect system locale, use LR if not zh-TW/zh-HK
    let system_is_zhtw = lr_service::is_system_locale_chinese_traditional();
    tracing::info!("system locale is Traditional Chinese: {system_is_zhtw}");

    let use_lr = !system_is_zhtw;

    // Never leave a second unsigned `MapleStory.exe --vpn-proxy` helper running
    // while launching the real game client + Nexon Game Security (BlackCipher).
    crate::services::local_proxy::suspend_helper_for_game().await;

    let spawn_result = if use_lr {
        game_launch_service::launch_with_lr(
            rt.dirs.data_dir.clone(),
            config.lr_fallback_dir.clone(),
            &launch_cmd,
            config.traditional_login,
            &config.region,
            &credentials,
        )
        .await
        .map_err(to_dto)
    } else {
        tracing::info!("system locale is Traditional Chinese, launching directly");
        // When not in traditional mode and credentials are available,
        // pass the full command line (server/port/account/otp) just like LR mode.
        let args = if !config.traditional_login
            && !credentials.account_id.is_empty()
            && !credentials.otp.is_empty()
        {
            let template = credentials
                .command_line_template
                .as_deref()
                .unwrap_or("tw.login.maplestory.beanfun.com 8484 BeanFun %s %s");
            let cmd_line = template
                .replacen("%s", &credentials.account_id, 1)
                .replacen("%s", &credentials.otp, 1);
            cmd_line
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>()
        } else {
            vec![]
        };
        process_service::spawn_process(&launch_cmd.executable, &launch_cmd.working_dir, &args)
            .await
            .map_err(to_dto)
    };
    let pid = match spawn_result {
        Ok(pid) => pid,
        Err(e) => {
            crate::services::local_proxy::resume_helper_after_game().await;
            return Err(e);
        }
    };

    // 8. Record initial PID in active processes.
    // For LR launches, `pid` is LRProc.exe which exits quickly.
    let account_id_for_track = account_id.clone();
    if pid > 0 {
        ss.active_processes
            .write()
            .await
            .insert(pid, account_id.clone());
    }

    // Background monitor: continuously track the real MapleStory.exe PID.
    // Anti-cheat (e.g. NGS/BlackCipher) may restart the game process multiple
    // times during startup, so we keep polling until the game truly exits.
    {
        let ss_clone = ss.clone();
        let initial_pid = (pid > 0).then_some(pid);
        let acct = account_id_for_track.clone();
        let game_path_for_track = config.game_path.clone();
        rt.spawn(async move {
            // Continuously track MapleStory.exe PID.
            // Poll every 2s for up to 10 minutes. Anti-cheat may restart the
            // process several times, so we keep updating the tracked PID.
            let mut current_pid: Option<u32> = initial_pid;
            let mut consecutive_missing = 0u32;

            for _ in 0..300 {
                tokio::time::sleep(std::time::Duration::from_millis(2000)).await;

                let found_pid = game_launch_service::find_running_game_pid(&game_path_for_track);

                match (found_pid, current_pid) {
                    (Some(new_pid), Some(old_pid)) if new_pid != old_pid => {
                        // PID changed (anti-cheat restarted the process)
                        ss_clone.active_processes.write().await.remove(&old_pid);
                        ss_clone
                            .active_processes
                            .write()
                            .await
                            .insert(new_pid, acct.clone());
                        tracing::info!(
                            old_pid,
                            new_pid,
                            "MapleStory PID changed (anti-cheat restart)"
                        );
                        current_pid = Some(new_pid);
                        consecutive_missing = 0;
                    }
                    (Some(new_pid), None) => {
                        // First time finding MapleStory
                        ss_clone
                            .active_processes
                            .write()
                            .await
                            .insert(new_pid, acct.clone());
                        tracing::info!(pid = new_pid, "MapleStory.exe found");
                        current_pid = Some(new_pid);
                        consecutive_missing = 0;
                    }
                    (Some(_), Some(_)) => {
                        // Same PID, still running
                        consecutive_missing = 0;
                    }
                    (None, Some(old_pid)) => {
                        // Process disappeared — might be anti-cheat restarting it.
                        // Wait a few cycles before declaring it dead.
                        consecutive_missing += 1;
                        if consecutive_missing >= 5 {
                            // 10 seconds of no MapleStory — it's really gone
                            ss_clone.active_processes.write().await.remove(&old_pid);
                            tracing::info!(pid = old_pid, "MapleStory.exe exited");
                            crate::services::local_proxy::resume_helper_after_game().await;
                            return;
                        }
                    }
                    (None, None) => {
                        // Not found yet — keep waiting (anti-cheat startup)
                        consecutive_missing += 1;
                        if consecutive_missing >= 30 {
                            // 60 seconds and never found — give up
                            tracing::warn!("MapleStory.exe never appeared after launch");
                            crate::services::local_proxy::resume_helper_after_game().await;
                            return;
                        }
                    }
                }
            }
            // 10 minutes — stop monitoring
            tracing::info!("game monitor timed out after 10 minutes");
        });
    }

    // 9. Auto-kill Patcher.exe (respects config toggle)
    if config.auto_kill_patcher {
        let game_dir = launch_cmd.working_dir.clone();
        let rt_for_patcher = rt.clone();
        rt.spawn(async move {
            game_launch_service::kill_patcher_loop(&game_dir, rt_for_patcher).await;
        });
    }

    // 10. Auto-close the game's "Play" startup window (StartUpDlgClass).
    // MapleStory shows a launcher window with a Play button before the actual
    // game starts. When skipPlayConfirm is enabled, we auto-close it.
    if config.skip_play_confirm {
        rt.spawn(async move {
            game_launch_service::skip_play_window_loop().await;
        });
    }

    tracing::info!(pid, account_id = %account_id, use_lr, "game launch requested");
    Ok(pid)
}

/// Launch the game directly without requiring a login session.
///
/// Validates the game path, then launches with LR or directly based on
/// system locale. No OTP or credentials are passed — the game starts
/// at its own login screen.
pub async fn launch_game_direct(
    updated_dir: Option<String>,
    rt: Arc<AppRuntime>,
) -> Result<u32, ErrorDto> {
    let state = &rt.state;
    let mut config = state.config.read().await.clone();
    config.game_path =
        game_env_service::resolve_game_path(&config.game_path).map_err(ErrorDto::from)?;

    // The manager may be repairing a second installation. Its folder is
    // only a guard, never a replacement for the configured executable.
    if let Some(dir) = updated_dir {
        let expected = std::path::Path::new(&dir)
            .join("MapleStory.exe")
            .canonicalize();
        let actual = std::path::Path::new(&config.game_path).canonicalize();
        if !matches!((expected, actual), (Ok(a), Ok(b)) if a == b) {
            return Err(ErrorDto {
                code: "UPDATED_GAME_PATH_MISMATCH".into(),
                message: "The updated folder differs from the configured game path.".into(),
                category: crate::models::error::ErrorCategory::Configuration,
                details: None,
            });
        }
        if let Some(pid) = game_launch_service::find_running_game_pid(&config.game_path) {
            return Ok(pid);
        }
    }
    let dummy_creds = GameCredentials {
        account_id: String::new(),
        otp: String::new(),
        retrieved_at: chrono::Utc::now(),
        command_line_template: None,
    };
    let launch_cmd = game_launcher::build_launch_command(&config, &dummy_creds).map_err(to_dto)?;

    let system_is_zhtw = lr_service::is_system_locale_chinese_traditional();
    let use_lr = !system_is_zhtw;

    // Never leave a second unsigned `MapleStory.exe --vpn-proxy` helper running
    // while launching the real game client + Nexon Game Security (BlackCipher).
    crate::services::local_proxy::suspend_helper_for_game().await;

    let spawn_result = if use_lr {
        game_launch_service::launch_with_lr(
            rt.dirs.data_dir.clone(),
            config.lr_fallback_dir.clone(),
            &launch_cmd,
            true,
            &config.region,
            &dummy_creds,
        )
        .await
        .map_err(to_dto)
    } else {
        process_service::spawn_process(&launch_cmd.executable, &launch_cmd.working_dir, &[])
            .await
            .map_err(to_dto)
    };
    let pid = match spawn_result {
        Ok(pid) => pid,
        Err(e) => {
            crate::services::local_proxy::resume_helper_after_game().await;
            return Err(e);
        }
    };

    // Create a temporary session for PID tracking
    let (_, ss) = state.create_session().await;
    if pid > 0 {
        ss.active_processes
            .write()
            .await
            .insert(pid, "__direct__".to_string());
    }

    // Background monitor: track the real MapleStory.exe PID immediately
    // (MapleLE injects directly into MapleStory.exe without LRProc.exe).
    {
        let ss_clone = ss.clone();
        let initial_pid = (pid > 0).then_some(pid);
        let game_path_for_track = config.game_path.clone();
        rt.spawn(async move {
            let mut current_pid: Option<u32> = initial_pid;
            let mut consecutive_missing = 0u32;

            for _ in 0..300 {
                tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
                let found_pid = game_launch_service::find_running_game_pid(&game_path_for_track);

                match (found_pid, current_pid) {
                    (Some(new_pid), Some(old_pid)) if new_pid != old_pid => {
                        ss_clone.active_processes.write().await.remove(&old_pid);
                        ss_clone
                            .active_processes
                            .write()
                            .await
                            .insert(new_pid, "__direct__".to_string());
                        tracing::info!(old_pid, new_pid, "MapleStory PID changed (direct)");
                        current_pid = Some(new_pid);
                        consecutive_missing = 0;
                    }
                    (Some(new_pid), None) => {
                        ss_clone
                            .active_processes
                            .write()
                            .await
                            .insert(new_pid, "__direct__".to_string());
                        tracing::info!(pid = new_pid, "MapleStory.exe found (direct)");
                        current_pid = Some(new_pid);
                        consecutive_missing = 0;
                    }
                    (Some(_), Some(_)) => {
                        consecutive_missing = 0;
                    }
                    (None, Some(old_pid)) => {
                        consecutive_missing += 1;
                        if consecutive_missing >= 5 {
                            ss_clone.active_processes.write().await.remove(&old_pid);
                            tracing::info!(pid = old_pid, "MapleStory.exe exited (direct)");
                            crate::services::local_proxy::resume_helper_after_game().await;
                            return;
                        }
                    }
                    (None, None) => {
                        consecutive_missing += 1;
                        if consecutive_missing >= 30 {
                            tracing::warn!("MapleStory.exe never appeared after direct launch");
                            crate::services::local_proxy::resume_helper_after_game().await;
                            return;
                        }
                    }
                }
            }
        });
    }

    // Auto-kill patcher
    if config.auto_kill_patcher {
        let game_dir = launch_cmd.working_dir.clone();
        let rt_for_patcher = rt.clone();
        rt.spawn(async move {
            game_launch_service::kill_patcher_loop(&game_dir, rt_for_patcher).await;
        });
    }

    if config.skip_play_confirm {
        rt.spawn(async move {
            game_launch_service::skip_play_window_loop().await;
        });
    }

    tracing::info!(pid, use_lr, "game launch requested (no login)");
    Ok(pid)
}

/// Check if any MapleStory process is currently running across ALL sessions.
///
/// Checks both tracked PIDs and the MapleStory window class name.
pub async fn is_game_running(state: &AppState) -> Result<bool, ErrorDto> {
    Ok(state.is_any_game_running().await)
}

/// Return the PID of the currently tracked MapleStory process across ALL sessions, or 0 if none.
pub async fn get_game_pid(state: &AppState) -> Result<u32, ErrorDto> {
    Ok(state.get_any_game_pid().await)
}

/// How long to wait for the game to actually be gone before giving up.
///
/// `taskkill /F` returns as soon as the kill is asked for, not when the process
/// has left the table, and MapleStory refuses to start while an older copy is
/// still shutting down — which is why relaunching used to need a second try.
/// So the kill is confirmed here instead of behind a guessed delay upstream.
#[cfg(target_os = "windows")]
const KILL_ATTEMPTS: u32 = 25;
#[cfg(target_os = "windows")]
const KILL_INTERVAL_MS: u64 = 200;

/// Kill all running MapleStory processes across ALL sessions and clear tracked
/// PIDs. Returns whether the game is confirmed gone.
pub async fn kill_game(state: &AppState) -> Result<bool, ErrorDto> {
    // Kill all tracked PIDs across all sessions
    let sessions = state.sessions.read().await;
    for ss in sessions.values() {
        let pids: Vec<u32> = ss.active_processes.read().await.keys().copied().collect();
        for pid in &pids {
            if *pid > 0
                && !game_launch_service::is_excluded_game_pid(*pid)
                && process_service::is_process_running(*pid)
            {
                let _ = process_service::terminate_process(*pid).await;
                tracing::info!(pid, "killed tracked game process");
            }
        }
        ss.active_processes.write().await.clear();
    }
    drop(sessions);

    // Also kill any MapleStory.exe not in our tracked list, then wait for the
    // last one to disappear. Bounded: a process that cannot be killed (another
    // user, or one that outranks us) must not hang the command for ever.
    #[cfg(target_os = "windows")]
    {
        let configured_game_path = state.config.read().await.game_path.clone();
        for attempt in 0..KILL_ATTEMPTS {
            let Some(pid) = game_launch_service::find_running_game_pid(&configured_game_path)
            else {
                tracing::info!("all game processes killed and tracking cleared");
                return Ok(true);
            };
            if attempt == 0 || attempt % 5 == 0 {
                let _ = process_service::terminate_process(pid).await;
                tracing::info!(pid, attempt, "killed MapleStory.exe");
            }
            tokio::time::sleep(std::time::Duration::from_millis(KILL_INTERVAL_MS)).await;
        }
        tracing::warn!(
            "MapleStory.exe still running after {}ms; launching anyway",
            KILL_ATTEMPTS as u64 * KILL_INTERVAL_MS
        );
        Ok(false)
    }

    #[cfg(not(target_os = "windows"))]
    {
        tracing::info!("all game processes killed and tracking cleared");
        Ok(true)
    }
}
