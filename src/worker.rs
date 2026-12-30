use crate::app_state::{ImportedAccountResult, ToastLevel, UiCommand, WorkerEvent};
use crate::instance_manager::{
    build_roblox_player_url, delete_clone, ensure_account_bundle, kill_account_instance,
    kill_all_instances, launch_account_instance, launch_base_roblox_app, list_cloned_bundles,
    parse_launch_input, prune_orphan_clones, read_bundle_version, run_roblox_updater,
    sanitize_id, scan_running_instances, ParsedInput, RunningInstance,
};
use crate::login_webview::spawn_login_window_async;
use crate::models::{Account, AppConfig, LaunchTarget, PresenceInfo, PresenceType};
use crate::relaunch::RelaunchTracker;
use crate::roblox_api::{validate_roblox_image_url, RobloxClient};
use crate::storage::{atomic_write, AppPaths};
use anyhow::Result;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, RwLock};
use zeroize::Zeroize;

struct MonitorState {
    accounts: Vec<Account>,
    config: AppConfig,
    presences: HashMap<String, PresenceInfo>,
    running: HashMap<String, RunningInstance>,
    tracker: RelaunchTracker,
    in_flight_images: HashSet<String>,
    launching_accounts: HashSet<String>,
    active_login_cancel: Option<tokio::sync::oneshot::Sender<()>>,
}

