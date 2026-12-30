use crate::app_state::{GamesSubTab, UiCommand};
use crate::models::{Account, GameInfo, PublicServerInfo, ServerListMode, ServerSortOrder};
use crate::ui::theme::{
    card_frame, format_count, ghost_button, primary_button, secondary_button, segmented_tab_button,
    status_pill, styled_text_edit, table_container_frame, tinted_accent_button, ThemeColors,
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};
use egui_extras::{Column, TableBuilder};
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
    pub servers_place_input: String,
    pub servers_place_id: Option<u64>,
    pub servers_loaded_mode: Option<ServerListMode>,
    pub servers_game_name: Option<String>,
    pub servers_mode: ServerListMode,
    pub servers_friend_account_id: Option<String>,
    pub servers_sort: ServerSortOrder,
    pub servers_exclude_full: bool,
    pub servers_filter_query: String,
    pub servers_list: Vec<PublicServerInfo>,
    pub servers_friends_by_job: HashMap<String, Vec<String>>,
    pub servers_next_cursor: Option<String>,
    pub loading_servers: bool,
    pub servers_error: Option<String>,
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
            servers_place_input: String::new(),
            servers_place_id: None,
            servers_loaded_mode: None,
            servers_game_name: None,
            servers_mode: ServerListMode::Public,
            servers_friend_account_id: None,
            servers_sort: ServerSortOrder::Desc,
            servers_exclude_full: true,
            servers_filter_query: String::new(),
            servers_list: Vec::new(),
            servers_friends_by_job: HashMap::new(),
            servers_next_cursor: None,
            loading_servers: false,
            servers_error: None,
        }
    }
}

