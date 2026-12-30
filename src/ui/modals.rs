use crate::bitwarden::{parse_bitwarden_json, ImportedBulkCredential, PasskeyMaterial};
use crate::ui::theme::{
    centered_overlay_backdrop, danger_button, ghost_button, primary_button, secondary_button,
    status_pill, styled_text_edit, ThemeColors,
};
use crate::updater::{ReleaseUpdateInfo, CURRENT_VERSION};
use egui::{Align2, Context, CornerRadius, Frame, Margin, RichText, Stroke};
use zeroize::Zeroize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BulkLoginStatus {
    Pending,
    InProgress,
    Done(String),
    Skipped,
    Failed(String),
}

pub struct BulkLoginEntry {
    pub label: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub passkey: Option<PasskeyMaterial>,
    pub status: BulkLoginStatus,
}

impl Zeroize for BulkLoginEntry {
    fn zeroize(&mut self) {
        if let Some(p) = &mut self.password {
            p.zeroize();
        }
        if let Some(pk) = &mut self.passkey {
            pk.zeroize();
        }
    }
}

pub struct BulkLoginModal {
    pub open: bool,
    pub raw_input: String,
    pub group: String,
    pub auto_fill: bool,
    pub silent_passkeys: bool,
    pub save_passkeys_to_vault: bool,
    pub load_error: Option<String>,
    pub entries: Vec<BulkLoginEntry>,
    pub current_idx: Option<usize>,
    pub paused: bool,
    pub skip_requested: bool,
    pub stop_requested: bool,
}

impl Default for BulkLoginModal {
    fn default() -> Self {
        Self {
            open: false,
            raw_input: String::new(),
            group: "Default".to_string(),
            auto_fill: true,
            silent_passkeys: true,
            save_passkeys_to_vault: true,
            load_error: None,
            entries: Vec::new(),
            current_idx: None,
            paused: false,
            skip_requested: false,
            stop_requested: false,
        }
    }
}

impl BulkLoginModal {
    pub fn clear_and_zeroize(&mut self) {
        self.raw_input.zeroize();
        self.load_error = None;
        for entry in &mut self.entries {
            entry.zeroize();
        }
        self.entries.clear();
        self.current_idx = None;
        self.paused = false;
        self.skip_requested = false;
        self.stop_requested = false;
    }

    pub fn is_queue_active(&self) -> bool {
        !self.entries.is_empty()
    }

    pub fn next_pending_index(&self, after: usize) -> Option<usize> {
        self.entries
            .iter()
            .enumerate()
            .skip(after)
            .find(|(_, e)| matches!(e.status, BulkLoginStatus::Pending))
            .map(|(i, _)| i)
    }

    pub fn completed_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| !matches!(e.status, BulkLoginStatus::Pending | BulkLoginStatus::InProgress))
            .count()
    }

    pub fn success_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| matches!(e.status, BulkLoginStatus::Done(_)))
            .count()
    }
}

pub fn parse_bulk_login_input(raw: &str) -> Result<Vec<ImportedBulkCredential>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('{') {
        return parse_bitwarden_json(trimmed).map_err(|e| e.to_string());
    }
    let lines = parse_bulk_login_lines(trimmed);
    Ok(lines
        .into_iter()
        .map(|(u, p)| ImportedBulkCredential {
            label: u.clone(),
            username: Some(u),
            password: Some(p),
            passkey: None,
        })
        .collect())
}

pub fn parse_bulk_login_lines(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((user_raw, pass_raw)) = trimmed.split_once(':') else {
            continue;
        };
        let username = user_raw.trim().to_string();
        let password = pass_raw
            .chars()
            .filter(|c| *c != '\r' && *c != '\n')
            .collect::<String>();
        if username.is_empty() || password.is_empty() {
            continue;
        }
        out.push((username, password));
    }
    out
}

