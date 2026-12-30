pub mod accounts;
pub mod games;
pub mod launch_bar;
pub mod modals;
pub mod settings;
pub mod theme;

use crate::app_state::{MainTab, ToastLevel, ToastMessage, UiCommand, WorkerEvent};
use crate::crypto::{
    decrypt_vault, decrypt_vault_with_password, delete_keychain_key, derive_key_from_password,
    encrypt_vault, generate_salt, get_or_create_keychain_key,
};
use crate::instance_manager::{ClonedBundleInfo, RunningInstance};
use crate::models::{Account, AppConfig, GameInfo, PresenceInfo, VaultAuthMode, VaultData};
use crate::storage::{
    load_config, load_games_list, load_vault_envelope, save_config, save_games_list,
    save_vault_envelope, AppPaths,
};
use crate::updater::{open_release_url, ReleaseUpdateInfo, CURRENT_VERSION};
use crate::worker::spawn_worker;
use accounts::{render_accounts_tab, AccountsUiAction, AccountsViewState};
use chrono::Utc;
use egui::{CornerRadius, Frame, Margin, RichText, Stroke};
use games::{render_games_tab, GamesUiAction, GamesViewState};
use launch_bar::{render_footer_status_bar, render_launch_bar, LaunchBarAction, LaunchBarState};
use modals::{
    parse_bulk_login_input, render_modals, BulkLoginEntry, BulkLoginModal, BulkLoginStatus,
    ConfirmDeleteModal, EditAccountModal, ImportCookieModal, ModalAction, PasswordSetupModal,
};
use settings::{render_settings_tab, SettingsAction};
use std::collections::{HashMap, HashSet};
use theme::{
    apply_macos_theme, card_frame, chrome_panel_frame, donate_button, primary_button,
    secondary_button, segmented_tab_button, status_pill, styled_text_edit, ThemeColors,
};
use tokio::sync::mpsc;
use zeroize::{Zeroize, Zeroizing};

const MAX_TEXTURE_DIM: u32 = 1024;
// Replace with your Buy Me a Coffee slug/URL (must stay https://buymeacoffee.com/...)
pub const BUY_ME_A_COFFEE_URL: &str = "https://buymeacoffee.com/nowbat";

pub fn open_buy_me_a_coffee() -> anyhow::Result<()> {
    let parsed = url::Url::parse(BUY_ME_A_COFFEE_URL)?;
    let host = parsed.host_str().unwrap_or("");
    if parsed.scheme() != "https" || (host != "buymeacoffee.com" && !host.ends_with(".buymeacoffee.com"))
    {
        anyhow::bail!("Invalid Buy Me a Coffee URL");
    }
    if BUY_ME_A_COFFEE_URL.chars().any(|c| c.is_control()) {
        anyhow::bail!("URL contains invalid characters");
    }
    crate::platform::open_external_url(BUY_ME_A_COFFEE_URL)
}

enum VaultUnlockState {
    Unlocked {
        key: Zeroizing<[u8; 32]>,
        mode: VaultAuthMode,
        salt: Option<Vec<u8>>,
    },
    LockedPassword {
        password_input: String,
        error: Option<String>,
    },
    FatalError(String),
}

pub struct RamMacApp {
    paths: AppPaths,
    config: AppConfig,
    theme: ThemeColors,
    vault_state: VaultUnlockState,
    accounts: Vec<Account>,
    presences: HashMap<String, PresenceInfo>,
    running: HashMap<String, RunningInstance>,
    recent_games: Vec<GameInfo>,
    pinned_games: Vec<GameInfo>,
    cloned_bundles: Vec<ClonedBundleInfo>,
    textures: HashMap<String, egui::TextureHandle>,
    requested_images: HashSet<String>,

    active_tab: MainTab,
    accounts_state: AccountsViewState,
    games_state: GamesViewState,
    launch_bar: LaunchBarState,
    import_modal: ImportCookieModal,
    bulk_login_modal: BulkLoginModal,
    edit_modal: Option<EditAccountModal>,
    delete_modal: Option<ConfirmDeleteModal>,
    password_modal: PasswordSetupModal,
    update_modal: Option<ReleaseUpdateInfo>,

    status_text: String,
    last_toast: Option<ToastMessage>,
    browser_login_busy: bool,
    refresh_status_busy: bool,
    validate_sessions_busy: bool,
    launch_busy: bool,
    roblox_update_busy: bool,
    app_update_check_busy: bool,

    cmd_tx: mpsc::UnboundedSender<UiCommand>,
    evt_rx: mpsc::UnboundedReceiver<WorkerEvent>,
    #[cfg(feature = "demo-capture")]
    demo_capture: Option<DemoRuntimeState>,
}

#[cfg(feature = "demo-capture")]
pub struct DemoCaptureConfig {
    pub tab: MainTab,
    pub output_path: std::path::PathBuf,
}

#[cfg(feature = "demo-capture")]
struct DemoRuntimeState {
    output_path: std::path::PathBuf,
    frame_idx: u32,
    saved: bool,
    _cmd_rx: mpsc::UnboundedReceiver<UiCommand>,
    _evt_tx: mpsc::UnboundedSender<WorkerEvent>,
}

impl RamMacApp {
    pub fn new(cc: &eframe::CreationContext<'_>, paths: AppPaths) -> Self {
        crate::instance_manager::ensure_multi_instance_ready();
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let config = load_config(&paths);
        let theme = apply_macos_theme(&cc.egui_ctx);

        let recent_games = load_games_list(&paths.recent_games_file);
        let pinned_games = load_games_list(&paths.pinned_games_file);

        let (cmd_tx, evt_rx) = spawn_worker(paths.clone(), config.clone(), cc.egui_ctx.clone());

        let (vault_state, accounts) = init_vault(&paths);
        if matches!(vault_state, VaultUnlockState::Unlocked { .. }) {
            let _ = cmd_tx.send(UiCommand::SyncMonitorState {
                accounts: accounts.clone(),
                config: config.clone(),
            });
            let _ = cmd_tx.send(UiCommand::RefreshAll {
                accounts: accounts.clone(),
                validate_cookies: false,
            });
            let _ = cmd_tx.send(UiCommand::ListClonedBundles);
            if config.check_for_updates {
                let _ = cmd_tx.send(UiCommand::CheckForAppUpdate { manual: false });
            }
        }

        Self {
            paths,
            config,
            theme,
            vault_state,
            accounts,
            presences: HashMap::new(),
            running: HashMap::new(),
            recent_games,
            pinned_games,
            cloned_bundles: Vec::new(),
            textures: HashMap::new(),
            requested_images: HashSet::new(),
            active_tab: MainTab::Accounts,
            accounts_state: AccountsViewState::default(),
            games_state: GamesViewState::default(),
            launch_bar: LaunchBarState::default(),
            import_modal: ImportCookieModal::default(),
            bulk_login_modal: BulkLoginModal::default(),
            edit_modal: None,
            delete_modal: None,
            password_modal: PasswordSetupModal::default(),
            update_modal: None,
            status_text: "Ready".to_string(),
            last_toast: None,
            browser_login_busy: false,
            refresh_status_busy: false,
            validate_sessions_busy: false,
            launch_busy: false,
            roblox_update_busy: false,
            app_update_check_busy: false,
            cmd_tx,
            evt_rx,
            #[cfg(feature = "demo-capture")]
            demo_capture: None,
        }
    }

