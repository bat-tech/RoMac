use crate::models::{
    GameInfo, PresenceInfo, PresenceType, PublicServerInfo, PublicServersPage, ServerListMode,
    ServerSortOrder,
};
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
        if let Ok(place_id) = crate::instance_manager::extract_place_id_from_input(trimmed) {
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

    pub async fn fetch_online_friends_in_place(
        &self,
        user_id: u64,
        place_id: u64,
        cookie: &str,
    ) -> Result<HashMap<String, Vec<String>>> {
        let cookie_hv = validate_cookie_header(cookie)?;
        let url = format!("https://friends.roblox.com/v1/users/{user_id}/friends/online");
        let resp = self.http.get(&url).header(COOKIE, cookie_hv).send().await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let txt = sanitize_error_snippet(&resp.text().await.unwrap_or_default());
            bail!("Failed to fetch online friends (HTTP {status}): {txt}");
        }
        let json: serde_json::Value = resp.json().await.context("Invalid online friends JSON")?;
        parse_online_friends_in_place_json(place_id, json)
    }

    pub async fn fetch_servers(
        &self,
        place_id: u64,
        mode: ServerListMode,
        sort_order: ServerSortOrder,
        exclude_full: bool,
        cursor: Option<&str>,
        cookie: Option<&str>,
        user_id: Option<u64>,
    ) -> Result<PublicServersPage> {
        let mut url = match mode {
            ServerListMode::Public => format!(
                "https://games.roblox.com/v1/games/{place_id}/servers/Public?sortOrder={}&excludeFullGames={exclude_full}&limit=100",
                sort_order.api_value()
            ),
            ServerListMode::Friends => format!(
                "https://games.roblox.com/v1/games/{place_id}/servers/Friend?sortOrder={}&limit=100",
                sort_order.api_value()
            ),
            ServerListMode::Private => format!(
                "https://games.roblox.com/v1/games/{place_id}/private-servers?limit=100&sortOrder={}",
                sort_order.api_value()
            ),
        };
        if let Some(c) = cursor.map(str::trim).filter(|c| !c.is_empty()) {
            if c.chars().any(|ch| ch.is_control()) {
                bail!("Invalid server pagination cursor");
            }
            url.push_str("&cursor=");
            url.push_str(&urlencoding::encode(c));
        }

        let cookie_str = cookie.map(str::trim).filter(|c| !c.is_empty());
        if mode == ServerListMode::Friends && cookie_str.is_none() {
            bail!("Add a valid Roblox account first to view servers with friends.");
        }
        if mode == ServerListMode::Private && cookie_str.is_none() {
            bail!("Add a valid Roblox account first to view private servers.");
        }
        let cookie_hv = match cookie_str {
            Some(c) => Some(validate_cookie_header(c)?),
            None => None,
        };

        let send_req = |with_cookie: Option<&HeaderValue>| {
            let mut req = self.http.get(&url);
            if let Some(hv) = with_cookie {
                req = req.header(COOKIE, hv.clone());
            }
            req.send()
        };

        match mode {
            ServerListMode::Public => {
                let mut resp = send_req(cookie_hv.as_ref()).await?;
                if resp.status() == StatusCode::UNAUTHORIZED && cookie_hv.is_some() {
                    resp = send_req(None).await?;
                }
                let status = resp.status();
                if status == StatusCode::TOO_MANY_REQUESTS {
                    bail!(
                        "Roblox rate-limited server list requests. Wait a few seconds and try again."
                    );
                }
                if !status.is_success() {
                    let txt = sanitize_error_snippet(&resp.text().await.unwrap_or_default());
                    bail!("Failed to load servers for place {place_id} (HTTP {status}): {txt}");
                }
                let json: serde_json::Value =
                    resp.json().await.context("Invalid server list JSON")?;
                let mut page = parse_public_servers_json(place_id, json)?;

                if cursor.is_none() {
                    if let (Some(uid), Some(c)) = (user_id, cookie_str) {
                        let friend_map = self
                            .fetch_online_friends_in_place(uid, place_id, c)
                            .await
                            .unwrap_or_default();
                        merge_friend_names(&mut page.servers, &friend_map, false);
                        page.friend_map = friend_map;
                    }
                }
                Ok(page)
            }
            ServerListMode::Friends => {
                let c = cookie_str.expect("checked above");
                let resp = send_req(cookie_hv.as_ref()).await?;
                let status = resp.status();
                if status == StatusCode::UNAUTHORIZED {
                    bail!("Account cookie expired or unauthorized. Re-validate or refresh cookie.");
                }
                if status == StatusCode::TOO_MANY_REQUESTS {
                    bail!(
                        "Roblox rate-limited server list requests. Wait a few seconds and try again."
                    );
                }

                let mut page_opt: Option<PublicServersPage> = None;
                let mut primary_err: Option<anyhow::Error> = None;
                if status.is_success() {
                    let json: serde_json::Value =
                        resp.json().await.context("Invalid friend server list JSON")?;
                    page_opt = Some(parse_public_servers_json(place_id, json)?);
                } else {
                    let txt = sanitize_error_snippet(&resp.text().await.unwrap_or_default());
                    primary_err = Some(anyhow!(
                        "Failed to load friend servers for place {place_id} (HTTP {status}): {txt}"
                    ));
                }

                let friend_map = if cursor.is_none() {
                    if let Some(uid) = user_id {
                        self.fetch_online_friends_in_place(uid, place_id, c)
                            .await
                            .unwrap_or_default()
                    } else {
                        HashMap::new()
                    }
                } else {
                    HashMap::new()
                };

                let mut page = match page_opt {
                    Some(p) => p,
                    None => {
                        if cursor.is_none() && !friend_map.is_empty() {
                            PublicServersPage {
                                place_id,
                                servers: Vec::new(),
                                next_page_cursor: None,
                                friend_map: HashMap::new(),
                            }
                        } else {
                            return Err(primary_err.unwrap_or_else(|| {
                                anyhow!("Failed to load friend servers for place {place_id}")
                            }));
                        }
                    }
                };

                merge_friend_names(&mut page.servers, &friend_map, cursor.is_none());
                if exclude_full {
                    page.servers
                        .retain(|s| !(s.max_players > 0 && s.playing >= s.max_players));
                }
                page.friend_map = friend_map;
                Ok(page)
            }
            ServerListMode::Private => {
                let resp = send_req(cookie_hv.as_ref()).await?;
                let status = resp.status();
                if status == StatusCode::UNAUTHORIZED {
                    bail!("Account cookie expired or unauthorized. Re-validate or refresh cookie.");
                }
                if status == StatusCode::TOO_MANY_REQUESTS {
                    bail!(
                        "Roblox rate-limited server list requests. Wait a few seconds and try again."
                    );
                }
                if !status.is_success() {
                    let txt = sanitize_error_snippet(&resp.text().await.unwrap_or_default());
                    bail!("Failed to load private servers for place {place_id} (HTTP {status}): {txt}");
                }
                let json: serde_json::Value = resp
                    .json()
                    .await
                    .context("Invalid private server list JSON")?;
                let mut page = parse_private_servers_json(place_id, json)?;
                if exclude_full {
                    page.servers
                        .retain(|s| !(s.max_players > 0 && s.playing >= s.max_players));
                }
                Ok(page)
            }
        }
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

fn clean_friend_label(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

fn push_unique_friend(list: &mut Vec<String>, candidate: &str) {
    let clean = clean_friend_label(candidate);
    if clean.is_empty() {
        return;
    }
    if !list.iter().any(|n| n.eq_ignore_ascii_case(&clean)) {
        list.push(clean);
    }
}

fn is_valid_job_id(job_id: &str) -> bool {
    !job_id.is_empty()
        && job_id.len() <= 128
        && job_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[derive(Deserialize)]
struct ServerPlayerEntry {
    #[serde(default, alias = "username")]
    name: String,
    #[serde(default, rename = "displayName")]
    display_name: String,
}

fn extract_player_names(players: Vec<ServerPlayerEntry>) -> Vec<String> {
    let mut names = Vec::new();
    for p in players {
        let label = if !p.name.trim().is_empty() {
            &p.name
        } else {
            &p.display_name
        };
        push_unique_friend(&mut names, label);
    }
    names
}

fn parse_public_servers_json(place_id: u64, raw: serde_json::Value) -> Result<PublicServersPage> {
    #[derive(Deserialize)]
    struct ServersResp {
        #[serde(default, rename = "nextPageCursor")]
        next_page_cursor: Option<String>,
        #[serde(default)]
        data: Vec<ServerEntry>,
    }
    #[derive(Deserialize)]
    struct ServerEntry {
        id: String,
        #[serde(default)]
        playing: u32,
        #[serde(default, rename = "maxPlayers")]
        max_players: u32,
        #[serde(default)]
        fps: Option<f64>,
        #[serde(default)]
        ping: Option<f64>,
        #[serde(default)]
        players: Vec<ServerPlayerEntry>,
    }

    let parsed: ServersResp = serde_json::from_value(raw).context("Unexpected server list JSON")?;
    let servers = parsed
        .data
        .into_iter()
        .filter(|s| is_valid_job_id(&s.id))
        .map(|s| PublicServerInfo {
            id: s.id,
            playing: s.playing,
            max_players: s.max_players,
            fps: s.fps.filter(|v| v.is_finite() && *v >= 0.0),
            ping: s
                .ping
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| v.round() as u32),
            friends: extract_player_names(s.players),
            name: None,
            owner: None,
            access_code: None,
        })
        .collect();

    Ok(PublicServersPage {
        place_id,
        servers,
        next_page_cursor: parsed.next_page_cursor.filter(|c| !c.trim().is_empty()),
        friend_map: HashMap::new(),
    })
}

fn parse_private_servers_json(place_id: u64, raw: serde_json::Value) -> Result<PublicServersPage> {
    #[derive(Deserialize)]
    struct PrivateServersResp {
        #[serde(default, rename = "nextPageCursor")]
        next_page_cursor: Option<String>,
        #[serde(default)]
        data: Vec<PrivateServerEntry>,
    }
    #[derive(Deserialize)]
    struct PrivateServerEntry {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default, rename = "accessCode")]
        access_code: Option<String>,
        #[serde(default)]
        playing: u32,
        #[serde(default, rename = "maxPlayers")]
        max_players: u32,
        #[serde(default)]
        fps: Option<f64>,
        #[serde(default)]
        ping: Option<f64>,
        #[serde(default)]
        owner: Option<ServerPlayerEntry>,
        #[serde(default)]
        players: Vec<ServerPlayerEntry>,
    }

    let parsed: PrivateServersResp =
        serde_json::from_value(raw).context("Unexpected private server list JSON")?;

    let mut servers = Vec::new();
    for entry in parsed.data {
        let valid_id = entry
            .id
            .as_deref()
            .map(str::trim)
            .filter(|id| is_valid_job_id(id))
            .map(|id| id.to_string());
        let valid_access_code = entry
            .access_code
            .as_deref()
            .map(str::trim)
            .filter(|ac| is_valid_job_id(ac))
            .map(|ac| ac.to_string());

        if valid_id.is_none() && valid_access_code.is_none() {
            continue;
        }

        let name = entry
            .name
            .as_deref()
            .map(clean_friend_label)
            .filter(|n| !n.is_empty());
        let owner = entry
            .owner
            .map(|o| {
                if !o.name.trim().is_empty() {
                    clean_friend_label(&o.name)
                } else {
                    clean_friend_label(&o.display_name)
                }
            })
            .filter(|o| !o.is_empty());

        servers.push(PublicServerInfo {
            id: valid_id.unwrap_or_default(),
            playing: entry.playing,
            max_players: entry.max_players,
            fps: entry.fps.filter(|v| v.is_finite() && *v >= 0.0),
            ping: entry
                .ping
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| v.round() as u32),
            friends: extract_player_names(entry.players),
            name,
            owner,
            access_code: valid_access_code,
        });
    }

    Ok(PublicServersPage {
        place_id,
        servers,
        next_page_cursor: parsed.next_page_cursor.filter(|c| !c.trim().is_empty()),
        friend_map: HashMap::new(),
    })
}

