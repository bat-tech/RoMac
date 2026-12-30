use crate::models::LaunchTarget;
use anyhow::{anyhow, bail, Context, Result};
use chrono::Utc;
#[cfg(target_os = "macos")]
use plist::Value;
use rand::Rng;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System};
use url::Url;

#[cfg(target_os = "macos")]
const VERSION_MARKER_FILE: &str = ".ram_source_version";
#[cfg(target_os = "macos")]
const ACCOUNT_ID_MARKER_FILE: &str = ".ram_account_id";

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct CloneSidecarMeta {
    account_id: String,
    source_version: String,
    preserve_signature: bool,
}

#[cfg(target_os = "macos")]
fn clone_meta_path(bundle_path: &Path) -> Option<PathBuf> {
    let parent = bundle_path.parent()?;
    let name = bundle_path.file_name()?.to_str()?;
    Some(parent.join(format!(".{name}.romac.json")))
}

#[cfg(target_os = "macos")]
fn read_clone_meta(bundle_path: &Path) -> Option<CloneSidecarMeta> {
    let path = clone_meta_path(bundle_path)?;
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

#[cfg(target_os = "macos")]
fn write_clone_meta(bundle_path: &Path, meta: &CloneSidecarMeta) -> Result<()> {
    let path = clone_meta_path(bundle_path)
        .ok_or_else(|| anyhow!("Could not resolve sidecar metadata path"))?;
    let json = serde_json::to_vec_pretty(meta)?;
    fs::write(&path, json)
        .with_context(|| format!("Failed to write clone metadata at {}", path.display()))?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn remove_clone_sidecar(bundle_path: &Path) {
    if let Some(meta_path) = clone_meta_path(bundle_path) {
        let _ = fs::remove_file(meta_path);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedInput {
    Ready(LaunchTarget),
    NeedsShareResolve { code: String, link_type: String },
}

#[derive(Debug, Clone)]
pub struct RunningInstance {
    pub pid: u32,
    pub clone_path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ClonedBundleInfo {
    pub account_id: String,
    pub bundle_name: String,
    pub bundle_path: PathBuf,
    pub source_version: Option<String>,
}

pub fn sanitize_id(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn sanitize_bundle_username(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(32)
        .collect()
}

#[cfg(target_os = "macos")]
pub fn clone_path(instances_dir: &Path, account_id: &str, username: &str) -> PathBuf {
    let clean_user = sanitize_bundle_username(username);
    let safe_name = if !clean_user.is_empty() {
        clean_user
    } else {
        let sanitized_id = sanitize_id(account_id);
        if sanitized_id.is_empty() {
            "unknown".to_string()
        } else {
            sanitized_id
        }
    };
    instances_dir.join(format!("Roblox ({safe_name}).app"))
}

#[cfg(target_os = "macos")]
pub fn bundle_account_id(bundle_path: &Path) -> Option<String> {
    if let Some(meta) = read_clone_meta(bundle_path) {
        let trimmed = meta.account_id.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let marker = bundle_path.join("Contents").join(ACCOUNT_ID_MARKER_FILE);
    if let Ok(raw) = fs::read_to_string(&marker) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let name = bundle_path.file_name()?.to_str()?;
    if let Some(rest) = name.strip_prefix("Roblox_") {
        if let Some(id) = rest.strip_suffix(".app") {
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
    }
    if let Some(rest) = name.strip_prefix("Roblox (") {
        if let Some(id) = rest.strip_suffix(").app") {
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
    }
    None
}

fn is_allowed_roblox_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "roblox.com"
        || h.ends_with(".roblox.com")
        || h == "ro.blox.com"
        || h.ends_with(".ro.blox.com")
}

fn validate_job_id(job_id: &str) -> Result<String> {
    let trimmed = job_id.trim();
    if trimmed.len() > 128 {
        bail!("Job ID is too long");
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("Job ID contains invalid characters");
    }
    Ok(trimmed.to_string())
}

pub fn parse_launch_input(input: &str, job_id_override: &str) -> Result<ParsedInput> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        if !job_id_override.trim().is_empty() {
            bail!("Enter a Place ID or game URL when specifying a Job ID");
        }
        return Ok(ParsedInput::Ready(LaunchTarget::HomeApp));
    }

    let job_override = if job_id_override.trim().is_empty() {
        None
    } else {
        Some(validate_job_id(job_id_override)?)
    };

    if let Ok(place_id) = trimmed.parse::<u64>() {
        if let Some(job_id) = job_override {
            return Ok(ParsedInput::Ready(LaunchTarget::Job { place_id, job_id }));
        }
        return Ok(ParsedInput::Ready(LaunchTarget::Place { place_id }));
    }

    let url = Url::parse(trimmed).context("Invalid Place ID or URL format")?;
    if url.scheme() != "https" {
        bail!("Launch URL must use https://");
    }
    let host = url
        .host_str()
        .ok_or_else(|| anyhow!("Launch URL is missing host"))?;
    if !is_allowed_roblox_host(host) {
        bail!("Only roblox.com URLs are allowed");
    }

    let path = url.path();

    // Modern share links: https://www.roblox.com/share?code=...&type=Server
    if path.starts_with("/share") {
        let mut code = None;
        let mut link_type = "Server".to_string();
        for (k, v) in url.query_pairs() {
            if k == "code" && !v.is_empty() {
                code = Some(v.to_string());
            } else if k == "type" && !v.is_empty() {
                if v.len() > 32 || !v.chars().all(|c| c.is_ascii_alphanumeric()) {
                    bail!("Invalid share link type");
                }
                link_type = v.to_string();
            }
        }
        let code = code.ok_or_else(|| anyhow!("Share link is missing 'code' query parameter"))?;
        if code.len() > 128 || !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            bail!("Invalid share link code");
        }
        return Ok(ParsedInput::NeedsShareResolve { code, link_type });
    }

    // Standard game or VIP link: https://www.roblox.com/games/1818/Game-Name?privateServerLinkCode=...
    let mut place_id: Option<u64> = None;
    let segments: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
    for (idx, seg) in segments.iter().enumerate() {
        if *seg == "games" {
            if let Some(next) = segments.get(idx + 1) {
                if let Ok(pid) = next.parse::<u64>() {
                    place_id = Some(pid);
                    break;
                }
            }
        }
    }
    if place_id.is_none() {
        for (k, v) in url.query_pairs() {
            if k == "placeId" || k == "PlaceId" {
                if let Ok(pid) = v.parse::<u64>() {
                    place_id = Some(pid);
                    break;
                }
            }
        }
    }

    let place_id = place_id.ok_or_else(|| anyhow!("Could not extract Place ID from URL"))?;

    let mut link_code = None;
    let mut access_code = None;
    let mut url_job_id = None;
    for (k, v) in url.query_pairs() {
        if (k == "privateServerLinkCode" || k == "linkCode") && !v.is_empty() {
            link_code = Some(v.to_string());
        } else if k == "accessCode" && !v.is_empty() {
            access_code = Some(v.to_string());
        } else if (k == "gameId" || k == "jobId") && !v.is_empty() {
            url_job_id = Some(validate_job_id(&v)?);
        }
    }

    if link_code.is_some() || access_code.is_some() {
        return Ok(ParsedInput::Ready(LaunchTarget::PrivateServer {
            place_id,
            access_code,
            link_code,
        }));
    }

    if let Some(job_id) = job_override {
        return Ok(ParsedInput::Ready(LaunchTarget::Job { place_id, job_id }));
    }
    if let Some(job_id) = url_job_id {
        return Ok(ParsedInput::Ready(LaunchTarget::Job { place_id, job_id }));
    }

    Ok(ParsedInput::Ready(LaunchTarget::Place { place_id }))
}

pub fn extract_place_id_from_input(input: &str) -> Result<u64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("Enter a Place ID or Roblox game URL (e.g. https://www.roblox.com/games/15588442388/...)");
    }
    match parse_launch_input(trimmed, "")? {
        ParsedInput::Ready(target) => target.place_id().ok_or_else(|| {
            anyhow!("Enter a numeric Place ID or a roblox.com/games/<placeId> URL")
        }),
        ParsedInput::NeedsShareResolve { .. } => {
            bail!("Enter a numeric Place ID or a roblox.com/games/<placeId> URL")
        }
    }
}

pub fn build_roblox_player_url(target: &LaunchTarget, ticket: &str) -> Result<String> {
    if ticket.is_empty()
        || ticket
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '+')
    {
        bail!("Authentication ticket contains invalid characters");
    }

    let mut rng = rand::thread_rng();
    let btid: u64 = rng.gen_range(100_000_000_000..999_999_999_999);
    let launch_time_ms = Utc::now().timestamp_millis();

    if matches!(target, LaunchTarget::HomeApp) {
        return Ok(format!(
            "roblox-player:1+launchmode:app+gameinfo:{ticket}+launchtime:{launch_time_ms}+browsertrackerid:{btid}+robloxLocale:en_us+gameLocale:en_us+channel:"
        ));
    }

    let place_launcher_url = match target {
        LaunchTarget::HomeApp => unreachable!(),
        LaunchTarget::Place { place_id } => format!(
            "https://assetgame.roblox.com/game/PlaceLauncher.ashx?request=RequestGame&browserTrackerId={btid}&placeId={place_id}&isPlayTogetherGame=false"
        ),
        LaunchTarget::Job { place_id, job_id } => {
            let encoded_job = urlencoding::encode(job_id);
            format!(
                "https://assetgame.roblox.com/game/PlaceLauncher.ashx?request=RequestGameJob&browserTrackerId={btid}&placeId={place_id}&gameId={encoded_job}&isPlayTogetherGame=false"
            )
        }
        LaunchTarget::PrivateServer {
            place_id,
            access_code,
            link_code,
        } => {
            let ac = urlencoding::encode(access_code.as_deref().unwrap_or(""));
            let lc = urlencoding::encode(link_code.as_deref().unwrap_or(""));
            format!(
                "https://assetgame.roblox.com/game/PlaceLauncher.ashx?request=RequestPrivateGame&browserTrackerId={btid}&placeId={place_id}&accessCode={ac}&linkCode={lc}"
            )
        }
        LaunchTarget::FollowUser { user_id, .. } => format!(
            "https://assetgame.roblox.com/game/PlaceLauncher.ashx?request=RequestFollowUser&browserTrackerId={btid}&userId={user_id}"
        ),
    };

    let encoded_launcher = urlencoding::encode(&place_launcher_url);
    Ok(format!(
        "roblox-player:1+launchmode:play+gameinfo:{ticket}+launchtime:{launch_time_ms}+placelauncherurl:{encoded_launcher}+browsertrackerid:{btid}+robloxLocale:en_us+gameLocale:en_us+channel:"
    ))
}

#[cfg(any(target_os = "windows", test))]
pub fn resolve_windows_roblox_exe_from_path(configured: &Path) -> Result<PathBuf> {
    if configured.is_file() {
        let is_roblox_exe = configured
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("RobloxPlayerBeta.exe"));
        if is_roblox_exe {
            return Ok(configured.to_path_buf());
        }
        bail!(
            "Selected file '{}' is not RobloxPlayerBeta.exe",
            configured.display()
        );
    }

    if !configured.is_dir() {
        bail!(
            "Roblox path not found at {}. Set the Roblox Versions folder or RobloxPlayerBeta.exe in Settings.",
            configured.display()
        );
    }

    let direct = configured.join("RobloxPlayerBeta.exe");
    if direct.is_file() {
        return Ok(direct);
    }

    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    let entries = fs::read_dir(configured).with_context(|| {
        format!(
            "Failed to read Roblox Versions directory {}",
            configured.display()
        )
    })?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let candidate = path.join("RobloxPlayerBeta.exe");
        if !candidate.is_file() {
            continue;
        }
        let modified = fs::metadata(&candidate)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        let replace = newest
            .as_ref()
            .is_none_or(|(best_time, _)| modified > *best_time);
        if replace {
            newest = Some((modified, candidate));
        }
    }

    newest.map(|(_, p)| p).ok_or_else(|| {
        anyhow!(
            "Could not find RobloxPlayerBeta.exe under {}",
            configured.display()
        )
    })
}

