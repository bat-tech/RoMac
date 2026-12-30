use crate::app_state::UiCommand;
use crate::instance_manager::{sanitize_id, RunningInstance};
use crate::models::{sort_accounts, Account, AppConfig, PresenceInfo, PresenceType, SortMode};
use crate::ui::theme::{
    card_frame, danger_button, ghost_button, ghost_danger_button, inline_status_dot_label,
    inline_tag, primary_button, secondary_button, status_dot, status_pill, styled_text_edit,
    table_container_frame, tinted_accent_button, ThemeColors,
};
use egui::{Align, Layout, RichText, Stroke, Ui};
use egui_extras::{Column, TableBuilder};
use std::collections::{BTreeSet, HashMap, HashSet};

pub struct AccountsViewState {
    pub search_query: String,
    pub group_filter: String,
    pub selected_ids: HashSet<String>,
}

impl Default for AccountsViewState {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            group_filter: "All".to_string(),
            selected_ids: HashSet::new(),
        }
    }
}

pub enum AccountsUiAction {
    None,
    OpenBrowserLogin,
    OpenBulkLogin,
    OpenImportCookie,
    OpenEdit(String),
    OpenDelete(String),
    LaunchSingle(Account),
    KillSelected(Vec<String>),
    RefreshStatus,
    ValidateSessions,
    ReloginExpiredPasskeys,
    SaveVaultAndSync,
    SaveConfigAndSync,
}

