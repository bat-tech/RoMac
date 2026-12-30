use crate::instance_manager::{ClonedBundleInfo, RunningInstance};
use crate::models::{
    Account, AppConfig, GameInfo, PresenceInfo, PublicServersPage, ServerListMode,
    ServerSortOrder,
};
use crate::updater::ReleaseUpdateInfo;
use chrono::{DateTime, Utc};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainTab {
    Accounts,
    Games,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamesSubTab {
    Recent,
    Favorites,
    Search,
    Servers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchBarMode {
    PlaceOrLink,
    FollowUser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastLevel {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct ToastMessage {
    pub text: String,
    pub level: ToastLevel,
}

#[derive(Debug, Clone)]
pub struct ImportedAccountResult {
    pub account: Account,
    pub presence: Option<PresenceInfo>,
}

#[derive(Debug, Clone)]
pub enum UiCommand {
    SyncMonitorState {
        accounts: Vec<Account>,
        config: AppConfig,
    },
    LockVault,
    StartBrowserLogin {
        group: String,
        prefill: Option<crate::login_webview::LoginPrefill>,
    },
    CancelBrowserLogin,
    ImportCookies {
        raw_input: String,
        group: String,
    },
    ValidateAccount {
        account_id: String,
        cookie: String,
    },
    RefreshAll {
        accounts: Vec<Account>,
        validate_cookies: bool,
    },
    LaunchPlaceOrLink {
        accounts: Vec<Account>,
        place_input: String,
        job_id: String,
        config: AppConfig,
    },
    OpenBaseRoblox {
        config: AppConfig,
    },
    FollowUser {
        accounts: Vec<Account>,
        target_input: String,
        known_user_id: Option<u64>,
        config: AppConfig,
    },
    KillAccounts {
        account_ids: Vec<String>,
    },
    KillAll,
    DeleteAccountClone {
        account_id: String,
    },
    RebuildAllClones {
        accounts: Vec<Account>,
        config: AppConfig,
    },
    UpdateRoblox {
        accounts: Vec<Account>,
        config: AppConfig,
    },
    CleanOrphanClones {
        valid_account_ids: Vec<String>,
    },
    ListClonedBundles,
    FetchFavorites {
        user_id: u64,
    },
    SearchGames {
        query: String,
    },
    FetchPublicServers {
        place_id: u64,
        mode: ServerListMode,
        sort_order: ServerSortOrder,
        exclude_full: bool,
        cursor: Option<String>,
        append: bool,
        cookie: Option<String>,
        user_id: Option<u64>,
    },
    FetchGameMetadata {
        place_id: u64,
    },
    FetchImage {
        url: String,
    },
    ClearRelaunchSession {
        account_id: String,
    },
    CheckForAppUpdate {
        manual: bool,
    },
}

#[derive(Debug, Clone)]
pub enum WorkerEvent {
    Status(String),
    Toast {
        text: String,
        level: ToastLevel,
    },
    BrowserLoginFinished {
        result: Result<Option<ImportedAccountResult>, String>,
    },
    CookiesImported {
        imported: Vec<ImportedAccountResult>,
        errors: Vec<String>,
    },
    AccountValidated {
        account_id: String,
        username: String,
        display_name: String,
        avatar_url: Option<String>,
        valid: bool,
        error: Option<String>,
    },
    PresencesUpdated {
        presences: HashMap<String, PresenceInfo>,
    },
    AvatarsUpdated {
        avatars: HashMap<String, String>,
    },
    RunningInstancesUpdated {
        running: HashMap<String, RunningInstance>,
    },
    RefreshFinished {
        validated_cookies: bool,
        account_count: usize,
    },
    AccountLaunched {
        account_id: String,
        launched_at: DateTime<Utc>,
    },
    LaunchFailed {
        account_id: String,
        error: String,
        cookie_invalid: bool,
    },
    LaunchBatchFinished,
    ClonedBundlesListed {
        bundles: Vec<ClonedBundleInfo>,
    },
    RobloxUpdateFinished {
        message: String,
        level: ToastLevel,
    },
    FavoritesLoaded {
        user_id: u64,
        result: Result<Vec<GameInfo>, String>,
    },
    SearchGamesLoaded {
        result: Result<Vec<GameInfo>, String>,
    },
    PublicServersLoaded {
        place_id: u64,
        mode: ServerListMode,
        game_name: Option<String>,
        append: bool,
        result: Result<PublicServersPage, String>,
    },
    GameMetadataLoaded {
        game: GameInfo,
    },
    ImageLoaded {
        url: String,
        bytes: Vec<u8>,
    },
    AppUpdateChecked {
        manual: bool,
        result: Result<Option<ReleaseUpdateInfo>, String>,
    },
}