    #[cfg(feature = "demo-capture")]
    pub fn new_demo(cc: &eframe::CreationContext<'_>, cfg: DemoCaptureConfig) -> Self {
        use crate::models::{PresenceType, SortMode};
        use std::path::PathBuf;

        egui_extras::install_image_loaders(&cc.egui_ctx);
        let config = AppConfig {
            auto_relaunch_enabled: true,
            sort_mode: SortMode::GroupThenName,
            sort_ascending: true,
            ..Default::default()
        };
        let theme = apply_macos_theme(&cc.egui_ctx);

        let paths = AppPaths {
            instances_dir: PathBuf::from("~/Library/Application Support/romac/instances"),
            image_cache_dir: PathBuf::from("~/Library/Application Support/romac/cache/images"),
            vault_file: PathBuf::from("~/Library/Application Support/romac/vault.enc"),
            config_file: PathBuf::from("~/Library/Application Support/romac/config.json"),
            recent_games_file: PathBuf::from("~/Library/Application Support/romac/recent_games.json"),
            pinned_games_file: PathBuf::from("~/Library/Application Support/romac/pinned_games.json"),
        };

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (evt_tx, evt_rx) = mpsc::unbounded_channel();

        let now = Utc::now();
        let accounts = vec![
            Account {
                id: "100001".into(),
                username: "AlexBuilder".into(),
                display_name: "Alex".into(),
                alias: "Main".into(),
                group: "Mains".into(),
                description: "Primary account".into(),
                cookie: "demo-redacted".into(),
                added_at: now - chrono::Duration::days(3),
                last_used_at: Some(now - chrono::Duration::minutes(12)),
                last_validated_at: Some(now),
                cookie_valid: true,
                auto_relaunch: true,
                avatar_url: Some("demo://avatar/100001".into()),
                passkey: None,
            },
            Account {
                id: "100002".into(),
                username: "SkyTrader_Alt".into(),
                display_name: "SkyTrader".into(),
                alias: "Trading".into(),
                group: "Alts".into(),
                description: "Trade hub session".into(),
                cookie: "demo-redacted".into(),
                added_at: now - chrono::Duration::days(5),
                last_used_at: Some(now - chrono::Duration::minutes(10)),
                last_validated_at: Some(now),
                cookie_valid: true,
                auto_relaunch: true,
                avatar_url: Some("demo://avatar/100002".into()),
                passkey: None,
            },
            Account {
                id: "100003".into(),
                username: "NovaGrind01".into(),
                display_name: "Nova".into(),
                alias: "AFK #1".into(),
                group: "Farm".into(),
                description: String::new(),
                cookie: "demo-redacted".into(),
                added_at: now - chrono::Duration::days(8),
                last_used_at: Some(now - chrono::Duration::hours(2)),
                last_validated_at: Some(now),
                cookie_valid: true,
                auto_relaunch: true,
                avatar_url: Some("demo://avatar/100003".into()),
                passkey: None,
            },
            Account {
                id: "100004".into(),
                username: "PixelScout99".into(),
                display_name: "PixelScout".into(),
                alias: "Event Alt".into(),
                group: "Alts".into(),
                description: String::new(),
                cookie: "demo-redacted".into(),
                added_at: now - chrono::Duration::days(24),
                last_used_at: Some(now - chrono::Duration::days(6)),
                last_validated_at: Some(now - chrono::Duration::days(24)),
                cookie_valid: true,
                auto_relaunch: false,
                avatar_url: Some("demo://avatar/100004".into()),
                passkey: None,
            },
            Account {
                id: "100005".into(),
                username: "CobaltDev".into(),
                display_name: "Cobalt".into(),
                alias: "Studio".into(),
                group: "Dev".into(),
                description: String::new(),
                cookie: "demo-redacted".into(),
                added_at: now - chrono::Duration::days(2),
                last_used_at: Some(now - chrono::Duration::hours(5)),
                last_validated_at: Some(now),
                cookie_valid: true,
                auto_relaunch: false,
                avatar_url: Some("demo://avatar/100005".into()),
                passkey: None,
            },
        ];

        let mut presences = HashMap::new();
        presences.insert(
            "100001".into(),
            PresenceInfo {
                presence_type: PresenceType::InGame,
                last_location: "Blox Fruits".into(),
                place_id: Some(2753915549),
                game_id: Some("demo-job-1".into()),
                root_place_id: Some(2753915549),
                universe_id: Some(994732206),
            },
        );
        presences.insert(
            "100002".into(),
            PresenceInfo {
                presence_type: PresenceType::InGame,
                last_location: "Pet Simulator 99!".into(),
                place_id: Some(8737899170),
                game_id: Some("demo-job-2".into()),
                root_place_id: Some(8737899170),
                universe_id: Some(3317771874),
            },
        );
        presences.insert(
            "100003".into(),
            PresenceInfo {
                presence_type: PresenceType::Online,
                last_location: "Website".into(),
                ..Default::default()
            },
        );
        presences.insert(
            "100004".into(),
            PresenceInfo {
                presence_type: PresenceType::Offline,
                ..Default::default()
            },
        );
        presences.insert(
            "100005".into(),
            PresenceInfo {
                presence_type: PresenceType::InStudio,
                last_location: "Roblox Studio".into(),
                ..Default::default()
            },
        );

        let mut running = HashMap::new();
        running.insert(
            "100001".into(),
            RunningInstance {
                pid: 48210,
                clone_path: PathBuf::from(
                    "~/Library/Application Support/romac/instances/Roblox (AlexBuilder).app",
                ),
            },
        );
        running.insert(
            "100002".into(),
            RunningInstance {
                pid: 48294,
                clone_path: PathBuf::from(
                    "~/Library/Application Support/romac/instances/Roblox (SkyTrader_Alt).app",
                ),
            },
        );

        let pinned_games = vec![
            GameInfo {
                place_id: 2753915549,
                universe_id: Some(994732206),
                name: "Blox Fruits".into(),
                creator: "Gamer Robot Inc".into(),
                playing: Some(412_500),
                visits: None,
                icon_url: Some("demo://game/2753915549".into()),
                last_played_at: Some(now - chrono::Duration::minutes(12)),
                pinned: true,
            },
            GameInfo {
                place_id: 8737899170,
                universe_id: Some(3317771874),
                name: "Pet Simulator 99!".into(),
                creator: "BIG Games Pets".into(),
                playing: Some(94_200),
                visits: None,
                icon_url: Some("demo://game/8737899170".into()),
                last_played_at: Some(now - chrono::Duration::minutes(10)),
                pinned: true,
            },
        ];

        let recent_games = vec![
            GameInfo {
                place_id: 6516141723,
                universe_id: Some(2440500124),
                name: "DOORS".into(),
                creator: "LSPLASH".into(),
                playing: Some(38_900),
                visits: None,
                icon_url: Some("demo://game/6516141723".into()),
                last_played_at: Some(now - chrono::Duration::hours(3)),
                pinned: false,
            },
            GameInfo {
                place_id: 6872265039,
                universe_id: Some(2619619496),
                name: "BedWars".into(),
                creator: "Easy.gg".into(),
                playing: Some(27_100),
                visits: None,
                icon_url: Some("demo://game/6872265039".into()),
                last_played_at: Some(now - chrono::Duration::hours(6)),
                pinned: false,
            },
            GameInfo {
                place_id: 920587237,
                universe_id: Some(383310974),
                name: "Adopt Me!".into(),
                creator: "DreamCraft".into(),
                playing: Some(118_400),
                visits: None,
                icon_url: Some("demo://game/920587237".into()),
                last_played_at: Some(now - chrono::Duration::days(1)),
                pinned: false,
            },
        ];

        let cloned_bundles = vec![
            ClonedBundleInfo {
                account_id: "100001".into(),
                bundle_name: "Roblox (AlexBuilder).app".into(),
                bundle_path: PathBuf::from(
                    "~/Library/Application Support/romac/instances/Roblox (AlexBuilder).app",
                ),
                source_version: Some("7491426 (0.749.0)".into()),
            },
            ClonedBundleInfo {
                account_id: "100002".into(),
                bundle_name: "Roblox (SkyTrader_Alt).app".into(),
                bundle_path: PathBuf::from(
                    "~/Library/Application Support/romac/instances/Roblox (SkyTrader_Alt).app",
                ),
                source_version: Some("7491426 (0.749.0)".into()),
            },
            ClonedBundleInfo {
                account_id: "100003".into(),
                bundle_name: "Roblox (NovaGrind01).app".into(),
                bundle_path: PathBuf::from(
                    "~/Library/Application Support/romac/instances/Roblox (NovaGrind01).app",
                ),
                source_version: Some("7491426 (0.749.0)".into()),
            },
        ];

        let mut textures = HashMap::new();
        let avatar_specs: [(&str, [u8; 3], [u8; 3]); 5] = [
            ("demo://avatar/100001", [56, 189, 248], [37, 99, 235]),
            ("demo://avatar/100002", [52, 211, 153], [5, 150, 105]),
            ("demo://avatar/100003", [167, 139, 250], [109, 40, 217]),
            ("demo://avatar/100004", [251, 191, 36], [217, 119, 6]),
            ("demo://avatar/100005", [248, 113, 113], [220, 38, 38]),
        ];
        for (url, c1, c2) in avatar_specs {
            let img = make_demo_tile(56, c1, c2, true);
            textures.insert(
                url.to_string(),
                cc.egui_ctx
                    .load_texture(url, img, egui::TextureOptions::LINEAR),
            );
        }

        let game_specs: [(&str, [u8; 3], [u8; 3]); 5] = [
            ("demo://game/2753915549", [14, 165, 233], [30, 64, 175]),
            ("demo://game/8737899170", [244, 114, 182], [147, 51, 234]),
            ("demo://game/6516141723", [234, 88, 12], [124, 45, 18]),
            ("demo://game/6872265039", [34, 197, 94], [21, 128, 61]),
            ("demo://game/920587237", [250, 204, 21], [234, 88, 12]),
        ];
        for (url, c1, c2) in game_specs {
            let img = make_demo_tile(88, c1, c2, false);
            textures.insert(
                url.to_string(),
                cc.egui_ctx
                    .load_texture(url, img, egui::TextureOptions::LINEAR),
            );
        }

        let mut accounts_state = AccountsViewState::default();
        accounts_state.selected_ids.insert("100001".into());
        accounts_state.selected_ids.insert("100002".into());
        accounts_state.selected_ids.insert("100003".into());

        let mut launch_bar = LaunchBarState::default();
        launch_bar.place_input = "2753915549".into();
        launch_bar.resolved_place_label = Some((2753915549, "Blox Fruits".into()));

        Self {
            paths,
            config,
            theme,
            vault_state: VaultUnlockState::Unlocked {
                key: Zeroizing::new([0u8; 32]),
                mode: VaultAuthMode::Keychain,
                salt: None,
            },
            accounts,
            presences,
            running,
            recent_games,
            pinned_games,
            cloned_bundles,
            textures,
            requested_images: HashSet::new(),
            active_tab: cfg.tab,
            accounts_state,
            games_state: GamesViewState::default(),
            launch_bar,
            import_modal: ImportCookieModal::default(),
            bulk_login_modal: BulkLoginModal::default(),
            edit_modal: None,
            delete_modal: None,
            password_modal: PasswordSetupModal::default(),
            update_modal: None,
            status_text: "Ready · 2 active clones".to_string(),
            last_toast: Some(ToastMessage {
                text: "Launched 2/2 account(s) into Place 2753915549.".into(),
                level: ToastLevel::Success,
            }),
            browser_login_busy: false,
            refresh_status_busy: false,
            validate_sessions_busy: false,
            launch_busy: false,
            roblox_update_busy: false,
            app_update_check_busy: false,
            cmd_tx,
            evt_rx,
            demo_capture: Some(DemoRuntimeState {
                output_path: cfg.output_path,
                frame_idx: 0,
                saved: false,
                _cmd_rx: cmd_rx,
                _evt_tx: evt_tx,
            }),
        }
    }

