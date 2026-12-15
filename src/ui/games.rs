use crate::app_state::{GamesSubTab, UiCommand};
use crate::models::{Account, GameInfo};
use crate::ui::theme::{
    card_frame, primary_button, secondary_button, segmented_tab_button, styled_text_edit,
    ThemeColors,
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};
use std::collections::HashMap;

pub struct GamesViewState {
    pub sub_tab: GamesSubTab,
    pub search_query: String,
    pub favorites_account_id: Option<String>,
    pub favorites_cache: HashMap<String, Vec<GameInfo>>,
    pub search_results: Vec<GameInfo>,
    pub loading_favorites: bool,
    pub loading_search: bool,
    pub error_message: Option<String>,
}

impl Default for GamesViewState {
    fn default() -> Self {
        Self {
            sub_tab: GamesSubTab::Recent,
            search_query: String::new(),
            favorites_account_id: None,
            favorites_cache: HashMap::new(),
            search_results: Vec::new(),
            loading_favorites: false,
            loading_search: false,
            error_message: None,
        }
    }
}

pub enum GamesUiAction {
    None,
    UsePlaceId(u64),
    LaunchPlaceNow(u64),
    TogglePin(GameInfo),
    RemoveRecent(u64),
}

#[allow(clippy::too_many_arguments)]
pub fn render_games_tab(
    ui: &mut Ui,
    t: &ThemeColors,
    state: &mut GamesViewState,
    accounts: &[Account],
    recent_games: &[GameInfo],
    pinned_games: &[GameInfo],
    textures: &HashMap<String, egui::TextureHandle>,
    cmd_tx: &tokio::sync::mpsc::UnboundedSender<UiCommand>,
    request_image: &mut dyn FnMut(&str),
) -> GamesUiAction {
    let mut action = GamesUiAction::None;

    // Centered segmented sub-tab control
    ui.vertical_centered(|ui| {
        ui.allocate_ui(egui::vec2(362.0, 30.0), |ui| {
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
                            t,
                            state.sub_tab == GamesSubTab::Recent,
                            "Recent & Pinned",
                            124.0,
                        )
                        .clicked()
                        {
                            state.sub_tab = GamesSubTab::Recent;
                        }
                        if segmented_tab_button(
                            ui,
                            t,
                            state.sub_tab == GamesSubTab::Favorites,
                            "Favorites",
                            96.0,
                        )
                        .clicked()
                        {
                            state.sub_tab = GamesSubTab::Favorites;
                        }
                        if segmented_tab_button(
                            ui,
                            t,
                            state.sub_tab == GamesSubTab::Search,
                            "Search / Place ID",
                            130.0,
                        )
                        .clicked()
                        {
                            state.sub_tab = GamesSubTab::Search;
                        }
                    });
                });
        });
    });

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(6.0);

    match state.sub_tab {
        GamesSubTab::Recent => {
            if pinned_games.is_empty() && recent_games.is_empty() {
                render_centered_empty_games(
                    ui,
                    t,
                    "No Recent Games",
                    "Launch a Place ID or search for an experience to populate your recent and pinned games.",
                );
                return action;
            }

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if !pinned_games.is_empty() {
                        ui.label(
                            RichText::new("Pinned")
                                .small()
                                .strong()
                                .color(t.text_secondary),
                        );
                        ui.add_space(4.0);
                        for game in pinned_games {
                            if let Some(a) =
                                render_game_row(ui, t, game, true, true, textures, request_image)
                            {
                                action = a;
                            }
                            ui.add_space(4.0);
                        }
                        ui.add_space(8.0);
                    }

                    if !recent_games.is_empty() {
                        ui.label(
                            RichText::new("Recently Launched")
                                .small()
                                .strong()
                                .color(t.text_secondary),
                        );
                        ui.add_space(4.0);
                        for game in recent_games {
                            let is_pinned =
                                pinned_games.iter().any(|p| p.place_id == game.place_id);
                            if let Some(a) = render_game_row(
                                ui,
                                t,
                                game,
                                is_pinned,
                                false,
                                textures,
                                request_image,
                            ) {
                                action = a;
                            }
                            ui.add_space(4.0);
                        }
                    }
                });
        }
        GamesSubTab::Favorites => {
            if accounts.is_empty() {
                render_centered_empty_games(
                    ui,
                    t,
                    "No Account Selected",
                    "Add a Roblox account first to browse its favorite experiences.",
                );
                return action;
            }
            if state.favorites_account_id.is_none() {
                state.favorites_account_id = Some(accounts[0].id.clone());
            }

            ui.horizontal(|ui| {
                ui.label(RichText::new("Account:").color(t.text_secondary));
                let selected_label = accounts
                    .iter()
                    .find(|a| Some(&a.id) == state.favorites_account_id.as_ref())
                    .map(|a| a.username.as_str())
                    .unwrap_or("Select...");

                egui::ComboBox::from_id_salt("favorites_acct_combo")
                    .selected_text(selected_label)
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        for acct in accounts {
                            ui.selectable_value(
                                &mut state.favorites_account_id,
                                Some(acct.id.clone()),
                                &acct.username,
                            );
                        }
                    });

                if primary_button(ui, t, "Load Favorites", !state.loading_favorites).clicked() {
                    if let Some(aid) = &state.favorites_account_id {
                        if let Ok(uid) = aid.parse::<u64>() {
                            state.loading_favorites = true;
                            state.error_message = None;
                            let _ = cmd_tx.send(UiCommand::FetchFavorites { user_id: uid });
                        }
                    }
                }
                if state.loading_favorites {
                    ui.spinner();
                }
            });

            if let Some(err) = &state.error_message {
                ui.add_space(4.0);
                ui.label(RichText::new(err).small().color(t.danger));
            }
            ui.add_space(8.0);

            if let Some(aid) = &state.favorites_account_id {
                if let Some(list) = state.favorites_cache.get(aid) {
                    if list.is_empty() {
                        render_centered_empty_games(
                            ui,
                            t,
                            "No Public Favorites",
                            "This account has no public favorite games.",
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for game in list {
                                    let is_pinned =
                                        pinned_games.iter().any(|p| p.place_id == game.place_id);
                                    if let Some(a) = render_game_row(
                                        ui,
                                        t,
                                        game,
                                        is_pinned,
                                        false,
                                        textures,
                                        request_image,
                                    ) {
                                        action = a;
                                    }
                                    ui.add_space(4.0);
                                }
                            });
                    }
                } else if !state.loading_favorites {
                    render_centered_empty_games(
                        ui,
                        t,
                        "Load Account Favorites",
                        "Click \"Load Favorites\" above to fetch favorite experiences for the selected account.",
                    );
                }
            }
        }
        GamesSubTab::Search => {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 32.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let search_w = (ui.available_width() - 120.0).max(220.0);
                    let resp = ui.add(styled_text_edit(
                        &mut state.search_query,
                        search_w,
                        "Search experience name or enter Place ID...",
                    ));
                    let enter_pressed =
                        resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let can_search = !state.loading_search && !state.search_query.trim().is_empty();
                    if (primary_button(ui, t, "Search", can_search).clicked() || enter_pressed)
                        && can_search
                    {
                        state.loading_search = true;
                        state.error_message = None;
                        let _ = cmd_tx.send(UiCommand::SearchGames {
                            query: state.search_query.clone(),
                        });
                    }
                    if state.loading_search {
                        ui.spinner();
                    }
                },
            );

            if let Some(err) = &state.error_message {
                ui.add_space(4.0);
                ui.label(RichText::new(err).small().color(t.danger));
            }
            ui.add_space(8.0);

            if state.search_results.is_empty() && !state.loading_search {
                render_centered_empty_games(
                    ui,
                    t,
                    "Search Experiences",
                    "Enter a game title or numeric Place ID above to look up an experience.",
                );
            } else {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for game in &state.search_results {
                            let is_pinned =
                                pinned_games.iter().any(|p| p.place_id == game.place_id);
                            if let Some(a) = render_game_row(
                                ui,
                                t,
                                game,
                                is_pinned,
                                false,
                                textures,
                                request_image,
                            ) {
                                action = a;
                            }
                            ui.add_space(4.0);
                        }
                    });
            }
        }
    }

    action
}