pub fn spawn_worker(
    paths: AppPaths,
    initial_config: AppConfig,
    egui_ctx: egui::Context,
) -> (mpsc::UnboundedSender<UiCommand>, mpsc::UnboundedReceiver<WorkerEvent>) {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<UiCommand>();
    let (evt_tx, evt_rx) = mpsc::unbounded_channel::<WorkerEvent>();

    let emit = {
        let evt_tx = evt_tx.clone();
        let ctx = egui_ctx.clone();
        move |event: WorkerEvent| {
            let _ = evt_tx.send(event);
            ctx.request_repaint();
        }
    };

    tokio::spawn(async move {
        let client = match RobloxClient::new() {
            Ok(c) => c,
            Err(e) => {
                emit(WorkerEvent::Toast {
                    text: format!("HTTP client init failed: {e}"),
                    level: ToastLevel::Error,
                });
                return;
            }
        };

        let shared = Arc::new(RwLock::new(MonitorState {
            accounts: Vec::new(),
            config: initial_config,
            presences: HashMap::new(),
            running: HashMap::new(),
            tracker: RelaunchTracker::default(),
            in_flight_images: HashSet::new(),
            launching_accounts: HashSet::new(),
            active_login_cancel: None,
        }));

        // Background process scanner (every 3s)
        {
            let shared = Arc::clone(&shared);
            let paths = paths.clone();
            let emit = emit.clone();
            tokio::spawn(async move {
                loop {
                    let instances_dir = paths.instances_dir.clone();
                    let running =
                        tokio::task::spawn_blocking(move || scan_running_instances(&instances_dir))
                            .await
                            .unwrap_or_default();
                    {
                        let mut guard = shared.write().await;
                        guard.running = running.clone();
                    }
                    emit(WorkerEvent::RunningInstancesUpdated { running });
                    tokio::time::sleep(Duration::from_secs(3)).await;
                }
            });
        }

        // Background presence poller
        {
            let shared = Arc::clone(&shared);
            let client = client.clone();
            let emit = emit.clone();
            tokio::spawn(async move {
                loop {
                    let (poll_secs, accounts) = {
                        let guard = shared.read().await;
                        (guard.config.presence_poll_secs.max(5), guard.accounts.clone())
                    };

                    if !accounts.is_empty() {
                        let user_ids: Vec<u64> =
                            accounts.iter().filter_map(|a| a.numeric_id()).collect();
                        let cookie = accounts
                            .iter()
                            .find(|a| a.cookie_valid && !a.cookie.trim().is_empty())
                            .map(|a| a.cookie.clone());

                        if let Ok(raw_presences) =
                            client.fetch_presences(cookie.as_deref(), &user_ids).await
                        {
                            let mapped: HashMap<String, PresenceInfo> = raw_presences
                                .into_iter()
                                .map(|(id, info)| (id.to_string(), info))
                                .collect();
                            {
                                let mut guard = shared.write().await;
                                guard.presences = mapped.clone();
                            }
                            emit(WorkerEvent::PresencesUpdated { presences: mapped });
                        }
                    }

                    tokio::time::sleep(Duration::from_secs(poll_secs)).await;
                }
            });
        }

        // Background auto-relaunch monitor
        {
            let shared = Arc::clone(&shared);
            let client = client.clone();
            let paths = paths.clone();
            let emit = emit.clone();
            tokio::spawn(async move {
                loop {
                    let check_secs = {
                        let guard = shared.read().await;
                        guard.config.relaunch_check_secs.max(5)
                    };
                    tokio::time::sleep(Duration::from_secs(check_secs)).await;

                    let (actions, accounts_map, config) = {
                        let mut guard = shared.write().await;
                        if !guard.config.auto_relaunch_enabled {
                            continue;
                        }
                        let enabled_ids: HashSet<String> = guard
                            .accounts
                            .iter()
                            .filter(|a| a.auto_relaunch && a.cookie_valid)
                            .map(|a| sanitize_id(&a.id))
                            .collect();
                        let running_ids: HashSet<String> =
                            guard.running.keys().cloned().collect();
                        let presences_sanitized: HashMap<String, PresenceInfo> = guard
                            .presences
                            .iter()
                            .map(|(k, v)| (sanitize_id(k), v.clone()))
                            .collect();

                        let cfg_clone = guard.config.clone();
                        let actions = guard.tracker.evaluate(
                            &cfg_clone,
                            &enabled_ids,
                            &running_ids,
                            &presences_sanitized,
                            Instant::now(),
                        );

                        let mut acct_map = HashMap::new();
                        for acct in &guard.accounts {
                            acct_map.insert(sanitize_id(&acct.id), acct.clone());
                        }
                        (actions, acct_map, cfg_clone)
                    };

                    for action in actions {
                        let Some(acct) = accounts_map.get(&action.account_id) else {
                            continue;
                        };
                        emit(WorkerEvent::Status(format!(
                            "Auto-relaunching {} ({})...",
                            acct.username,
                            action.reason.label()
                        )));

                        if action.kill_existing_first {
                            let dir = paths.instances_dir.clone();
                            let aid = acct.id.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                kill_account_instance(&dir, &aid)
                            })
                            .await;
                        }

                        {
                            let mut guard = shared.write().await;
                            guard.tracker.mark_relaunched(&action.account_id, Instant::now());
                        }

                        match launch_single_account(
                            &client,
                            &paths,
                            &config,
                            acct,
                            &action.target,
                        )
                        .await
                        {
                            Ok(()) => {
                                emit(WorkerEvent::AccountLaunched {
                                    account_id: acct.id.clone(),
                                    launched_at: Utc::now(),
                                });
                                emit(WorkerEvent::Toast {
                                    text: format!(
                                        "Auto-relaunched {} ({})",
                                        acct.username,
                                        action.reason.label()
                                    ),
                                    level: ToastLevel::Info,
                                });
                            }
                            Err(e) => {
                                let err_str = e.to_string();
                                let cookie_invalid = err_str.contains("401")
                                    || err_str.contains("expired")
                                    || err_str.contains("unauthorized");
                                emit(WorkerEvent::LaunchFailed {
                                    account_id: acct.id.clone(),
                                    error: format!("Auto-relaunch failed: {err_str}"),
                                    cookie_invalid,
                                });
                            }
                        }
                    }
                }
            });
        }

        // Main command loop
        while let Some(cmd) = cmd_rx.recv().await {
            match cmd {
                UiCommand::SyncMonitorState { accounts, config } => {
                    let mut guard = shared.write().await;
                    for acct in &mut guard.accounts {
                        acct.cookie.zeroize();
                        if let Some(pk) = &mut acct.passkey {
                            pk.zeroize();
                        }
                    }
                    guard.accounts = accounts;
                    guard.config = config;
                }
                UiCommand::LockVault => {
                    let mut guard = shared.write().await;
                    for acct in &mut guard.accounts {
                        acct.cookie.zeroize();
                        if let Some(pk) = &mut acct.passkey {
                            pk.zeroize();
                        }
                    }
                    guard.accounts.clear();
                    guard.presences.clear();
                    guard.tracker.clear_all();
                }
                UiCommand::ClearRelaunchSession { account_id } => {
                    let mut guard = shared.write().await;
                    guard.tracker.clear_account(&sanitize_id(&account_id));
                }
                UiCommand::StartBrowserLogin { group, prefill } => {
                    let client = client.clone();
                    let emit = emit.clone();
                    let shared = Arc::clone(&shared);
                    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
                    {
                        let mut guard = shared.write().await;
                        if let Some(prev) = guard.active_login_cancel.replace(cancel_tx) {
                            let _ = prev.send(());
                        }
                    }
                    let status_msg = if prefill.as_ref().is_some_and(|p| p.passkey.is_some()) {
                        "Signing in with passkey..."
                    } else {
                        "Waiting for Roblox login in browser window..."
                    };
                    emit(WorkerEvent::Status(status_msg.into()));
                    tokio::spawn(async move {
                        let res = match spawn_login_window_async(prefill, Some(cancel_rx)).await {
                            Ok(Some(cookie)) => {
                                match import_single_cookie(&client, &cookie, &group).await {
                                    Ok(imported) => Ok(Some(imported)),
                                    Err(e) => Err(e.to_string()),
                                }
                            }
                            Ok(None) => Ok(None),
                            Err(e) => Err(e.to_string()),
                        };
                        {
                            let mut guard = shared.write().await;
                            guard.active_login_cancel = None;
                        }
                        emit(WorkerEvent::BrowserLoginFinished { result: res });
                    });
                }
                UiCommand::CancelBrowserLogin => {
                    let mut guard = shared.write().await;
                    if let Some(tx) = guard.active_login_cancel.take() {
                        let _ = tx.send(());
                    }
                }
                UiCommand::ImportCookies { raw_input, group } => {
                    let client = client.clone();
                    let emit = emit.clone();
                    emit(WorkerEvent::Status("Validating imported cookie(s)...".into()));
                    tokio::spawn(async move {
                        let cookies = extract_cookies_from_bulk_text(&raw_input);
                        let mut imported = Vec::new();
                        let mut errors = Vec::new();
                        if cookies.is_empty() {
                            errors.push("No valid .ROBLOSECURITY cookie found in input.".into());
                        }
                        for cookie in cookies {
                            match import_single_cookie(&client, &cookie, &group).await {
                                Ok(item) => imported.push(item),
                                Err(e) => errors.push(e.to_string()),
                            }
                        }
                        emit(WorkerEvent::CookiesImported { imported, errors });
                    });
                }
                UiCommand::ValidateAccount { account_id, cookie } => {
                    let client = client.clone();
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        match client.validate_cookie(&cookie).await {
                            Ok(user) => {
                                let avatar_url = client
                                    .fetch_avatar_headshots(&[user.id])
                                    .await
                                    .ok()
                                    .and_then(|m| m.get(&user.id).cloned());
                                emit(WorkerEvent::AccountValidated {
                                    account_id,
                                    username: user.name,
                                    display_name: user.display_name,
                                    avatar_url,
                                    valid: true,
                                    error: None,
                                });
                            }
                            Err(e) => {
                                emit(WorkerEvent::AccountValidated {
                                    account_id,
                                    username: String::new(),
                                    display_name: String::new(),
                                    avatar_url: None,
                                    valid: false,
                                    error: Some(e.to_string()),
                                });
                            }
                        }
                    });
                }
                UiCommand::RefreshAll {
                    accounts,
                    validate_cookies,
                } => {
                    let client = client.clone();
                    let emit = emit.clone();
                    let shared = Arc::clone(&shared);
                    let paths = paths.clone();
                    let status_msg = if validate_cookies {
                        "Refreshing status and validating sessions..."
                    } else {
                        "Refreshing status for all accounts..."
                    };
                    emit(WorkerEvent::Status(status_msg.into()));
                    tokio::spawn(async move {
                        let instances_dir = paths.instances_dir.clone();
                        let running = tokio::task::spawn_blocking(move || {
                            scan_running_instances(&instances_dir)
                        })
                        .await
                        .unwrap_or_default();
                        {
                            let mut guard = shared.write().await;
                            guard.running = running.clone();
                        }
                        emit(WorkerEvent::RunningInstancesUpdated { running });

                        // Fetch live presence & avatars first so status updates feel instant
                        // even when full cookie validation is requested.
                        let user_ids: Vec<u64> =
                            accounts.iter().filter_map(|a| a.numeric_id()).collect();
                        if !user_ids.is_empty() {
                            let cookie = accounts
                                .iter()
                                .find(|a| a.cookie_valid && !a.cookie.trim().is_empty())
                                .map(|a| a.cookie.as_str());
                            let (avatars_res, presences_res) = tokio::join!(
                                client.fetch_avatar_headshots(&user_ids),
                                client.fetch_presences(cookie, &user_ids)
                            );
                            if let Ok(avatars) = avatars_res {
                                let mapped = avatars
                                    .into_iter()
                                    .map(|(k, v)| (k.to_string(), v))
                                    .collect();
                                emit(WorkerEvent::AvatarsUpdated { avatars: mapped });
                            }
                            if let Ok(presences) = presences_res {
                                let mapped: HashMap<String, PresenceInfo> = presences
                                    .into_iter()
                                    .map(|(k, v)| (k.to_string(), v))
                                    .collect();
                                {
                                    let mut guard = shared.write().await;
                                    guard.presences = mapped.clone();
                                }
                                emit(WorkerEvent::PresencesUpdated { presences: mapped });
                            }
                        }

                        if validate_cookies {
                            for acct in &accounts {
                                match client.validate_cookie(&acct.cookie).await {
                                    Ok(user) => {
                                        emit(WorkerEvent::AccountValidated {
                                            account_id: acct.id.clone(),
                                            username: user.name,
                                            display_name: user.display_name,
                                            avatar_url: None,
                                            valid: true,
                                            error: None,
                                        });
                                    }
                                    Err(e) => {
                                        emit(WorkerEvent::AccountValidated {
                                            account_id: acct.id.clone(),
                                            username: acct.username.clone(),
                                            display_name: acct.display_name.clone(),
                                            avatar_url: None,
                                            valid: false,
                                            error: Some(e.to_string()),
                                        });
                                    }
                                }
                            }
                        }

                        emit(WorkerEvent::RefreshFinished {
                            validated_cookies: validate_cookies,
                            account_count: accounts.len(),
                        });
                        emit(WorkerEvent::Status(
                            if validate_cookies {
                                "Refresh complete."
                            } else {
                                "Status refreshed."
                            }
                            .into(),
                        ));
                    });
                }
                UiCommand::LaunchPlaceOrLink {
                    accounts,
                    place_input,
                    job_id,
                    config,
                } => {
                    let client = client.clone();
                    let paths = paths.clone();
                    let emit = emit.clone();
                    let shared = Arc::clone(&shared);
                    tokio::spawn(async move {
                        if accounts.is_empty() {
                            emit(WorkerEvent::Toast {
                                text: "Select at least one account to launch.".into(),
                                level: ToastLevel::Error,
                            });
                            emit(WorkerEvent::LaunchBatchFinished);
                            return;
                        }

                        let parsed = match parse_launch_input(&place_input, &job_id) {
                            Ok(p) => p,
                            Err(e) => {
                                emit(WorkerEvent::Toast {
                                    text: e.to_string(),
                                    level: ToastLevel::Error,
                                });
                                emit(WorkerEvent::LaunchBatchFinished);
                                return;
                            }
                        };

                        let target = match parsed {
                            ParsedInput::Ready(t) => t,
                            ParsedInput::NeedsShareResolve { code, link_type } => {
                                emit(WorkerEvent::Status("Resolving Roblox share link...".into()));
                                let cookie = &accounts[0].cookie;
                                match client.resolve_share_link(cookie, &code, &link_type).await {
                                    Ok(resolved) => LaunchTarget::PrivateServer {
                                        place_id: resolved.place_id,
                                        access_code: resolved.access_code,
                                        link_code: resolved.link_code,
                                    },
                                    Err(e) => {
                                        emit(WorkerEvent::Toast {
                                            text: format!("Failed to resolve share link: {e}"),
                                            level: ToastLevel::Error,
                                        });
                                        emit(WorkerEvent::LaunchBatchFinished);
                                        return;
                                    }
                                }
                            }
                        };

                        if let Some(pid) = target.place_id() {
                            if let Ok(game) = client.fetch_game_by_place_id(pid).await {
                                emit(WorkerEvent::GameMetadataLoaded { game });
                            }
                        }

                        launch_batch(client, paths, shared, emit, accounts, target, config).await;
                    });
                }
                UiCommand::OpenBaseRoblox { config } => {
                    let emit = emit.clone();
                    emit(WorkerEvent::Status("Opening Roblox app...".into()));
                    tokio::spawn(async move {
                        let src = config.roblox_app_path.clone();
                        match tokio::task::spawn_blocking(move || launch_base_roblox_app(&src)).await
                        {
                            Ok(Ok(())) => {
                                emit(WorkerEvent::Toast {
                                    text: "Opened Roblox app.".into(),
                                    level: ToastLevel::Success,
                                });
                            }
                            Ok(Err(e)) => {
                                emit(WorkerEvent::Toast {
                                    text: format!("Failed to open Roblox: {e}"),
                                    level: ToastLevel::Error,
                                });
                            }
                            Err(e) => {
                                emit(WorkerEvent::Toast {
                                    text: format!("Failed to open Roblox: {e}"),
                                    level: ToastLevel::Error,
                                });
                            }
                        }
                        emit(WorkerEvent::Status("Ready.".into()));
                    });
                }
                UiCommand::FollowUser {
                    accounts,
                    target_input,
                    known_user_id,
                    config,
                } => {
                    let client = client.clone();
                    let paths = paths.clone();
                    let emit = emit.clone();
                    let shared = Arc::clone(&shared);
                    tokio::spawn(async move {
                        if accounts.is_empty() {
                            emit(WorkerEvent::Toast {
                                text: "Select at least one account to follow with.".into(),
                                level: ToastLevel::Error,
                            });
                            emit(WorkerEvent::LaunchBatchFinished);
                            return;
                        }
                        let trimmed = target_input.trim();
                        if trimmed.is_empty() && known_user_id.is_none() {
                            emit(WorkerEvent::Toast {
                                text: "Enter a Roblox username or user ID to follow.".into(),
                                level: ToastLevel::Error,
                            });
                            emit(WorkerEvent::LaunchBatchFinished);
                            return;
                        }

                        emit(WorkerEvent::Status("Looking up target user...".into()));
                        let (user_id, username) = if let Some(uid) = known_user_id {
                            (uid, Some(trimmed.to_string()).filter(|s| !s.is_empty()))
                        } else if let Ok(uid) = trimmed.parse::<u64>() {
                            (uid, None)
                        } else {
                            match client.lookup_user_by_username(trimmed).await {
                                Ok(user) => (user.id, Some(user.name)),
                                Err(e) => {
                                    emit(WorkerEvent::Toast {
                                        text: e.to_string(),
                                        level: ToastLevel::Error,
                                    });
                                    emit(WorkerEvent::LaunchBatchFinished);
                                    return;
                                }
                            }
                        };

                        // Check if target user's presence already exposes exact placeId + gameId (Job ID)
                        let cookie = accounts.first().map(|a| a.cookie.as_str());
                        let mut target = LaunchTarget::FollowUser {
                            user_id,
                            username: username.clone(),
                        };
                        if let Ok(presences) = client.fetch_presences(cookie, &[user_id]).await {
                            if let Some(p) = presences.get(&user_id) {
                                if p.presence_type == PresenceType::InGame {
                                    if let (Some(place_id), Some(game_id)) =
                                        (p.place_id, p.game_id.clone())
                                    {
                                        if !game_id.is_empty() {
                                            target = LaunchTarget::Job {
                                                place_id,
                                                job_id: game_id,
                                            };
                                        }
                                    }
                                }
                            }
                        }

                        if let Some(pid) = target.place_id() {
                            if let Ok(game) = client.fetch_game_by_place_id(pid).await {
                                emit(WorkerEvent::GameMetadataLoaded { game });
                            }
                        }

                        launch_batch(client, paths, shared, emit, accounts, target, config).await;
                    });
                }
                UiCommand::KillAccounts { account_ids } => {
                    let paths = paths.clone();
                    let shared = Arc::clone(&shared);
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        let mut killed = 0usize;
                        for id in &account_ids {
                            {
                                let mut guard = shared.write().await;
                                guard.tracker.clear_account(&sanitize_id(id));
                            }
                            let dir = paths.instances_dir.clone();
                            let aid = id.clone();
                            if let Ok(true) = tokio::task::spawn_blocking(move || {
                                kill_account_instance(&dir, &aid)
                            })
                            .await
                            .unwrap_or(Ok(false))
                            {
                                killed += 1;
                            }
                        }
                        let dir = paths.instances_dir.clone();
                        let running =
                            tokio::task::spawn_blocking(move || scan_running_instances(&dir))
                                .await
                                .unwrap_or_default();
                        {
                            let mut guard = shared.write().await;
                            guard.running = running.clone();
                        }
                        emit(WorkerEvent::RunningInstancesUpdated { running });
                        emit(WorkerEvent::Toast {
                            text: format!("Stopped {killed} Roblox instance(s)."),
                            level: ToastLevel::Info,
                        });
                    });
                }
                UiCommand::KillAll => {
                    let paths = paths.clone();
                    let shared = Arc::clone(&shared);
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        {
                            let mut guard = shared.write().await;
                            guard.tracker.clear_all();
                        }
                        let dir = paths.instances_dir.clone();
                        let count = tokio::task::spawn_blocking(move || kill_all_instances(&dir))
                            .await
                            .unwrap_or(0);
                        let dir2 = paths.instances_dir.clone();
                        let running =
                            tokio::task::spawn_blocking(move || scan_running_instances(&dir2))
                                .await
                                .unwrap_or_default();
                        {
                            let mut guard = shared.write().await;
                            guard.running = running.clone();
                        }
                        emit(WorkerEvent::RunningInstancesUpdated { running });
                        emit(WorkerEvent::Toast {
                            text: format!("Stopped all {count} running Roblox instance(s)."),
                            level: ToastLevel::Info,
                        });
                    });
                }
                UiCommand::DeleteAccountClone { account_id } => {
                    let dir = paths.instances_dir.clone();
                    let dir2 = paths.instances_dir.clone();
                    let shared = Arc::clone(&shared);
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        {
                            let mut guard = shared.write().await;
                            guard.tracker.clear_account(&sanitize_id(&account_id));
                        }
                        let _ = tokio::task::spawn_blocking(move || delete_clone(&dir, &account_id))
                            .await;
                        let bundles =
                            tokio::task::spawn_blocking(move || list_cloned_bundles(&dir2))
                                .await
                                .unwrap_or_default();
                        emit(WorkerEvent::ClonedBundlesListed { bundles });
                    });
                }
                UiCommand::RebuildAllClones { accounts, config } => {
                    let paths = paths.clone();
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        let total = accounts.len();
                        let mut ok_count = 0usize;
                        for (idx, acct) in accounts.into_iter().enumerate() {
                            emit(WorkerEvent::Status(format!(
                                "Rebuilding clone {}/{} for {}...",
                                idx + 1,
                                total,
                                acct.username
                            )));
                            let src = config.roblox_app_path.clone();
                            let dir = paths.instances_dir.clone();
                            let aid = acct.id.clone();
                            let uname = acct.username.clone();
                            let res = tokio::task::spawn_blocking(move || {
                                let _ = delete_clone(&dir, &aid);
                                ensure_account_bundle(&src, &dir, &aid, &uname)
                            })
                            .await;
                            if matches!(res, Ok(Ok(_))) {
                                ok_count += 1;
                            }
                        }
                        let dir = paths.instances_dir.clone();
                        let bundles =
                            tokio::task::spawn_blocking(move || list_cloned_bundles(&dir))
                                .await
                                .unwrap_or_default();
                        emit(WorkerEvent::ClonedBundlesListed { bundles });
                        emit(WorkerEvent::Toast {
                            text: format!("Rebuilt {ok_count}/{total} Roblox.app clone(s)."),
                            level: ToastLevel::Success,
                        });
                    });
                }
                UiCommand::UpdateRoblox { accounts, config } => {
                    let paths = paths.clone();
                    let emit = emit.clone();
                    emit(WorkerEvent::Status("Running Roblox updater...".into()));
                    tokio::spawn(async move {
                        let src_old = config.roblox_app_path.clone();
                        let old_version =
                            tokio::task::spawn_blocking(move || read_bundle_version(&src_old).ok())
                                .await
                                .unwrap_or(None);

                        let src_upd = config.roblox_app_path.clone();
                        let update_res =
                            tokio::task::spawn_blocking(move || run_roblox_updater(&src_upd)).await;
                        match update_res {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => {
                                emit(WorkerEvent::RobloxUpdateFinished {
                                    message: format!("Roblox update failed: {e}"),
                                    level: ToastLevel::Error,
                                });
                                emit(WorkerEvent::Status("Ready.".into()));
                                return;
                            }
                            Err(e) => {
                                emit(WorkerEvent::RobloxUpdateFinished {
                                    message: format!("Roblox update failed: {e}"),
                                    level: ToastLevel::Error,
                                });
                                emit(WorkerEvent::Status("Ready.".into()));
                                return;
                            }
                        }

                        let src_new = config.roblox_app_path.clone();
                        let new_version =
                            tokio::task::spawn_blocking(move || read_bundle_version(&src_new).ok())
                                .await
                                .unwrap_or(None);

                        let dir_scan = paths.instances_dir.clone();
                        let (existing_bundles, running) = tokio::task::spawn_blocking(move || {
                            (
                                list_cloned_bundles(&dir_scan),
                                scan_running_instances(&dir_scan),
                            )
                        })
                        .await
                        .unwrap_or_default();

                        if new_version.is_some() && new_version != old_version {
                            let acct_map: HashMap<String, Account> = accounts
                                .into_iter()
                                .map(|a| (sanitize_id(&a.id), a))
                                .collect();
                            let mut rebuilt = 0usize;
                            let mut skipped_running = 0usize;

                            for bundle in existing_bundles {
                                if bundle.source_version == new_version {
                                    continue;
                                }
                                if running.contains_key(&bundle.account_id) {
                                    skipped_running += 1;
                                    continue;
                                }
                                if let Some(acct) = acct_map.get(&bundle.account_id) {
                                    emit(WorkerEvent::Status(format!(
                                        "Updating clone for {}...",
                                        acct.username
                                    )));
                                    let src = config.roblox_app_path.clone();
                                    let dir = paths.instances_dir.clone();
                                    let aid = acct.id.clone();
                                    let uname = acct.username.clone();
                                    let res = tokio::task::spawn_blocking(move || {
                                        ensure_account_bundle(&src, &dir, &aid, &uname)
                                    })
                                    .await;
                                    if matches!(res, Ok(Ok(_))) {
                                        rebuilt += 1;
                                    }
                                }
                            }

                            let dir_list = paths.instances_dir.clone();
                            let bundles =
                                tokio::task::spawn_blocking(move || list_cloned_bundles(&dir_list))
                                    .await
                                    .unwrap_or_default();
                            emit(WorkerEvent::ClonedBundlesListed { bundles });

                            let ver_label = new_version.as_deref().unwrap_or("unknown");
                            let message = match (rebuilt, skipped_running) {
                                (0, 0) => format!("Updated Roblox to {ver_label}."),
                                (r, 0) => {
                                    format!("Updated Roblox to {ver_label} and refreshed {r} clone(s).")
                                }
                                (0, s) => format!(
                                    "Updated Roblox to {ver_label} ({s} running clone(s) will update on next launch)."
                                ),
                                (r, s) => format!(
                                    "Updated Roblox to {ver_label}, refreshed {r} clone(s) ({s} running will update on next launch)."
                                ),
                            };
                            emit(WorkerEvent::RobloxUpdateFinished {
                                message,
                                level: ToastLevel::Success,
                            });
                        } else {
                            emit(WorkerEvent::ClonedBundlesListed {
                                bundles: existing_bundles,
                            });
                            let ver_label = new_version
                                .or(old_version)
                                .unwrap_or_else(|| "unknown".into());
                            emit(WorkerEvent::RobloxUpdateFinished {
                                message: format!(
                                    "Roblox updater finished (version {ver_label} — unchanged)."
                                ),
                                level: ToastLevel::Info,
                            });
                        }
                        emit(WorkerEvent::Status("Ready.".into()));
                    });
                }
                UiCommand::CleanOrphanClones { valid_account_ids } => {
                    let dir = paths.instances_dir.clone();
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        let valid_set: HashSet<String> = valid_account_ids.into_iter().collect();
                        let dir_clone = dir.clone();
                        let removed = tokio::task::spawn_blocking(move || {
                            prune_orphan_clones(&dir_clone, &valid_set)
                        })
                        .await
                        .unwrap_or(0);
                        let bundles = tokio::task::spawn_blocking(move || list_cloned_bundles(&dir))
                            .await
                            .unwrap_or_default();
                        emit(WorkerEvent::ClonedBundlesListed { bundles });
                        emit(WorkerEvent::Toast {
                            text: format!("Cleaned {removed} unused Roblox.app clone(s)."),
                            level: ToastLevel::Info,
                        });
                    });
                }
                UiCommand::ListClonedBundles => {
                    let dir = paths.instances_dir.clone();
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        let bundles = tokio::task::spawn_blocking(move || list_cloned_bundles(&dir))
                            .await
                            .unwrap_or_default();
                        emit(WorkerEvent::ClonedBundlesListed { bundles });
                    });
                }
                UiCommand::FetchFavorites { user_id } => {
                    let client = client.clone();
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        let result = client
                            .fetch_favorite_games(user_id)
                            .await
                            .map_err(|e| e.to_string());
                        emit(WorkerEvent::FavoritesLoaded { user_id, result });
                    });
                }
                UiCommand::SearchGames { query } => {
                    let client = client.clone();
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        let result = client.search_games(&query).await.map_err(|e| e.to_string());
                        emit(WorkerEvent::SearchGamesLoaded { result });
                    });
                }
                UiCommand::FetchPublicServers {
                    place_id,
                    mode,
                    sort_order,
                    exclude_full,
                    cursor,
                    append,
                    cookie,
                    user_id,
                } => {
                    let client = client.clone();
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        let res = client
                            .fetch_servers(
                                place_id,
                                mode,
                                sort_order,
                                exclude_full,
                                cursor.as_deref(),
                                cookie.as_deref(),
                                user_id,
                            )
                            .await
                            .map_err(|e| e.to_string());
                        let game_name = if !append && res.is_ok() {
                            client
                                .fetch_game_by_place_id(place_id)
                                .await
                                .ok()
                                .map(|g| g.name)
                        } else {
                            None
                        };
                        emit(WorkerEvent::PublicServersLoaded {
                            place_id,
                            mode,
                            game_name,
                            append,
                            result: res,
                        });
                    });
                }
                UiCommand::FetchGameMetadata { place_id } => {
                    let client = client.clone();
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        if let Ok(game) = client.fetch_game_by_place_id(place_id).await {
                            emit(WorkerEvent::GameMetadataLoaded { game });
                        }
                    });
                }
                UiCommand::FetchImage { url } => {
                    if validate_roblox_image_url(&url).is_err() {
                        continue;
                    }
                    let should_fetch = {
                        let mut guard = shared.write().await;
                        guard.in_flight_images.insert(url.clone())
                    };
                    if !should_fetch {
                        continue;
                    }
                    let client = client.clone();
                    let cache_path = paths.cached_image_path(&url);
                    let emit = emit.clone();
                    let shared = Arc::clone(&shared);
                    tokio::spawn(async move {
                        let bytes_opt = if cache_path.exists() {
                            fs::read(&cache_path).ok()
                        } else if let Ok(bytes) = client.download_image_bytes(&url).await {
                            let _ = atomic_write(&cache_path, &bytes);
                            Some(bytes)
                        } else {
                            None
                        };

                        {
                            let mut guard = shared.write().await;
                            guard.in_flight_images.remove(&url);
                        }
                        if let Some(bytes) = bytes_opt {
                            emit(WorkerEvent::ImageLoaded { url, bytes });
                        }
                    });
                }
                UiCommand::CheckForAppUpdate { manual } => {
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        let result = crate::updater::check_latest_release()
                            .await
                            .map_err(|e| e.to_string());
                        emit(WorkerEvent::AppUpdateChecked { manual, result });
                    });
                }
            }
        }
    });

    (cmd_tx, evt_rx)
}

