use anyhow::{anyhow, bail, Context, Result};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, USER_AGENT};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use std::time::Duration;
use url::Url;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/bat-tech/RoMac/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseUpdateInfo {
    pub tag_name: String,
    pub version: String,
    pub title: String,
    pub notes: String,
    pub html_url: String,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: Option<String>,
    html_url: String,
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core = stripped.split(['-', '+']).next()?.trim();
    if core.is_empty() {
        return None;
    }
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let major = parts[0].parse::<u64>().ok()?;
    let minor = parts[1].parse::<u64>().ok()?;
    let patch = if parts.len() == 3 {
        parts[2].parse::<u64>().ok()?
    } else {
        0
    };
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub fn validate_release_url(raw: &str) -> Result<String> {
    if raw.chars().any(|c| c.is_control()) {
        bail!("Release URL contains invalid characters");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Release URL is empty");
    }
    let url = Url::parse(trimmed).context("Invalid GitHub release URL")?;
    if url.scheme() != "https" {
        bail!("Release URL must use https://");
    }
    if url.host_str() != Some("github.com") {
        bail!("Release URL host must be github.com");
    }
    if !url.path().starts_with("/bat-tech/RoMac/releases/") {
        bail!("Release URL must point to bat-tech/RoMac/releases/");
    }
    Ok(trimmed.to_string())
}

pub fn open_release_url(raw: &str) -> Result<()> {
    let validated = validate_release_url(raw)?;
    std::process::Command::new("/usr/bin/open")
        .arg(validated)
        .spawn()
        .context("Failed to open GitHub release page")?;
    Ok(())
}

fn sanitize_notes(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| c == '\n' || !c.is_control())
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= 1400 {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(1397).collect();
        out.push_str("...");
        out
    }
}

fn evaluate_release_payload(
    current_version: &str,
    release: GitHubRelease,
) -> Result<Option<ReleaseUpdateInfo>> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    if !is_newer_version(current_version, &release.tag_name) {
        return Ok(None);
    }

    let html_url = validate_release_url(&release.html_url)?;
    let version_tuple = parse_semver(&release.tag_name)
        .ok_or_else(|| anyhow!("Invalid release tag version"))?;
    let version = format!("{}.{}.{}", version_tuple.0, version_tuple.1, version_tuple.2);
    let title = release
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("RoMac {}", release.tag_name));
    let notes = release
        .body
        .as_deref()
        .map(sanitize_notes)
        .unwrap_or_default();

    Ok(Some(ReleaseUpdateInfo {
        tag_name: release.tag_name,
        version,
        title,
        notes,
        html_url,
    }))
}

pub async fn check_latest_release() -> Result<Option<ReleaseUpdateInfo>> {
    let ua = format!("RoMac/{CURRENT_VERSION}");
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/vnd.github+json"),
    );
    headers.insert(
        USER_AGENT,
        HeaderValue::from_str(&ua).context("Invalid User-Agent header")?,
    );

    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .https_only(true)
        .redirect(Policy::none())
        .default_headers(headers)
        .build()?;

    let resp = client.get(GITHUB_RELEASES_API).send().await?;
    let status = resp.status();
    if status == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        bail!("GitHub API returned HTTP {status}");
    }

    let release: GitHubRelease = resp.json().await.context("Invalid GitHub release JSON")?;
    evaluate_release_payload(CURRENT_VERSION, release)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_release(tag: &str, url: &str, draft: bool, prerelease: bool) -> GitHubRelease {
        GitHubRelease {
            tag_name: tag.into(),
            name: Some(format!("RoMac {tag}")),
            html_url: url.into(),
            body: Some("Bug fixes\r\nand improvements".into()),
            draft,
            prerelease,
        }
    }

    #[test]
    fn parse_semver_and_compare_versions() {
        assert_eq!(parse_semver("0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver("v0.2.5"), Some((0, 2, 5)));
        assert_eq!(parse_semver("V1.2"), Some((1, 2, 0)));
        assert_eq!(parse_semver("v1.2.3-beta.1+build"), Some((1, 2, 3)));
        assert_eq!(parse_semver("bad"), None);
        assert_eq!(parse_semver("1"), None);
        assert_eq!(parse_semver("1.2.3.4"), None);

        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.2.0", "v0.10.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.1.0", "not-a-version"));
    }

    #[test]
    fn validate_release_url_accepts_only_romac_github_releases() {
        assert!(
            validate_release_url("https://github.com/bat-tech/RoMac/releases/tag/v0.2.0").is_ok()
        );
        assert!(
            validate_release_url("http://github.com/bat-tech/RoMac/releases/tag/v0.2.0").is_err()
        );
        assert!(
            validate_release_url("https://evil.com/bat-tech/RoMac/releases/tag/v0.2.0").is_err()
        );
        assert!(
            validate_release_url("https://github.com/other/repo/releases/tag/v0.2.0").is_err()
        );
        assert!(
            validate_release_url("https://github.com/bat-tech/RoMac/releases/tag/v0.2.0\n")
                .is_err()
        );
    }

    #[test]
    fn evaluate_release_payload_filters_drafts_prereleases_and_older() {
        let url = "https://github.com/bat-tech/RoMac/releases/tag/v0.2.0";

        let draft = evaluate_release_payload("0.1.0", sample_release("v0.2.0", url, true, false))
            .unwrap();
        assert!(draft.is_none());

        let pre = evaluate_release_payload("0.1.0", sample_release("v0.2.0", url, false, true))
            .unwrap();
        assert!(pre.is_none());

        let same = evaluate_release_payload("0.2.0", sample_release("v0.2.0", url, false, false))
            .unwrap();
        assert!(same.is_none());

        let newer =
            evaluate_release_payload("0.1.0", sample_release("v0.2.0", url, false, false))
                .unwrap()
                .expect("expected update");
        assert_eq!(newer.tag_name, "v0.2.0");
        assert_eq!(newer.version, "0.2.0");
        assert_eq!(newer.html_url, url);
        assert_eq!(newer.notes, "Bug fixes\nand improvements");
    }
}