fn parse_online_friends_in_place_json(
    place_id: u64,
    raw: serde_json::Value,
) -> Result<HashMap<String, Vec<String>>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let Some(entries) = raw.get("data").and_then(|v| v.as_array()) else {
        return Ok(map);
    };

    for entry in entries {
        let name = entry
            .get("username")
            .or_else(|| entry.get("name"))
            .or_else(|| entry.get("displayName"))
            .and_then(|v| v.as_str())
            .map(clean_friend_label)
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }

        let Some(presence) = entry.get("userPresence") else {
            continue;
        };

        if let Some(pt) = presence
            .get("userPresenceType")
            .or_else(|| presence.get("UserPresenceType"))
        {
            let in_game = pt.as_u64() == Some(2) || pt.as_str() == Some("InGame");
            if !in_game {
                continue;
            }
        }

        let entry_place = presence
            .get("placeId")
            .or_else(|| presence.get("PlaceId"))
            .and_then(|v| v.as_u64());
        if entry_place != Some(place_id) {
            continue;
        }

        let Some(job_id) = presence
            .get("gameId")
            .or_else(|| presence.get("GameId"))
            .and_then(|v| v.as_str())
            .map(str::trim)
        else {
            continue;
        };
        if !is_valid_job_id(job_id) {
            continue;
        }

        let bucket = map.entry(job_id.to_string()).or_default();
        push_unique_friend(bucket, &name);
    }

    Ok(map)
}

