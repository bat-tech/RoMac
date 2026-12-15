use crate::app_state::{LaunchBarMode, ToastLevel, ToastMessage};
use crate::models::Account;
use crate::ui::theme::{primary_button, segmented_tab_button, styled_text_edit, ThemeColors};
use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};

pub struct LaunchBarState {
    pub mode: LaunchBarMode,
    pub place_input: String,
    pub job_id_input: String,
    pub follow_input: String,
    pub follow_known_user_id: Option<u64>,
    pub resolved_place_label: Option<(u64, String)>,
}

impl Default for LaunchBarState {
    fn default() -> Self {
        Self {
            mode: LaunchBarMode::PlaceOrLink,
            place_input: String::new(),
            job_id_input: String::new(),
            follow_input: String::new(),
            follow_known_user_id: None,
            resolved_place_label: None,
        }
    }
}

pub enum LaunchBarAction {
    None,
    LaunchPlaceOrLink,
    FollowUser,
}

pub fn render_launch_bar(
    ui: &mut Ui,
    t: &ThemeColors,
    state: &mut LaunchBarState,
    accounts: &[Account],
    selected_count: usize,
    status_text: &str,
    last_toast: Option<&ToastMessage>,
) -> LaunchBarAction {
    let mut action = LaunchBarAction::None;

    ui.vertical(|ui| {
        // Row 1: Single-centerline bar (32px height)
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 32.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                Frame::new()
                    .fill(t.input)
                    .stroke(Stroke::new(1.0_f32, t.border))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::same(2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if segmented_tab_button(
                                ui,
                                t,
                                state.mode == LaunchBarMode::PlaceOrLink,
                                "Place / Link",
                                90.0,
                            )
                            .clicked()
                            {
                                state.mode = LaunchBarMode::PlaceOrLink;
                            }
                            if segmented_tab_button(
                                ui,
                                t,
                                state.mode == LaunchBarMode::FollowUser,
                                "Follow User",
                                90.0,
                            )
                            .clicked()
                            {
                                state.mode = LaunchBarMode::FollowUser;
                            }
                        });
                    });

                match state.mode {
                    LaunchBarMode::PlaceOrLink => {
                        let btn_label = if selected_count > 0 {
                            format!("Launch Selected ({selected_count})")
                        } else {
                            "Launch Selected".to_string()
                        };
                        let btn_reserve = 165.0;
                        let job_w = 190.0;
                        let place_w =
                            (ui.available_width() - btn_reserve - job_w - 24.0).max(180.0);

                        let place_resp = ui.add(styled_text_edit(
                            &mut state.place_input,
                            place_w,
                            "Place ID, game URL, VIP, or /share link",
                        ));
                        if place_resp.changed() {
                            state.resolved_place_label = None;
                        }

                        ui.add(styled_text_edit(
                            &mut state.job_id_input,
                            job_w,
                            "Job ID (optional)",
                        ));

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if primary_button(
                                ui,
                                t,
                                &btn_label,
                                selected_count > 0 && !state.place_input.trim().is_empty(),
                            )
                            .clicked()
                            {
                                action = LaunchBarAction::LaunchPlaceOrLink;
                            }
                        });
                    }
                    LaunchBarMode::FollowUser => {
                        let btn_label = if selected_count > 0 {
                            format!("Follow ({selected_count})")
                        } else {
                            "Follow Selected".to_string()
                        };
                        let btn_reserve = 155.0;
                        let picker_w = if accounts.is_empty() { 0.0 } else { 175.0 };
                        let input_w =
                            (ui.available_width() - btn_reserve - picker_w - 20.0).max(160.0);

                        let resp = ui.add(styled_text_edit(
                            &mut state.follow_input,
                            input_w,
                            "Target username or user ID",
                        ));
                        if resp.changed() {
                            state.follow_known_user_id = None;
                        }

                        if !accounts.is_empty() {
                            egui::ComboBox::from_id_salt("follow_saved_acct_combo")
                                .selected_text("Saved Account...")
                                .height(28.0)
                                .width(picker_w)
                                .show_ui(ui, |ui| {
                                    for acct in accounts {
                                        if ui
                                            .selectable_label(
                                                false,
                                                format!("{} ({})", acct.username, acct.id),
                                            )
                                            .clicked()
                                        {
                                            state.follow_input = acct.username.clone();
                                            state.follow_known_user_id = acct.numeric_id();
                                        }
                                    }
                                });
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if primary_button(
                                ui,
                                t,
                                &btn_label,
                                selected_count > 0 && !state.follow_input.trim().is_empty(),
                            )
                            .clicked()
                            {
                                action = LaunchBarAction::FollowUser;
                            }
                        });
                    }
                }
            },
        );

        ui.add_space(4.0);

        // Row 2: Subtle status & toast footer strip
        ui.horizontal(|ui| {
            if let Some((pid, name)) = &state.resolved_place_label {
                ui.label(
                    RichText::new(format!("{name} ({pid})"))
                        .small()
                        .color(t.accent),
                );
                ui.label(RichText::new("·").small().color(t.text_muted));
            }

            ui.label(RichText::new(status_text).small().color(t.text_muted));

            if let Some(toast) = last_toast {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let color = match toast.level {
                        ToastLevel::Info => t.text_secondary,
                        ToastLevel::Success => t.success,
                        ToastLevel::Error => t.danger,
                    };
                    ui.label(RichText::new(&toast.text).small().color(color));
                });
            }
        });
    });

    action
}