fn render_centered_empty_games(ui: &mut Ui, t: &ThemeColors, title: &str, subtitle: &str) {
    let avail = ui.available_size();
    ui.add_space(((avail.y - 120.0) * 0.38).max(24.0));
    ui.vertical_centered(|ui| {
        ui.allocate_ui(egui::vec2(380.0_f32.min(avail.x - 32.0), 0.0), |ui| {
            card_frame(t).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(title).strong());
                    ui.add_space(4.0);
                    ui.label(RichText::new(subtitle).small().color(t.text_secondary));
                });
            });
        });
    });
}

fn render_game_row(
    ui: &mut Ui,
    t: &ThemeColors,
    game: &GameInfo,
    is_pinned: bool,
    show_unpin_only: bool,
    textures: &HashMap<String, egui::TextureHandle>,
    request_image: &mut dyn FnMut(&str),
) -> Option<GamesUiAction> {
    let mut result = None;

    Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(1.0_f32, t.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(url) = &game.icon_url {
                    if let Some(tex) = textures.get(url) {
                        ui.image((tex.id(), egui::vec2(44.0, 44.0)));
                    } else {
                        request_image(url);
                        draw_game_placeholder(ui, t);
                    }
                } else {
                    draw_game_placeholder(ui, t);
                }

                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&game.name).strong());
                    let mut sub = format!("Place {}", game.place_id);
                    if !game.creator.is_empty() {
                        sub.push_str(&format!("  ·  {}", game.creator));
                    }
                    if let Some(playing) = game.playing {
                        sub.push_str(&format!("  ·  {playing} active"));
                    }
                    ui.label(RichText::new(sub).small().color(t.text_secondary));
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, t, "Launch", true).clicked() {
                        result = Some(GamesUiAction::LaunchPlaceNow(game.place_id));
                    }
                    if secondary_button(ui, t, "Use ID", true).clicked() {
                        result = Some(GamesUiAction::UsePlaceId(game.place_id));
                    }
                    let pin_label = if is_pinned { "Unpin" } else { "Pin" };
                    if secondary_button(ui, t, pin_label, true).clicked() {
                        result = Some(GamesUiAction::TogglePin(game.clone()));
                    }
                    if !show_unpin_only
                        && game.last_played_at.is_some()
                        && secondary_button(ui, t, "×", true).clicked()
                    {
                        result = Some(GamesUiAction::RemoveRecent(game.place_id));
                    }
                });
            });
        });

    result
}

fn draw_game_placeholder(ui: &mut Ui, t: &ThemeColors) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), t.chrome);
    ui.painter()
        .rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0_f32, t.border), egui::StrokeKind::Inside);
}