async fn launch_batch(
    client: RobloxClient,
    paths: AppPaths,
    shared: Arc<RwLock<MonitorState>>,
    emit: impl Fn(WorkerEvent) + Clone + Send + 'static,
    accounts: Vec<Account>,
    target: LaunchTarget,
    config: AppConfig,
) {
    let mut queued = Vec::new();
    {
        let mut guard = shared.write().await;
        for acct in accounts {
            let sid = sanitize_id(&acct.id);
            if guard.launching_accounts.insert(sid) {
                queued.push(acct);
            }
        }
    }

    if queued.is_empty() {
        emit(WorkerEvent::LaunchBatchFinished);
        return;
    }

    let total = queued.len();
    let mut launched_ok = 0usize;

    for (idx, acct) in queued.into_iter().enumerate() {
        let sid = sanitize_id(&acct.id);
        emit(WorkerEvent::Status(format!(
            "Preparing instance {}/{} for {}...",
            idx + 1,
            total,
            acct.username
        )));

        let launch_res = launch_single_account(&client, &paths, &config, &acct, &target).await;
        {
            let mut guard = shared.write().await;
            guard.launching_accounts.remove(&sid);
        }

        match launch_res {
            Ok(()) => {
                launched_ok += 1;
                {
                    let mut guard = shared.write().await;
                    if matches!(target, LaunchTarget::HomeApp) {
                        guard.tracker.clear_account(&sid);
                    } else {
                        guard.tracker.register_launch(
                            sid,
                            target.clone(),
                            Instant::now(),
                        );
                    }
                }
                emit(WorkerEvent::AccountLaunched {
                    account_id: acct.id.clone(),
                    launched_at: Utc::now(),
                });
            }
            Err(e) => {
                let err_str = e.to_string();
                let cookie_invalid = err_str.contains("401")
                    || err_str.contains("expired")
                    || err_str.contains("unauthorized");
                emit(WorkerEvent::LaunchFailed {
                    account_id: acct.id.clone(),
                    error: format!("{}: {err_str}", acct.username),
                    cookie_invalid,
                });
            }
        }

        if idx + 1 < total && config.bulk_launch_delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(config.bulk_launch_delay_ms)).await;
        }
    }

    let dir = paths.instances_dir.clone();
    let running = tokio::task::spawn_blocking(move || scan_running_instances(&dir))
        .await
        .unwrap_or_default();
    {
        let mut guard = shared.write().await;
        guard.running = running.clone();
    }
    emit(WorkerEvent::RunningInstancesUpdated { running });

    if launched_ok > 0 {
        let toast_text = if matches!(target, LaunchTarget::HomeApp) {
            format!("Opened Roblox app for {launched_ok}/{total} account(s).")
        } else {
            format!(
                "Launched {launched_ok}/{total} account(s) into {}.",
                target.summary()
            )
        };
        emit(WorkerEvent::Toast {
            text: toast_text,
            level: ToastLevel::Success,
        });
    }
    emit(WorkerEvent::Status("Ready.".into()));
    emit(WorkerEvent::LaunchBatchFinished);
}

