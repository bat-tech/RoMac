use crate::models::LaunchTarget;
use anyhow::{anyhow, bail, Context, Result};
use chrono::Utc;
use plist::Value;
use rand::Rng;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System};
use url::Url;

const VERSION_MARKER_FILE: &str = ".ram_source_version";
const ACCOUNT_ID_MARKER_FILE: &str = ".ram_account_id";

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

fn sanitize_bundle_username(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(32)
        .collect()
}

fn sanitize_display_label(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect::<String>()
        .trim()
        .to_string()
}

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

pub fn bundle_account_id(bundle_path: &Path) -> Option<String> {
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

pub fn patch_clone_info_plist(
    clone_app: &Path,
    account_id: &str,
    display_username: &str,
) -> Result<()> {
    let plist_path = clone_app.join("Contents").join("Info.plist");
    let mut value = Value::from_file(&plist_path)
        .with_context(|| format!("Failed to read clone Info.plist at {}", plist_path.display()))?;

    let dict = value
        .as_dictionary_mut()
        .ok_or_else(|| anyhow!("Clone Info.plist root is not a dictionary"))?;

    let sanitized = sanitize_id(account_id);
    let clean_user = sanitize_display_label(display_username);
    let bundle_id = format!("com.roblox.RobloxPlayer.ram.{sanitized}");
    let app_label = if clean_user.is_empty() {
        format!("Roblox ({sanitized})")
    } else {
        format!("Roblox ({clean_user})")
    };

    dict.insert("CFBundleIdentifier".into(), Value::String(bundle_id));
    dict.insert("CFBundleName".into(), Value::String(app_label.clone()));
    dict.insert("CFBundleDisplayName".into(), Value::String(app_label));
    dict.insert(
        "LSMultipleInstancesProhibited".into(),
        Value::Boolean(false),
    );

    value
        .to_file_xml(&plist_path)
        .with_context(|| format!("Failed to write patched Info.plist to {}", plist_path.display()))?;
    Ok(())
}

fn clone_bundle_needs_rebuild(
    source_version: &str,
    dest_app: &Path,
    expected_display_name: &str,
    expected_account_id: &str,
) -> bool {
    if !dest_app.exists() {
        return true;
    }
    let marker_path = dest_app.join("Contents").join(VERSION_MARKER_FILE);
    let Ok(marker) = fs::read_to_string(&marker_path) else {
        return true;
    };
    if marker.trim() != source_version {
        return true;
    }

    let id_marker_path = dest_app.join("Contents").join(ACCOUNT_ID_MARKER_FILE);
    let Ok(id_marker) = fs::read_to_string(&id_marker_path) else {
        return true;
    };
    if id_marker.trim() != expected_account_id {
        return true;
    }

    let plist_path = dest_app.join("Contents").join("Info.plist");
    let Ok(Value::Dictionary(dict)) = Value::from_file(&plist_path) else {
        return true;
    };
    let current_name = dict
        .get("CFBundleDisplayName")
        .and_then(|v| v.as_string())
        .unwrap_or("");
    current_name != expected_display_name
}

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
        }
    }

    let clean_user = sanitize_display_label(display_username);
    let expected_label = if clean_user.is_empty() {
        format!("Roblox ({sanitized_aid})")
    } else {
        format!("Roblox ({clean_user})")
    };

    if !clone_bundle_needs_rebuild(&source_version, &dest_app, &expected_label, &sanitized_aid) {
        return Ok(dest_app);
    }

    if dest_app.exists() {
        fs::remove_dir_all(&dest_app).with_context(|| {
            format!(
                "Failed to remove outdated clone at {}",
                dest_app.display()
            )
        })?;
    }

    // Use APFS copy-on-write (-c) for near-zero disk usage; fall back to standard cp -R if unsupported.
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

    patch_clone_info_plist(&dest_app, account_id, display_username)?;

    let xattr_status = Command::new("/usr/bin/xattr")
        .arg("-cr")
        .arg(&dest_app)
        .status()
        .context("Failed to execute /usr/bin/xattr -cr")?;
    if !xattr_status.success() {
        tracing::warn!("xattr -cr returned non-zero status on {}", dest_app.display());
    }

    let codesign_out = Command::new("/usr/bin/codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(&dest_app)
        .output()
        .context("Failed to execute /usr/bin/codesign")?;
    if !codesign_out.status.success() {
        let stderr = String::from_utf8_lossy(&codesign_out.stderr);
        bail!("Ad-hoc codesign failed on cloned Roblox.app: {stderr}");
    }

    let marker_path = dest_app.join("Contents").join(VERSION_MARKER_FILE);
    fs::write(&marker_path, source_version.as_bytes())?;
    let id_marker_path = dest_app.join("Contents").join(ACCOUNT_ID_MARKER_FILE);
    fs::write(&id_marker_path, sanitized_aid.as_bytes())?;

    Ok(dest_app)
}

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