    fn push_toast(&mut self, text: impl Into<String>, level: ToastLevel) {
        self.last_toast = Some(ToastMessage {
            text: text.into(),
            level,
        });
    }

    fn save_vault(&mut self) {
        let VaultUnlockState::Unlocked { key, mode, salt } = &self.vault_state else {
            return;
        };
        let data = VaultData {
            accounts: self.accounts.clone(),
        };
        match encrypt_vault(&data, key, *mode, salt.as_deref()) {
            Ok(env) => {
                if let Err(e) = save_vault_envelope(&self.paths, &env) {
                    self.push_toast(format!("Failed to save vault: {e}"), ToastLevel::Error);
                }
            }
            Err(e) => self.push_toast(format!("Vault encryption error: {e}"), ToastLevel::Error),
        }
    }

    fn sync_worker_state(&self) {
        let _ = self.cmd_tx.send(UiCommand::SyncMonitorState {
            accounts: self.accounts.clone(),
            config: self.config.clone(),
        });
    }

    fn upsert_account(&mut self, mut acct: Account) {
        if let Some(existing) = self.accounts.iter_mut().find(|a| a.id == acct.id) {
            existing.username = acct.username;
            existing.display_name = acct.display_name;
            existing.cookie.zeroize();
            existing.cookie = acct.cookie;
            existing.added_at = acct.added_at;
            existing.last_validated_at = acct.last_validated_at;
            existing.cookie_valid = true;
            if acct.avatar_url.is_some() {
                existing.avatar_url = acct.avatar_url;
            }
            if acct.passkey.is_some() {
                existing.passkey = acct.passkey;
            }
            if existing.group.trim().is_empty() && !acct.group.trim().is_empty() {
                existing.group = acct.group;
            }
        } else {
            if acct.group.trim().is_empty() {
                acct.group = "Default".to_string();
            }
            self.accounts.push(acct);
        }
    }

    fn record_recent_game(&mut self, mut game: GameInfo) {
        game.last_played_at = Some(Utc::now());
        self.recent_games.retain(|g| g.place_id != game.place_id);
        self.recent_games.insert(0, game);
        if self.recent_games.len() > 25 {
            self.recent_games.truncate(25);
        }
        let _ = save_games_list(&self.paths.recent_games_file, &self.recent_games);
    }

