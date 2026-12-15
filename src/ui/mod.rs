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
use crate::worker::spawn_worker;
use accounts::{render_accounts_tab, AccountsUiAction, AccountsViewState};
use chrono::Utc;
use egui::{CornerRadius, Frame, Margin, RichText, Stroke};
use games::{render_games_tab, GamesUiAction, GamesViewState};
use launch_bar::{render_launch_bar, LaunchBarAction, LaunchBarState};
use modals::{
    render_modals, ConfirmDeleteModal, EditAccountModal, ImportCookieModal, ModalAction,
    PasswordSetupModal,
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
pub const BUY_ME_A_COFFEE_URL: &str = "https://buymeacoffee.com/YOUR_USERNAME";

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
    std::process::Command::new("/usr/bin/open")
        .arg(BUY_ME_A_COFFEE_URL)
        .spawn()?;
    Ok(())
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
    edit_modal: Option<EditAccountModal>,
    delete_modal: Option<ConfirmDeleteModal>,
    password_modal: PasswordSetupModal,

    status_text: String,
    last_toast: Option<ToastMessage>,
    browser_login_busy: bool,

    cmd_tx: mpsc::UnboundedSender<UiCommand>,
    evt_rx: mpsc::UnboundedReceiver<WorkerEvent>,
}

impl RamMacApp {
    pub fn new(cc: &eframe::CreationContext<'_>, paths: AppPaths) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let config = load_config(&paths);
        let theme = apply_macos_theme(&cc.egui_ctx, config.dark_mode);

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
            edit_modal: None,
            delete_modal: None,
            password_modal: PasswordSetupModal::default(),
            status_text: "Ready".to_string(),
            last_toast: None,
            browser_login_busy: false,
            cmd_tx,
            evt_rx,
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
                    match result {
                        Ok(Some(imported)) => {
                            let uname = imported.account.username.clone();
                            let uid = imported.account.id.clone();
                            if let Some(p) = imported.presence {
                                self.presences.insert(uid, p);
                            }
                            self.upsert_account(imported.account);
                            self.save_vault();
                            self.sync_worker_state();
                            self.push_toast(format!("Logged in as {uname}"), ToastLevel::Success);
                        }
                        Ok(None) => {
                            self.push_toast("Browser login closed.", ToastLevel::Info);
                        }
                        Err(err) => {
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
                WorkerEvent::ClonedBundlesListed { bundles } => {
                    self.cloned_bundles = bundles;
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

    fn trigger_launch_accounts(&self, target_accounts: Vec<Account>) {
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
        let _ = self.cmd_tx.send(UiCommand::StartBrowserLogin);
    }
}

impl eframe::App for RamMacApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_worker_events(ctx);
        let t = self.theme;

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
            .frame(chrome_panel_frame(&t))
            .exact_height(52.0)
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect();
                let seg_w = 258.0;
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
                            (t.text_secondary, t.card)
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

                // Right zone: Donate + Refresh + Import + Browser Login
                let right_rect = egui::Rect::from_min_max(
                    egui::pos2(bar_rect.center().x + half_seg + 8.0, bar_rect.min.y),
                    bar_rect.max,
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, &t, "Browser Login", !self.browser_login_busy)
                            .clicked()
                        {
                            self.start_browser_login();
                        }
                        if secondary_button(ui, &t, "Import", true).clicked() {
                            self.open_import_cookie_modal();
                        }
                        if secondary_button(ui, &t, "Refresh", true).clicked() {
                            let _ = self.cmd_tx.send(UiCommand::RefreshAll {
                                accounts: self.accounts.clone(),
                                validate_cookies: true,
                            });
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

        // Persistent Bottom Launch Bar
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
                    &self.status_text,
                    self.last_toast.as_ref(),
                );
                match bar_action {
                    LaunchBarAction::None => {}
                    LaunchBarAction::LaunchPlaceOrLink | LaunchBarAction::FollowUser => {
                        let selected = self.selected_accounts();
                        self.trigger_launch_accounts(selected);
                    }
                }
            });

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
                            &self.cmd_tx,
                            &mut request_image,
                        );
                        match act {
                            AccountsUiAction::None => {}
                            AccountsUiAction::OpenBrowserLogin => self.start_browser_login(),
                            AccountsUiAction::OpenImportCookie => self.open_import_cookie_modal(),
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
                                self.theme = apply_macos_theme(ctx, self.config.dark_mode);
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
                                                    "Switched vault encryption to macOS Keychain.",
                                                    ToastLevel::Success,
                                                );
                                            }
                                            Err(e) => {
                                                self.push_toast(
                                                    format!("Failed to switch to Keychain: {e}"),
                                                    ToastLevel::Error,
                                                );
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        self.push_toast(
                                            format!("Keychain error: {e}"),
                                            ToastLevel::Error,
                                        );
                                    }
                                }
                            }
                            SettingsAction::LockVaultNow => {
                                self.lock_vault_and_scrub();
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
                        }
                    }
                }
            });

        // Modals (centered with backdrop dim)
        let modal_action = render_modals(
            ctx,
            &t,
            &mut self.import_modal,
            &mut self.edit_modal,
            &mut self.delete_modal,
            &mut self.password_modal,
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
            ModalAction::ConfirmDelete {
                account_id,
                delete_clone,
            } => {
                for acct in &mut self.accounts {
                    if acct.id == account_id {
                        acct.cookie.zeroize();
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
