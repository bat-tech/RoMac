use crate::models::{GameInfo, PresenceInfo, PresenceType};
use anyhow::{anyhow, bail, Context, Result};
use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE, COOKIE, ORIGIN, REFERER, USER_AGENT};
use reqwest::redirect::Policy;
use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use url::Url;

const BROWSER_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15";
const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct RobloxClient {
    http: Client,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthenticatedUser {
    pub id: u64,
    pub name: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserSummary {
    pub id: u64,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedShareLink {
    pub place_id: u64,
    pub link_code: Option<String>,
    pub access_code: Option<String>,
}

pub fn validate_cookie_header(cookie: &str) -> Result<HeaderValue> {
    let trimmed = cookie.trim();
    if trimmed.is_empty() {
        bail!("Cookie is empty");
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        bail!("Cookie contains invalid control characters");
    }
    let header_str = if trimmed.starts_with(".ROBLOSECURITY=") {
        trimmed.to_string()
    } else {
        format!(".ROBLOSECURITY={trimmed}")
    };
    HeaderValue::from_str(&header_str).context("Cookie contains invalid HTTP header bytes")
}

pub fn validate_roblox_image_url(raw_url: &str) -> Result<Url> {
    let url = Url::parse(raw_url.trim()).context("Invalid image URL")?;
    if url.scheme() != "https" {
        bail!("Image URL must use https");
    }
    let host = url
        .host_str()
        .ok_or_else(|| anyhow!("Image URL missing host"))?
        .to_ascii_lowercase();
    let allowed = host == "rbxcdn.com"
        || host.ends_with(".rbxcdn.com")
        || host == "roblox.com"
        || host.ends_with(".roblox.com");
    if !allowed {
        bail!("Blocked image host: {host}");
    }
    Ok(url)
}

pub fn sanitize_error_snippet(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(180)
        .collect();
    cleaned.trim().to_string()
}

impl RobloxClient {
    pub fn new() -> Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(20))
            .https_only(true)
            .redirect(Policy::none())
            .user_agent(BROWSER_UA)
            .build()?;
        Ok(Self { http })
    }

    async fn post_with_csrf<T: Serialize + ?Sized>(
        &self,
        url: &str,
        cookie: Option<&str>,
        body: &T,
    ) -> Result<Response> {
        let cookie_hv = match cookie {
            Some(c) => Some(validate_cookie_header(c)?),
            None => None,
        };

        let send_once = |csrf: Option<&str>| {
            let mut headers = HeaderMap::new();
            headers.insert(REFERER, HeaderValue::from_static("https://www.roblox.com/"));
            headers.insert(ORIGIN, HeaderValue::from_static("https://www.roblox.com"));
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            headers.insert(USER_AGENT, HeaderValue::from_static(BROWSER_UA));
            if let Some(val) = &cookie_hv {
                headers.insert(COOKIE, val.clone());
            }
            if let Some(token) = csrf {
                if let Ok(val) = HeaderValue::from_str(token) {
                    headers.insert("x-csrf-token", val);
                }
            }
            self.http.post(url).headers(headers).json(body).send()
        };

        let resp = send_once(None).await?;
        if resp.status() == StatusCode::FORBIDDEN {
            if let Some(token) = resp
                .headers()
                .get("x-csrf-token")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
            {
                return Ok(send_once(Some(&token)).await?);
            }
        }
        Ok(resp)
    }

    pub async fn validate_cookie(&self, cookie: &str) -> Result<AuthenticatedUser> {
        let cookie_hv = validate_cookie_header(cookie)?;
        let resp = self
            .http
            .get("https://users.roblox.com/v1/users/authenticated")
            .header(COOKIE, cookie_hv)
            .send()
            .await
            .context("Failed to reach Roblox auth endpoint")?;

        if resp.status() == StatusCode::UNAUTHORIZED || resp.status() == StatusCode::FORBIDDEN {
            bail!("Cookie rejected by Roblox (HTTP {})", resp.status());
        }
        if !resp.status().is_success() {
            bail!("Unexpected HTTP {} from users/authenticated", resp.status());
        }
        Ok(resp.json::<AuthenticatedUser>().await?)
    }

    pub async fn fetch_auth_ticket(&self, cookie: &str) -> Result<String> {
        let empty = serde_json::json!({});
        let resp = self
            .post_with_csrf(
                "https://auth.roblox.com/v1/authentication-ticket",
                Some(cookie),
                &empty,
            )
            .await
            .context("Failed to request authentication ticket")?;

        if resp.status() == StatusCode::UNAUTHORIZED {
            bail!("Cookie expired or unauthorized (401)");
        }
        if !resp.status().is_success() {
            let status = resp.status();
            let text = sanitize_error_snippet(&resp.text().await.unwrap_or_default());
            bail!("Auth ticket request failed (HTTP {status}): {text}");
        }

        let ticket = resp
            .headers()
            .get("rbx-authentication-ticket")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("Missing rbx-authentication-ticket header in response"))?;

        Ok(ticket)
    }

    pub async fn fetch_presences(
        &self,
        cookie: Option<&str>,
        user_ids: &[u64],
    ) -> Result<HashMap<u64, PresenceInfo>> {
        let mut out = HashMap::new();
        if user_ids.is_empty() {
            return Ok(out);
        }

        let cookie_hv = match cookie {
            Some(c) if !c.trim().is_empty() => validate_cookie_header(c).ok(),
            _ => None,
        };

        #[derive(Deserialize)]
        struct PresenceResp {
            #[serde(rename = "userPresences")]
            user_presences: Vec<PresenceEntry>,
        }
        #[derive(Deserialize)]
        struct PresenceEntry {
            #[serde(rename = "userId")]
            user_id: u64,
            #[serde(rename = "userPresenceType")]
            user_presence_type: u64,
            #[serde(rename = "lastLocation", default)]
            last_location: String,
            #[serde(rename = "placeId")]
            place_id: Option<u64>,
            #[serde(rename = "gameId")]
            game_id: Option<String>,
            #[serde(rename = "rootPlaceId")]
            root_place_id: Option<u64>,
            #[serde(rename = "universeId")]
            universe_id: Option<u64>,
        }

        for chunk in user_ids.chunks(50) {
            let body = serde_json::json!({ "userIds": chunk });
            let mut req = self
                .http
                .post("https://presence.roblox.com/v1/presence/users")
                .header(CONTENT_TYPE, "application/json")
                .json(&body);
            if let Some(hv) = &cookie_hv {
                req = req.header(COOKIE, hv.clone());
            }
            let resp = req.send().await?;
            if !resp.status().is_success() {
                continue;
            }
            if let Ok(parsed) = resp.json::<PresenceResp>().await {
                for entry in parsed.user_presences {
                    out.insert(
                        entry.user_id,
                        PresenceInfo {
                            presence_type: PresenceType::from_api_code(entry.user_presence_type),
                            last_location: entry.last_location,
                            place_id: entry.place_id,
                            game_id: entry.game_id,
                            root_place_id: entry.root_place_id,
                            universe_id: entry.universe_id,
                        },
                    );
                }
            }
        }
        Ok(out)
    }

    pub async fn lookup_user_by_username(&self, username: &str) -> Result<UserSummary> {
        #[derive(Deserialize)]
        struct Resp {
            data: Vec<UserSummary>,
        }
        let body = serde_json::json!({
            "usernames": [username.trim()],
            "excludeBannedUsers": false
        });
        let resp = self
            .http
            .post("https://users.roblox.com/v1/usernames/users")
            .json(&body)
            .send()
            .await?;
        if !resp.status().is_success() {
            bail!("Username lookup failed (HTTP {})", resp.status());
        }
        let parsed: Resp = resp.json().await?;
        parsed
            .data
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("User '{}' not found", sanitize_error_snippet(username)))
    }

    pub async fn fetch_avatar_headshots(&self, user_ids: &[u64]) -> Result<HashMap<u64, String>> {
        #[derive(Deserialize)]
        struct ThumbResp {
            data: Vec<ThumbEntry>,
        }
        #[derive(Deserialize)]
        struct ThumbEntry {
            target_id: Option<u64>,
            #[serde(rename = "targetId")]
            target_id_camel: Option<u64>,
            #[serde(rename = "imageUrl")]
            image_url: Option<String>,
            state: Option<String>,
        }

        let mut out = HashMap::new();
        for chunk in user_ids.chunks(50) {
            let ids_param = chunk
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let url = format!(
                "https://thumbnails.roblox.com/v1/users/avatar-headshot?userIds={ids_param}&size=150x150&format=Png&isCircular=true"
            );
            let resp = self.http.get(&url).send().await?;
            if !resp.status().is_success() {
                continue;
            }
            if let Ok(parsed) = resp.json::<ThumbResp>().await {
                for item in parsed.data {
                    if let (Some(id), Some(img)) =
                        (item.target_id_camel.or(item.target_id), item.image_url)
                    {
                        if item.state.as_deref() == Some("Completed")
                            && validate_roblox_image_url(&img).is_ok()
                        {
                            out.insert(id, img);
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    pub async fn resolve_share_link(
        &self,
        cookie: &str,
        code: &str,
        link_type: &str,
    ) -> Result<ResolvedShareLink> {
        let body = serde_json::json!({
            "linkId": code,
            "linkType": link_type
        });
        let resp = self
            .post_with_csrf(
                "https://apis.roblox.com/sharelinks/v1/resolve-link",
                Some(cookie),
                &body,
            )
            .await
            .context("Failed to resolve Roblox share link")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let txt = sanitize_error_snippet(&resp.text().await.unwrap_or_default());
            bail!("Failed to resolve share link (HTTP {status}): {txt}");
        }

        let json: serde_json::Value = resp.json().await?;
        let place_id = json
            .pointer("/privateServerInviteData/placeId")
            .or_else(|| json.pointer("/experienceInviteData/placeId"))
            .and_then(|v| v.as_u64())
            .ok_or_else(|| anyhow!("Share link did not contain a valid placeId"))?;

        let link_code = json
            .pointer("/privateServerInviteData/linkCode")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let access_code = json
            .pointer("/privateServerInviteData/accessCode")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        Ok(ResolvedShareLink {
            place_id,
            link_code,
            access_code,
        })
    }

    pub async fn fetch_game_by_place_id(&self, place_id: u64) -> Result<GameInfo> {
        #[derive(Deserialize)]
        struct UniverseResp {
            #[serde(rename = "universeId")]
            universe_id: Option<u64>,
        }
        let uni_url = format!("https://apis.roblox.com/universes/v1/places/{place_id}/universe");
        let uni_resp = self.http.get(&uni_url).send().await?;
        if !uni_resp.status().is_success() {
            bail!("Failed to look up universe for place {place_id}");
        }
        let uni: UniverseResp = uni_resp.json().await?;
        let universe_id = uni
            .universe_id
            .ok_or_else(|| anyhow!("No universe found for place {place_id}"))?;

        let mut games = self.fetch_games_by_universes(&[universe_id]).await?;
        if let Some(mut g) = games.pop() {
            g.place_id = place_id;
            Ok(g)
        } else {
            bail!("Game details missing for universe {universe_id}");
        }
    }

    async fn fetch_games_by_universes(&self, universe_ids: &[u64]) -> Result<Vec<GameInfo>> {
        if universe_ids.is_empty() {
            return Ok(Vec::new());
        }
        #[derive(Deserialize)]
        struct GamesResp {
            data: Vec<GameEntry>,
        }
        #[derive(Deserialize)]
        struct GameEntry {
            id: u64,
            #[serde(rename = "rootPlaceId")]
            root_place_id: u64,
            name: String,
            creator: Option<CreatorEntry>,
            playing: Option<u64>,
            visits: Option<u64>,
        }
        #[derive(Deserialize)]
        struct CreatorEntry {
            name: String,
        }

        let ids_str = universe_ids
            .iter()
            .map(|u| u.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let url = format!("https://games.roblox.com/v1/games?universeIds={ids_str}");
        let resp = self.http.get(&url).send().await?;
        if !resp.status().is_success() {
            bail!("Failed to fetch game details (HTTP {})", resp.status());
        }
        let parsed: GamesResp = resp.json().await?;
        let icons = self
            .fetch_game_icons(universe_ids)
            .await
            .unwrap_or_default();

        Ok(parsed
            .data
            .into_iter()
            .map(|g| GameInfo {
                place_id: g.root_place_id,
                universe_id: Some(g.id),
                name: g.name,
                creator: g.creator.map(|c| c.name).unwrap_or_default(),
                playing: g.playing,
                visits: g.visits,
                icon_url: icons.get(&g.id).cloned(),
                last_played_at: None,
                pinned: false,
            })
            .collect())
    }

    pub async fn fetch_game_icons(&self, universe_ids: &[u64]) -> Result<HashMap<u64, String>> {
        #[derive(Deserialize)]
        struct IconResp {
            data: Vec<IconEntry>,
        }
        #[derive(Deserialize)]
        struct IconEntry {
            #[serde(rename = "targetId")]
            target_id: u64,
            #[serde(rename = "imageUrl")]
            image_url: Option<String>,
            state: Option<String>,
        }

        let mut out = HashMap::new();
        for chunk in universe_ids.chunks(50) {
            let ids = chunk
                .iter()
                .map(|u| u.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let url = format!(
                "https://thumbnails.roblox.com/v1/games/icons?universeIds={ids}&size=150x150&format=Png&isCircular=false"
            );
            let resp = self.http.get(&url).send().await?;
            if !resp.status().is_success() {
                continue;
            }
            if let Ok(parsed) = resp.json::<IconResp>().await {
                for item in parsed.data {
                    if item.state.as_deref() == Some("Completed") {
                        if let Some(img) = item.image_url {
                            if validate_roblox_image_url(&img).is_ok() {
                                out.insert(item.target_id, img);
                            }
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    pub async fn fetch_favorite_games(&self, user_id: u64) -> Result<Vec<GameInfo>> {
        #[derive(Deserialize)]
        struct FavResp {
            data: Vec<FavEntry>,
        }
        #[derive(Deserialize)]
        struct FavEntry {
            id: u64,
            name: String,
            creator: Option<FavCreator>,
            #[serde(rename = "rootPlace")]
            root_place: Option<FavRootPlace>,
        }
        #[derive(Deserialize)]
        struct FavCreator {
            name: String,
        }
        #[derive(Deserialize)]
        struct FavRootPlace {
            id: u64,
        }

        let url = format!(
            "https://games.roblox.com/v2/users/{user_id}/favorite/games?sortOrder=Desc&limit=50"
        );
        let resp = self.http.get(&url).send().await?;
        if !resp.status().is_success() {
            bail!("Failed to load favorite games (HTTP {})", resp.status());
        }
        let parsed: FavResp = resp.json().await?;
        let universe_ids: Vec<u64> = parsed.data.iter().map(|e| e.id).collect();
        if universe_ids.is_empty() {
            return Ok(Vec::new());
        }
        if let Ok(detailed) = self.fetch_games_by_universes(&universe_ids).await {
            if !detailed.is_empty() {
                return Ok(detailed);
            }
        }

        let icons = self
            .fetch_game_icons(&universe_ids)
            .await
            .unwrap_or_default();
        Ok(parsed
            .data
            .into_iter()
            .filter_map(|e| {
                let place_id = e.root_place.map(|r| r.id)?;
                Some(GameInfo {
                    place_id,
                    universe_id: Some(e.id),
                    name: e.name,
                    creator: e.creator.map(|c| c.name).unwrap_or_default(),
                    playing: None,
                    visits: None,
                    icon_url: icons.get(&e.id).cloned(),
                    last_played_at: None,
                    pinned: false,
                })
            })
            .collect())
    }

    pub async fn search_games(&self, query: &str) -> Result<Vec<GameInfo>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        if let Ok(place_id) = trimmed.parse::<u64>() {
            if let Ok(game) = self.fetch_game_by_place_id(place_id).await {
                return Ok(vec![game]);
            }
        }

        let session_id = format!("ram-mac-{}", chrono::Utc::now().timestamp_millis());
        let encoded_q = urlencoding::encode(trimmed);
        let url = format!(
            "https://apis.roblox.com/search-api/omni-search?searchQuery={encoded_q}&pageType=all&sessionId={session_id}"
        );
        let resp = self.http.get(&url).send().await?;
        if !resp.status().is_success() {
            bail!("Game search failed (HTTP {})", resp.status());
        }
        let json: serde_json::Value = resp.json().await?;
        let mut results = Vec::new();
        let mut universe_ids = Vec::new();

        if let Some(groups) = json.get("searchResults").and_then(|v| v.as_array()) {
            for group in groups {
                if let Some(contents) = group.get("contents").and_then(|v| v.as_array()) {
                    for item in contents {
                        let content_type = item
                            .get("contentType")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default();
                        if !content_type.is_empty() && content_type != "Game" {
                            continue;
                        }
                        let Some(place_id) = item.get("rootPlaceId").and_then(|v| v.as_u64()) else {
                            continue;
                        };
                        let universe_id = item.get("universeId").and_then(|v| v.as_u64());
                        if let Some(uid) = universe_id {
                            universe_ids.push(uid);
                        }
                        let name = item
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Unknown Experience")
                            .to_string();
                        let creator = item
                            .get("creatorName")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let playing = item.get("playerCount").and_then(|v| v.as_u64());
                        results.push(GameInfo {
                            place_id,
                            universe_id,
                            name,
                            creator,
                            playing,
                            visits: None,
                            icon_url: None,
                            last_played_at: None,
                            pinned: false,
                        });
                    }
                }
            }
        }

        if !universe_ids.is_empty() {
            if let Ok(icons) = self.fetch_game_icons(&universe_ids).await {
                for game in &mut results {
                    if let Some(uid) = game.universe_id {
                        game.icon_url = icons.get(&uid).cloned();
                    }
                }
            }
        }

        Ok(results)
    }

    pub async fn download_image_bytes(&self, raw_url: &str) -> Result<Vec<u8>> {
        let url = validate_roblox_image_url(raw_url)?;
        let mut resp = self.http.get(url).send().await?;
        if !resp.status().is_success() {
            bail!("Image download failed (HTTP {})", resp.status());
        }
        if let Some(len) = resp.content_length() {
            if len as usize > MAX_IMAGE_BYTES {
                bail!("Image exceeds maximum size limit");
            }
        }

        let mut buf = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            if buf.len() + chunk.len() > MAX_IMAGE_BYTES {
                bail!("Image exceeds maximum size limit");
            }
            buf.extend_from_slice(&chunk);
        }
        Ok(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_image_url_allows_only_https_roblox_cdn() {
        assert!(validate_roblox_image_url("https://tr.rbxcdn.com/abc/150/150/AvatarHeadshot/Png").is_ok());
        assert!(validate_roblox_image_url("https://t0.rbxcdn.com/icon.png").is_ok());
        assert!(validate_roblox_image_url("http://tr.rbxcdn.com/icon.png").is_err());
        assert!(validate_roblox_image_url("https://127.0.0.1/secret").is_err());
        assert!(validate_roblox_image_url("https://evil.com/tr.rbxcdn.com.png").is_err());
        assert!(validate_roblox_image_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn validate_cookie_header_rejects_crlf_injection() {
        assert!(validate_cookie_header("_|WARNING:-DO-NOT-SHARE-THIS|--valid").is_ok());
        assert!(validate_cookie_header("abc\r\nX-Injected: 1").is_err());
        assert!(validate_cookie_header("abc\0def").is_err());
        assert!(validate_cookie_header("   ").is_err());
    }
}