pub fn merge_friend_names(
    servers: &mut Vec<PublicServerInfo>,
    friend_map: &HashMap<String, Vec<String>>,
    include_missing_servers: bool,
) {
    for srv in servers.iter_mut() {
        if let Some(names) = friend_map.get(&srv.id) {
            for name in names {
                push_unique_friend(&mut srv.friends, name);
            }
        }
    }

    if include_missing_servers {
        let mut extras: Vec<(&String, &Vec<String>)> = friend_map
            .iter()
            .filter(|(job_id, _)| !servers.iter().any(|s| s.id == **job_id))
            .collect();
        extras.sort_by(|a, b| a.0.cmp(b.0));
        for (job_id, names) in extras {
            servers.push(PublicServerInfo {
                id: job_id.clone(),
                playing: 0,
                max_players: 0,
                fps: None,
                ping: None,
                friends: names.clone(),
                name: None,
                owner: None,
                access_code: None,
            });
        }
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

    #[test]
    fn parse_public_servers_json_handles_metrics_cursor_and_invalid_ids() {
        let payload = serde_json::json!({
            "previousPageCursor": null,
            "nextPageCursor": "cursor-next-123",
            "data": [
                {
                    "id": "12345678-1234-5678-abcd-123456789abc",
                    "maxPlayers": 20,
                    "playing": 12,
                    "fps": 59.87,
                    "ping": 44.6
                },
                {
                    "id": "server_valid_2",
                    "maxPlayers": 10,
                    "playing": 3
                },
                {
                    "id": "bad+job&id",
                    "maxPlayers": 10,
                    "playing": 1
                },
                {
                    "id": "",
                    "maxPlayers": 10,
                    "playing": 1
                }
            ]
        });

        let page = parse_public_servers_json(15588442388, payload).unwrap();
        assert_eq!(page.place_id, 15588442388);
        assert_eq!(page.next_page_cursor.as_deref(), Some("cursor-next-123"));
        assert_eq!(page.servers.len(), 2);
        assert_eq!(page.servers[0].id, "12345678-1234-5678-abcd-123456789abc");
        assert_eq!(page.servers[0].playing, 12);
        assert_eq!(page.servers[0].max_players, 20);
        assert_eq!(page.servers[0].ping, Some(45));
        assert!((page.servers[0].fps.unwrap() - 59.87).abs() < 0.001);
        assert_eq!(page.servers[1].id, "server_valid_2");
        assert_eq!(page.servers[1].ping, None);
        assert_eq!(page.servers[1].fps, None);
    }

    #[test]
    fn parse_online_friends_and_merge_servers() {
        let payload = serde_json::json!({
            "data": [
                {
                    "id": 101,
                    "username": "FriendAlpha",
                    "displayName": "Alpha",
                    "userPresence": {
                        "userPresenceType": 2,
                        "placeId": 15588442388u64,
                        "gameId": "job-shared-1"
                    }
                },
                {
                    "id": 102,
                    "name": "FriendBeta",
                    "userPresence": {
                        "userPresenceType": "InGame",
                        "placeId": 15588442388u64,
                        "gameId": "job-shared-1"
                    }
                },
                {
                    "id": 103,
                    "username": "OtherGameFriend",
                    "userPresence": {
                        "userPresenceType": 2,
                        "placeId": 999999,
                        "gameId": "job-other-place"
                    }
                },
                {
                    "id": 104,
                    "username": "FriendGamma",
                    "userPresence": {
                        "userPresenceType": 2,
                        "placeId": 15588442388u64,
                        "gameId": "job-only-in-presence"
                    }
                }
            ]
        });

        let map = parse_online_friends_in_place_json(15588442388, payload).unwrap();
        assert_eq!(map.len(), 2);
        assert_eq!(
            map.get("job-shared-1").unwrap(),
            &vec!["FriendAlpha".to_string(), "FriendBeta".to_string()]
        );
        assert_eq!(
            map.get("job-only-in-presence").unwrap(),
            &vec!["FriendGamma".to_string()]
        );

        let mut servers = vec![PublicServerInfo {
            id: "job-shared-1".into(),
            playing: 10,
            max_players: 20,
            fps: Some(60.0),
            ping: Some(40),
            friends: vec!["friendalpha".into()],
            name: None,
            owner: None,
            access_code: None,
        }];

        // Public mode: merges without adding missing entries
        merge_friend_names(&mut servers, &map, false);
        assert_eq!(servers.len(), 1);
        assert_eq!(
            servers[0].friends,
            vec!["friendalpha".to_string(), "FriendBeta".to_string()]
        );

        // Friends mode: includes missing friend server from presence
        merge_friend_names(&mut servers, &map, true);
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[1].id, "job-only-in-presence");
        assert_eq!(servers[1].friends, vec!["FriendGamma".to_string()]);
    }

    #[test]
    fn parse_private_servers_json_handles_idle_and_active_vip_servers() {
        let payload = serde_json::json!({
            "nextPageCursor": "vip-next-1",
            "data": [
                {
                    "id": null,
                    "name": "My Idle VIP",
                    "accessCode": "ac-idle-111",
                    "playing": 0,
                    "maxPlayers": 12,
                    "owner": {
                        "id": 42,
                        "name": "OwnerOne",
                        "displayName": "Owner"
                    },
                    "players": []
                },
                {
                    "id": "job-vip-active",
                    "name": "Active Squad",
                    "accessCode": "ac-active-222",
                    "playing": 2,
                    "maxPlayers": 10,
                    "fps": 60.0,
                    "ping": 38.2,
                    "owner": {
                        "id": 99,
                        "name": "OwnerTwo"
                    },
                    "players": [
                        { "name": "FriendAlpha", "displayName": "Alpha" },
                        { "name": "FriendBeta", "displayName": "Beta" }
                    ]
                },
                {
                    "id": null,
                    "name": "Invalid Entry",
                    "accessCode": "bad+code&1",
                    "playing": 0,
                    "maxPlayers": 10
                }
            ]
        });

        let page = parse_private_servers_json(15588442388, payload).unwrap();
        assert_eq!(page.next_page_cursor.as_deref(), Some("vip-next-1"));
        assert_eq!(page.servers.len(), 2);

        assert_eq!(page.servers[0].id, "");
        assert_eq!(page.servers[0].name.as_deref(), Some("My Idle VIP"));
        assert_eq!(page.servers[0].owner.as_deref(), Some("OwnerOne"));
        assert_eq!(page.servers[0].access_code.as_deref(), Some("ac-idle-111"));
        assert_eq!(page.servers[0].unique_key(), "ac-idle-111");

        assert_eq!(page.servers[1].id, "job-vip-active");
        assert_eq!(page.servers[1].playing, 2);
        assert_eq!(page.servers[1].ping, Some(38));
        assert_eq!(
            page.servers[1].friends,
            vec!["FriendAlpha".to_string(), "FriendBeta".to_string()]
        );
    }
}