#[derive(Default)]
pub struct ImportCookieModal {
    pub open: bool,
    pub raw_input: String,
    pub group: String,
    pub busy: bool,
    pub error: Option<String>,
}

pub struct EditAccountModal {
    pub account_id: String,
    pub username: String,
    pub alias: String,
    pub group: String,
    pub description: String,
    pub replacement_cookie: String,
    pub auto_relaunch: bool,
    pub has_passkey: bool,
}

pub struct ConfirmDeleteModal {
    pub account_id: String,
    pub username: String,
    pub also_delete_clone: bool,
}

#[derive(Default)]
pub struct PasswordSetupModal {
    pub open: bool,
    pub password: String,
    pub confirm_password: String,
    pub error: Option<String>,
}

pub enum ModalAction {
    None,
    SubmitImportCookies {
        raw_input: String,
        group: String,
    },
    SaveAccountEdit {
        account_id: String,
        alias: String,
        group: String,
        description: String,
        replacement_cookie: Option<String>,
        auto_relaunch: bool,
    },
    RevalidateAccount(String),
    ReloginAccountWithPasskey(String),
    ConfirmDelete {
        account_id: String,
        delete_clone: bool,
    },
    EnablePasswordMode(String),
    OpenUpdateDownload(String),
    SkipUpdateVersion(String),
    StartBulkLoginQueue,
    LoadBitwardenJsonFile,
    BulkLoginLaunchCurrent,
    BulkLoginSkipCurrent,
    BulkLoginStopQueue,
    CopyToClipboard(String),
}

fn modal_frame(t: &ThemeColors) -> Frame {
    Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(1.0_f32, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(18))
}