pub fn launch_cloned_instance(clone_app: &Path, launch_url: &str) -> Result<()> {
    if !launch_url.starts_with("roblox-player:")
        || launch_url.chars().any(|c| c == '\0' || c == '\r' || c == '\n')
    {
        bail!("Refusing to launch invalid roblox-player URL");
    }

    let out = Command::new("/usr/bin/open")
        .arg("-n")
        .arg("-a")
        .arg(clone_app)
        .arg(launch_url)
        .output()
        .context("Failed to invoke /usr/bin/open")?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!(
            "Failed to launch {} via open -n -a: {stderr}",
            clone_app.display()
        );
    }
    Ok(())
}

fn is_instance_executable(exe: &Path, instances_dir: &Path, canonical_instances: &Path) -> bool {
    let matches_dir = exe.starts_with(instances_dir) || exe.starts_with(canonical_instances);
    matches_dir && exe.to_string_lossy().ends_with("/Contents/MacOS/RobloxPlayer")
}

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

pub fn kill_account_instance(instances_dir: &Path, account_id: &str) -> Result<bool> {
    let running = scan_running_instances(instances_dir);
    let sanitized = sanitize_id(account_id);
    let Some(inst) = running.get(&sanitized).or_else(|| running.get(account_id)) else {
        return Ok(false);
    };
    kill_pid_in_instances(inst.pid, instances_dir)?;
    Ok(true)
}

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

pub fn kill_all_instances(instances_dir: &Path) -> usize {
    let running = scan_running_instances(instances_dir);
    let count = running.len();
    for inst in running.values() {
        let _ = kill_pid_in_instances(inst.pid, instances_dir);
    }
    count
}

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
                let marker = fs::read_to_string(path.join("Contents").join(VERSION_MARKER_FILE))
                    .ok()
                    .map(|s| s.trim().to_string());
                items.push(ClonedBundleInfo {
                    account_id: acct_id,
                    bundle_name: name.to_string(),
                    bundle_path: path,
                    source_version: marker,
                });
            }
        }
    }
    items.sort_by(|a, b| a.bundle_name.cmp(&b.bundle_name));
    items
}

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
        }
    }
    Ok(removed_any)
}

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
        }
    }
    removed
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

    #[test]
    fn patch_mock_bundle_info_plist_and_detect_stale_version() {
        let tmp = std::env::temp_dir().join(format!("ram_mac_plist_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let contents_dir = tmp.join("Roblox (my_alt).app").join("Contents");
        fs::create_dir_all(&contents_dir).unwrap();

        let mut root = plist::Dictionary::new();
        root.insert("CFBundleIdentifier".into(), Value::String("com.roblox.RobloxPlayer".into()));
        root.insert("CFBundleName".into(), Value::String("Roblox".into()));
        root.insert("CFBundleVersion".into(), Value::String("7491426".into()));
        root.insert("CFBundleShortVersionString".into(), Value::String("0.749.0".into()));
        root.insert("LSMultipleInstancesProhibited".into(), Value::Boolean(true));
        let url_types = Value::Array(vec![Value::Dictionary({
            let mut d = plist::Dictionary::new();
            d.insert("CFBundleURLName".into(), Value::String("Roblox Player URL".into()));
            d
        })]);
        root.insert("CFBundleURLTypes".into(), url_types);
        Value::Dictionary(root)
            .to_file_xml(contents_dir.join("Info.plist"))
            .unwrap();

        let clone_root = tmp.join("Roblox (my_alt).app");
        patch_clone_info_plist(&clone_root, "123", "my_alt").unwrap();

        let patched = Value::from_file(contents_dir.join("Info.plist")).unwrap();
        let dict = patched.as_dictionary().unwrap();
        assert_eq!(
            dict.get("CFBundleIdentifier").and_then(|v| v.as_string()),
            Some("com.roblox.RobloxPlayer.ram.123")
        );
        assert_eq!(
            dict.get("CFBundleDisplayName").and_then(|v| v.as_string()),
            Some("Roblox (my_alt)")
        );
        assert_eq!(
            dict.get("LSMultipleInstancesProhibited").and_then(|v| v.as_boolean()),
            Some(false)
        );
        assert!(dict.get("CFBundleURLTypes").is_some());

        fs::write(contents_dir.join(VERSION_MARKER_FILE), "7491426 (0.749.0)").unwrap();
        fs::write(contents_dir.join(ACCOUNT_ID_MARKER_FILE), "123").unwrap();
        assert!(!clone_bundle_needs_rebuild("7491426 (0.749.0)", &clone_root, "Roblox (my_alt)", "123"));
        assert!(clone_bundle_needs_rebuild("7500000 (0.750.0)", &clone_root, "Roblox (my_alt)", "123"));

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
}