#[cfg(any(target_os = "windows", test))]
pub fn find_windows_roblox_launcher_from_exe(exe_path: &Path) -> Option<PathBuf> {
    let exe_dir = exe_path.parent()?;
    let same_dir = exe_dir.join("RobloxPlayerLauncher.exe");
    if same_dir.is_file() {
        return Some(same_dir);
    }
    let parent_dir = exe_dir.parent()?;
    let up_one = parent_dir.join("RobloxPlayerLauncher.exe");
    if up_one.is_file() {
        return Some(up_one);
    }
    None
}

#[cfg(target_os = "macos")]
pub fn ensure_multi_instance_ready() -> bool {
    true
}

#[cfg(target_os = "macos")]
pub fn verify_source_roblox_bundle(app_path: &Path) -> Result<()> {
    let plist_path = app_path.join("Contents").join("Info.plist");
    let value = Value::from_file(&plist_path)
        .with_context(|| format!("Failed to read Info.plist at {}", plist_path.display()))?;
    let dict = value
        .as_dictionary()
        .ok_or_else(|| anyhow!("Info.plist root is not a dictionary"))?;

    let bundle_id = dict
        .get("CFBundleIdentifier")
        .and_then(|v| v.as_string())
        .unwrap_or("");
    if bundle_id != "com.roblox.RobloxPlayer" {
        bail!(
            "Source app CFBundleIdentifier is '{bundle_id}', expected 'com.roblox.RobloxPlayer'"
        );
    }

    let player_bin = app_path.join("Contents").join("MacOS").join("RobloxPlayer");
    let meta = fs::symlink_metadata(&player_bin)
        .with_context(|| format!("Missing RobloxPlayer executable at {}", player_bin.display()))?;
    if !meta.is_file() {
        bail!("RobloxPlayer inside source bundle is not a regular file");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn read_bundle_version(app_path: &Path) -> Result<String> {
    let plist_path = app_path.join("Contents").join("Info.plist");
    let value = Value::from_file(&plist_path)
        .with_context(|| format!("Failed to read Info.plist at {}", plist_path.display()))?;
    let dict = value
        .as_dictionary()
        .ok_or_else(|| anyhow!("Info.plist root is not a dictionary"))?;

    let bundle_ver = dict
        .get("CFBundleVersion")
        .and_then(|v| v.as_string())
        .unwrap_or("0");
    let short_ver = dict
        .get("CFBundleShortVersionString")
        .and_then(|v| v.as_string())
        .unwrap_or("");
    Ok(format!("{bundle_ver} ({short_ver})"))
}

#[cfg(target_os = "macos")]
fn clone_bundle_needs_rebuild(
    source_version: &str,
    dest_app: &Path,
    expected_account_id: &str,
) -> bool {
    if !dest_app.exists() {
        return true;
    }

    // Force one-time migration of legacy clones that wrote marker files inside Contents/
    let contents_dir = dest_app.join("Contents");
    if contents_dir.join(VERSION_MARKER_FILE).exists()
        || contents_dir.join(ACCOUNT_ID_MARKER_FILE).exists()
    {
        return true;
    }

    let Some(meta) = read_clone_meta(dest_app) else {
        return true;
    };
    if !meta.preserve_signature
        || meta.source_version.trim() != source_version
        || meta.account_id.trim() != expected_account_id
    {
        return true;
    }

    // Ensure Info.plist still carries Roblox's original bundle ID (signature intact)
    let plist_path = contents_dir.join("Info.plist");
    let Ok(Value::Dictionary(dict)) = Value::from_file(&plist_path) else {
        return true;
    };
    dict.get("CFBundleIdentifier")
        .and_then(|v| v.as_string())
        != Some("com.roblox.RobloxPlayer")
}

#[cfg(target_os = "macos")]
pub fn ensure_account_bundle(
    source_roblox_app: &Path,
    instances_dir: &Path,
    account_id: &str,
    display_username: &str,
) -> Result<PathBuf> {
    if account_id.trim().is_empty() {
        bail!("Account ID cannot be empty");
    }
    if !source_roblox_app.exists() {
        bail!(
            "Source Roblox.app not found at {}. Please set the correct path in Settings.",
            source_roblox_app.display()
        );
    }
    verify_source_roblox_bundle(source_roblox_app)?;
    fs::create_dir_all(instances_dir)?;

    let sanitized_aid = sanitize_id(account_id);
    let source_version = read_bundle_version(source_roblox_app)?;
    let dest_app = clone_path(instances_dir, account_id, display_username);
    if dest_app.parent() != Some(instances_dir) {
        bail!("Invalid clone destination path");
    }

    // Remove legacy ID-named clones or previous username clones for this same account
    for existing in list_cloned_bundles(instances_dir) {
        if existing.account_id == sanitized_aid && existing.bundle_path != dest_app {
            let _ = kill_account_instance(instances_dir, account_id);
            let _ = fs::remove_dir_all(&existing.bundle_path);
            remove_clone_sidecar(&existing.bundle_path);
        }
    }

    if !clone_bundle_needs_rebuild(&source_version, &dest_app, &sanitized_aid) {
        return Ok(dest_app);
    }

    if dest_app.exists() {
        let _ = kill_account_instance(instances_dir, account_id);
        fs::remove_dir_all(&dest_app).with_context(|| {
            format!(
                "Failed to remove outdated clone at {}",
                dest_app.display()
            )
        })?;
    }
    remove_clone_sidecar(&dest_app);

    // Use APFS copy-on-write (-c) for near-zero disk usage and preserve Roblox's genuine
    // Apple Developer ID signature completely (no Info.plist edits, no ad-hoc re-signing).
    let cow_status = Command::new("/bin/cp")
        .arg("-c")
        .arg("-R")
        .arg(source_roblox_app)
        .arg(&dest_app)
        .status();

    let copied_ok = match cow_status {
        Ok(s) if s.success() => true,
        _ => {
            if dest_app.exists() {
                let _ = fs::remove_dir_all(&dest_app);
            }
            let fallback = Command::new("/bin/cp")
                .arg("-R")
                .arg(source_roblox_app)
                .arg(&dest_app)
                .status()
                .context("Failed to execute /bin/cp -R for Roblox.app clone")?;
            fallback.success()
        }
    };

    if !copied_ok {
        bail!("Failed to copy Roblox.app to {}", dest_app.display());
    }

    write_clone_meta(
        &dest_app,
        &CloneSidecarMeta {
            account_id: sanitized_aid,
            source_version,
            preserve_signature: true,
        },
    )?;

    Ok(dest_app)
}

#[cfg(target_os = "macos")]
pub fn launch_base_roblox_app(source_roblox_app: &Path) -> Result<()> {
    if !source_roblox_app.exists() {
        bail!(
            "Source Roblox.app not found at {}. Please set the correct path in Settings.",
            source_roblox_app.display()
        );
    }
    verify_source_roblox_bundle(source_roblox_app)?;

    let out = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(source_roblox_app)
        .output()
        .context("Failed to invoke /usr/bin/open")?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!(
            "Failed to open {} via open -a: {stderr}",
            source_roblox_app.display()
        );
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn verify_roblox_installer_bundle(source_roblox_app: &Path) -> Result<PathBuf> {
    if !source_roblox_app.exists() {
        bail!(
            "Source Roblox.app not found at {}. Please set the correct path in Settings.",
            source_roblox_app.display()
        );
    }
    verify_source_roblox_bundle(source_roblox_app)?;

    let installer_app = source_roblox_app
        .join("Contents")
        .join("MacOS")
        .join("RobloxPlayerInstaller.app");
    if !installer_app.exists() {
        bail!(
            "RobloxPlayerInstaller.app not found inside {}",
            source_roblox_app.display()
        );
    }

    let plist_path = installer_app.join("Contents").join("Info.plist");
    let value = Value::from_file(&plist_path)
        .with_context(|| format!("Failed to read Info.plist at {}", plist_path.display()))?;
    let dict = value
        .as_dictionary()
        .ok_or_else(|| anyhow!("Installer Info.plist root is not a dictionary"))?;

    let bundle_id = dict
        .get("CFBundleIdentifier")
        .and_then(|v| v.as_string())
        .unwrap_or("");
    if bundle_id != "com.roblox.RobloxPlayerInstaller" {
        bail!(
            "Installer CFBundleIdentifier is '{bundle_id}', expected 'com.roblox.RobloxPlayerInstaller'"
        );
    }

    let installer_bin = installer_app
        .join("Contents")
        .join("MacOS")
        .join("RobloxPlayerInstaller");
    let meta = fs::symlink_metadata(&installer_bin).with_context(|| {
        format!(
            "Missing RobloxPlayerInstaller executable at {}",
            installer_bin.display()
        )
    })?;
    if !meta.is_file() {
        bail!("RobloxPlayerInstaller inside bundle is not a regular file");
    }

    Ok(installer_app)
}

#[cfg(target_os = "macos")]
pub fn run_roblox_updater(source_roblox_app: &Path) -> Result<()> {
    let installer_app = verify_roblox_installer_bundle(source_roblox_app)?;

    let out = Command::new("/usr/bin/open")
        .arg("-W")
        .arg("-a")
        .arg(&installer_app)
        .output()
        .context("Failed to invoke /usr/bin/open for RobloxPlayerInstaller.app")?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!(
            "Roblox updater failed ({}): {stderr}",
            installer_app.display()
        );
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn profile_dir_for_account(instances_dir: &Path, account_id: &str) -> PathBuf {
    let base = instances_dir.parent().unwrap_or(instances_dir);
    base.join("profiles").join(sanitize_id(account_id))
}

#[cfg(target_os = "macos")]
fn ensure_account_profile_dir(instances_dir: &Path, account_id: &str) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let base = instances_dir.parent().unwrap_or(instances_dir);
    let profiles_root = base.join("profiles");
    let profile_dir = profiles_root.join(sanitize_id(account_id));
    let library = profile_dir.join("Library");
    for sub in [
        "Keychains",
        "HTTPStorages",
        "Caches",
        "Preferences",
        "Logs",
        "Application Support",
        "Roblox",
    ] {
        fs::create_dir_all(library.join(sub)).with_context(|| {
            format!(
                "Failed to create isolated Roblox profile directory {}",
                library.join(sub).display()
            )
        })?;
    }
    let _ = fs::set_permissions(&profiles_root, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&profile_dir, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(library.join("Keychains"), fs::Permissions::from_mode(0o700));
    Ok(profile_dir)
}

#[cfg(target_os = "macos")]
fn ensure_profile_keychain(profile_dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let keychains_dir = profile_dir.join("Library").join("Keychains");
    fs::create_dir_all(&keychains_dir)?;
    let _ = fs::set_permissions(&keychains_dir, fs::Permissions::from_mode(0o700));
    let kc_path = keychains_dir.join("login.keychain-db");

    let run_security = |args: &[&str], kc: &Path| -> Result<()> {
        let out = Command::new("/usr/bin/security")
            .args(args)
            .arg(kc)
            .env("HOME", profile_dir)
            .env("CFFIXED_USER_HOME", profile_dir)
            .output()
            .context("Failed to run /usr/bin/security")?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            bail!(
                "security {:?} failed for {}: {stderr}",
                args,
                kc.display()
            );
        }
        Ok(())
    };

    if !kc_path.exists() {
        run_security(&["create-keychain", "-p", ""], &kc_path)?;
        run_security(&["set-keychain-settings"], &kc_path)?;
        run_security(&["default-keychain", "-d", "user", "-s"], &kc_path)?;
        run_security(&["list-keychains", "-d", "user", "-s"], &kc_path)?;
    }

    let _ = run_security(&["unlock-keychain", "-p", ""], &kc_path);
    if kc_path.exists() {
        let _ = fs::set_permissions(&kc_path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn remove_account_profile_dir(instances_dir: &Path, account_id: &str) {
    let profile_dir = profile_dir_for_account(instances_dir, account_id);
    if profile_dir.exists() {
        let _ = fs::remove_dir_all(profile_dir);
    }
}

#[cfg(target_os = "macos")]
pub fn launch_account_instance(account_id: &str, clone_app: &Path, launch_url: &str) -> Result<()> {
    launch_cloned_instance(account_id, clone_app, launch_url)
}

#[cfg(target_os = "macos")]
pub fn launch_cloned_instance(account_id: &str, clone_app: &Path, launch_url: &str) -> Result<()> {
    if !launch_url.starts_with("roblox-player:")
        || launch_url.chars().any(|c| c == '\0' || c == '\r' || c == '\n')
    {
        bail!("Refusing to launch invalid roblox-player URL");
    }

    let player_bin = clone_app.join("Contents").join("MacOS").join("RobloxPlayer");
    if !player_bin.is_file() {
        bail!("RobloxPlayer executable not found at {}", player_bin.display());
    }

    let instances_dir = clone_app
        .parent()
        .ok_or_else(|| anyhow!("Could not resolve instances directory for clone"))?;
    let profile_dir = ensure_account_profile_dir(instances_dir, account_id)?;
    if let Err(e) = ensure_profile_keychain(&profile_dir) {
        tracing::warn!("Could not prepare isolated keychain for {account_id}: {e}");
    }

    // Spawn the cloned RobloxPlayer binary directly with -protocolString and an isolated
    // per-account HOME / CFFIXED_USER_HOME so CFNetwork writes each account's
    // HTTPStorages/com.roblox.RobloxPlayer.binarycookies separately while keeping Roblox's
    // unmodified Developer ID signature (avoiding Keychain prompts and cross-account logouts).
    let mut child = Command::new(&player_bin)
        .arg("-protocolString")
        .arg(launch_url)
        .env("HOME", &profile_dir)
        .env("CFFIXED_USER_HOME", &profile_dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .with_context(|| format!("Failed to spawn {}", player_bin.display()))?;

    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(target_os = "macos")]
fn is_instance_executable(exe: &Path, instances_dir: &Path, canonical_instances: &Path) -> bool {
    let matches_dir = exe.starts_with(instances_dir) || exe.starts_with(canonical_instances);
    matches_dir && exe.to_string_lossy().ends_with("/Contents/MacOS/RobloxPlayer")
}

#[cfg(target_os = "macos")]
pub fn scan_running_instances(instances_dir: &Path) -> HashMap<String, RunningInstance> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
    );

    let mut result = HashMap::new();
    let canonical_instances =
        fs::canonicalize(instances_dir).unwrap_or_else(|_| instances_dir.to_path_buf());

    for (pid, process) in sys.processes() {
        let Some(exe) = process.exe() else {
            continue;
        };
        if !is_instance_executable(exe, instances_dir, &canonical_instances) {
            continue;
        }
        for ancestor in exe.ancestors() {
            if let Some(name) = ancestor.file_name().and_then(|n| n.to_str()) {
                if name.ends_with(".app") && (name.starts_with("Roblox (") || name.starts_with("Roblox_")) {
                    if let Some(acct_id) = bundle_account_id(ancestor) {
                        result.insert(
                            acct_id,
                            RunningInstance {
                                pid: pid.as_u32(),
                                clone_path: ancestor.to_path_buf(),
                            },
                        );
                        break;
                    }
                }
            }
        }
    }

    result
}

#[cfg(target_os = "macos")]
pub fn kill_account_instance(instances_dir: &Path, account_id: &str) -> Result<bool> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
    );

    let sanitized = sanitize_id(account_id);
    let canonical_instances =
        fs::canonicalize(instances_dir).unwrap_or_else(|_| instances_dir.to_path_buf());
    let mut pids = Vec::new();

    for (pid, process) in sys.processes() {
        let Some(exe) = process.exe() else {
            continue;
        };
        if !is_instance_executable(exe, instances_dir, &canonical_instances) {
            continue;
        }
        for ancestor in exe.ancestors() {
            if let Some(name) = ancestor.file_name().and_then(|n| n.to_str()) {
                if name.ends_with(".app")
                    && (name.starts_with("Roblox (") || name.starts_with("Roblox_"))
                {
                    if let Some(acct_id) = bundle_account_id(ancestor) {
                        if acct_id == sanitized || acct_id == account_id {
                            pids.push(pid.as_u32());
                        }
                        break;
                    }
                }
            }
        }
    }

    let mut killed = false;
    for pid_num in pids {
        kill_pid_in_instances(pid_num, instances_dir)?;
        killed = true;
    }
    Ok(killed)
}

#[cfg(target_os = "macos")]
pub fn kill_pid_in_instances(pid_num: u32, instances_dir: &Path) -> Result<()> {
    let mut sys = System::new();
    let pid = Pid::from_u32(pid_num);
    let canonical_instances =
        fs::canonicalize(instances_dir).unwrap_or_else(|_| instances_dir.to_path_buf());

    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always),
    );
    if let Some(proc_ref) = sys.process(pid) {
        let valid_target = proc_ref
            .exe()
            .map(|e| is_instance_executable(e, instances_dir, &canonical_instances))
            .unwrap_or(false);
        if !valid_target {
            return Ok(());
        }
        let _ = proc_ref.kill_with(Signal::Term);
        std::thread::sleep(std::time::Duration::from_millis(350));
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always),
        );
        if let Some(still_alive) = sys.process(pid) {
            let still_valid = still_alive
                .exe()
                .map(|e| is_instance_executable(e, instances_dir, &canonical_instances))
                .unwrap_or(false);
            if still_valid {
                let _ = still_alive.kill();
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn kill_all_instances(instances_dir: &Path) -> usize {
    let running = scan_running_instances(instances_dir);
    let count = running.len();
    for inst in running.values() {
        let _ = kill_pid_in_instances(inst.pid, instances_dir);
    }
    count
}

#[cfg(target_os = "macos")]
pub fn list_cloned_bundles(instances_dir: &Path) -> Vec<ClonedBundleInfo> {
    let mut items = Vec::new();
    let Ok(entries) = fs::read_dir(instances_dir) else {
        return items;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.ends_with(".app") && (name.starts_with("Roblox (") || name.starts_with("Roblox_")) {
            if let Some(acct_id) = bundle_account_id(&path) {
                let source_version = read_clone_meta(&path)
                    .map(|m| m.source_version)
                    .or_else(|| {
                        fs::read_to_string(path.join("Contents").join(VERSION_MARKER_FILE))
                            .ok()
                            .map(|s| s.trim().to_string())
                    });
                items.push(ClonedBundleInfo {
                    account_id: acct_id,
                    bundle_name: name.to_string(),
                    bundle_path: path,
                    source_version,
                });
            }
        }
    }
    items.sort_by(|a, b| a.bundle_name.cmp(&b.bundle_name));
    items
}

#[cfg(target_os = "macos")]
pub fn delete_clone(instances_dir: &Path, account_id: &str) -> Result<bool> {
    let sanitized = sanitize_id(account_id);
    let _ = kill_account_instance(instances_dir, account_id);
    let mut removed_any = false;
    for bundle in list_cloned_bundles(instances_dir) {
        if bundle.account_id == sanitized || bundle.account_id == account_id {
            if bundle.bundle_path.exists() {
                fs::remove_dir_all(&bundle.bundle_path)?;
                removed_any = true;
            }
            remove_clone_sidecar(&bundle.bundle_path);
        }
    }
    remove_account_profile_dir(instances_dir, account_id);
    Ok(removed_any)
}

#[cfg(target_os = "macos")]
pub fn prune_orphan_clones(instances_dir: &Path, valid_account_ids: &HashSet<String>) -> usize {
    let sanitized_valid: HashSet<String> = valid_account_ids
        .iter()
        .map(|id| sanitize_id(id))
        .collect();
    let mut removed = 0;
    for bundle in list_cloned_bundles(instances_dir) {
        if !sanitized_valid.contains(&bundle.account_id) {
            let _ = kill_account_instance(instances_dir, &bundle.account_id);
            if fs::remove_dir_all(&bundle.bundle_path).is_ok() {
                removed += 1;
            }
            remove_clone_sidecar(&bundle.bundle_path);
            remove_account_profile_dir(instances_dir, &bundle.account_id);
        }
    }
    let profiles_root = instances_dir
        .parent()
        .unwrap_or(instances_dir)
        .join("profiles");
    if let Ok(entries) = fs::read_dir(profiles_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if !sanitized_valid.contains(name) {
                    let _ = fs::remove_dir_all(&path);
                }
            }
        }
    }
    removed
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    struct WindowsMutexHold {
        _event_handle: usize,
        _mutex_handle: usize,
    }

    static MULTI_INSTANCE_MUTEX: OnceLock<WindowsMutexHold> = OnceLock::new();
    static TRACKED_WINDOWS_PIDS: OnceLock<Mutex<HashMap<String, RunningInstance>>> =
        OnceLock::new();

    fn tracked_map() -> &'static Mutex<HashMap<String, RunningInstance>> {
        TRACKED_WINDOWS_PIDS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn create_named_mutex(name: &str) -> usize {
        let wide: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 1, wide.as_ptr()) };
        handle as usize
    }

    pub fn ensure_multi_instance_ready() -> bool {
        let hold = MULTI_INSTANCE_MUTEX.get_or_init(|| WindowsMutexHold {
            _event_handle: create_named_mutex("ROBLOX_singletonEvent"),
            _mutex_handle: create_named_mutex("ROBLOX_singletonMutex"),
        });
        hold._event_handle != 0 || hold._mutex_handle != 0
    }

    pub fn is_roblox_player_exe(exe: &Path) -> bool {
        exe.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("RobloxPlayerBeta.exe"))
    }

    pub fn resolve_windows_roblox_exe(configured: &Path) -> Result<PathBuf> {
        if let Ok(found) = resolve_windows_roblox_exe_from_path(configured) {
            return Ok(found);
        }
        if let Some(local_data) = dirs::data_local_dir() {
            let candidate = local_data.join("Roblox").join("Versions");
            if let Ok(found) = resolve_windows_roblox_exe_from_path(&candidate) {
                return Ok(found);
            }
        }
        let prog_files = PathBuf::from(r"C:\Program Files (x86)\Roblox\Versions");
        if let Ok(found) = resolve_windows_roblox_exe_from_path(&prog_files) {
            return Ok(found);
        }
        resolve_windows_roblox_exe_from_path(configured)
    }

    pub fn record_tracked_pid(account_id: &str, pid: u32, exe_path: &Path) {
        if let Ok(mut map) = tracked_map().lock() {
            map.insert(
                sanitize_id(account_id),
                RunningInstance {
                    pid,
                    clone_path: exe_path.to_path_buf(),
                },
            );
        }
    }

    pub fn snapshot_tracked() -> HashMap<String, RunningInstance> {
        tracked_map()
            .lock()
            .map(|m| m.clone())
            .unwrap_or_default()
    }

    pub fn retain_alive(alive_keys: &HashSet<String>) {
        if let Ok(mut map) = tracked_map().lock() {
            map.retain(|k, _| alive_keys.contains(k));
        }
    }

    pub fn remove_pid(pid_num: u32) {
        if let Ok(mut map) = tracked_map().lock() {
            map.retain(|_, inst| inst.pid != pid_num);
        }
    }
}

