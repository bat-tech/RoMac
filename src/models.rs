use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub alias: String,
    #[serde(default = "default_group")]
    pub group: String,
    #[serde(default)]
    pub description: String,
    pub cookie: String,
    pub added_at: DateTime<Utc>,
    #[serde(default)]
    pub last_used_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_validated_at: Option<DateTime<Utc>>,
    #[serde(default = "default_true")]
    pub cookie_valid: bool,
    #[serde(default)]
    pub auto_relaunch: bool,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passkey: Option<crate::bitwarden::PasskeyMaterial>,
}

fn default_group() -> String {
    "Default".to_string()
}

fn default_true() -> bool {
    true
}

impl Account {
    pub fn display_label(&self) -> &str {
        if !self.alias.trim().is_empty() {
            &self.alias
        } else {
            &self.username
        }
    }

    pub fn numeric_id(&self) -> Option<u64> {
        self.id.parse::<u64>().ok()
    }

    pub fn is_cookie_stale(&self, warning_days: i64) -> bool {
        (Utc::now() - self.added_at).num_days() >= warning_days
    }
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account")
            .field("id", &self.id)
            .field("username", &self.username)
            .field("display_name", &self.display_name)
            .field("alias", &self.alias)
            .field("group", &self.group)
            .field("description", &self.description)
            .field("cookie", &"[REDACTED]")
            .field("added_at", &self.added_at)
            .field("last_used_at", &self.last_used_at)
            .field("last_validated_at", &self.last_validated_at)
            .field("cookie_valid", &self.cookie_valid)
            .field("auto_relaunch", &self.auto_relaunch)
            .field("avatar_url", &self.avatar_url)
            .field("passkey", &self.passkey.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PresenceType {
    Offline,
    Online,
    InGame,
    InStudio,
    #[default]
    Unknown,
}

impl PresenceType {
    pub fn from_api_code(code: u64) -> Self {
        match code {
            0 => Self::Offline,
            1 => Self::Online,
            2 => Self::InGame,
            3 => Self::InStudio,
            _ => Self::Unknown,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Offline => "Offline",
            Self::Online => "Online",
            Self::InGame => "In Game",
            Self::InStudio => "In Studio",
            Self::Unknown => "Unknown",
        }
    }

    pub fn sort_rank(&self) -> u8 {
        match self {
            Self::InGame => 0,
            Self::Online => 1,
            Self::InStudio => 2,
            Self::Offline => 3,
            Self::Unknown => 4,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PresenceInfo {
    pub presence_type: PresenceType,
    pub last_location: String,
    pub place_id: Option<u64>,
    pub game_id: Option<String>,
    pub root_place_id: Option<u64>,
    pub universe_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchTarget {
    HomeApp,
    Place {
        place_id: u64,
    },
    Job {
        place_id: u64,
        job_id: String,
    },
    PrivateServer {
        place_id: u64,
        access_code: Option<String>,
        link_code: Option<String>,
    },
    FollowUser {
        user_id: u64,
        username: Option<String>,
    },
}

impl LaunchTarget {
    pub fn summary(&self) -> String {
        match self {
            Self::HomeApp => "Roblox App".to_string(),
            Self::Place { place_id } => format!("Place {place_id}"),
            Self::Job { place_id, job_id } => {
                let short = if job_id.len() > 8 {
                    &job_id[..8]
                } else {
                    job_id
                };
                format!("Place {place_id} (Job {short}...)")
            }
            Self::PrivateServer { place_id, .. } => format!("VIP Place {place_id}"),
            Self::FollowUser { user_id, username } => match username {
                Some(name) => format!("Follow {name} ({user_id})"),
                None => format!("Follow User {user_id}"),
            },
        }
    }

    pub fn place_id(&self) -> Option<u64> {
        match self {
            Self::Place { place_id }
            | Self::Job { place_id, .. }
            | Self::PrivateServer { place_id, .. } => Some(*place_id),
            Self::HomeApp | Self::FollowUser { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameInfo {
    pub place_id: u64,
    #[serde(default)]
    pub universe_id: Option<u64>,
    pub name: String,
    #[serde(default)]
    pub creator: String,
    #[serde(default)]
    pub playing: Option<u64>,
    #[serde(default)]
    pub visits: Option<u64>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub last_played_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SortMode {
    #[default]
    GroupThenName,
    Username,
    Alias,
    LastUsed,
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerListMode {
    #[default]
    Public,
    Friends,
    Private,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerSortOrder {
    #[default]
    Desc,
    Asc,
}

impl ServerSortOrder {
    pub fn api_value(self) -> &'static str {
        match self {
            Self::Desc => "Desc",
            Self::Asc => "Asc",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Desc => "Most Players",
            Self::Asc => "Least Players",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublicServerInfo {
    pub id: String,
    pub playing: u32,
    pub max_players: u32,
    pub fps: Option<f64>,
    pub ping: Option<u32>,
    pub friends: Vec<String>,
    pub name: Option<String>,
    pub owner: Option<String>,
    pub access_code: Option<String>,
}

impl PublicServerInfo {
    pub fn unique_key(&self) -> &str {
        self.access_code
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone)]
pub struct PublicServersPage {
    pub place_id: u64,
    pub servers: Vec<PublicServerInfo>,
    pub next_page_cursor: Option<String>,
    pub friend_map: std::collections::HashMap<String, Vec<String>>,
}

impl SortMode {
    pub fn all() -> &'static [SortMode] {
        &[
            Self::GroupThenName,
            Self::Username,
            Self::Alias,
            Self::LastUsed,
            Self::Status,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::GroupThenName => "Group + Name",
            Self::Username => "Username",
            Self::Alias => "Alias",
            Self::LastUsed => "Last Used",
            Self::Status => "Status",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VaultAuthMode {
    #[default]
    Keychain,
    Password,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub roblox_app_path: PathBuf,
    pub bulk_launch_delay_ms: u64,
    pub presence_poll_secs: u64,
    pub auto_relaunch_enabled: bool,
    pub relaunch_check_secs: u64,
    pub relaunch_grace_secs: u64,
    pub relaunch_disconnect_strikes: u32,
    pub relaunch_cooldown_secs: u64,
    pub cookie_warning_days: i64,
    pub sort_mode: SortMode,
    pub sort_ascending: bool,
    pub check_for_updates: bool,
    pub skipped_update_version: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            roblox_app_path: crate::platform::default_roblox_path(),
            bulk_launch_delay_ms: 2500,
            presence_poll_secs: 20,
            auto_relaunch_enabled: false,
            relaunch_check_secs: 15,
            relaunch_grace_secs: 45,
            relaunch_disconnect_strikes: 2,
            relaunch_cooldown_secs: 30,
            cookie_warning_days: 20,
            sort_mode: SortMode::GroupThenName,
            sort_ascending: true,
            check_for_updates: true,
            skipped_update_version: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VaultData {
    pub accounts: Vec<Account>,
}

pub fn sort_accounts(
    accounts: &mut [Account],
    presences: &std::collections::HashMap<String, PresenceInfo>,
    running_ids: &std::collections::HashSet<String>,
    mode: SortMode,
    ascending: bool,
) {
    accounts.sort_by(|a, b| {
        let ord = match mode {
            SortMode::GroupThenName => a
                .group
                .to_lowercase()
                .cmp(&b.group.to_lowercase())
                .then_with(|| a.username.to_lowercase().cmp(&b.username.to_lowercase())),
            SortMode::Username => a.username.to_lowercase().cmp(&b.username.to_lowercase()),
            SortMode::Alias => a
                .display_label()
                .to_lowercase()
                .cmp(&b.display_label().to_lowercase()),
            SortMode::LastUsed => a.last_used_at.cmp(&b.last_used_at),
            SortMode::Status => {
                let a_run = if running_ids.contains(&a.id) { 0 } else { 1 };
                let b_run = if running_ids.contains(&b.id) { 0 } else { 1 };
                let a_rank = presences
                    .get(&a.id)
                    .map(|p| p.presence_type.sort_rank())
                    .unwrap_or(5);
                let b_rank = presences
                    .get(&b.id)
                    .map(|p| p.presence_type.sort_rank())
                    .unwrap_or(5);
                a_run
                    .cmp(&b_run)
                    .then_with(|| a_rank.cmp(&b_rank))
                    .then_with(|| a.username.to_lowercase().cmp(&b.username.to_lowercase()))
            }
        };
        if ascending {
            ord
        } else {
            ord.reverse()
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    fn make_acct(id: &str, username: &str, group: &str, alias: &str) -> Account {
        Account {
            id: id.to_string(),
            username: username.to_string(),
            display_name: username.to_string(),
            alias: alias.to_string(),
            group: group.to_string(),
            description: String::new(),
            cookie: "cookie".to_string(),
            added_at: Utc::now(),
            last_used_at: None,
            last_validated_at: None,
            cookie_valid: true,
            auto_relaunch: false,
            avatar_url: None,
            passkey: None,
        }
    }

    #[test]
    fn sort_by_group_then_name() {
        let mut accounts = vec![
            make_acct("1", "zack", "Farm", ""),
            make_acct("2", "alice", "Main", ""),
            make_acct("3", "bob", "Farm", ""),
        ];
        let presences = HashMap::new();
        let running = HashSet::new();
        sort_accounts(&mut accounts, &presences, &running, SortMode::GroupThenName, true);
        assert_eq!(accounts[0].username, "bob");
        assert_eq!(accounts[1].username, "zack");
        assert_eq!(accounts[2].username, "alice");
    }

    #[test]
    fn sort_by_status_puts_running_first() {
        let mut accounts = vec![
            make_acct("1", "idle_user", "Default", ""),
            make_acct("2", "active_user", "Default", ""),
        ];
        let mut presences = HashMap::new();
        presences.insert(
            "1".to_string(),
            PresenceInfo {
                presence_type: PresenceType::Online,
                ..Default::default()
            },
        );
        let mut running = HashSet::new();
        running.insert("2".to_string());
        sort_accounts(&mut accounts, &presences, &running, SortMode::Status, true);
        assert_eq!(accounts[0].id, "2");
        assert_eq!(accounts[1].id, "1");
    }

    #[test]
    fn account_debug_redacts_cookie() {
        let mut acct = make_acct("1", "alice", "Default", "");
        acct.cookie = "SUPER_SECRET_COOKIE_TOKEN".to_string();
        let dbg = format!("{acct:?}");
        assert!(!dbg.contains("SUPER_SECRET_COOKIE_TOKEN"));
        assert!(dbg.contains("[REDACTED]"));
    }

    #[test]
    fn account_debug_redacts_passkey_and_legacy_json_defaults_none() {
        let mut acct = make_acct("1", "alice", "Default", "");
        acct.passkey = Some(crate::bitwarden::PasskeyMaterial {
            credential_id_b64u: "cred-secret".into(),
            key_pkcs8_b64: "SUPER_SECRET_KEY_MATERIAL".into(),
            rp_id: "roblox.com".into(),
            user_handle_b64u: "handle".into(),
            user_name: "alice".into(),
            counter: 0,
        });
        let dbg = format!("{acct:?}");
        assert!(!dbg.contains("SUPER_SECRET_KEY_MATERIAL"));
        assert!(!dbg.contains("cred-secret"));
        assert!(dbg.contains(r#"passkey: Some("[REDACTED]")"#));

        let legacy_json = r#"{
            "id": "42",
            "username": "legacy_user",
            "display_name": "Legacy",
            "cookie": "c",
            "added_at": "2026-01-01T00:00:00Z"
        }"#;
        let decoded: Account = serde_json::from_str(legacy_json).unwrap();
        assert!(decoded.passkey.is_none());
    }
}
