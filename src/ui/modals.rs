use crate::ui::theme::{
    centered_overlay_backdrop, danger_button, primary_button, secondary_button, status_pill,
    ThemeColors,
};
use crate::updater::{ReleaseUpdateInfo, CURRENT_VERSION};
use egui::{Align2, Context, CornerRadius, Frame, Margin, RichText, Stroke};
use zeroize::Zeroize;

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
    ConfirmDelete {
        account_id: String,
        delete_clone: bool,
    },
    EnablePasswordMode(String),
    OpenUpdateDownload(String),
    SkipUpdateVersion(String),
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
    edit_modal: &mut Option<EditAccountModal>,
    delete_modal: &mut Option<ConfirmDeleteModal>,
    password_modal: &mut PasswordSetupModal,
    update_modal: &mut Option<ReleaseUpdateInfo>,
) -> ModalAction {
    let mut action = ModalAction::None;

    let any_open = import_modal.open
        || edit_modal.is_some()
        || delete_modal.is_some()
        || password_modal.open
        || update_modal.is_some();
    if any_open {
        centered_overlay_backdrop(ctx);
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
                        ui.add(
                            egui::TextEdit::singleline(&mut import_modal.group)
                                .desired_width(220.0)
                                .hint_text("Default"),
                        );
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
                        ui.add(
                            egui::TextEdit::singleline(&mut edit.alias)
                                .desired_width(260.0)
                                .hint_text("Optional nickname"),
                        );
                        ui.end_row();

                        ui.label("Group");
                        ui.add(
                            egui::TextEdit::singleline(&mut edit.group)
                                .desired_width(260.0)
                                .hint_text("Default"),
                        );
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
                            egui::TextEdit::singleline(&mut edit.replacement_cookie)
                                .password(true)
                                .desired_width(260.0)
                                .hint_text("Leave blank to keep current"),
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
                    egui::TextEdit::singleline(&mut password_modal.password)
                        .password(true)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(6.0);
                ui.label("Confirm Password");
                ui.add(
                    egui::TextEdit::singleline(&mut password_modal.confirm_password)
                        .password(true)
                        .desired_width(f32::INFINITY),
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