#[cfg(target_os = "windows")]
pub fn ensure_multi_instance_ready() -> bool {
    windows_impl::ensure_multi_instance_ready()
}

#[cfg(target_os = "windows")]
pub fn verify_source_roblox_bundle(app_path: &Path) -> Result<()> {
    windows_impl::resolve_windows_roblox_exe(app_path)?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn read_bundle_version(app_path: &Path) -> Result<String> {
    let exe = windows_impl::resolve_windows_roblox_exe(app_path)?;
    let ver = exe
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");
    Ok(ver.to_string())
}

#[cfg(target_os = "windows")]
pub fn ensure_account_bundle(
    source_roblox_app: &Path,
    _instances_dir: &Path,
    _account_id: &str,
    _display_username: &str,
) -> Result<PathBuf> {
    ensure_multi_instance_ready();
    windows_impl::resolve_windows_roblox_exe(source_roblox_app)
}

#[cfg(target_os = "windows")]
pub fn launch_account_instance(account_id: &str, exe_path: &Path, launch_url: &str) -> Result<()> {
    if !launch_url.starts_with("roblox-player:")
        || launch_url.chars().any(|c| c == '\0' || c == '\r' || c == '\n')
    {
        bail!("Refusing to launch invalid roblox-player URL");
    }
    ensure_multi_instance_ready();
    let child = Command::new(exe_path)
        .arg(launch_url)
        .spawn()
        .with_context(|| format!("Failed to launch {}", exe_path.display()))?;
    windows_impl::record_tracked_pid(account_id, child.id(), exe_path);
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn launch_base_roblox_app(source_roblox_app: &Path) -> Result<()> {
    let exe = windows_impl::resolve_windows_roblox_exe(source_roblox_app)?;
    ensure_multi_instance_ready();
    Command::new(&exe)
        .arg("--app")
        .spawn()
        .with_context(|| format!("Failed to open {}", exe.display()))?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn run_roblox_updater(source_roblox_app: &Path) -> Result<()> {
    let launcher = if let Ok(exe) = windows_impl::resolve_windows_roblox_exe(source_roblox_app) {
        find_windows_roblox_launcher_from_exe(&exe)
    } else {
        None
    }
    .or_else(|| {
        let direct = source_roblox_app.join("RobloxPlayerLauncher.exe");
        direct.is_file().then_some(direct)
    })
    .ok_or_else(|| {
        anyhow!(
            "RobloxPlayerLauncher.exe not found near {}. Reinstall Roblox from roblox.com to update.",
            source_roblox_app.display()
        )
    })?;

    let status = Command::new(&launcher)
        .status()
        .with_context(|| format!("Failed to run {}", launcher.display()))?;
    if !status.success() {
        bail!("Roblox updater exited with status {status}");
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn scan_running_instances(_instances_dir: &Path) -> HashMap<String, RunningInstance> {
    let tracked = windows_impl::snapshot_tracked();
    if tracked.is_empty() {
        return HashMap::new();
    }

    let pids: Vec<Pid> = tracked.values().map(|inst| Pid::from_u32(inst.pid)).collect();
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always),
    );

    let mut live = HashMap::new();
    let mut alive_keys = HashSet::new();
    for (acct_id, inst) in tracked {
        if let Some(proc_ref) = sys.process(Pid::from_u32(inst.pid)) {
            let valid_exe = proc_ref
                .exe()
                .map(windows_impl::is_roblox_player_exe)
                .unwrap_or(false);
            if valid_exe {
                alive_keys.insert(acct_id.clone());
                live.insert(acct_id, inst);
            }
        }
    }
    windows_impl::retain_alive(&alive_keys);
    live
}

#[cfg(target_os = "windows")]
pub fn kill_account_instance(instances_dir: &Path, account_id: &str) -> Result<bool> {
    let running = scan_running_instances(instances_dir);
    let sanitized = sanitize_id(account_id);
    let Some(inst) = running.get(&sanitized).or_else(|| running.get(account_id)) else {
        return Ok(false);
    };
    kill_pid_in_instances(inst.pid, instances_dir)?;
    Ok(true)
}

#[cfg(target_os = "windows")]
pub fn kill_pid_in_instances(pid_num: u32, _instances_dir: &Path) -> Result<()> {
    let mut sys = System::new();
    let pid = Pid::from_u32(pid_num);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always),
    );
    if let Some(proc_ref) = sys.process(pid) {
        let valid_target = proc_ref
            .exe()
            .map(windows_impl::is_roblox_player_exe)
            .unwrap_or(false);
        if !valid_target {
            windows_impl::remove_pid(pid_num);
            return Ok(());
        }
        let _ = proc_ref.kill_with(Signal::Term);
        std::thread::sleep(std::time::Duration::from_millis(350));
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always),
        );
        if let Some(still_alive) = sys.process(pid) {
            let still_valid = still_alive
                .exe()
                .map(windows_impl::is_roblox_player_exe)
                .unwrap_or(false);
            if still_valid {
                let _ = still_alive.kill();
            }
        }
    }
    windows_impl::remove_pid(pid_num);
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn kill_all_instances(instances_dir: &Path) -> usize {
    let running = scan_running_instances(instances_dir);
    let count = running.len();
    for inst in running.values() {
        let _ = kill_pid_in_instances(inst.pid, instances_dir);
    }
    count
}