pub fn render_modals(
    ctx: &Context,
    t: &ThemeColors,
    import_modal: &mut ImportCookieModal,
    bulk_login_modal: &mut BulkLoginModal,
    edit_modal: &mut Option<EditAccountModal>,
    delete_modal: &mut Option<ConfirmDeleteModal>,
    password_modal: &mut PasswordSetupModal,
    update_modal: &mut Option<ReleaseUpdateInfo>,
) -> ModalAction {
    let mut action = ModalAction::None;

    let any_open = import_modal.open
        || bulk_login_modal.open
        || edit_modal.is_some()
        || delete_modal.is_some()
        || password_modal.open
        || update_modal.is_some();
    if any_open {
        centered_overlay_backdrop(ctx);
    }

    if bulk_login_modal.open {
        let mut keep_open = true;
        let mut close_now = false;
        let is_queue = bulk_login_modal.is_queue_active();
        let title = if is_queue {
            "Bulk Login Queue"
        } else {
            "Bulk Login"
        };
        egui::Window::new(title)
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(egui::vec2(500.0, 0.0))
            .frame(modal_frame(t))
            .show(ctx, |ui| {
                if !is_queue {
                    ui.label(
                        RichText::new(
                            "Paste username:password lines or load an unencrypted Bitwarden .json export. Roblox passkeys sign in automatically with zero clicks; credentials stay in memory unless saved to your encrypted vault.",
                        )
                        .small()
                        .color(t.text_secondary),
                    );
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        ui.label("Group");
                        ui.add(styled_text_edit(
                            &mut bulk_login_modal.group,
                            180.0,
                            "Default",
                        ));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, t, "Load Bitwarden .json...", true)
                                .on_hover_text(
                                    "Import Roblox logins and passkeys from an unencrypted Bitwarden JSON export",
                                )
                                .clicked()
                            {
                                action = ModalAction::LoadBitwardenJsonFile;
                            }
                        });
                    });

                    ui.add_space(8.0);
                    let edit_resp = ui.add(
                        egui::TextEdit::multiline(&mut bulk_login_modal.raw_input)
                            .desired_rows(7)
                            .desired_width(f32::INFINITY)
                            .hint_text(
                                "AltAccount01:MyPassword1\nAltAccount02:MyPassword2\n— or click \"Load Bitwarden .json...\" above",
                            ),
                    );
                    if edit_resp.changed() {
                        bulk_login_modal.load_error = None;
                    }

                    let parse_result = parse_bulk_login_input(&bulk_login_modal.raw_input);
                    let (parsed_count, passkey_count, parse_err) = match parse_result {
                        Ok(mut list) => {
                            let pk = list.iter().filter(|c| c.passkey.is_some()).count();
                            let total = list.len();
                            for c in &mut list {
                                c.zeroize();
                            }
                            (total, pk, None)
                        }
                        Err(err) => (0, 0, Some(err)),
                    };
                    let display_err = bulk_login_modal.load_error.as_deref().or(parse_err.as_deref());
                    if let Some(err_msg) = display_err {
                        ui.add_space(6.0);
                        ui.label(RichText::new(err_msg).small().color(t.danger));
                    }

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let status_txt = if parsed_count == 0 {
                            "0 accounts ready".to_string()
                        } else if passkey_count > 0 {
                            let pw_count = parsed_count - passkey_count;
                            if pw_count > 0 {
                                format!(
                                    "{parsed_count} ready ({passkey_count} passkey, {pw_count} password)"
                                )
                            } else {
                                format!("{parsed_count} passkey account(s) ready")
                            }
                        } else {
                            format!("{parsed_count} account(s) ready")
                        };
                        let label_color = if parsed_count > 0 {
                            t.success
                        } else {
                            t.text_muted
                        };
                        if parsed_count == 0 || parsed_count > passkey_count {
                            ui.checkbox(
                                &mut bulk_login_modal.auto_fill,
                                "Auto-fill username & password in login window",
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(status_txt).small().color(label_color));
                        });
                    });
                    if passkey_count > 0 {
                        ui.add_space(4.0);
                        ui.checkbox(
                            &mut bulk_login_modal.silent_passkeys,
                            "Run passkeys silently (show window only if Roblox asks for verification)",
                        );
                        ui.checkbox(
                            &mut bulk_login_modal.save_passkeys_to_vault,
                            "Save passkeys in encrypted vault (1-click re-login later)",
                        );
                    }

                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let start_label = if parsed_count > 0 {
                            format!("Start Queue ({parsed_count})")
                        } else {
                            "Start Queue".to_string()
                        };
                        if primary_button(ui, t, &start_label, parsed_count > 0).clicked() {
                            action = ModalAction::StartBulkLoginQueue;
                        }
                        if secondary_button(ui, t, "Cancel", true).clicked() {
                            close_now = true;
                        }
                    });
                } else {
                    let total = bulk_login_modal.entries.len();
                    let completed = bulk_login_modal.completed_count();
                    let succeeded = bulk_login_modal.success_count();
                    let progress = if total > 0 {
                        completed as f32 / total as f32
                    } else {
                        1.0
                    };
                    let finished = bulk_login_modal.current_idx.is_none();

                    ui.horizontal(|ui| {
                        let headline = if finished {
                            format!("Finished — {succeeded}/{total} logged in")
                        } else if bulk_login_modal.paused {
                            format!("Paused — {completed}/{total} processed")
                        } else {
                            let pos = bulk_login_modal.current_idx.unwrap_or(0) + 1;
                            format!("Account {pos} of {total}")
                        };
                        ui.label(RichText::new(headline).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            status_pill(
                                ui,
                                &format!("{succeeded} added"),
                                if succeeded > 0 {
                                    t.success
                                } else {
                                    t.text_muted
                                },
                                if succeeded > 0 {
                                    t.success.gamma_multiply(0.14)
                                } else {
                                    t.stripe
                                },
                            );
                        });
                    });
                    ui.add_space(6.0);
                    ui.add(egui::ProgressBar::new(progress).show_percentage());

                    if let Some(cur_idx) = bulk_login_modal.current_idx {
                        if let Some(cur) = bulk_login_modal.entries.get(cur_idx) {
                            ui.add_space(10.0);
                            Frame::new()
                                .fill(t.input)
                                .stroke(Stroke::new(1.0_f32, t.border_control))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&cur.label).strong());
                                        if cur.passkey.is_some() {
                                            status_pill(
                                                ui,
                                                "Passkey",
                                                t.accent,
                                                t.accent.gamma_multiply(0.14),
                                            );
                                        } else {
                                            status_pill(
                                                ui,
                                                "Password",
                                                t.text_secondary,
                                                t.stripe,
                                            );
                                        }
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                match &cur.status {
                                                    BulkLoginStatus::InProgress => {
                                                        let pill_label = if cur.passkey.is_some() {
                                                            "Signing in..."
                                                        } else {
                                                            "Waiting for login"
                                                        };
                                                        status_pill(
                                                            ui,
                                                            pill_label,
                                                            t.accent,
                                                            t.accent.gamma_multiply(0.14),
                                                        );
                                                    }
                                                    BulkLoginStatus::Failed(_) => {
                                                        status_pill(
                                                            ui,
                                                            "Failed",
                                                            t.danger,
                                                            t.danger.gamma_multiply(0.14),
                                                        );
                                                    }
                                                    _ => {
                                                        status_pill(
                                                            ui,
                                                            "Paused",
                                                            t.warning,
                                                            t.warning.gamma_multiply(0.14),
                                                        );
                                                    }
                                                }
                                            },
                                        );
                                    });
                                    if cur.passkey.is_some() {
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(
                                                "Signing in automatically with passkey — no clicks needed (window only opens if Roblox asks for verification).",
                                            )
                                            .small()
                                            .color(t.text_secondary),
                                        );
                                    }
                                    if let BulkLoginStatus::Failed(err) = &cur.status {
                                        ui.add_space(4.0);
                                        ui.label(RichText::new(err).small().color(t.danger));
                                    }
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        if let Some(u) = &cur.username {
                                            if secondary_button(ui, t, "Copy Username", true)
                                                .clicked()
                                            {
                                                action = ModalAction::CopyToClipboard(u.clone());
                                            }
                                        }
                                        if let Some(p) = &cur.password {
                                            if secondary_button(ui, t, "Copy Password", true)
                                                .clicked()
                                            {
                                                action = ModalAction::CopyToClipboard(p.clone());
                                            }
                                        }
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ghost_button(ui, t, "Skip", true).clicked() {
                                                    action = ModalAction::BulkLoginSkipCurrent;
                                                }
                                                if bulk_login_modal.paused {
                                                    let retry_label = if matches!(
                                                        cur.status,
                                                        BulkLoginStatus::Failed(_)
                                                    ) {
                                                        "Retry"
                                                    } else {
                                                        "Resume"
                                                    };
                                                    if primary_button(ui, t, retry_label, true)
                                                        .clicked()
                                                    {
                                                        action =
                                                            ModalAction::BulkLoginLaunchCurrent;
                                                    }
                                                }
                                            },
                                        );
                                    });
                                });
                        }
                    }

                    ui.add_space(10.0);
                    Frame::new()
                        .fill(t.input)
                        .stroke(Stroke::new(1.0_f32, t.border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(180.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    for (idx, entry) in
                                        bulk_login_modal.entries.iter().enumerate()
                                    {
                                        ui.horizontal(|ui| {
                                            let is_cur =
                                                bulk_login_modal.current_idx == Some(idx);
                                            let name_text = RichText::new(&entry.label).color(
                                                if is_cur {
                                                    t.text_primary
                                                } else {
                                                    t.text_secondary
                                                },
                                            );
                                            ui.label(if is_cur {
                                                name_text.strong()
                                            } else {
                                                name_text
                                            });
                                            if entry.passkey.is_some() {
                                                ui.label(
                                                    RichText::new("· passkey")
                                                        .small()
                                                        .color(t.text_muted),
                                                );
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| match &entry.status {
                                                    BulkLoginStatus::Pending => {
                                                        ui.label(
                                                            RichText::new("Pending")
                                                                .small()
                                                                .color(t.text_muted),
                                                        );
                                                    }
                                                    BulkLoginStatus::InProgress => {
                                                        ui.label(
                                                            RichText::new("In Progress")
                                                                .small()
                                                                .color(t.accent),
                                                        );
                                                    }
                                                    BulkLoginStatus::Done(actual) => {
                                                        ui.label(
                                                            RichText::new(format!("Done ({actual})"))
                                                                .small()
                                                                .color(t.success),
                                                        );
                                                    }
                                                    BulkLoginStatus::Skipped => {
                                                        ui.label(
                                                            RichText::new("Skipped")
                                                                .small()
                                                                .color(t.warning),
                                                        );
                                                    }
                                                    BulkLoginStatus::Failed(_) => {
                                                        ui.label(
                                                            RichText::new("Failed")
                                                                .small()
                                                                .color(t.danger),
                                                        );
                                                    }
                                                },
                                            );
                                        });
                                    }
                                });
                        });

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if finished {
                            if secondary_button(ui, t, "Start New Batch", true).clicked() {
                                bulk_login_modal.clear_and_zeroize();
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if primary_button(ui, t, "Done", true).clicked() {
                                        close_now = true;
                                    }
                                },
                            );
                        } else {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if danger_button(ui, t, "Stop Queue", true).clicked() {
                                        action = ModalAction::BulkLoginStopQueue;
                                    }
                                },
                            );
                        }
                    });
                }
            });
        if !keep_open || close_now {
            if is_queue && bulk_login_modal.current_idx.is_some() && !bulk_login_modal.paused {
                action = ModalAction::BulkLoginStopQueue;
            }
            bulk_login_modal.clear_and_zeroize();
            bulk_login_modal.open = false;
        }
    }

    if import_modal.open {
        let mut open = true;
        let mut close_now = false;
        egui::Window::new("Import .ROBLOSECURITY Cookie(s)")
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(egui::vec2(480.0, 0.0))
            .frame(modal_frame(t))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Paste one or multiple cookies (one per line). Supports raw tokens, '.ROBLOSECURITY=...' or 'user:pass:_|WARNING:...' lines.",
                    )
                    .small()
                    .color(t.text_secondary),
                );
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    ui.label("Group");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(styled_text_edit(&mut import_modal.group, 220.0, "Default"));
                    });
                });

                ui.add_space(8.0);
                ui.add(
                    egui::TextEdit::multiline(&mut import_modal.raw_input)
                        .desired_rows(6)
                        .desired_width(f32::INFINITY)
                        .hint_text("_|WARNING:-DO-NOT-SHARE-THIS|--..."),
                );

                if let Some(err) = &import_modal.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(err).small().color(t.danger));
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if import_modal.busy {
                        ui.spinner();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_submit =
                            !import_modal.busy && !import_modal.raw_input.trim().is_empty();
                        if primary_button(ui, t, "Validate & Import", can_submit).clicked() {
                            import_modal.busy = true;
                            import_modal.error = None;
                            action = ModalAction::SubmitImportCookies {
                                raw_input: import_modal.raw_input.clone(),
                                group: if import_modal.group.trim().is_empty() {
                                    "Default".to_string()
                                } else {
                                    import_modal.group.trim().to_string()
                                },
                            };
                        }
                        if secondary_button(ui, t, "Cancel", true).clicked() {
                            close_now = true;
                        }
                    });
                });
            });
        if !open || close_now {
            import_modal.raw_input.zeroize();
            import_modal.error = None;
            import_modal.open = false;
        }
    }

    if let Some(edit) = edit_modal {
        let mut keep_open = true;
        let mut close_now = false;
        egui::Window::new(format!("Edit Account — {}", edit.username))
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(egui::vec2(420.0, 0.0))
            .frame(modal_frame(t))
            .show(ctx, |ui| {
                egui::Grid::new("edit_account_grid")
                    .num_columns(2)
                    .spacing([12.0, 10.0])
                    .show(ui, |ui| {
                        ui.label("Alias");
                        ui.add(styled_text_edit(&mut edit.alias, 260.0, "Optional nickname"));
                        ui.end_row();

                        ui.label("Group");
                        ui.add(styled_text_edit(&mut edit.group, 260.0, "Default"));
                        ui.end_row();

                        ui.label("Notes");
                        ui.add(
                            egui::TextEdit::multiline(&mut edit.description)
                                .desired_rows(3)
                                .desired_width(260.0),
                        );
                        ui.end_row();

                        ui.label("Replace Cookie");
                        ui.add(
                            styled_text_edit(
                                &mut edit.replacement_cookie,
                                260.0,
                                "Leave blank to keep current",
                            )
                            .password(true),
                        );
                        ui.end_row();
                    });

                ui.add_space(6.0);
                ui.checkbox(&mut edit.auto_relaunch, "Enable Auto-Relaunch for this account");
                ui.add_space(12.0);

                ui.horizontal(|ui| {
                    if secondary_button(ui, t, "Re-validate Cookie", true).clicked() {
                        action = ModalAction::RevalidateAccount(edit.account_id.clone());
                    }
                    if edit.has_passkey
                        && secondary_button(ui, t, "Re-login (Passkey)", true).clicked()
                    {
                        action = ModalAction::ReloginAccountWithPasskey(edit.account_id.clone());
                        close_now = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, t, "Save", true).clicked() {
                            let repl = if edit.replacement_cookie.trim().is_empty() {
                                None
                            } else {
                                Some(edit.replacement_cookie.clone())
                            };
                            action = ModalAction::SaveAccountEdit {
                                account_id: edit.account_id.clone(),
                                alias: edit.alias.trim().to_string(),
                                group: if edit.group.trim().is_empty() {
                                    "Default".to_string()
                                } else {
                                    edit.group.trim().to_string()
                                },
                                description: edit.description.trim().to_string(),
                                replacement_cookie: repl,
                                auto_relaunch: edit.auto_relaunch,
                            };
                            close_now = true;
                        }
                        if secondary_button(ui, t, "Cancel", true).clicked() {
                            close_now = true;
                        }
                    });
                });
            });
        if !keep_open || close_now {
            if let Some(m) = edit_modal {
                m.replacement_cookie.zeroize();
            }
            *edit_modal = None;
        }
    }

    if let Some(del) = delete_modal {
        let mut keep_open = true;
        let mut close_now = false;
        egui::Window::new("Delete Account")
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(egui::vec2(380.0, 0.0))
            .frame(modal_frame(t))
            .show(ctx, |ui| {
                ui.label(format!(
                    "Remove \"{}\" from your encrypted vault?",
                    del.username
                ));
                #[cfg(target_os = "macos")]
                {
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut del.also_delete_clone,
                        "Also delete this account's cloned Roblox.app bundle",
                    );
                }
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if danger_button(ui, t, "Delete", true).clicked() {
                        action = ModalAction::ConfirmDelete {
                            account_id: del.account_id.clone(),
                            delete_clone: del.also_delete_clone,
                        };
                        close_now = true;
                    }
                    if secondary_button(ui, t, "Cancel", true).clicked() {
                        close_now = true;
                    }
                });
            });
        if !keep_open || close_now {
            *delete_modal = None;
        }
    }

    if password_modal.open {
        let mut open = true;
        let mut close_now = false;
        egui::Window::new("Set Master Password")
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(egui::vec2(360.0, 0.0))
            .frame(modal_frame(t))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Encrypt your vault using a Master Password (Argon2id + AES-256-GCM).",
                    )
                    .small()
                    .color(t.text_secondary),
                );
                ui.add_space(10.0);

                ui.label("New Master Password (min 8 chars)");
                ui.add(
                    styled_text_edit(
                        &mut password_modal.password,
                        f32::INFINITY,
                        "Enter master password",
                    )
                    .password(true),
                );
                ui.add_space(6.0);
                ui.label("Confirm Password");
                ui.add(
                    styled_text_edit(
                        &mut password_modal.confirm_password,
                        f32::INFINITY,
                        "Re-enter master password",
                    )
                    .password(true),
                );

                if let Some(err) = &password_modal.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(err).small().color(t.danger));
                }

                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, t, "Save Password", true).clicked() {
                        if password_modal.password.len() < 8 {
                            password_modal.error =
                                Some("Password must be at least 8 characters.".into());
                        } else if password_modal.password != password_modal.confirm_password {
                            password_modal.error = Some("Passwords do not match.".into());
                        } else {
                            let pw = password_modal.password.clone();
                            password_modal.password.zeroize();
                            password_modal.confirm_password.zeroize();
                            password_modal.error = None;
                            password_modal.open = false;
                            action = ModalAction::EnablePasswordMode(pw);
                        }
                    }
                    if secondary_button(ui, t, "Cancel", true).clicked() {
                        close_now = true;
                    }
                });
            });
        if !open || close_now {
            password_modal.password.zeroize();
            password_modal.confirm_password.zeroize();
            password_modal.error = None;
            password_modal.open = false;
        }
    }

    if let Some(info) = update_modal {
        let mut keep_open = true;
        let mut close_now = false;
        egui::Window::new("Update Available")
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(egui::vec2(440.0, 0.0))
            .frame(modal_frame(t))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("RoMac {}", info.tag_name)).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        status_pill(
                            ui,
                            &format!("Installed v{CURRENT_VERSION}"),
                            t.text_secondary,
                            t.chrome,
                        );
                    });
                });

                ui.add_space(6.0);
                let update_note = if cfg!(target_os = "windows") {
                    "RoMac does not auto-update. Download the latest Windows ZIP from GitHub and replace RoMac.exe — your saved accounts and encrypted vault are preserved."
                } else {
                    "RoMac does not auto-update. Download the latest DMG from GitHub and drag RoMac.app into Applications — your saved accounts and encrypted vault are preserved."
                };
                ui.label(RichText::new(update_note).small().color(t.text_secondary));

                if !info.notes.is_empty() {
                    ui.add_space(10.0);
                    Frame::new()
                        .fill(t.input)
                        .stroke(Stroke::new(1.0_f32, t.border))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(140.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(&info.notes)
                                            .small()
                                            .color(t.text_secondary),
                                    );
                                });
                        });
                }

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if secondary_button(ui, t, "Skip This Version", true).clicked() {
                        action = ModalAction::SkipUpdateVersion(info.tag_name.clone());
                        close_now = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, t, "Download on GitHub", true).clicked() {
                            action = ModalAction::OpenUpdateDownload(info.html_url.clone());
                            close_now = true;
                        }
                        if secondary_button(ui, t, "Later", true).clicked() {
                            close_now = true;
                        }
                    });
                });
            });
        if !keep_open || close_now {
            *update_modal = None;
        }
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bulk_login_lines_handles_comments_blanks_and_colons_in_password() {
        let input = "\n# shared alts\nAltUser01:SimplePass\n  AltUser02 : Pass:With:Colons!  \nNoColonLine\n:MissingUser\nMissingPass:\n# trailing comment\n";
        let parsed = parse_bulk_login_lines(input);
        assert_eq!(
            parsed,
            vec![
                ("AltUser01".to_string(), "SimplePass".to_string()),
                ("AltUser02".to_string(), " Pass:With:Colons!".to_string()),
            ]
        );
    }
}