pub enum GamesUiAction {
    None,
    UsePlaceId(u64),
    LaunchPlaceNow(u64),
    BrowseServers(u64),
    LoadServers { place_input: String, append: bool },
    UseServer {
        place_id: u64,
        job_id: String,
        access_code: Option<String>,
    },
    JoinServer {
        place_id: u64,
        job_id: String,
        access_code: Option<String>,
    },
    CopyJobId(String),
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
    selected_count: usize,
    launch_busy: bool,
    textures: &HashMap<String, egui::TextureHandle>,
    cmd_tx: &tokio::sync::mpsc::UnboundedSender<UiCommand>,
    request_image: &mut dyn FnMut(&str),
) -> GamesUiAction {
    let mut action = GamesUiAction::None;

    // Centered segmented sub-tab control
    ui.vertical_centered(|ui| {
        ui.allocate_ui(egui::vec2(384.0, 30.0), |ui| {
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
                            118.0,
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
                            86.0,
                        )
                        .clicked()
                        {
                            state.sub_tab = GamesSubTab::Favorites;
                        }
                        if segmented_tab_button(
                            ui,
                            t,
                            state.sub_tab == GamesSubTab::Search,
                            "Search",
                            82.0,
                        )
                        .clicked()
                        {
                            state.sub_tab = GamesSubTab::Search;
                        }
                        if segmented_tab_button(
                            ui,
                            t,
                            state.sub_tab == GamesSubTab::Servers,
                            "Servers",
                            86.0,
                        )
                        .clicked()
                        {
                            state.sub_tab = GamesSubTab::Servers;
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
                            if let Some(a) = render_game_row(
                                ui,
                                t,
                                game,
                                true,
                                true,
                                launch_busy,
                                textures,
                                request_image,
                            ) {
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
                                launch_busy,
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
                                        launch_busy,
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
                        "Search experience name or enter Place ID / URL...",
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
                                launch_busy,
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
        GamesSubTab::Servers => {
            action = render_servers_sub_tab(ui, t, state, accounts, selected_count, launch_busy);
        }
    }

    action
}

fn render_servers_sub_tab(
    ui: &mut Ui,
    t: &ThemeColors,
    state: &mut GamesViewState,
    accounts: &[Account],
    selected_count: usize,
    launch_busy: bool,
) -> GamesUiAction {
    let mut action = GamesUiAction::None;

    let friend_acct_valid = state
        .servers_friend_account_id
        .as_ref()
        .is_some_and(|id| accounts.iter().any(|a| &a.id == id));
    if !friend_acct_valid {
        state.servers_friend_account_id = accounts
            .iter()
            .find(|a| a.cookie_valid && !a.cookie.trim().is_empty())
            .or_else(|| accounts.first())
            .map(|a| a.id.clone());
    }

    // Row 1: Place ID / game URL bar
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 32.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            let spinner_w = if state.loading_servers { 26.0 } else { 0.0 };
            let input_w = (ui.available_width() - 134.0 - spinner_w).max(200.0);
            let resp = ui.add(styled_text_edit(
                &mut state.servers_place_input,
                input_w,
                "Paste Place ID or Roblox game link (e.g. https://www.roblox.com/games/15588442388/...)",
            ));
            let enter_pressed =
                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let can_load =
                !state.loading_servers && !state.servers_place_input.trim().is_empty();
            if (primary_button(ui, t, "Load Servers", can_load).clicked() || enter_pressed)
                && can_load
            {
                action = GamesUiAction::LoadServers {
                    place_input: state.servers_place_input.clone(),
                    append: false,
                };
            }
            if state.loading_servers {
                ui.spinner();
            }
        },
    );

    ui.add_space(4.0);

    // Row 2: Mode (Public | Friends), Sort / Account, Exclude Full, Filter, Refresh / Load More
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 30.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            let prev_mode = state.servers_mode;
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
                            state.servers_mode == ServerListMode::Public,
                            "Public",
                            58.0,
                        )
                        .clicked()
                        {
                            state.servers_mode = ServerListMode::Public;
                        }
                        if segmented_tab_button(
                            ui,
                            t,
                            state.servers_mode == ServerListMode::Friends,
                            "Friends",
                            60.0,
                        )
                        .clicked()
                        {
                            state.servers_mode = ServerListMode::Friends;
                        }
                        if segmented_tab_button(
                            ui,
                            t,
                            state.servers_mode == ServerListMode::Private,
                            "Private",
                            60.0,
                        )
                        .clicked()
                        {
                            state.servers_mode = ServerListMode::Private;
                        }
                    });
                });

            let mut should_reload =
                state.servers_mode != prev_mode && state.servers_place_id.is_some();

            match state.servers_mode {
                ServerListMode::Public => {
                    let prev_sort = state.servers_sort;
                    egui::ComboBox::from_id_salt("servers_sort_combo")
                        .selected_text(format!("Sort: {}", state.servers_sort.label()))
                        .height(28.0)
                        .width(130.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut state.servers_sort,
                                ServerSortOrder::Desc,
                                ServerSortOrder::Desc.label(),
                            );
                            ui.selectable_value(
                                &mut state.servers_sort,
                                ServerSortOrder::Asc,
                                ServerSortOrder::Asc.label(),
                            );
                        });
                    if state.servers_sort != prev_sort
                        && state.servers_place_id.is_some()
                        && !state.loading_servers
                    {
                        should_reload = true;
                    }

                    if ui
                        .checkbox(&mut state.servers_exclude_full, "Exclude Full")
                        .changed()
                        && state.servers_place_id.is_some()
                        && !state.loading_servers
                    {
                        should_reload = true;
                    }

                    ui.add(styled_text_edit(
                        &mut state.servers_filter_query,
                        120.0,
                        "Filter Job ID / friend...",
                    ));
                }
                ServerListMode::Friends | ServerListMode::Private => {
                    if !accounts.is_empty() {
                        let prev_acct = state.servers_friend_account_id.clone();
                        let selected_name = accounts
                            .iter()
                            .find(|a| Some(&a.id) == state.servers_friend_account_id.as_ref())
                            .map(|a| a.username.as_str())
                            .unwrap_or("Account...");
                        egui::ComboBox::from_id_salt("servers_friend_acct_combo")
                            .selected_text(format!("Account: {selected_name}"))
                            .height(28.0)
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                for acct in accounts {
                                    ui.selectable_value(
                                        &mut state.servers_friend_account_id,
                                        Some(acct.id.clone()),
                                        &acct.username,
                                    );
                                }
                            });
                        if state.servers_friend_account_id != prev_acct
                            && state.servers_place_id.is_some()
                            && !state.loading_servers
                        {
                            should_reload = true;
                        }
                    }

                    ui.add(styled_text_edit(
                        &mut state.servers_filter_query,
                        145.0,
                        "Filter name, owner, or ID...",
                    ));
                }
            }

            if should_reload {
                action = GamesUiAction::LoadServers {
                    place_input: state.servers_place_input.clone(),
                    append: false,
                };
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if secondary_button(
                    ui,
                    t,
                    "Load More",
                    state.servers_next_cursor.is_some() && !state.loading_servers,
                )
                .clicked()
                {
                    action = GamesUiAction::LoadServers {
                        place_input: state.servers_place_input.clone(),
                        append: true,
                    };
                }
                if secondary_button(
                    ui,
                    t,
                    "Refresh",
                    state.servers_place_id.is_some() && !state.loading_servers,
                )
                .clicked()
                {
                    action = GamesUiAction::LoadServers {
                        place_input: state.servers_place_input.clone(),
                        append: false,
                    };
                }
                if !state.servers_list.is_empty() {
                    status_pill(
                        ui,
                        &format!("{} servers", state.servers_list.len()),
                        t.text_secondary,
                        t.chrome,
                    );
                }
            });
        },
    );

    if let Some(pid) = state.servers_place_id {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let label = match &state.servers_game_name {
                Some(name) if !name.trim().is_empty() => format!("{name}  ·  Place {pid}"),
                _ => format!("Place {pid}"),
            };
            ui.label(RichText::new(label).small().strong().color(t.text_primary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if selected_count > 0 {
                    ui.label(
                        RichText::new(format!("{selected_count} account(s) selected for Join"))
                            .small()
                            .color(t.accent),
                    );
                } else {
                    ui.label(
                        RichText::new("Select accounts on Accounts tab to join directly")
                            .small()
                            .color(t.text_muted),
                    );
                }
            });
        });
    }

    if let Some(err) = &state.servers_error {
        ui.add_space(4.0);
        ui.label(RichText::new(err).small().color(t.danger));
    }

    ui.add_space(6.0);

    let filter = state.servers_filter_query.trim().to_ascii_lowercase();
    let filtered: Vec<&PublicServerInfo> = state
        .servers_list
        .iter()
        .filter(|s| {
            filter.is_empty()
                || s.id.to_ascii_lowercase().contains(&filter)
                || s.friends
                    .iter()
                    .any(|f| f.to_ascii_lowercase().contains(&filter))
                || s.name
                    .as_deref()
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&filter))
                || s.owner
                    .as_deref()
                    .is_some_and(|o| o.to_ascii_lowercase().contains(&filter))
                || s.access_code
                    .as_deref()
                    .is_some_and(|ac| ac.to_ascii_lowercase().contains(&filter))
        })
        .collect();

    if state.servers_place_id.is_none() && !state.loading_servers {
        render_centered_empty_games(
            ui,
            t,
            "Browse Public, Friend & Private Servers",
            "Paste a Place ID or Roblox game link above (including sub-places like Pro Trading Plaza) to list active servers.",
        );
        return action;
    }

    if filtered.is_empty() && !state.loading_servers {
        let (empty_title, empty_sub) = match state.servers_mode {
            ServerListMode::Public => (
                "No Public Servers Found",
                "No matching active servers were returned. Try unchecking Exclude Full, clearing the filter, or refreshing.",
            ),
            ServerListMode::Friends => (
                "No Friends in This Place",
                "None of this account's online friends are currently in this place (or their join privacy hides their server).",
            ),
            ServerListMode::Private => (
                "No Private Servers Found",
                "This account does not own or have access to any private servers for this place.",
            ),
        };
        render_centered_empty_games(ui, t, empty_title, empty_sub);
        return action;
    }

    let place_id = state.servers_place_id.unwrap_or(0);
    let row_height = if state.servers_mode == ServerListMode::Private
        || filtered.iter().any(|s| !s.friends.is_empty())
    {
        44.0
    } else {
        40.0
    };

    table_container_frame(t).show(ui, |ui| {
        TableBuilder::new(ui)
            .striped(true)
            .resizable(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(112.0)) // Players
            .column(Column::exact(84.0)) // Ping
            .column(Column::exact(76.0)) // FPS
            .column(Column::remainder().at_least(210.0)) // Server / Job ID
            .column(Column::exact(198.0)) // Actions
            .header(30.0, |mut header| {
                header.col(|ui| {
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new("Players").small().color(t.text_muted));
                    });
                });
                header.col(|ui| {
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new("Ping").small().color(t.text_muted));
                    });
                });
                header.col(|ui| {
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new("FPS").small().color(t.text_muted));
                    });
                });
                header.col(|ui| {
                    ui.label(RichText::new("Server / Job ID").small().color(t.text_muted));
                });
                header.col(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new("Actions").small().color(t.text_muted));
                    });
                });
            })
            .body(|body| {
                body.rows(row_height, filtered.len(), |mut row| {
                    let srv = filtered[row.index()];

                    row.col(|ui| {
                        ui.centered_and_justified(|ui| {
                            if srv.max_players == 0 && srv.playing == 0 && !srv.friends.is_empty() {
                                status_pill(
                                    ui,
                                    "In Game",
                                    t.accent,
                                    t.accent.gamma_multiply(0.14),
                                );
                            } else {
                                let color = if srv.max_players > 0 && srv.playing >= srv.max_players {
                                    t.danger
                                } else if srv.max_players > 0 && srv.playing * 10 >= srv.max_players * 8
                                {
                                    t.warning
                                } else {
                                    t.success
                                };
                                status_pill(
                                    ui,
                                    &format!("{} / {}", srv.playing, srv.max_players),
                                    color,
                                    color.gamma_multiply(0.14),
                                );
                            }
                        });
                    });

                    row.col(|ui| {
                        ui.centered_and_justified(|ui| {
                            let txt = srv
                                .ping
                                .map(|p| format!("{p} ms"))
                                .unwrap_or_else(|| "—".to_string());
                            ui.label(RichText::new(txt).color(t.text_secondary));
                        });
                    });

                    row.col(|ui| {
                        ui.centered_and_justified(|ui| {
                            let txt = srv
                                .fps
                                .map(|f| format!("{f:.1}"))
                                .unwrap_or_else(|| "—".to_string());
                            ui.label(RichText::new(txt).color(t.text_secondary));
                        });
                    });

                    row.col(|ui| {
                        if let Some(ac) = &srv.access_code {
                            let srv_title = srv
                                .name
                                .as_deref()
                                .filter(|n| !n.is_empty())
                                .unwrap_or("Private Server");
                            let sub_text = if !srv.id.is_empty() {
                                srv.id.clone()
                            } else {
                                format!("VIP · {ac}")
                            };
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 34.0),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(srv_title).strong());
                                        if let Some(owner) = &srv.owner {
                                            ui.label(
                                                RichText::new(format!("by {owner}"))
                                                    .small()
                                                    .color(t.text_secondary),
                                            );
                                        }
                                        if !srv.friends.is_empty() {
                                            let shown: Vec<&str> =
                                                srv.friends.iter().take(2).map(|s| s.as_str()).collect();
                                            let extra = srv.friends.len().saturating_sub(2);
                                            let badge = if extra > 0 {
                                                format!("{} +{extra}", shown.join(", "))
                                            } else {
                                                shown.join(", ")
                                            };
                                            status_pill(
                                                ui,
                                                &badge,
                                                t.accent,
                                                t.accent.gamma_multiply(0.14),
                                            )
                                            .on_hover_text(srv.friends.join(", "));
                                        }
                                    });
                                    ui.label(
                                        RichText::new(sub_text)
                                            .monospace()
                                            .small()
                                            .color(t.text_muted),
                                    );
                                },
                            );
                        } else if srv.friends.is_empty() {
                            ui.label(RichText::new(&srv.id).monospace().small());
                        } else {
                            let shown: Vec<&str> = srv.friends.iter().take(3).map(|s| s.as_str()).collect();
                            let extra = srv.friends.len().saturating_sub(3);
                            let badge = if extra > 0 {
                                format!("Friends: {} +{extra}", shown.join(", "))
                            } else {
                                format!("Friends: {}", shown.join(", "))
                            };
                            let full_friends = srv.friends.join(", ");
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 34.0),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    status_pill(
                                        ui,
                                        &badge,
                                        t.accent,
                                        t.accent.gamma_multiply(0.14),
                                    )
                                    .on_hover_text(full_friends);
                                    ui.label(
                                        RichText::new(&srv.id)
                                            .monospace()
                                            .small()
                                            .color(t.text_muted),
                                    );
                                },
                            );
                        }
                    });

                    row.col(|ui| {
                        let can_target = place_id > 0 && (!srv.id.is_empty() || srv.access_code.is_some());
                        let copy_value = match &srv.access_code {
                            Some(ac) if place_id > 0 => {
                                format!("https://www.roblox.com/games/{place_id}?accessCode={ac}")
                            }
                            Some(ac) => ac.clone(),
                            None => srv.id.clone(),
                        };
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(12.0);
                            ui.spacing_mut().item_spacing.x = 5.0;
                            if tinted_accent_button(ui, t, "Join", can_target && !launch_busy)
                                .clicked()
                            {
                                action = GamesUiAction::JoinServer {
                                    place_id,
                                    job_id: srv.id.clone(),
                                    access_code: srv.access_code.clone(),
                                };
                            }
                            if ghost_button(ui, t, "Use", can_target).clicked() {
                                action = GamesUiAction::UseServer {
                                    place_id,
                                    job_id: srv.id.clone(),
                                    access_code: srv.access_code.clone(),
                                };
                            }
                            if ghost_button(ui, t, "Copy", !copy_value.is_empty()).clicked() {
                                action = GamesUiAction::CopyJobId(copy_value);
                            }
                        });
                    });
                });
            });
    });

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
    launch_busy: bool,
    textures: &HashMap<String, egui::TextureHandle>,
    request_image: &mut dyn FnMut(&str),
) -> Option<GamesUiAction> {
    let mut result = None;

    Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(1.0_f32, t.border))
        .corner_radius(CornerRadius::same(10))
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

                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(&game.name).strong());
                    let mut sub = format!("Place {}", game.place_id);
                    if !game.creator.is_empty() {
                        sub.push_str(&format!("  ·  {}", game.creator));
                    }
                    if let Some(playing) = game.playing {
                        sub.push_str(&format!("  ·  {} active", format_count(playing)));
                    }
                    ui.label(RichText::new(sub).small().color(t.text_secondary));
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if tinted_accent_button(ui, t, "Launch", !launch_busy).clicked() {
                        result = Some(GamesUiAction::LaunchPlaceNow(game.place_id));
                    }
                    if secondary_button(ui, t, "Use ID", true).clicked() {
                        result = Some(GamesUiAction::UsePlaceId(game.place_id));
                    }
                    if secondary_button(ui, t, "Servers", true).clicked() {
                        result = Some(GamesUiAction::BrowseServers(game.place_id));
                    }
                    let pin_label = if is_pinned { "Unpin" } else { "Pin" };
                    if ghost_button(ui, t, pin_label, true).clicked() {
                        result = Some(GamesUiAction::TogglePin(game.clone()));
                    }
                    if !show_unpin_only
                        && game.last_played_at.is_some()
                        && ghost_button(ui, t, "×", true).clicked()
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