#[cfg(target_os = "windows")]
pub fn list_cloned_bundles(_instances_dir: &Path) -> Vec<ClonedBundleInfo> {
    Vec::new()
}

#[cfg(target_os = "windows")]
pub fn delete_clone(instances_dir: &Path, account_id: &str) -> Result<bool> {
    let _ = kill_account_instance(instances_dir, account_id);
    Ok(false)
}

#[cfg(target_os = "windows")]
pub fn prune_orphan_clones(_instances_dir: &Path, _valid_account_ids: &HashSet<String>) -> usize {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_raw_place_id_and_job_override() {
        let parsed = parse_launch_input("1818", "").unwrap();
        assert_eq!(parsed, ParsedInput::Ready(LaunchTarget::Place { place_id: 1818 }));

        let parsed_job = parse_launch_input("1818", "job-uuid-123").unwrap();
        assert_eq!(
            parsed_job,
            ParsedInput::Ready(LaunchTarget::Job {
                place_id: 1818,
                job_id: "job-uuid-123".into()
            })
        );
    }

    #[test]
    fn parse_standard_and_vip_and_share_urls() {
        let std_url =
            parse_launch_input("https://www.roblox.com/games/920587237/Adopt-Me", "").unwrap();
        assert_eq!(
            std_url,
            ParsedInput::Ready(LaunchTarget::Place { place_id: 920587237 })
        );

        let vip_url = parse_launch_input(
            "https://www.roblox.com/games/1818/Crossroads?privateServerLinkCode=99887766",
            "",
        )
        .unwrap();
        assert_eq!(
            vip_url,
            ParsedInput::Ready(LaunchTarget::PrivateServer {
                place_id: 1818,
                access_code: None,
                link_code: Some("99887766".into())
            })
        );

        let share_url = parse_launch_input(
            "https://www.roblox.com/share?code=abcdef123456&type=Server",
            "",
        )
        .unwrap();
        assert_eq!(
            share_url,
            ParsedInput::NeedsShareResolve {
                code: "abcdef123456".into(),
                link_type: "Server".into()
            }
        );
    }

    #[test]
    fn parse_launch_input_rejects_untrusted_hosts_and_schemes() {
        assert!(parse_launch_input("http://www.roblox.com/games/1818", "").is_err());
        assert!(parse_launch_input("https://evil.com/games/1818", "").is_err());
        assert!(parse_launch_input("https://notroblox.com/share?code=abc", "").is_err());
        assert!(parse_launch_input("1818", "bad+job&id").is_err());
    }

    #[test]
    fn build_player_urls_for_all_modes_and_rejects_bad_tickets() {
        let u1 = build_roblox_player_url(&LaunchTarget::Place { place_id: 1818 }, "TICKET1").unwrap();
        assert!(u1.starts_with("roblox-player:1+launchmode:play+gameinfo:TICKET1+"));
        assert!(u1.contains("RequestGame"));
        assert!(u1.contains("placeId%3D1818"));

        let u2 = build_roblox_player_url(
            &LaunchTarget::Job {
                place_id: 1818,
                job_id: "abc-def".into(),
            },
            "TICKET2",
        )
        .unwrap();
        assert!(u2.contains("RequestGameJob"));
        assert!(u2.contains("gameId%3Dabc-def"));

        let u3 = build_roblox_player_url(
            &LaunchTarget::PrivateServer {
                place_id: 1818,
                access_code: Some("ac1".into()),
                link_code: Some("lc2".into()),
            },
            "TICKET3",
        )
        .unwrap();
        assert!(u3.contains("RequestPrivateGame"));
        assert!(u3.contains("accessCode%3Dac1"));
        assert!(u3.contains("linkCode%3Dlc2"));

        let u4 = build_roblox_player_url(
            &LaunchTarget::FollowUser {
                user_id: 42,
                username: Some("Player".into()),
            },
            "TICKET4",
        )
        .unwrap();
        assert!(u4.contains("RequestFollowUser"));
        assert!(u4.contains("userId%3D42"));

        assert!(build_roblox_player_url(&LaunchTarget::Place { place_id: 1 }, "BAD+TICKET").is_err());
        assert!(build_roblox_player_url(&LaunchTarget::Place { place_id: 1 }, "BAD\nTICKET").is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn verify_source_bundle_rejects_non_roblox_app() {
        let tmp = std::env::temp_dir().join(format!("ram_mac_verify_bundle_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let contents_dir = tmp.join("Fake.app").join("Contents");
        fs::create_dir_all(contents_dir.join("MacOS")).unwrap();
        fs::write(contents_dir.join("MacOS").join("RobloxPlayer"), b"fake").unwrap();

        let mut root = plist::Dictionary::new();
        root.insert("CFBundleIdentifier".into(), Value::String("com.evil.FakeApp".into()));
        Value::Dictionary(root)
            .to_file_xml(contents_dir.join("Info.plist"))
            .unwrap();

        assert!(verify_source_roblox_bundle(&tmp.join("Fake.app")).is_err());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn clone_path_uses_username_and_bundle_account_id_reads_marker_and_legacy() {
        let dir = Path::new("/tmp/instances");
        assert_eq!(
            clone_path(dir, "987654321", "SampleUser"),
            dir.join("Roblox (SampleUser).app")
        );
        assert_eq!(
            clone_path(dir, "987654321", ""),
            dir.join("Roblox (987654321).app")
        );

        let tmp = std::env::temp_dir().join(format!("ram_mac_marker_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let new_bundle = tmp.join("Roblox (SampleUser).app");
        fs::create_dir_all(new_bundle.join("Contents")).unwrap();
        fs::write(new_bundle.join("Contents").join(ACCOUNT_ID_MARKER_FILE), "987654321").unwrap();
        assert_eq!(bundle_account_id(&new_bundle).as_deref(), Some("987654321"));

        let legacy_bundle = tmp.join("Roblox_987654321.app");
        fs::create_dir_all(legacy_bundle.join("Contents")).unwrap();
        assert_eq!(bundle_account_id(&legacy_bundle).as_deref(), Some("987654321"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sidecar_meta_preserves_bundle_id_and_detects_legacy_or_stale_clones() {
        let tmp = std::env::temp_dir().join(format!("ram_mac_sidecar_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let clone_root = tmp.join("Roblox (my_alt).app");
        let contents_dir = clone_root.join("Contents");
        fs::create_dir_all(&contents_dir).unwrap();

        let mut root = plist::Dictionary::new();
        root.insert(
            "CFBundleIdentifier".into(),
            Value::String("com.roblox.RobloxPlayer".into()),
        );
        root.insert("CFBundleName".into(), Value::String("Roblox".into()));
        root.insert("CFBundleVersion".into(), Value::String("7511608".into()));
        root.insert(
            "CFBundleShortVersionString".into(),
            Value::String("0.751.0".into()),
        );
        Value::Dictionary(root)
            .to_file_xml(contents_dir.join("Info.plist"))
            .unwrap();

        // Missing sidecar -> rebuild
        assert!(clone_bundle_needs_rebuild("7511608 (0.751.0)", &clone_root, "123"));

        // Valid sidecar + intact bundle ID -> no rebuild
        write_clone_meta(
            &clone_root,
            &CloneSidecarMeta {
                account_id: "123".into(),
                source_version: "7511608 (0.751.0)".into(),
                preserve_signature: true,
            },
        )
        .unwrap();
        assert_eq!(bundle_account_id(&clone_root).as_deref(), Some("123"));
        assert!(!clone_bundle_needs_rebuild("7511608 (0.751.0)", &clone_root, "123"));

        // Stale version or mismatched account ID -> rebuild
        assert!(clone_bundle_needs_rebuild("7520000 (0.752.0)", &clone_root, "123"));
        assert!(clone_bundle_needs_rebuild("7511608 (0.751.0)", &clone_root, "999"));

        // Legacy in-bundle marker forces migration rebuild
        fs::write(contents_dir.join(ACCOUNT_ID_MARKER_FILE), "123").unwrap();
        assert!(clone_bundle_needs_rebuild("7511608 (0.751.0)", &clone_root, "123"));
        fs::remove_file(contents_dir.join(ACCOUNT_ID_MARKER_FILE)).unwrap();
        assert!(!clone_bundle_needs_rebuild("7511608 (0.751.0)", &clone_root, "123"));

        // Legacy patched CFBundleIdentifier forces migration rebuild
        let mut patched = plist::Dictionary::new();
        patched.insert(
            "CFBundleIdentifier".into(),
            Value::String("com.roblox.RobloxPlayer.ram.123".into()),
        );
        Value::Dictionary(patched)
            .to_file_xml(contents_dir.join("Info.plist"))
            .unwrap();
        assert!(clone_bundle_needs_rebuild("7511608 (0.751.0)", &clone_root, "123"));

        // Sidecar cleanup helper removes metadata file
        let meta_path = clone_meta_path(&clone_root).unwrap();
        assert!(meta_path.exists());
        remove_clone_sidecar(&clone_root);
        assert!(!meta_path.exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn isolated_profile_dir_creates_strict_dirs_and_cleans_up_on_delete() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = std::env::temp_dir().join(format!("ram_mac_profile_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let instances_dir = tmp.join("instances");
        fs::create_dir_all(&instances_dir).unwrap();

        let p1 = ensure_account_profile_dir(&instances_dir, "111").unwrap();
        let p2 = ensure_account_profile_dir(&instances_dir, "222").unwrap();
        assert_ne!(p1, p2);
        assert!(p1.join("Library").join("HTTPStorages").is_dir());
        assert!(p2.join("Library").join("HTTPStorages").is_dir());
        assert!(p1.join("Library").join("Keychains").is_dir());
        assert_eq!(
            fs::metadata(p1.join("Library").join("Keychains"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&p1).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(p1.parent().unwrap()).unwrap().permissions().mode() & 0o777,
            0o700
        );

        let _ = delete_clone(&instances_dir, "111").unwrap();
        assert!(!p1.exists());
        assert!(p2.exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn empty_launch_input_returns_home_app_or_rejects_orphan_job() {
        let parsed = parse_launch_input("", "").unwrap();
        assert_eq!(parsed, ParsedInput::Ready(LaunchTarget::HomeApp));

        let parsed_ws = parse_launch_input("   ", "  ").unwrap();
        assert_eq!(parsed_ws, ParsedInput::Ready(LaunchTarget::HomeApp));

        assert!(parse_launch_input("", "job-123").is_err());

        let home_url = build_roblox_player_url(&LaunchTarget::HomeApp, "TICKET0").unwrap();
        assert!(home_url.starts_with("roblox-player:1+launchmode:app+gameinfo:TICKET0+"));
        assert!(!home_url.contains("placelauncherurl"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn verify_roblox_installer_bundle_checks_bundle_and_identifier() {
        let tmp = std::env::temp_dir().join(format!("ram_mac_installer_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        let app_dir = tmp.join("Roblox.app");
        let app_macos = app_dir.join("Contents").join("MacOS");
        let installer_app = app_macos.join("RobloxPlayerInstaller.app");
        let installer_macos = installer_app.join("Contents").join("MacOS");
        fs::create_dir_all(&installer_macos).unwrap();
        fs::write(app_macos.join("RobloxPlayer"), b"player").unwrap();

        let mut app_plist = plist::Dictionary::new();
        app_plist.insert(
            "CFBundleIdentifier".into(),
            Value::String("com.roblox.RobloxPlayer".into()),
        );
        Value::Dictionary(app_plist)
            .to_file_xml(app_dir.join("Contents").join("Info.plist"))
            .unwrap();

        // Missing installer binary & plist -> err
        assert!(verify_roblox_installer_bundle(&app_dir).is_err());

        // Valid installer plist & binary -> ok
        fs::write(installer_macos.join("RobloxPlayerInstaller"), b"installer").unwrap();
        let mut inst_plist = plist::Dictionary::new();
        inst_plist.insert(
            "CFBundleIdentifier".into(),
            Value::String("com.roblox.RobloxPlayerInstaller".into()),
        );
        Value::Dictionary(inst_plist)
            .to_file_xml(installer_app.join("Contents").join("Info.plist"))
            .unwrap();
        assert_eq!(
            verify_roblox_installer_bundle(&app_dir).unwrap(),
            installer_app
        );

        // Wrong installer bundle ID -> err
        let mut bad_plist = plist::Dictionary::new();
        bad_plist.insert(
            "CFBundleIdentifier".into(),
            Value::String("com.evil.Installer".into()),
        );
        Value::Dictionary(bad_plist)
            .to_file_xml(installer_app.join("Contents").join("Info.plist"))
            .unwrap();
        assert!(verify_roblox_installer_bundle(&app_dir).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn extract_place_id_supports_ids_and_subplace_game_urls() {
        assert_eq!(
            extract_place_id_from_input("15588442388").unwrap(),
            15588442388
        );
        assert_eq!(
            extract_place_id_from_input("https://www.roblox.com/games/15588442388/Pro-Trading-Plaza")
                .unwrap(),
            15588442388
        );
        assert_eq!(
            extract_place_id_from_input(
                "https://www.roblox.com/games/15588442388/Pro-Trading-Plaza?foo=bar"
            )
            .unwrap(),
            15588442388
        );

        assert!(extract_place_id_from_input("").is_err());
        assert!(extract_place_id_from_input("https://evil.com/games/15588442388").is_err());
        assert!(
            extract_place_id_from_input("https://www.roblox.com/share?code=abc&type=Server")
                .is_err()
        );
    }

    #[test]
    fn resolve_windows_roblox_exe_handles_direct_version_dir_and_newest() {
        let tmp = std::env::temp_dir().join(format!("romac_win_paths_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        let versions_dir = tmp.join("Versions");
        let old_dir = versions_dir.join("version-1111aaaa");
        let new_dir = versions_dir.join("version-2222bbbb");
        fs::create_dir_all(&old_dir).unwrap();
        fs::create_dir_all(&new_dir).unwrap();

        let old_exe = old_dir.join("RobloxPlayerBeta.exe");
        fs::write(&old_exe, b"old").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        let new_exe = new_dir.join("RobloxPlayerBeta.exe");
        fs::write(&new_exe, b"new").unwrap();

        // Direct exe path
        assert_eq!(resolve_windows_roblox_exe_from_path(&old_exe).unwrap(), old_exe);
        // Single version directory
        assert_eq!(resolve_windows_roblox_exe_from_path(&old_dir).unwrap(), old_exe);
        // Versions parent directory picks newest version
        assert_eq!(
            resolve_windows_roblox_exe_from_path(&versions_dir).unwrap(),
            new_exe
        );

        // Wrong filename rejected
        let fake_exe = tmp.join("NotRoblox.exe");
        fs::write(&fake_exe, b"fake").unwrap();
        assert!(resolve_windows_roblox_exe_from_path(&fake_exe).is_err());

        // Launcher resolution (same dir and parent dir)
        assert_eq!(find_windows_roblox_launcher_from_exe(&new_exe), None);
        let parent_launcher = versions_dir.join("RobloxPlayerLauncher.exe");
        fs::write(&parent_launcher, b"launcher").unwrap();
        assert_eq!(
            find_windows_roblox_launcher_from_exe(&new_exe),
            Some(parent_launcher)
        );
        let same_launcher = new_dir.join("RobloxPlayerLauncher.exe");
        fs::write(&same_launcher, b"launcher2").unwrap();
        assert_eq!(
            find_windows_roblox_launcher_from_exe(&new_exe),
            Some(same_launcher)
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