#[allow(clippy::too_many_arguments)]
pub fn render_accounts_tab(
    ui: &mut Ui,
    t: &ThemeColors,
    state: &mut AccountsViewState,
    accounts: &mut Vec<Account>,
    config: &mut AppConfig,
    presences: &HashMap<String, PresenceInfo>,
    running: &HashMap<String, RunningInstance>,
    textures: &HashMap<String, egui::TextureHandle>,
    browser_login_busy: bool,
    refresh_status_busy: bool,
    validate_sessions_busy: bool,
    launch_busy: bool,
    cmd_tx: &tokio::sync::mpsc::UnboundedSender<UiCommand>,
    request_image: &mut dyn FnMut(&str),
) -> AccountsUiAction {
    let mut action = AccountsUiAction::None;

    let running_account_ids: HashSet<String> = accounts
        .iter()
        .filter(|a| running.contains_key(&sanitize_id(&a.id)))
        .map(|a| a.id.clone())
        .collect();

    let mut groups: BTreeSet<String> = BTreeSet::new();
    groups.insert("Default".to_string());
    for acct in accounts.iter() {
        if !acct.group.trim().is_empty() {
            groups.insert(acct.group.clone());
        }
    }

    let mut display_accounts = accounts.clone();
    sort_accounts(
        &mut display_accounts,
        presences,
        &running_account_ids,
        config.sort_mode,
        config.sort_ascending,
    );

    let q = state.search_query.trim().to_lowercase();
    let filtered: Vec<Account> = display_accounts
        .into_iter()
        .filter(|a| {
            if state.group_filter != "All" && a.group != state.group_filter {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            a.username.to_lowercase().contains(&q)
                || a.display_name.to_lowercase().contains(&q)
                || a.alias.to_lowercase().contains(&q)
                || a.description.to_lowercase().contains(&q)
                || a.group.to_lowercase().contains(&q)
        })
        .collect();

    let selected_accounts: Vec<Account> = accounts
        .iter()
        .filter(|a| state.selected_ids.contains(&a.id))
        .cloned()
        .collect();
    let selected_count = selected_accounts.len();
    let selected_running_ids: Vec<String> = selected_accounts
        .iter()
        .filter(|a| running.contains_key(&sanitize_id(&a.id)))
        .map(|a| a.id.clone())
        .collect();

    // Strip 1: Accounts Menu / Action Bar
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 30.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(RichText::new("Accounts").size(15.0).strong());
            let total = accounts.len();
            let summary = if selected_count > 0 {
                format!("{total} total  ·  {selected_count} selected")
            } else {
                format!("{total} total")
            };
            ui.label(RichText::new(summary).small().color(t.text_muted));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if danger_button(
                    ui,
                    t,
                    &format!("Kill All ({})", running.len()),
                    !running.is_empty(),
                )
                .clicked()
                {
                    let _ = cmd_tx.send(UiCommand::KillAll);
                }

                if danger_button(
                    ui,
                    t,
                    &format!("Kill ({})", selected_running_ids.len()),
                    !selected_running_ids.is_empty(),
                )
                .clicked()
                {
                    action = AccountsUiAction::KillSelected(selected_running_ids);
                }

                let mut auto_rl = config.auto_relaunch_enabled;
                if ui
                    .checkbox(&mut auto_rl, "Auto-Relaunch")
                    .on_hover_text(
                        "Automatically relaunch accounts with Relaunch enabled if they exit or disconnect",
                    )
                    .changed()
                {
                    config.auto_relaunch_enabled = auto_rl;
                    action = AccountsUiAction::SaveConfigAndSync;
                }

                let validate_label = if validate_sessions_busy {
                    "Validating..."
                } else {
                    "Validate"
                };
                if ghost_button(
                    ui,
                    t,
                    validate_label,
                    !accounts.is_empty() && !validate_sessions_busy && !refresh_status_busy,
                )
                .on_hover_text("Re-check every account's .ROBLOSECURITY session cookie")
                .clicked()
                {
                    action = AccountsUiAction::ValidateSessions;
                }

                if secondary_button(
                    ui,
                    t,
                    "Bulk Login",
                    !browser_login_busy,
                )
                .on_hover_text("Bulk log in with Bitwarden passkeys (.json) or username:password lines")
                .clicked()
                {
                    action = AccountsUiAction::OpenBulkLogin;
                }

                let refresh_label = if refresh_status_busy {
                    "Refreshing..."
                } else {
                    "Refresh Status"
                };
                if secondary_button(
                    ui,
                    t,
                    refresh_label,
                    !accounts.is_empty() && !refresh_status_busy,
                )
                .on_hover_text(
                    "Refresh online presence, running instances, and avatars for all accounts",
                )
                .clicked()
                {
                    action = AccountsUiAction::RefreshStatus;
                }

                if refresh_status_busy || validate_sessions_busy {
                    ui.spinner();
                }
            });
        },
    );

    ui.add_space(4.0);

    // Strip 2: Filter & Selection Bar
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 30.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add(styled_text_edit(&mut state.search_query, 190.0, "Search accounts..."));

            egui::ComboBox::from_id_salt("group_filter_combo")
                .selected_text(format!("Group: {}", state.group_filter))
                .height(28.0)
                .width(116.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut state.group_filter, "All".to_string(), "All");
                    for g in &groups {
                        ui.selectable_value(&mut state.group_filter, g.clone(), g);
                    }
                });

            let mut sort_changed = false;
            egui::ComboBox::from_id_salt("sort_mode_combo")
                .selected_text(format!("Sort: {}", config.sort_mode.label()))
                .height(28.0)
                .width(138.0)
                .show_ui(ui, |ui| {
                    for mode in SortMode::all() {
                        if ui
                            .selectable_value(&mut config.sort_mode, *mode, mode.label())
                            .changed()
                        {
                            sort_changed = true;
                        }
                    }
                });

            let dir_label = if config.sort_ascending { "Asc" } else { "Desc" };
            if secondary_button(ui, t, dir_label, true).clicked() {
                config.sort_ascending = !config.sort_ascending;
                sort_changed = true;
            }
            if sort_changed {
                action = AccountsUiAction::SaveConfigAndSync;
            }

            let expired_passkey_count = accounts
                .iter()
                .filter(|a| !a.cookie_valid && a.passkey.is_some())
                .count();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ghost_button(ui, t, "Clear", selected_count > 0).clicked() {
                    state.selected_ids.clear();
                }

                if ghost_button(ui, t, "Select All", !filtered.is_empty()).clicked() {
                    for a in &filtered {
                        state.selected_ids.insert(a.id.clone());
                    }
                }

                if expired_passkey_count > 0
                    && secondary_button(
                        ui,
                        t,
                        &format!("Re-login Expired ({expired_passkey_count})"),
                        !browser_login_busy,
                    )
                    .on_hover_text(
                        "Silently re-login expired accounts using their saved passkeys",
                    )
                    .clicked()
                {
                    action = AccountsUiAction::ReloginExpiredPasskeys;
                }
            });
        },
    );

    ui.add_space(6.0);

    if accounts.is_empty() {
        let avail = ui.available_size();
        let card_w = 400.0_f32.min(avail.x - 32.0);
        let top_pad = ((avail.y - 190.0) * 0.42).max(24.0);
        ui.add_space(top_pad);
        ui.vertical_centered(|ui| {
            ui.allocate_ui(egui::vec2(card_w, 0.0), |ui| {
                card_frame(t).show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(6.0);
                        ui.heading("No Accounts Added");
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "Sign in with Roblox or import .ROBLOSECURITY cookies to manage and launch multiple instances.",
                            )
                            .color(t.text_secondary),
                        );
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            let btn_w = (ui.available_width() - 16.0) / 3.0;
                            if ui
                                .allocate_ui(egui::vec2(btn_w, 30.0), |ui| {
                                    primary_button(
                                        ui,
                                        t,
                                        "Browser Login",
                                        !browser_login_busy,
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                action = AccountsUiAction::OpenBrowserLogin;
                            }
                            if ui
                                .allocate_ui(egui::vec2(btn_w, 30.0), |ui| {
                                    secondary_button(
                                        ui,
                                        t,
                                        "Bulk Login",
                                        !browser_login_busy,
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                action = AccountsUiAction::OpenBulkLogin;
                            }
                            if ui
                                .allocate_ui(egui::vec2(btn_w, 30.0), |ui| {
                                    secondary_button(ui, t, "Import Cookie", true)
                                })
                                .inner
                                .clicked()
                            {
                                action = AccountsUiAction::OpenImportCookie;
                            }
                        });
                        ui.add_space(4.0);
                    });
                });
            });
        });
        return action;
    }

    if filtered.is_empty() {
        let avail = ui.available_size();
        ui.add_space(((avail.y - 80.0) * 0.4).max(24.0));
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("No accounts match your current search or group filter.")
                    .color(t.text_secondary),
            );
            ui.add_space(8.0);
            if secondary_button(ui, t, "Reset Filters", true).clicked() {
                state.search_query.clear();
                state.group_filter = "All".to_string();
            }
        });
        return action;
    }

    let mut toggle_relaunch_id: Option<(String, bool)> = None;

    table_container_frame(t).show(ui, |ui| {
        ui.scope(|ui| {
            ui.visuals_mut().selection.bg_fill = t.accent.gamma_multiply(0.14);
            ui.visuals_mut().selection.stroke = Stroke::new(1.0_f32, t.text_primary);
            TableBuilder::new(ui)
                .striped(true)
                .resizable(false)
                .sense(egui::Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::exact(40.0)) // Checkbox
                .column(Column::remainder().at_least(210.0)) // Account
                .column(Column::exact(96.0)) // Group
                .column(Column::remainder().at_least(185.0)) // Presence
                .column(Column::exact(90.0)) // Session
                .column(Column::exact(72.0)) // Relaunch
                .column(Column::exact(224.0)) // Actions
                .header(32.0, |mut header| {
                    header.col(|ui| {
                        ui.centered_and_justified(|ui| {
                            let all_vis_selected = !filtered.is_empty()
                                && filtered.iter().all(|a| state.selected_ids.contains(&a.id));
                            let mut hdr_checked = all_vis_selected;
                            if ui.checkbox(&mut hdr_checked, "").changed() {
                                if hdr_checked {
                                    for a in &filtered {
                                        state.selected_ids.insert(a.id.clone());
                                    }
                                } else {
                                    for a in &filtered {
                                        state.selected_ids.remove(&a.id);
                                    }
                                }
                            }
                        });
                    });
                    header.col(|ui| {
                        ui.label(RichText::new("Account").small().color(t.text_muted));
                    });
                    header.col(|ui| {
                        ui.centered_and_justified(|ui| {
                            ui.label(RichText::new("Group").small().color(t.text_muted));
                        });
                    });
                    header.col(|ui| {
                        ui.label(RichText::new("Presence").small().color(t.text_muted));
                    });
                    header.col(|ui| {
                        ui.centered_and_justified(|ui| {
                            ui.label(RichText::new("Session").small().color(t.text_muted));
                        });
                    });
                    header.col(|ui| {
                        ui.centered_and_justified(|ui| {
                            ui.label(RichText::new("Relaunch").small().color(t.text_muted));
                        });
                    });
                    header.col(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(12.0);
                            ui.label(RichText::new("Actions").small().color(t.text_muted));
                        });
                    });
                })
                .body(|body| {
                    body.rows(52.0, filtered.len(), |mut row| {
                        let acct = &filtered[row.index()];
                        let presence = presences.get(&acct.id);
                        let running_inst = running.get(&sanitize_id(&acct.id));
                        let was_selected = state.selected_ids.contains(&acct.id);
                        row.set_selected(was_selected);
                        let mut cell_handled_click = false;

                        // 1. Centered Checkbox
                        row.col(|ui| {
                            ui.centered_and_justified(|ui| {
                                let mut is_sel = was_selected;
                                let cb = ui.checkbox(&mut is_sel, "");
                                if cb.changed() {
                                    if is_sel {
                                        state.selected_ids.insert(acct.id.clone());
                                    } else {
                                        state.selected_ids.remove(&acct.id);
                                    }
                                }
                                if cb.clicked() || cb.changed() {
                                    cell_handled_click = true;
                                }
                            });
                        });

                        // 2. Avatar + Username + Alias / Notes
                        row.col(|ui| {
                            if let Some(url) = &acct.avatar_url {
                                if let Some(tex) = textures.get(url) {
                                    ui.image((tex.id(), egui::vec2(30.0, 30.0)));
                                } else {
                                    request_image(url);
                                    draw_avatar_placeholder(ui, t, &acct.username);
                                }
                            } else {
                                draw_avatar_placeholder(ui, t, &acct.username);
                            }

                            if acct.description.trim().is_empty() {
                                ui.label(RichText::new(&acct.username).strong().color(t.text_primary));
                                if !acct.alias.trim().is_empty() {
                                    ui.label(
                                        RichText::new(format!("· {}", acct.alias))
                                            .small()
                                            .color(t.text_secondary),
                                    );
                                }
                            } else {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(ui.available_width(), 34.0),
                                    Layout::top_down(Align::LEFT),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&acct.username)
                                                    .strong()
                                                    .color(t.text_primary),
                                            );
                                            if !acct.alias.trim().is_empty() {
                                                ui.label(
                                                    RichText::new(format!("· {}", acct.alias))
                                                        .small()
                                                        .color(t.text_secondary),
                                                );
                                            }
                                        });
                                        ui.label(
                                            RichText::new(&acct.description)
                                                .small()
                                                .color(t.text_muted),
                                        );
                                    },
                                );
                            }
                        });

                        // 3. Quiet understated Group tag (exact-sized, centered in cell)
                        row.col(|ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(((ui.available_height() - 20.0) * 0.5).max(0.0));
                                inline_tag(
                                    ui,
                                    &acct.group,
                                    t.text_secondary,
                                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                                );
                            });
                        });

                        // 4. Status Dot + Presence + Running PID
                        row.col(|ui| {
                            let p_type = presence
                                .map(|p| p.presence_type)
                                .unwrap_or(PresenceType::Offline);
                            let dot_color = match p_type {
                                PresenceType::InGame => t.success,
                                PresenceType::Online => t.accent,
                                PresenceType::InStudio => t.warning,
                                _ => t.text_muted,
                            };
                            let game_location = presence
                                .filter(|p| {
                                    p.presence_type == PresenceType::InGame
                                        && !p.last_location.trim().is_empty()
                                })
                                .map(|p| p.last_location.as_str());

                            if let Some(loc) = game_location {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(ui.available_width(), 34.0),
                                    Layout::top_down(Align::LEFT),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            status_dot(ui, dot_color);
                                            ui.label(
                                                RichText::new(p_type.label())
                                                    .color(t.text_primary),
                                            );
                                            if let Some(inst) = running_inst {
                                                status_pill(
                                                    ui,
                                                    &format!("PID {}", inst.pid),
                                                    t.success,
                                                    t.success.gamma_multiply(0.14),
                                                )
                                                .on_hover_text(
                                                    inst.clone_path.display().to_string(),
                                                );
                                            }
                                        });
                                        ui.label(
                                            RichText::new(loc).small().color(t.text_secondary),
                                        );
                                    },
                                );
                            } else {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    status_dot(ui, dot_color);
                                    ui.label(
                                        RichText::new(p_type.label()).color(
                                            if p_type == PresenceType::Offline {
                                                t.text_secondary
                                            } else {
                                                t.text_primary
                                            },
                                        ),
                                    );
                                    if let Some(inst) = running_inst {
                                        status_pill(
                                            ui,
                                            &format!("PID {}", inst.pid),
                                            t.success,
                                            t.success.gamma_multiply(0.14),
                                        )
                                        .on_hover_text(inst.clone_path.display().to_string());
                                    }
                                });
                            }
                        });

                        // 5. Session Health (quiet dot for Valid, pill for alerts)
                        row.col(|ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(((ui.available_height() - 20.0) * 0.5).max(0.0));
                                if !acct.cookie_valid {
                                    status_pill(
                                        ui,
                                        "Expired",
                                        t.danger,
                                        t.danger.gamma_multiply(0.14),
                                    );
                                } else if acct.is_cookie_stale(config.cookie_warning_days) {
                                    let age = (chrono::Utc::now() - acct.added_at).num_days();
                                    status_pill(
                                        ui,
                                        &format!("{age}d old"),
                                        t.warning,
                                        t.warning.gamma_multiply(0.14),
                                    );
                                } else {
                                    inline_status_dot_label(
                                        ui,
                                        t.success,
                                        "Valid",
                                        t.text_secondary,
                                    );
                                }
                            });
                        });

                        // 6. Centered Auto-Relaunch Checkbox
                        row.col(|ui| {
                            ui.centered_and_justified(|ui| {
                                let mut auto_rl = acct.auto_relaunch;
                                let rl_cb = ui.checkbox(&mut auto_rl, "");
                                if rl_cb.changed() {
                                    toggle_relaunch_id = Some((acct.id.clone(), auto_rl));
                                }
                                if rl_cb.clicked() || rl_cb.changed() {
                                    cell_handled_click = true;
                                }
                            });
                        });

                        // 7. Quiet Right-Aligned Row Actions
                        row.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_space(12.0);
                                ui.spacing_mut().item_spacing.x = 5.0;
                                if ghost_danger_button(ui, t, "Del", true).clicked() {
                                    cell_handled_click = true;
                                    action = AccountsUiAction::OpenDelete(acct.id.clone());
                                }
                                if ghost_button(ui, t, "Edit", true).clicked() {
                                    cell_handled_click = true;
                                    action = AccountsUiAction::OpenEdit(acct.id.clone());
                                }
                                if running_inst.is_some()
                                    && danger_button(ui, t, "Kill", true).clicked()
                                {
                                    cell_handled_click = true;
                                    action = AccountsUiAction::KillSelected(vec![acct.id.clone()]);
                                }
                                if tinted_accent_button(ui, t, "Launch", !launch_busy).clicked() {
                                    cell_handled_click = true;
                                    action = AccountsUiAction::LaunchSingle(acct.clone());
                                }
                            });
                        });

                        if !cell_handled_click && row.response().clicked() {
                            if was_selected {
                                state.selected_ids.remove(&acct.id);
                            } else {
                                state.selected_ids.insert(acct.id.clone());
                            }
                        }
                    });
                });
        });
    });

    if let Some((aid, val)) = toggle_relaunch_id {
        if let Some(acct) = accounts.iter_mut().find(|a| a.id == aid) {
            acct.auto_relaunch = val;
        }
        if !val {
            let _ = cmd_tx.send(UiCommand::ClearRelaunchSession { account_id: aid });
        }
        action = AccountsUiAction::SaveVaultAndSync;
    }

    action
}

fn draw_avatar_placeholder(ui: &mut Ui, t: &ThemeColors, username: &str) {
    let initial = username
        .chars()
        .next()
        .unwrap_or('?')
        .to_ascii_uppercase()
        .to_string();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 15.0, t.chrome);
    ui.painter()
        .circle_stroke(rect.center(), 15.0, Stroke::new(1.0_f32, t.border));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        initial,
        egui::FontId::proportional(12.5),
        t.text_secondary,
    );
}