    fn drain_worker_events(&mut self, ctx: &egui::Context) {
        while let Ok(evt) = self.evt_rx.try_recv() {
            match evt {
                WorkerEvent::Status(s) => {
                    self.status_text = s;
                }
                WorkerEvent::Toast { text, level } => {
                    self.push_toast(text, level);
                }
                WorkerEvent::BrowserLoginFinished { result } => {
                    self.browser_login_busy = false;
                    self.status_text = "Ready".to_string();
                    let bulk_idx = self.bulk_login_modal.current_idx;
                    match result {
                        Ok(Some(mut imported)) => {
                            if let Some(idx) = bulk_idx {
                                if self.bulk_login_modal.save_passkeys_to_vault {
                                    imported.account.passkey = self
                                        .bulk_login_modal
                                        .entries
                                        .get(idx)
                                        .and_then(|e| e.passkey.clone());
                                }
                            }
                            let uname = imported.account.username.clone();
                            let uid = imported.account.id.clone();
                            if let Some(p) = imported.presence {
                                self.presences.insert(uid, p);
                            }
                            self.upsert_account(imported.account);
                            self.save_vault();
                            self.sync_worker_state();
                            self.push_toast(format!("Logged in as {uname}"), ToastLevel::Success);

                            if let Some(idx) = bulk_idx {
                                if let Some(entry) = self.bulk_login_modal.entries.get_mut(idx) {
                                    entry.status = BulkLoginStatus::Done(uname);
                                    entry.zeroize();
                                }
                                if self.bulk_login_modal.stop_requested {
                                    self.bulk_login_modal.stop_requested = false;
                                    self.bulk_login_modal.current_idx = None;
                                    self.bulk_login_modal.paused = false;
                                } else if let Some(next_idx) =
                                    self.bulk_login_modal.next_pending_index(idx + 1)
                                {
                                    self.launch_bulk_login_index(next_idx, false);
                                } else {
                                    self.bulk_login_modal.current_idx = None;
                                    self.bulk_login_modal.paused = false;
                                    self.push_toast(
                                        format!(
                                            "Bulk login finished: {}/{} account(s) added.",
                                            self.bulk_login_modal.success_count(),
                                            self.bulk_login_modal.entries.len()
                                        ),
                                        ToastLevel::Success,
                                    );
                                }
                            }
                        }
                        Ok(None) => {
                            if let Some(idx) = bulk_idx {
                                let was_stop = self.bulk_login_modal.stop_requested;
                                let was_skip = self.bulk_login_modal.skip_requested;
                                self.bulk_login_modal.stop_requested = false;
                                self.bulk_login_modal.skip_requested = false;
                                if was_stop {
                                    if let Some(entry) =
                                        self.bulk_login_modal.entries.get_mut(idx)
                                    {
                                        entry.status = BulkLoginStatus::Skipped;
                                        entry.zeroize();
                                    }
                                    self.bulk_login_modal.current_idx = None;
                                    self.bulk_login_modal.paused = false;
                                    self.push_toast("Bulk login queue stopped.", ToastLevel::Info);
                                } else if was_skip {
                                    if let Some(entry) =
                                        self.bulk_login_modal.entries.get_mut(idx)
                                    {
                                        entry.status = BulkLoginStatus::Skipped;
                                        entry.zeroize();
                                    }
                                    if let Some(next_idx) =
                                        self.bulk_login_modal.next_pending_index(idx + 1)
                                    {
                                        self.launch_bulk_login_index(next_idx, false);
                                    } else {
                                        self.bulk_login_modal.current_idx = None;
                                        self.bulk_login_modal.paused = false;
                                    }
                                } else {
                                    if let Some(entry) =
                                        self.bulk_login_modal.entries.get_mut(idx)
                                    {
                                        entry.status = BulkLoginStatus::Pending;
                                    }
                                    self.bulk_login_modal.paused = true;
                                    self.push_toast(
                                        "Bulk login paused (window closed).",
                                        ToastLevel::Info,
                                    );
                                }
                            } else {
                                self.push_toast("Browser login closed.", ToastLevel::Info);
                            }
                        }
                        Err(err) => {
                            if let Some(idx) = bulk_idx {
                                if let Some(entry) = self.bulk_login_modal.entries.get_mut(idx) {
                                    entry.status = BulkLoginStatus::Failed(err.clone());
                                }
                                self.bulk_login_modal.paused = true;
                            }
                            self.push_toast(format!("Browser login failed: {err}"), ToastLevel::Error);
                        }
                    }
                }
                WorkerEvent::CookiesImported { imported, errors } => {
                    self.import_modal.busy = false;
                    self.status_text = "Ready".to_string();
                    let count = imported.len();
                    for item in imported {
                        if let Some(p) = item.presence {
                            self.presences.insert(item.account.id.clone(), p);
                        }
                        self.upsert_account(item.account);
                    }
                    if count > 0 {
                        self.save_vault();
                        self.sync_worker_state();
                    }
                    if errors.is_empty() {
                        self.import_modal.raw_input.zeroize();
                        self.import_modal.open = false;
                        self.push_toast(
                            format!("Imported {count} account(s)."),
                            ToastLevel::Success,
                        );
                    } else {
                        self.import_modal.error = Some(errors.join("\n"));
                        if count > 0 {
                            self.push_toast(
                                format!("Imported {count} account(s) with {} error(s).", errors.len()),
                                ToastLevel::Info,
                            );
                        }
                    }
                }
                WorkerEvent::AccountValidated {
                    account_id,
                    username,
                    display_name,
                    avatar_url,
                    valid,
                    error,
                } => {
                    if let Some(acct) = self.accounts.iter_mut().find(|a| a.id == account_id) {
                        acct.cookie_valid = valid;
                        acct.last_validated_at = Some(Utc::now());
                        if valid {
                            if !username.is_empty() {
                                acct.username = username.clone();
                            }
                            if !display_name.is_empty() {
                                acct.display_name = display_name;
                            }
                            if avatar_url.is_some() {
                                acct.avatar_url = avatar_url;
                            }
                        }
                    }
                    self.save_vault();
                    self.sync_worker_state();
                    if let Some(err) = error {
                        self.push_toast(format!("Validation failed: {err}"), ToastLevel::Error);
                    } else {
                        self.push_toast("Cookie validated.", ToastLevel::Success);
                    }
                }
                WorkerEvent::PresencesUpdated { presences } => {
                    self.presences = presences;
                }
                WorkerEvent::AvatarsUpdated { avatars } => {
                    let mut changed = false;
                    for acct in &mut self.accounts {
                        if let Some(url) = avatars.get(&acct.id) {
                            if acct.avatar_url.as_ref() != Some(url) {
                                acct.avatar_url = Some(url.clone());
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        self.save_vault();
                    }
                }
                WorkerEvent::RunningInstancesUpdated { running } => {
                    self.running = running;
                }
                WorkerEvent::RefreshFinished {
                    validated_cookies,
                    account_count,
                } => {
                    self.refresh_status_busy = false;
                    if validated_cookies {
                        self.validate_sessions_busy = false;
                        self.push_toast(
                            format!("Validated and refreshed {account_count} account(s)."),
                            ToastLevel::Success,
                        );
                    } else {
                        self.push_toast(
                            format!("Refreshed status for {account_count} account(s)."),
                            ToastLevel::Success,
                        );
                    }
                }
                WorkerEvent::AccountLaunched {
                    account_id,
                    launched_at,
                } => {
                    if let Some(acct) = self.accounts.iter_mut().find(|a| a.id == account_id) {
                        acct.last_used_at = Some(launched_at);
                        acct.cookie_valid = true;
                    }
                    self.save_vault();
                    self.sync_worker_state();
                }
                WorkerEvent::LaunchFailed {
                    account_id,
                    error,
                    cookie_invalid,
                } => {
                    if cookie_invalid {
                        if let Some(acct) = self.accounts.iter_mut().find(|a| a.id == account_id) {
                            acct.cookie_valid = false;
                        }
                        self.save_vault();
                        self.sync_worker_state();
                    }
                    self.push_toast(error, ToastLevel::Error);
                }
                WorkerEvent::LaunchBatchFinished => {
                    self.launch_busy = false;
                }
                WorkerEvent::ClonedBundlesListed { bundles } => {
                    self.cloned_bundles = bundles;
                }
                WorkerEvent::RobloxUpdateFinished { message, level } => {
                    self.roblox_update_busy = false;
                    self.push_toast(message, level);
                }
                WorkerEvent::FavoritesLoaded { user_id, result } => {
                    self.games_state.loading_favorites = false;
                    match result {
                        Ok(games) => {
                            self.games_state
                                .favorites_cache
                                .insert(user_id.to_string(), games);
                        }
                        Err(e) => {
                            self.games_state.error_message = Some(e);
                        }
                    }
                }
                WorkerEvent::SearchGamesLoaded { result } => {
                    self.games_state.loading_search = false;
                    match result {
                        Ok(games) => {
                            self.games_state.search_results = games;
                        }
                        Err(e) => {
                            self.games_state.error_message = Some(e);
                        }
                    }
                }
                WorkerEvent::PublicServersLoaded {
                    place_id,
                    mode,
                    game_name,
                    append,
                    result,
                } => {
                    if self.games_state.servers_place_id != Some(place_id)
                        || self.games_state.servers_mode != mode
                    {
                        continue;
                    }
                    self.games_state.loading_servers = false;
                    match result {
                        Ok(mut page) => {
                            self.games_state.servers_place_id = Some(page.place_id);
                            self.games_state.servers_loaded_mode = Some(mode);
                            self.games_state.servers_next_cursor = page.next_page_cursor;
                            if game_name.is_some() {
                                self.games_state.servers_game_name = game_name;
                            }
                            if append {
                                crate::roblox_api::merge_friend_names(
                                    &mut page.servers,
                                    &self.games_state.servers_friends_by_job,
                                    false,
                                );
                                let existing: HashSet<String> = self
                                    .games_state
                                    .servers_list
                                    .iter()
                                    .map(|s| s.unique_key().to_string())
                                    .collect();
                                for srv in page.servers {
                                    if !existing.contains(srv.unique_key()) {
                                        self.games_state.servers_list.push(srv);
                                    }
                                }
                            } else {
                                self.games_state.servers_friends_by_job = page.friend_map;
                                self.games_state.servers_list = page.servers;
                            }
                            self.games_state.servers_error = None;
                        }
                        Err(e) => {
                            self.games_state.servers_error = Some(e);
                        }
                    }
                }
                WorkerEvent::GameMetadataLoaded { game } => {
                    self.launch_bar.resolved_place_label =
                        Some((game.place_id, game.name.clone()));
                    self.record_recent_game(game);
                }
                WorkerEvent::ImageLoaded { url, bytes } => {
                    if let Ok(dyn_img) = image::load_from_memory(&bytes) {
                        if dyn_img.width() <= MAX_TEXTURE_DIM && dyn_img.height() <= MAX_TEXTURE_DIM
                        {
                            let rgba = dyn_img.to_rgba8();
                            let size = [rgba.width() as usize, rgba.height() as usize];
                            let color_image =
                                egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                            let handle = ctx.load_texture(
                                url.clone(),
                                color_image,
                                egui::TextureOptions::LINEAR,
                            );
                            self.textures.insert(url, handle);
                        }
                    }
                }
                WorkerEvent::AppUpdateChecked { manual, result } => {
                    self.app_update_check_busy = false;
                    match result {
                        Ok(Some(info)) => {
                            let skipped = self.config.skipped_update_version.as_deref()
                                == Some(info.tag_name.as_str());
                            if manual || !skipped {
                                self.update_modal = Some(info);
                            }
                        }
                        Ok(None) => {
                            if manual {
                                self.push_toast(
                                    format!("RoMac v{CURRENT_VERSION} is up to date."),
                                    ToastLevel::Success,
                                );
                            }
                        }
                        Err(err) => {
                            if manual {
                                self.push_toast(
                                    format!("Update check failed: {err}"),
                                    ToastLevel::Error,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn selected_accounts(&self) -> Vec<Account> {
        self.accounts
            .iter()
            .filter(|a| self.accounts_state.selected_ids.contains(&a.id))
            .cloned()
            .collect()
    }

    fn request_public_servers(&mut self, place_input: &str, append: bool) {
        let place_id = match crate::instance_manager::extract_place_id_from_input(place_input) {
            Ok(pid) => pid,
            Err(e) => {
                self.games_state.servers_error = Some(e.to_string());
                self.games_state.loading_servers = false;
                return;
            }
        };

        let target_acct = self
            .games_state
            .servers_friend_account_id
            .as_ref()
            .and_then(|id| {
                self.accounts
                    .iter()
                    .find(|a| &a.id == id && a.cookie_valid && !a.cookie.trim().is_empty())
            })
            .or_else(|| {
                self.accounts.iter().find(|a| {
                    self.accounts_state.selected_ids.contains(&a.id)
                        && a.cookie_valid
                        && !a.cookie.trim().is_empty()
                })
            })
            .or_else(|| {
                self.accounts
                    .iter()
                    .find(|a| a.cookie_valid && !a.cookie.trim().is_empty())
            });
        let cookie = target_acct.map(|a| a.cookie.clone());
        let user_id = target_acct.and_then(|a| a.numeric_id());

        let cursor = if append {
            self.games_state.servers_next_cursor.clone()
        } else {
            None
        };

        let mode = self.games_state.servers_mode;
        if !append {
            if self.games_state.servers_place_id != Some(place_id) {
                self.games_state.servers_game_name = None;
                self.games_state.servers_list.clear();
                self.games_state.servers_friends_by_job.clear();
            } else if self.games_state.servers_loaded_mode != Some(mode) {
                self.games_state.servers_list.clear();
                self.games_state.servers_friends_by_job.clear();
            }
            self.games_state.servers_place_id = Some(place_id);
            self.games_state.servers_error = None;
            self.games_state.servers_next_cursor = None;
        }

        self.games_state.loading_servers = true;
        let _ = self.cmd_tx.send(UiCommand::FetchPublicServers {
            place_id,
            mode,
            sort_order: self.games_state.servers_sort,
            exclude_full: self.games_state.servers_exclude_full,
            cursor,
            append,
            cookie,
            user_id,
        });
    }

    fn trigger_launch_accounts(&mut self, target_accounts: Vec<Account>) {
        if target_accounts.is_empty() {
            let _ = self.cmd_tx.send(UiCommand::OpenBaseRoblox {
                config: self.config.clone(),
            });
            return;
        }
        if self.launch_busy {
            return;
        }
        self.launch_busy = true;
        match self.launch_bar.mode {
            crate::app_state::LaunchBarMode::PlaceOrLink => {
                let _ = self.cmd_tx.send(UiCommand::LaunchPlaceOrLink {
                    accounts: target_accounts,
                    place_input: self.launch_bar.place_input.clone(),
                    job_id: self.launch_bar.job_id_input.clone(),
                    config: self.config.clone(),
                });
            }
            crate::app_state::LaunchBarMode::FollowUser => {
                let _ = self.cmd_tx.send(UiCommand::FollowUser {
                    accounts: target_accounts,
                    target_input: self.launch_bar.follow_input.clone(),
                    known_user_id: self.launch_bar.follow_known_user_id,
                    config: self.config.clone(),
                });
            }
        }
    }

    fn lock_vault_and_scrub(&mut self) {
        for acct in &mut self.accounts {
            acct.cookie.zeroize();
            if let Some(pk) = &mut acct.passkey {
                pk.zeroize();
            }
        }
        self.accounts.clear();
        self.presences.clear();
        self.accounts_state.selected_ids.clear();
        self.edit_modal = None;
        self.delete_modal = None;
        self.import_modal.raw_input.zeroize();
        self.import_modal.open = false;
        let _ = self.cmd_tx.send(UiCommand::LockVault);
        self.vault_state = VaultUnlockState::LockedPassword {
            password_input: String::new(),
            error: None,
        };
    }

    fn open_import_cookie_modal(&mut self) {
        self.import_modal.open = true;
        self.import_modal.error = None;
        if self.import_modal.group.is_empty() {
            self.import_modal.group = "Default".to_string();
        }
    }

    fn start_browser_login(&mut self) {
        self.browser_login_busy = true;
        let _ = self.cmd_tx.send(UiCommand::StartBrowserLogin {
            group: "Default".to_string(),
            prefill: None,
        });
    }

    fn launch_bulk_login_index(&mut self, idx: usize, force_visible: bool) {
        let Some(entry) = self.bulk_login_modal.entries.get_mut(idx) else {
            self.bulk_login_modal.current_idx = None;
            return;
        };
        entry.status = BulkLoginStatus::InProgress;
        let prefill = if let Some(pk) = entry.passkey.clone() {
            Some(crate::login_webview::LoginPrefill {
                username: None,
                password: None,
                passkey: Some(pk),
                silent_passkey: !force_visible && self.bulk_login_modal.silent_passkeys,
            })
        } else {
            let username = if self.bulk_login_modal.auto_fill {
                entry.username.clone()
            } else {
                None
            };
            let password = if self.bulk_login_modal.auto_fill {
                entry.password.clone()
            } else {
                None
            };
            if username.is_some() || password.is_some() {
                Some(crate::login_webview::LoginPrefill {
                    username,
                    password,
                    passkey: None,
                    silent_passkey: false,
                })
            } else {
                None
            }
        };
        let group = if self.bulk_login_modal.group.trim().is_empty() {
            "Default".to_string()
        } else {
            self.bulk_login_modal.group.trim().to_string()
        };
        self.bulk_login_modal.current_idx = Some(idx);
        self.bulk_login_modal.paused = false;
        self.bulk_login_modal.skip_requested = false;
        self.bulk_login_modal.stop_requested = false;
        self.browser_login_busy = true;
        let _ = self.cmd_tx.send(UiCommand::StartBrowserLogin { group, prefill });
    }

    fn start_saved_passkey_relogin(&mut self, targets: Vec<Account>) {
        let entries: Vec<BulkLoginEntry> = targets
            .into_iter()
            .filter_map(|acct| {
                let pk = acct.passkey?;
                Some(BulkLoginEntry {
                    label: acct.username,
                    username: None,
                    password: None,
                    passkey: Some(pk),
                    status: BulkLoginStatus::Pending,
                })
            })
            .collect();
        if entries.is_empty() {
            return;
        }
        self.bulk_login_modal.clear_and_zeroize();
        self.bulk_login_modal.open = true;
        self.bulk_login_modal.entries = entries;
        self.launch_bulk_login_index(0, false);
    }
}

impl eframe::App for RamMacApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_worker_events(ctx);
        let t = self.theme;

        #[cfg(feature = "demo-capture")]
        if let Some(demo) = &mut self.demo_capture {
            let captured = ctx.input(|i| {
                i.events.iter().find_map(|ev| {
                    if let egui::Event::Screenshot { image, .. } = ev {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(img) = captured {
                if !demo.saved {
                    if let Some(parent) = demo.output_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let w = img.size[0] as u32;
                    let h = img.size[1] as u32;
                    if let Err(e) = image::save_buffer(
                        &demo.output_path,
                        img.as_raw(),
                        w,
                        h,
                        image::ColorType::Rgba8,
                    ) {
                        eprintln!("Screenshot save failed: {e}");
                    } else {
                        println!("SAVED:{}", demo.output_path.display());
                    }
                    demo.saved = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            } else if !demo.saved {
                if demo.frame_idx < 4 {
                    demo.frame_idx += 1;
                    ctx.request_repaint();
                } else if demo.frame_idx == 4 {
                    demo.frame_idx += 1;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                        egui::UserData::default(),
                    ));
                    ctx.request_repaint();
                } else if demo.frame_idx < 60 {
                    demo.frame_idx += 1;
                    ctx.request_repaint();
                } else {
                    eprintln!("Timed out waiting for screenshot event");
                    demo.saved = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // Locked / Fatal screens (centered vertically & horizontally)
        match &mut self.vault_state {
            VaultUnlockState::FatalError(err) => {
                let msg = err.clone();
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(t.canvas).inner_margin(Margin::same(24)))
                    .show(ctx, |ui| {
                        let avail = ui.available_size();
                        let top_pad = ((avail.y - 160.0) * 0.45).max(20.0);
                        ui.add_space(top_pad);
                        ui.vertical_centered(|ui| {
                            ui.allocate_ui(egui::vec2(380.0_f32.min(avail.x - 32.0), 0.0), |ui| {
                                card_frame(&t).show(ui, |ui| {
                                    ui.vertical_centered(|ui| {
                                        ui.heading("Vault Unavailable");
                                        ui.add_space(8.0);
                                        ui.label(RichText::new(msg).color(t.danger));
                                    });
                                });
                            });
                        });
                    });
                return;
            }
            VaultUnlockState::LockedPassword {
                password_input,
                error,
            } => {
                let mut unlock_attempt: Option<String> = None;
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(t.canvas).inner_margin(Margin::same(24)))
                    .show(ctx, |ui| {
                        let avail = ui.available_size();
                        let top_pad = ((avail.y - 210.0) * 0.43).max(24.0);
                        ui.add_space(top_pad);
                        ui.vertical_centered(|ui| {
                            let card_w = 360.0_f32.min(avail.x - 32.0);
                            ui.allocate_ui(egui::vec2(card_w, 0.0), |ui| {
                                card_frame(&t).show(ui, |ui| {
                                    ui.vertical_centered(|ui| {
                                        ui.heading("Unlock RoMac");
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new("Enter your master password to decrypt saved accounts.")
                                                .small()
                                                .color(t.text_secondary),
                                        );
                                    });
                                    ui.add_space(14.0);

                                    let resp = ui.add(
                                        styled_text_edit(
                                            password_input,
                                            f32::INFINITY,
                                            "Master Password",
                                        )
                                        .password(true),
                                    );
                                    let enter = resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter));

                                    ui.add_space(10.0);
                                    let btn = ui
                                        .allocate_ui(egui::vec2(ui.available_width(), 30.0), |ui| {
                                            primary_button(
                                                ui,
                                                &t,
                                                "Unlock Vault",
                                                !password_input.is_empty(),
                                            )
                                        })
                                        .inner;
                                    if (btn.clicked() || enter) && !password_input.is_empty() {
                                        unlock_attempt = Some(password_input.clone());
                                    }

                                    if let Some(err_msg) = error {
                                        ui.add_space(8.0);
                                        ui.vertical_centered(|ui| {
                                            ui.label(
                                                RichText::new(err_msg.as_str())
                                                    .small()
                                                    .color(t.danger),
                                            );
                                        });
                                    }
                                });
                            });
                        });
                    });

                if let Some(mut pw) = unlock_attempt {
                    match load_vault_envelope(&self.paths) {
                        Ok(Some(env)) => match decrypt_vault_with_password(&env, &pw) {
                            Ok((data, key, salt)) => {
                                if let VaultUnlockState::LockedPassword { password_input, .. } =
                                    &mut self.vault_state
                                {
                                    password_input.zeroize();
                                }
                                pw.zeroize();
                                self.accounts = data.accounts;
                                self.vault_state = VaultUnlockState::Unlocked {
                                    key,
                                    mode: VaultAuthMode::Password,
                                    salt: Some(salt),
                                };
                                self.sync_worker_state();
                                let _ = self.cmd_tx.send(UiCommand::RefreshAll {
                                    accounts: self.accounts.clone(),
                                    validate_cookies: false,
                                });
                                let _ = self.cmd_tx.send(UiCommand::ListClonedBundles);
                                if self.config.check_for_updates {
                                    let _ = self
                                        .cmd_tx
                                        .send(UiCommand::CheckForAppUpdate { manual: false });
                                }
                            }
                            Err(e) => {
                                pw.zeroize();
                                if let VaultUnlockState::LockedPassword { error, .. } =
                                    &mut self.vault_state
                                {
                                    *error = Some(e.to_string());
                                }
                            }
                        },
                        Ok(None) => {
                            pw.zeroize();
                        }
                        Err(e) => {
                            pw.zeroize();
                            self.vault_state = VaultUnlockState::FatalError(e.to_string());
                        }
                    }
                }
                return;
            }
            VaultUnlockState::Unlocked { .. } => {}
        }

        // Top Unified Toolbar (3-zone layout with mathematically centered segmented tabs)
        egui::TopBottomPanel::top("top_toolbar")
            .frame(
                chrome_panel_frame(&t)
                    .stroke(Stroke::new(1.0_f32, t.border)),
            )
            .exact_height(54.0)
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect();
                let seg_w = 256.0;
                let half_seg = seg_w * 0.5;

                // Left zone: App Title + Running Pill
                let left_rect = egui::Rect::from_min_max(
                    bar_rect.min,
                    egui::pos2(bar_rect.center().x - half_seg - 8.0, bar_rect.max.y),
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.label(RichText::new("RoMac").size(15.0).strong());
                        let (pill_fg, pill_bg) = if self.running.is_empty() {
                            (t.text_muted, t.stripe)
                        } else {
                            (t.success, t.success.gamma_multiply(0.14))
                        };
                        status_pill(
                            ui,
                            &format!("{} running", self.running.len()),
                            pill_fg,
                            pill_bg,
                        );
                    });
                });

                // Center zone: Mathematically centered Segmented Control (3 equal 82px tabs)
                let center_rect = egui::Rect::from_center_size(
                    bar_rect.center(),
                    egui::vec2(seg_w, 30.0),
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(center_rect), |ui| {
                    Frame::new()
                        .fill(t.input)
                        .stroke(Stroke::new(1.0_f32, t.border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                if segmented_tab_button(
                                    ui,
                                    &t,
                                    self.active_tab == MainTab::Accounts,
                                    "Accounts",
                                    82.0,
                                )
                                .clicked()
                                {
                                    self.active_tab = MainTab::Accounts;
                                }
                                if segmented_tab_button(
                                    ui,
                                    &t,
                                    self.active_tab == MainTab::Games,
                                    "Games",
                                    82.0,
                                )
                                .clicked()
                                {
                                    self.active_tab = MainTab::Games;
                                }
                                if segmented_tab_button(
                                    ui,
                                    &t,
                                    self.active_tab == MainTab::Settings,
                                    "Settings",
                                    82.0,
                                )
                                .clicked()
                                {
                                    self.active_tab = MainTab::Settings;
                                }
                            });
                        });
                });

                // Right zone: Donate + Import + Browser Login (fits cleanly at 840px min width)
                let right_rect = egui::Rect::from_min_max(
                    egui::pos2(bar_rect.center().x + half_seg + 8.0, bar_rect.min.y),
                    bar_rect.max,
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if primary_button(ui, &t, "Browser Login", !self.browser_login_busy)
                            .clicked()
                        {
                            self.start_browser_login();
                        }
                        if secondary_button(ui, &t, "Import", true).clicked() {
                            self.open_import_cookie_modal();
                        }
                        if donate_button(ui, &t, "Donate")
                            .on_hover_text("Support RoMac on Buy Me a Coffee")
                            .clicked()
                        {
                            if let Err(e) = open_buy_me_a_coffee() {
                                self.push_toast(
                                    format!("Failed to open link: {e}"),
                                    ToastLevel::Error,
                                );
                            }
                        }
                    });
                });
            });

        // Context-aware bottom bar: Launch Bar on Accounts & Games, slim status bar on Settings
        if self.active_tab == MainTab::Settings {
            egui::TopBottomPanel::bottom("bottom_status_bar")
                .frame(
                    Frame::new()
                        .fill(t.chrome)
                        .stroke(Stroke::new(1.0_f32, t.border))
                        .inner_margin(Margin::symmetric(16, 6)),
                )
                .exact_height(30.0)
                .show(ctx, |ui| {
                    render_footer_status_bar(
                        ui,
                        &t,
                        self.launch_bar.resolved_place_label.as_ref(),
                        &self.status_text,
                        self.last_toast.as_ref(),
                    );
                });
        } else {
            egui::TopBottomPanel::bottom("bottom_launch_bar")
                .frame(
                    chrome_panel_frame(&t)
                        .stroke(Stroke::new(1.0_f32, t.border)),
                )
                .show(ctx, |ui| {
                    let selected_count = self.accounts_state.selected_ids.len();
                    let bar_action = render_launch_bar(
                        ui,
                        &t,
                        &mut self.launch_bar,
                        &self.accounts,
                        selected_count,
                        self.launch_busy,
                        &self.status_text,
                        self.last_toast.as_ref(),
                    );
                    match bar_action {
                        LaunchBarAction::None => {}
                        LaunchBarAction::OpenBaseRoblox => {
                            let _ = self.cmd_tx.send(UiCommand::OpenBaseRoblox {
                                config: self.config.clone(),
                            });
                        }
                        LaunchBarAction::OpenServers => {
                            self.active_tab = MainTab::Games;
                            self.games_state.sub_tab = crate::app_state::GamesSubTab::Servers;
                            let input = self.launch_bar.place_input.trim().to_string();
                            if !input.is_empty() {
                                self.games_state.servers_place_input = input.clone();
                                self.request_public_servers(&input, false);
                            }
                        }
                        LaunchBarAction::LaunchPlaceOrLink | LaunchBarAction::FollowUser => {
                            let selected = self.selected_accounts();
                            self.trigger_launch_accounts(selected);
                        }
                    }
                });
        }

        // Main Central Panel
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(t.canvas)
                    .inner_margin(Margin::symmetric(16, 12)),
            )
            .show(ctx, |ui| {
                let cmd_tx = &self.cmd_tx;
                let requested_images = &mut self.requested_images;
                let mut request_image = |url: &str| {
                    if requested_images.insert(url.to_string()) {
                        let _ = cmd_tx.send(UiCommand::FetchImage {
                            url: url.to_string(),
                        });
                    }
                };

                match self.active_tab {
                    MainTab::Accounts => {
                        let act = render_accounts_tab(
                            ui,
                            &t,
                            &mut self.accounts_state,
                            &mut self.accounts,
                            &mut self.config,
                            &self.presences,
                            &self.running,
                            &self.textures,
                            self.browser_login_busy,
                            self.refresh_status_busy,
                            self.validate_sessions_busy,
                            self.launch_busy,
                            &self.cmd_tx,
                            &mut request_image,
                        );
                        match act {
                            AccountsUiAction::None => {}
                            AccountsUiAction::OpenBrowserLogin => self.start_browser_login(),
                            AccountsUiAction::OpenBulkLogin => {
                                self.bulk_login_modal.open = true;
                                if self.bulk_login_modal.group.trim().is_empty() {
                                    self.bulk_login_modal.group = "Default".to_string();
                                }
                            }
                            AccountsUiAction::OpenImportCookie => self.open_import_cookie_modal(),
                            AccountsUiAction::RefreshStatus => {
                                self.refresh_status_busy = true;
                                let _ = self.cmd_tx.send(UiCommand::RefreshAll {
                                    accounts: self.accounts.clone(),
                                    validate_cookies: false,
                                });
                            }
                            AccountsUiAction::ValidateSessions => {
                                self.validate_sessions_busy = true;
                                let _ = self.cmd_tx.send(UiCommand::RefreshAll {
                                    accounts: self.accounts.clone(),
                                    validate_cookies: true,
                                });
                            }
                            AccountsUiAction::ReloginExpiredPasskeys => {
                                let expired: Vec<Account> = self
                                    .accounts
                                    .iter()
                                    .filter(|a| !a.cookie_valid && a.passkey.is_some())
                                    .cloned()
                                    .collect();
                                self.start_saved_passkey_relogin(expired);
                            }
                            AccountsUiAction::OpenEdit(aid) => {
                                if let Some(acct) = self.accounts.iter().find(|a| a.id == aid) {
                                    self.edit_modal = Some(EditAccountModal {
                                        account_id: acct.id.clone(),
                                        username: acct.username.clone(),
                                        alias: acct.alias.clone(),
                                        group: acct.group.clone(),
                                        description: acct.description.clone(),
                                        replacement_cookie: String::new(),
                                        auto_relaunch: acct.auto_relaunch,
                                        has_passkey: acct.passkey.is_some(),
                                    });
                                }
                            }
                            AccountsUiAction::OpenDelete(aid) => {
                                if let Some(acct) = self.accounts.iter().find(|a| a.id == aid) {
                                    self.delete_modal = Some(ConfirmDeleteModal {
                                        account_id: acct.id.clone(),
                                        username: acct.username.clone(),
                                        also_delete_clone: true,
                                    });
                                }
                            }
                            AccountsUiAction::LaunchSingle(acct) => {
                                self.trigger_launch_accounts(vec![acct]);
                            }
                            AccountsUiAction::KillSelected(ids) => {
                                let _ = self
                                    .cmd_tx
                                    .send(UiCommand::KillAccounts { account_ids: ids });
                            }
                            AccountsUiAction::SaveVaultAndSync => {
                                self.save_vault();
                                self.sync_worker_state();
                            }
                            AccountsUiAction::SaveConfigAndSync => {
                                let _ = save_config(&self.paths, &self.config);
                                self.sync_worker_state();
                            }
                        }
                    }
                    MainTab::Games => {
                        let act = render_games_tab(
                            ui,
                            &t,
                            &mut self.games_state,
                            &self.accounts,
                            &self.recent_games,
                            &self.pinned_games,
                            self.accounts_state.selected_ids.len(),
                            self.launch_busy,
                            &self.textures,
                            &self.cmd_tx,
                            &mut request_image,
                        );
                        match act {
                            GamesUiAction::None => {}
                            GamesUiAction::UsePlaceId(pid) => {
                                self.launch_bar.mode =
                                    crate::app_state::LaunchBarMode::PlaceOrLink;
                                self.launch_bar.place_input = pid.to_string();
                                self.launch_bar.job_id_input.clear();
                                let _ = self
                                    .cmd_tx
                                    .send(UiCommand::FetchGameMetadata { place_id: pid });
                                self.active_tab = MainTab::Accounts;
                            }
                            GamesUiAction::LaunchPlaceNow(pid) => {
                                self.launch_bar.mode =
                                    crate::app_state::LaunchBarMode::PlaceOrLink;
                                self.launch_bar.place_input = pid.to_string();
                                self.launch_bar.job_id_input.clear();
                                let selected = self.selected_accounts();
                                self.trigger_launch_accounts(selected);
                            }
                            GamesUiAction::BrowseServers(pid) => {
                                self.active_tab = MainTab::Games;
                                self.games_state.sub_tab = crate::app_state::GamesSubTab::Servers;
                                let pid_str = pid.to_string();
                                self.games_state.servers_place_input = pid_str.clone();
                                self.request_public_servers(&pid_str, false);
                            }
                            GamesUiAction::LoadServers {
                                place_input,
                                append,
                            } => {
                                self.request_public_servers(&place_input, append);
                            }
                            GamesUiAction::UseServer {
                                place_id,
                                job_id,
                                access_code,
                            } => {
                                self.launch_bar.mode =
                                    crate::app_state::LaunchBarMode::PlaceOrLink;
                                let (place_val, job_val, msg) = match access_code {
                                    Some(ac) => (
                                        format!(
                                            "https://www.roblox.com/games/{place_id}?accessCode={ac}"
                                        ),
                                        String::new(),
                                        "Filled private server into launch bar.",
                                    ),
                                    None => (
                                        place_id.to_string(),
                                        job_id,
                                        "Filled server Job ID into launch bar.",
                                    ),
                                };
                                self.launch_bar.place_input = place_val;
                                self.launch_bar.job_id_input = job_val;
                                let _ = self
                                    .cmd_tx
                                    .send(UiCommand::FetchGameMetadata { place_id });
                                self.active_tab = MainTab::Accounts;
                                self.push_toast(msg, ToastLevel::Info);
                            }
                            GamesUiAction::JoinServer {
                                place_id,
                                job_id,
                                access_code,
                            } => {
                                self.launch_bar.mode =
                                    crate::app_state::LaunchBarMode::PlaceOrLink;
                                let (place_val, job_val, empty_msg) = match access_code {
                                    Some(ac) => (
                                        format!(
                                            "https://www.roblox.com/games/{place_id}?accessCode={ac}"
                                        ),
                                        String::new(),
                                        "Private server filled — select account(s) and click Launch Selected.",
                                    ),
                                    None => (
                                        place_id.to_string(),
                                        job_id,
                                        "Server Job ID filled — select account(s) and click Launch Selected.",
                                    ),
                                };
                                self.launch_bar.place_input = place_val;
                                self.launch_bar.job_id_input = job_val;
                                let selected = self.selected_accounts();
                                if selected.is_empty() {
                                    self.active_tab = MainTab::Accounts;
                                    self.push_toast(empty_msg, ToastLevel::Info);
                                } else {
                                    self.trigger_launch_accounts(selected);
                                }
                            }
                            GamesUiAction::CopyJobId(val) => {
                                ctx.copy_text(val);
                                self.push_toast("Copied server link / ID.", ToastLevel::Info);
                            }
                            GamesUiAction::TogglePin(mut game) => {
                                if let Some(pos) = self
                                    .pinned_games
                                    .iter()
                                    .position(|p| p.place_id == game.place_id)
                                {
                                    self.pinned_games.remove(pos);
                                } else {
                                    game.pinned = true;
                                    self.pinned_games.push(game);
                                }
                                let _ = save_games_list(
                                    &self.paths.pinned_games_file,
                                    &self.pinned_games,
                                );
                            }
                            GamesUiAction::RemoveRecent(pid) => {
                                self.recent_games.retain(|g| g.place_id != pid);
                                let _ = save_games_list(
                                    &self.paths.recent_games_file,
                                    &self.recent_games,
                                );
                            }
                        }
                    }
                    MainTab::Settings => {
                        let current_mode = match &self.vault_state {
                            VaultUnlockState::Unlocked { mode, .. } => *mode,
                            _ => VaultAuthMode::Keychain,
                        };
                        let act = render_settings_tab(
                            ui,
                            &t,
                            &mut self.config,
                            current_mode,
                            &self.paths,
                            &self.cloned_bundles,
                            self.roblox_update_busy,
                            self.app_update_check_busy,
                            BUY_ME_A_COFFEE_URL,
                        );
                        match act {
                            SettingsAction::None => {}
                            SettingsAction::OpenDonate => {
                                if let Err(e) = open_buy_me_a_coffee() {
                                    self.push_toast(
                                        format!("Failed to open link: {e}"),
                                        ToastLevel::Error,
                                    );
                                }
                            }
                            SettingsAction::SaveConfig => {
                                let _ = save_config(&self.paths, &self.config);
                                self.sync_worker_state();
                            }
                            SettingsAction::OpenSetPasswordModal => {
                                self.password_modal.open = true;
                                self.password_modal.error = None;
                            }
                            SettingsAction::SwitchToKeychain => {
                                match get_or_create_keychain_key() {
                                    Ok(key) => {
                                        let data = VaultData {
                                            accounts: self.accounts.clone(),
                                        };
                                        match encrypt_vault(
                                            &data,
                                            &key,
                                            VaultAuthMode::Keychain,
                                            None,
                                        )
                                        .map_err(|e| e.to_string())
                                        .and_then(|env| {
                                            save_vault_envelope(&self.paths, &env)
                                                .map_err(|e| e.to_string())
                                        }) {
                                            Ok(()) => {
                                                self.vault_state = VaultUnlockState::Unlocked {
                                                    key,
                                                    mode: VaultAuthMode::Keychain,
                                                    salt: None,
                                                };
                                                self.push_toast(
                                                    format!(
                                                        "Switched vault encryption to {}.",
                                                        crate::platform::keychain_name()
                                                    ),
                                                    ToastLevel::Success,
                                                );
                                            }
                                            Err(e) => {
                                                self.push_toast(
                                                    format!(
                                                        "Failed to switch to {}: {e}",
                                                        crate::platform::keychain_name()
                                                    ),
                                                    ToastLevel::Error,
                                                );
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        self.push_toast(
                                            format!(
                                                "{} error: {e}",
                                                crate::platform::keychain_name()
                                            ),
                                            ToastLevel::Error,
                                        );
                                    }
                                }
                            }
                            SettingsAction::LockVaultNow => {
                                self.lock_vault_and_scrub();
                            }
                            SettingsAction::UpdateRoblox => {
                                self.roblox_update_busy = true;
                                let _ = self.cmd_tx.send(UiCommand::UpdateRoblox {
                                    accounts: self.accounts.clone(),
                                    config: self.config.clone(),
                                });
                            }
                            SettingsAction::RebuildAllClones => {
                                let _ = self.cmd_tx.send(UiCommand::RebuildAllClones {
                                    accounts: self.accounts.clone(),
                                    config: self.config.clone(),
                                });
                            }
                            SettingsAction::CleanUnusedClones => {
                                let valid_ids =
                                    self.accounts.iter().map(|a| a.id.clone()).collect();
                                let _ = self.cmd_tx.send(UiCommand::CleanOrphanClones {
                                    valid_account_ids: valid_ids,
                                });
                            }
                            SettingsAction::RefreshCloneList => {
                                let _ = self.cmd_tx.send(UiCommand::ListClonedBundles);
                            }
                            SettingsAction::CheckForAppUpdate => {
                                self.app_update_check_busy = true;
                                let _ = self
                                    .cmd_tx
                                    .send(UiCommand::CheckForAppUpdate { manual: true });
                            }
                        }
                    }
                }
            });

        // Modals (centered with backdrop dim)
        let modal_action = render_modals(
            ctx,
            &t,
            &mut self.import_modal,
            &mut self.bulk_login_modal,
            &mut self.edit_modal,
            &mut self.delete_modal,
            &mut self.password_modal,
            &mut self.update_modal,
        );
        match modal_action {
            ModalAction::None => {}
            ModalAction::SubmitImportCookies { raw_input, group } => {
                let _ = self
                    .cmd_tx
                    .send(UiCommand::ImportCookies { raw_input, group });
            }
            ModalAction::SaveAccountEdit {
                account_id,
                alias,
                group,
                description,
                replacement_cookie,
                auto_relaunch,
            } => {
                let mut validate_cookie_opt = None;
                if let Some(acct) = self.accounts.iter_mut().find(|a| a.id == account_id) {
                    acct.alias = alias;
                    acct.group = group;
                    acct.description = description;
                    acct.auto_relaunch = auto_relaunch;
                    if let Some(mut new_c) = replacement_cookie {
                        let cleaned = crate::worker::normalize_cookie(&new_c);
                        new_c.zeroize();
                        acct.cookie.zeroize();
                        acct.cookie = cleaned.clone();
                        acct.added_at = Utc::now();
                        validate_cookie_opt = Some(cleaned);
                    }
                }
                if !auto_relaunch {
                    let _ = self.cmd_tx.send(UiCommand::ClearRelaunchSession {
                        account_id: account_id.clone(),
                    });
                }
                self.save_vault();
                self.sync_worker_state();
                if let Some(cookie) = validate_cookie_opt {
                    let _ = self
                        .cmd_tx
                        .send(UiCommand::ValidateAccount { account_id, cookie });
                }
            }
            ModalAction::RevalidateAccount(aid) => {
                if let Some(acct) = self.accounts.iter().find(|a| a.id == aid) {
                    let _ = self.cmd_tx.send(UiCommand::ValidateAccount {
                        account_id: acct.id.clone(),
                        cookie: acct.cookie.clone(),
                    });
                }
            }
            ModalAction::ReloginAccountWithPasskey(aid) => {
                if let Some(acct) = self.accounts.iter().find(|a| a.id == aid).cloned() {
                    self.start_saved_passkey_relogin(vec![acct]);
                }
            }
            ModalAction::ConfirmDelete {
                account_id,
                delete_clone,
            } => {
                for acct in &mut self.accounts {
                    if acct.id == account_id {
                        acct.cookie.zeroize();
                        if let Some(pk) = &mut acct.passkey {
                            pk.zeroize();
                        }
                    }
                }
                self.accounts.retain(|a| a.id != account_id);
                self.accounts_state.selected_ids.remove(&account_id);
                self.save_vault();
                self.sync_worker_state();
                let _ = self.cmd_tx.send(UiCommand::ClearRelaunchSession {
                    account_id: account_id.clone(),
                });
                if delete_clone {
                    let _ = self
                        .cmd_tx
                        .send(UiCommand::DeleteAccountClone { account_id });
                }
                self.push_toast("Account removed.", ToastLevel::Info);
            }
            ModalAction::EnablePasswordMode(mut pw) => {
                let salt = generate_salt().to_vec();
                match derive_key_from_password(&pw, &salt) {
                    Ok(key) => {
                        pw.zeroize();
                        let data = VaultData {
                            accounts: self.accounts.clone(),
                        };
                        match encrypt_vault(&data, &key, VaultAuthMode::Password, Some(&salt))
                            .map_err(|e| e.to_string())
                            .and_then(|env| {
                                save_vault_envelope(&self.paths, &env).map_err(|e| e.to_string())
                            }) {
                            Ok(()) => {
                                let _ = delete_keychain_key();
                                self.vault_state = VaultUnlockState::Unlocked {
                                    key,
                                    mode: VaultAuthMode::Password,
                                    salt: Some(salt),
                                };
                                self.push_toast(
                                    "Vault encrypted with Master Password.",
                                    ToastLevel::Success,
                                );
                            }
                            Err(e) => {
                                self.push_toast(
                                    format!("Failed to save password-encrypted vault: {e}"),
                                    ToastLevel::Error,
                                );
                            }
                        }
                    }
                    Err(e) => {
                        pw.zeroize();
                        self.push_toast(format!("Password setup failed: {e}"), ToastLevel::Error);
                    }
                }
            }
            ModalAction::OpenUpdateDownload(url) => {
                if let Err(e) = open_release_url(&url) {
                    self.push_toast(
                        format!("Failed to open release page: {e}"),
                        ToastLevel::Error,
                    );
                }
            }
            ModalAction::SkipUpdateVersion(tag) => {
                self.config.skipped_update_version = Some(tag.clone());
                let _ = save_config(&self.paths, &self.config);
                self.sync_worker_state();
                self.push_toast(
                    format!("Skipped update notification for {tag}."),
                    ToastLevel::Info,
                );
            }
            ModalAction::StartBulkLoginQueue => {
                match parse_bulk_login_input(&self.bulk_login_modal.raw_input) {
                    Ok(parsed) => {
                        self.bulk_login_modal.raw_input.zeroize();
                        self.bulk_login_modal.load_error = None;
                        self.bulk_login_modal.entries = parsed
                            .into_iter()
                            .map(|cred| BulkLoginEntry {
                                label: cred.label,
                                username: cred.username,
                                password: cred.password,
                                passkey: cred.passkey,
                                status: BulkLoginStatus::Pending,
                            })
                            .collect();
                        if !self.bulk_login_modal.entries.is_empty() {
                            self.launch_bulk_login_index(0, false);
                        }
                    }
                    Err(err) => {
                        self.bulk_login_modal.load_error = Some(err);
                    }
                }
            }
            ModalAction::LoadBitwardenJsonFile => {
                if let Some(path) = crate::platform::pick_json_file() {
                    const MAX_BW_JSON_BYTES: u64 = 10 * 1024 * 1024;
                    match std::fs::metadata(&path) {
                        Ok(meta) if meta.len() > MAX_BW_JSON_BYTES => {
                            self.bulk_login_modal.load_error =
                                Some("Selected JSON file is too large (max 10 MB).".to_string());
                        }
                        Ok(_) => match std::fs::read_to_string(&path) {
                            Ok(contents) => {
                                self.bulk_login_modal.raw_input.zeroize();
                                self.bulk_login_modal.raw_input = contents;
                                self.bulk_login_modal.load_error = None;
                            }
                            Err(e) => {
                                self.bulk_login_modal.load_error =
                                    Some(format!("Failed to read JSON file: {e}"));
                            }
                        },
                        Err(e) => {
                            self.bulk_login_modal.load_error =
                                Some(format!("Failed to access JSON file: {e}"));
                        }
                    }
                }
            }
            ModalAction::BulkLoginLaunchCurrent => {
                if let Some(idx) = self.bulk_login_modal.current_idx {
                    self.launch_bulk_login_index(idx, true);
                }
            }
            ModalAction::BulkLoginSkipCurrent => {
                if let Some(idx) = self.bulk_login_modal.current_idx {
                    if self.browser_login_busy {
                        self.bulk_login_modal.skip_requested = true;
                        let _ = self.cmd_tx.send(UiCommand::CancelBrowserLogin);
                    } else {
                        if let Some(entry) = self.bulk_login_modal.entries.get_mut(idx) {
                            entry.status = BulkLoginStatus::Skipped;
                            entry.zeroize();
                        }
                        if let Some(next_idx) = self.bulk_login_modal.next_pending_index(idx + 1) {
                            self.launch_bulk_login_index(next_idx, false);
                        } else {
                            self.bulk_login_modal.current_idx = None;
                            self.bulk_login_modal.paused = false;
                        }
                    }
                }
            }
            ModalAction::BulkLoginStopQueue => {
                if self.browser_login_busy {
                    self.bulk_login_modal.stop_requested = true;
                    let _ = self.cmd_tx.send(UiCommand::CancelBrowserLogin);
                } else {
                    if let Some(idx) = self.bulk_login_modal.current_idx {
                        if let Some(entry) = self.bulk_login_modal.entries.get_mut(idx) {
                            if matches!(entry.status, BulkLoginStatus::Pending | BulkLoginStatus::InProgress)
                            {
                                entry.status = BulkLoginStatus::Skipped;
                                entry.zeroize();
                            }
                        }
                    }
                    self.bulk_login_modal.current_idx = None;
                    self.bulk_login_modal.paused = false;
                    self.push_toast("Bulk login queue stopped.", ToastLevel::Info);
                }
            }
            ModalAction::CopyToClipboard(val) => {
                ctx.copy_text(val);
                self.push_toast("Copied to clipboard.", ToastLevel::Info);
            }
        }
    }
}

fn init_vault(paths: &AppPaths) -> (VaultUnlockState, Vec<Account>) {
    match load_vault_envelope(paths) {
        Ok(Some(env)) => match env.mode {
            VaultAuthMode::Keychain => match get_or_create_keychain_key() {
                Ok(key) => match decrypt_vault(&env, &key) {
                    Ok(data) => (
                        VaultUnlockState::Unlocked {
                            key,
                            mode: VaultAuthMode::Keychain,
                            salt: None,
                        },
                        data.accounts,
                    ),
                    Err(e) => (VaultUnlockState::FatalError(e.to_string()), Vec::new()),
                },
                Err(e) => (VaultUnlockState::FatalError(e.to_string()), Vec::new()),
            },
            VaultAuthMode::Password => (
                VaultUnlockState::LockedPassword {
                    password_input: String::new(),
                    error: None,
                },
                Vec::new(),
            ),
        },
        Ok(None) => match get_or_create_keychain_key() {
            Ok(key) => {
                let empty = VaultData::default();
                if let Ok(env) = encrypt_vault(&empty, &key, VaultAuthMode::Keychain, None) {
                    let _ = save_vault_envelope(paths, &env);
                }
                (
                    VaultUnlockState::Unlocked {
                        key,
                        mode: VaultAuthMode::Keychain,
                        salt: None,
                    },
                    Vec::new(),
                )
            }
            Err(e) => (VaultUnlockState::FatalError(e.to_string()), Vec::new()),
        },
        Err(e) => (VaultUnlockState::FatalError(e.to_string()), Vec::new()),
    }
}

#[cfg(feature = "demo-capture")]
fn make_demo_tile(size: usize, c1: [u8; 3], c2: [u8; 3], circular: bool) -> egui::ColorImage {
    let mut pixels = vec![egui::Color32::TRANSPARENT; size * size];
    let half = (size as f32) * 0.5;
    let radius = half - 1.0;
    for y in 0..size {
        for x in 0..size {
            let t = ((x + y) as f32) / ((size * 2) as f32);
            let r = (c1[0] as f32 * (1.0 - t) + c2[0] as f32 * t) as u8;
            let g = (c1[1] as f32 * (1.0 - t) + c2[1] as f32 * t) as u8;
            let b = (c1[2] as f32 * (1.0 - t) + c2[2] as f32 * t) as u8;
            let dx = x as f32 + 0.5 - half;
            let dy = y as f32 + 0.5 - half;
            let inside = if circular {
                (dx * dx + dy * dy).sqrt() <= radius
            } else {
                let corner = 12.0;
                let bx = (half - corner).max(1.0);
                let ax = dx.abs();
                let ay = dy.abs();
                if ax <= bx || ay <= bx {
                    true
                } else {
                    let cx = ax - bx;
                    let cy = ay - bx;
                    (cx * cx + cy * cy).sqrt() <= corner
                }
            };
            if inside {
                // Subtle inner diamond highlight
                let inner_sq = dx.abs().max(dy.abs());
                let ring = inner_sq > (size as f32 * 0.14) && inner_sq < (size as f32 * 0.25);
                if ring {
                    pixels[y * size + x] = egui::Color32::from_rgba_unmultiplied(
                        r.saturating_add(36),
                        g.saturating_add(36),
                        b.saturating_add(36),
                        255,
                    );
                } else {
                    pixels[y * size + x] = egui::Color32::from_rgb(r, g, b);
                }
            }
        }
    }
    egui::ColorImage {
        size: [size, size],
        pixels,
    }
}