async fn launch_single_account(
    client: &RobloxClient,
    paths: &AppPaths,
    config: &AppConfig,
    acct: &Account,
    target: &LaunchTarget,
) -> Result<()> {
    let ticket = client.fetch_auth_ticket(&acct.cookie).await?;
    let launch_url = build_roblox_player_url(target, &ticket)?;

    let src_app = config.roblox_app_path.clone();
    let instances_dir = paths.instances_dir.clone();
    let aid = acct.id.clone();
    let aid_launch = aid.clone();
    let uname = acct.username.clone();

    #[cfg(target_os = "macos")]
    {
        let kill_dir = instances_dir.clone();
        let kill_aid = aid.clone();
        let _ = tokio::task::spawn_blocking(move || kill_account_instance(&kill_dir, &kill_aid))
            .await;
    }

    let clone_app = tokio::task::spawn_blocking(move || {
        ensure_account_bundle(&src_app, &instances_dir, &aid, &uname)
    })
    .await??;

    tokio::task::spawn_blocking(move || {
        launch_account_instance(&aid_launch, &clone_app, &launch_url)
    })
    .await??;
    Ok(())
}

async fn import_single_cookie(
    client: &RobloxClient,
    cookie: &str,
    group: &str,
) -> Result<ImportedAccountResult> {
    let cleaned = normalize_cookie(cookie);
    let user = client.validate_cookie(&cleaned).await?;
    let uid_str = user.id.to_string();

    let avatar_url = client
        .fetch_avatar_headshots(&[user.id])
        .await
        .ok()
        .and_then(|m| m.get(&user.id).cloned());
    let presence = client
        .fetch_presences(Some(&cleaned), &[user.id])
        .await
        .ok()
        .and_then(|m| m.get(&user.id).cloned());

    let group_name = if group.trim().is_empty() {
        "Default".to_string()
    } else {
        group.trim().to_string()
    };

    let account = Account {
        id: uid_str,
        username: user.name,
        display_name: user.display_name,
        alias: String::new(),
        group: group_name,
        description: String::new(),
        cookie: cleaned,
        added_at: Utc::now(),
        last_used_at: None,
        last_validated_at: Some(Utc::now()),
        cookie_valid: true,
        auto_relaunch: false,
        avatar_url,
        passkey: None,
    };

    Ok(ImportedAccountResult { account, presence })
}

