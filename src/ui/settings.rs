use crate::instance_manager::{read_bundle_version, ClonedBundleInfo};
use crate::models::{AppConfig, VaultAuthMode};
use crate::storage::AppPaths;
use crate::ui::theme::{
    card_frame, donate_button, primary_button, secondary_button, status_pill, styled_text_edit,
    ThemeColors,
};
use crate::updater::CURRENT_VERSION;
use egui::{RichText, Ui};

pub enum SettingsAction {
    None,
    SaveConfig,
    OpenSetPasswordModal,
    SwitchToKeychain,
    LockVaultNow,
    UpdateRoblox,
    RebuildAllClones,
    CleanUnusedClones,
    RefreshCloneList,
    CheckForAppUpdate,
    OpenDonate,
}

#[allow(clippy::too_many_arguments)]
pub fn render_settings_tab(
    ui: &mut Ui,
    t: &ThemeColors,
    config: &mut AppConfig,
    auth_mode: VaultAuthMode,
    paths: &AppPaths,
    cloned_bundles: &[ClonedBundleInfo],
    roblox_update_busy: bool,
    app_update_check_busy: bool,
    donate_url: &str,
) -> SettingsAction {
    let mut action = SettingsAction::None;
    let mut dirty = false;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let max_w = 680.0_f32.min(ui.available_width() - 8.0);
            ui.vertical_centered(|ui| {
                ui.allocate_ui(egui::vec2(max_w, 0.0), |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                        // 1. Security & Encrypted Vault
                        ui.label(
                            RichText::new("Security & Vault")
                                .small()
                                .strong()
                                .color(t.text_secondary),
                        );
                        ui.add_space(4.0);
                        card_frame(t).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Encryption Mode");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let label = match auth_mode {
                                            VaultAuthMode::Keychain => {
                                                crate::platform::keychain_name()
                                            }
                                            VaultAuthMode::Password => "Master Password (Argon2id)",
                                        };
                                        status_pill(
                                            ui,
                                            label,
                                            t.accent,
                                            t.accent.gamma_multiply(0.14),
                                        );
                                    },
                                );
                            });
                            ui.label(
                                RichText::new(format!("Vault: {}", paths.vault_file.display()))
                                    .small()
                                    .color(t.text_muted),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| match auth_mode {
                                VaultAuthMode::Keychain => {
                                    if secondary_button(ui, t, "Switch to Master Password...", true)
                                        .clicked()
                                    {
                                        action = SettingsAction::OpenSetPasswordModal;
                                    }
                                }
                                VaultAuthMode::Password => {
                                    if secondary_button(ui, t, "Change Master Password...", true)
                                        .clicked()
                                    {
                                        action = SettingsAction::OpenSetPasswordModal;
                                    }
                                    if secondary_button(
                                        ui,
                                        t,
                                        &format!("Switch to {}", crate::platform::keychain_name()),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        action = SettingsAction::SwitchToKeychain;
                                    }
                                    if secondary_button(ui, t, "Lock Vault Now", true).clicked() {
                                        action = SettingsAction::LockVaultNow;
                                    }
                                }
                            });
                        });

                        ui.add_space(14.0);

                        // 2. Multi-Instance / Roblox Client
                        #[cfg(target_os = "macos")]
                        {
                            ui.label(
                                RichText::new("Multi-Instance Clones")
                                    .small()
                                    .strong()
                                    .color(t.text_secondary),
                            );
                            ui.add_space(4.0);
                            card_frame(t).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label("Source Roblox.app");
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let mut path_str =
                                                config.roblox_app_path.to_string_lossy().to_string();
                                            if ui
                                                .add(styled_text_edit(
                                                    &mut path_str,
                                                    300.0,
                                                    "/Applications/Roblox.app",
                                                ))
                                                .changed()
                                            {
                                                config.roblox_app_path = path_str.into();
                                                dirty = true;
                                            }
                                        },
                                    );
                                });

                                let detected_version = read_bundle_version(&config.roblox_app_path);
                                match &detected_version {
                                    Ok(ver) => {
                                        ui.label(
                                            RichText::new(format!("Detected version: {ver}"))
                                                .small()
                                                .color(t.success),
                                        );
                                    }
                                    Err(e) => {
                                        ui.label(
                                            RichText::new(format!("Invalid source bundle: {e}"))
                                                .small()
                                                .color(t.danger),
                                        );
                                    }
                                }

                                ui.label(
                                    RichText::new(format!(
                                        "APFS clones folder: {}",
                                        paths.instances_dir.display()
                                    ))
                                    .small()
                                    .color(t.text_muted),
                                );
                                ui.add_space(6.0);

                                ui.horizontal(|ui| {
                                    let update_label = if roblox_update_busy {
                                        "Updating Roblox..."
                                    } else {
                                        "Update Roblox"
                                    };
                                    if primary_button(
                                        ui,
                                        t,
                                        update_label,
                                        !roblox_update_busy && detected_version.is_ok(),
                                    )
                                    .on_hover_text(
                                        "Run Roblox's official macOS updater and refresh idle clones",
                                    )
                                    .clicked()
                                    {
                                        action = SettingsAction::UpdateRoblox;
                                    }
                                    if secondary_button(ui, t, "Refresh List", true).clicked() {
                                        action = SettingsAction::RefreshCloneList;
                                    }
                                    if secondary_button(ui, t, "Rebuild All Clones", true).clicked()
                                    {
                                        action = SettingsAction::RebuildAllClones;
                                    }
                                    if secondary_button(ui, t, "Clean Unused Clones", true)
                                        .clicked()
                                    {
                                        action = SettingsAction::CleanUnusedClones;
                                    }
                                });

                                if !cloned_bundles.is_empty() {
                                    ui.add_space(6.0);
                                    ui.separator();
                                    ui.add_space(4.0);
                                    for b in cloned_bundles {
                                        let ver = b.source_version.as_deref().unwrap_or("unknown");
                                        let is_outdated = detected_version
                                            .as_ref()
                                            .ok()
                                            .is_some_and(|cur_ver| {
                                                b.source_version.as_deref()
                                                    != Some(cur_ver.as_str())
                                            });
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}  ·  v{ver}",
                                                    b.bundle_name
                                                ))
                                                .small()
                                                .color(t.text_secondary),
                                            );
                                            if is_outdated {
                                                ui.label(
                                                    RichText::new("· outdated")
                                                        .small()
                                                        .color(t.warning),
                                                );
                                            }
                                        });
                                    }
                                }
                            });
                        }

                        #[cfg(target_os = "windows")]
                        {
                            let _ = cloned_bundles;
                            ui.label(
                                RichText::new("Roblox Client & Multi-Instance")
                                    .small()
                                    .strong()
                                    .color(t.text_secondary),
                            );
                            ui.add_space(4.0);
                            card_frame(t).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label("Roblox Versions / EXE");
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let mut path_str =
                                                config.roblox_app_path.to_string_lossy().to_string();
                                            if ui
                                                .add(styled_text_edit(
                                                    &mut path_str,
                                                    300.0,
                                                    r"%LOCALAPPDATA%\Roblox\Versions",
                                                ))
                                                .changed()
                                            {
                                                config.roblox_app_path = path_str.into();
                                                dirty = true;
                                            }
                                        },
                                    );
                                });

                                let detected_version = read_bundle_version(&config.roblox_app_path);
                                ui.horizontal(|ui| {
                                    match &detected_version {
                                        Ok(ver) => {
                                            ui.label(
                                                RichText::new(format!("Detected version: {ver}"))
                                                    .small()
                                                    .color(t.success),
                                            );
                                        }
                                        Err(e) => {
                                            ui.label(
                                                RichText::new(format!("Roblox not found: {e}"))
                                                    .small()
                                                    .color(t.danger),
                                            );
                                        }
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            status_pill(
                                                ui,
                                                "Multi-Instance Active",
                                                t.success,
                                                t.success.gamma_multiply(0.14),
                                            );
                                        },
                                    );
                                });

                                ui.label(
                                    RichText::new(
                                        "Uses the native Windows singleton mutex so multiple RobloxPlayerBeta.exe clients run simultaneously without duplicating game files.",
                                    )
                                    .small()
                                    .color(t.text_muted),
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    let update_label = if roblox_update_busy {
                                        "Updating Roblox..."
                                    } else {
                                        "Update Roblox"
                                    };
                                    if primary_button(
                                        ui,
                                        t,
                                        update_label,
                                        !roblox_update_busy && detected_version.is_ok(),
                                    )
                                    .on_hover_text(
                                        "Run RobloxPlayerLauncher.exe to check for and install updates",
                                    )
                                    .clicked()
                                    {
                                        action = SettingsAction::UpdateRoblox;
                                    }
                                });
                            });
                        }

                        ui.add_space(14.0);

                        // 3. Launching & Auto-Relaunch
                        ui.label(
                            RichText::new("Launching & Auto-Relaunch")
                                .small()
                                .strong()
                                .color(t.text_secondary),
                        );
                        ui.add_space(4.0);
                        card_frame(t).show(ui, |ui| {
                            setting_drag_row(
                                ui,
                                "Bulk launch stagger delay (ms)",
                                &mut config.bulk_launch_delay_ms,
                                0..=30_000,
                                100.0,
                                &mut dirty,
                            );
                            setting_drag_row(
                                ui,
                                "Presence poll interval (seconds)",
                                &mut config.presence_poll_secs,
                                5..=300,
                                1.0,
                                &mut dirty,
                            );
                            setting_drag_row(
                                ui,
                                "Auto-relaunch check interval (seconds)",
                                &mut config.relaunch_check_secs,
                                5..=120,
                                1.0,
                                &mut dirty,
                            );
                            setting_drag_row(
                                ui,
                                "Launch grace period (seconds)",
                                &mut config.relaunch_grace_secs,
                                15..=180,
                                1.0,
                                &mut dirty,
                            );
                            setting_drag_row_u32(
                                ui,
                                "Disconnect strike threshold",
                                &mut config.relaunch_disconnect_strikes,
                                1..=10,
                                &mut dirty,
                            );
                            setting_drag_row(
                                ui,
                                "Relaunch cooldown (seconds)",
                                &mut config.relaunch_cooldown_secs,
                                10..=300,
                                1.0,
                                &mut dirty,
                            );
                            setting_drag_row_i64(
                                ui,
                                "Cookie age warning (days)",
                                &mut config.cookie_warning_days,
                                1..=365,
                                &mut dirty,
                            );
                        });

                        ui.add_space(14.0);

                        // 4. Appearance
                        ui.label(
                            RichText::new("Appearance")
                                .small()
                                .strong()
                                .color(t.text_secondary),
                        );
                        ui.add_space(4.0);
                        card_frame(t).show(ui, |ui| {
                            if ui.checkbox(&mut config.dark_mode, "Use Dark Appearance").changed() {
                                dirty = true;
                            }
                        });

                        ui.add_space(14.0);

                        // 5. Updates
                        ui.label(
                            RichText::new("Updates")
                                .small()
                                .strong()
                                .color(t.text_secondary),
                        );
                        ui.add_space(4.0);
                        card_frame(t).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(format!("RoMac v{CURRENT_VERSION}"));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let label = if app_update_check_busy {
                                            "Checking..."
                                        } else {
                                            "Check for Updates"
                                        };
                                        if secondary_button(
                                            ui,
                                            t,
                                            label,
                                            !app_update_check_busy,
                                        )
                                        .clicked()
                                        {
                                            action = SettingsAction::CheckForAppUpdate;
                                        }
                                    },
                                );
                            });
                            ui.add_space(4.0);
                            if ui
                                .checkbox(
                                    &mut config.check_for_updates,
                                    "Notify on startup when an update is available",
                                )
                                .changed()
                            {
                                dirty = true;
                            }
                            let update_hint = if cfg!(target_os = "windows") {
                                "Updates are manual — download the latest Windows ZIP from GitHub and replace RoMac.exe."
                            } else {
                                "Updates are manual — download the latest DMG from GitHub and replace RoMac.app in Applications."
                            };
                            ui.label(RichText::new(update_hint).small().color(t.text_muted));
                        });

                        ui.add_space(14.0);

                        // 6. Support
                        ui.label(
                            RichText::new("Support")
                                .small()
                                .strong()
                                .color(t.text_secondary),
                        );
                        ui.add_space(4.0);
                        card_frame(t).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label("Support RoMac development");
                                    ui.label(
                                        RichText::new(donate_url)
                                            .small()
                                            .color(t.text_muted),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if donate_button(ui, t, "Buy Me a Coffee").clicked() {
                                            action = SettingsAction::OpenDonate;
                                        }
                                    },
                                );
                            });
                        });

                        ui.add_space(12.0);
                    });
                });
            });
        });

    if dirty && matches!(action, SettingsAction::None) {
        action = SettingsAction::SaveConfig;
    }

    action
}

fn setting_drag_row(
    ui: &mut Ui,
    label: &str,
    val: &mut u64,
    range: std::ops::RangeInclusive<u64>,
    speed: f64,
    dirty: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(egui::DragValue::new(val).range(range).speed(speed))
                .changed()
            {
                *dirty = true;
            }
        });
    });
}

fn setting_drag_row_u32(
    ui: &mut Ui,
    label: &str,
    val: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    dirty: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::DragValue::new(val).range(range)).changed() {
                *dirty = true;
            }
        });
    });
}

fn setting_drag_row_i64(
    ui: &mut Ui,
    label: &str,
    val: &mut i64,
    range: std::ops::RangeInclusive<i64>,
    dirty: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::DragValue::new(val).range(range)).changed() {
                *dirty = true;
            }
        });
    });
}