pub fn normalize_cookie(raw: &str) -> String {
    let mut s = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    if let Some(stripped) = s.strip_prefix(".ROBLOSECURITY=") {
        s = stripped.to_string();
    }
    if let Some(idx) = s.find("_|WARNING:") {
        s = s[idx..].to_string();
    }
    if let Some(end) = s.find(';') {
        s = s[..end].to_string();
    }
    s.trim().to_string()
}

pub fn extract_cookies_from_bulk_text(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cookie = normalize_cookie(trimmed);
        if cookie.len() >= 20 && seen.insert(cookie.clone()) {
            out.push(cookie);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_bulk_cookies_handles_prefixes_and_combo_lines() {
        let raw = "
            .ROBLOSECURITY=_|WARNING:-DO-NOT-SHARE-THIS|--COOKIE_ONE; Path=/
            user:pass:_|WARNING:-DO-NOT-SHARE-THIS|--COOKIE_TWO
            _|WARNING:-DO-NOT-SHARE-THIS|--COOKIE_ONE
        ";
        let extracted = extract_cookies_from_bulk_text(raw);
        assert_eq!(extracted.len(), 2);
        assert_eq!(extracted[0], "_|WARNING:-DO-NOT-SHARE-THIS|--COOKIE_ONE");
        assert_eq!(extracted[1], "_|WARNING:-DO-NOT-SHARE-THIS|--COOKIE_TWO");
    }
}
