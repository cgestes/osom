//! Osom's access to the gateway, over the tailnet, on one async transport
//! (`reqwest` and the shared `/ws/chat` loop) on native and wasm32:
//! - the space: on the Mac a copy kept on disk ([`spaces::Replica`]) and
//!   synced with `/api/spaces` in the background; in a browser a live
//!   client of `/api/spaces`. Both are [`Space`];
//! - the ZeroClaw agent: sessions over REST, turns over `/ws/chat`.
pub use margin_core::agent::{AgentChat, Ask, Canned, ChatEvent, ChatFuture};
use osom_topics::{CronJob, CronRun, LogPage, Message, Session};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

mod api;
pub mod discovery;
pub mod reach;
mod chat_outbox;
pub use chat_outbox::{ChatOutbox, Waiting};
#[cfg(not(target_arch = "wasm32"))]
mod space;
#[cfg(target_arch = "wasm32")]
mod space_web;
#[cfg(not(target_arch = "wasm32"))]
pub mod spaces;
#[cfg(not(target_arch = "wasm32"))]
mod sse;
mod storage;
mod ws;

pub use api::SpaceApi;
#[cfg(not(target_arch = "wasm32"))]
pub use space::{Space, SyncHandle};
#[cfg(target_arch = "wasm32")]
pub use space_web::{Space, SyncHandle};
#[cfg(not(target_arch = "wasm32"))]
pub use storage::config_dir;
#[cfg(not(target_arch = "wasm32"))]
pub use storage::use_home;
pub use storage::{ThemePreference, UiLayout, local_tz_offset_secs, token};

/// `unix` as `YYYY-MM-DD HH:MM` in this device's time zone.
pub fn local_datetime(unix: i64) -> String {
    margin_core::dates::local_datetime(unix, local_tz_offset_secs(unix))
}
#[cfg(target_arch = "wasm32")]
pub use storage::{copy_to_clipboard, copy_to_clipboard_confirmed};
#[cfg(not(target_arch = "wasm32"))]
pub use ws::block_on;

/// Wait `d`, wherever a UI future runs: natively on the hub's runtime, with
/// or without a Tokio runtime of its own, and in a browser on its timer.
pub async fn pause(d: std::time::Duration) {
    // Made inside the runtime: a timer registers where it is created.
    #[cfg(not(target_arch = "wasm32"))]
    ws::io(async move { tokio::time::sleep(d).await }).await;
    #[cfg(target_arch = "wasm32")]
    gloo_timers::future::sleep(d).await;
}

pub type Result<T> = std::result::Result<T, String>;

/// Where Osom's gateway and its space live (see `storage` for where they
/// are kept).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Endpoints {
    /// The space's id on the gateway (`[spaces.<id>]`), e.g. `personal` or
    /// `home`. A URL left from the SilverBullet days means `home`.
    #[serde(default)]
    pub space: String,
    /// ZeroClaw gateway, e.g. `https://host.tailnet.ts.net` or `/_zeroclaw`.
    pub zeroclaw: String,
    /// Agent alias that answers topic chats.
    #[serde(default)]
    pub agent: String,
    /// Read-only agent alias that answers comments on pages.
    #[serde(default = "default_comment_agent")]
    pub comment_agent: String,
}

fn default_comment_agent() -> String {
    "scribe".into()
}

/// The space id to use: an old SilverBullet URL means `home`; empty means no
/// space is selected yet.
pub(crate) fn space_id(raw: &str) -> String {
    let raw = raw.trim();
    if raw.contains("://") {
        "home".into()
    } else {
        raw.into()
    }
}

impl Endpoints {
    /// The gateway without a trailing `/`, so paths can be appended.
    pub fn new(space: &str, zeroclaw: &str, agent: &str) -> Self {
        Self {
            space: space_id(space),
            zeroclaw: zeroclaw.trim_end_matches('/').into(),
            agent: agent.into(),
            comment_agent: default_comment_agent(),
        }
    }

    /// Keep the current space on a no-op save. A different gateway supplies
    /// its own space and agents after pairing and space discovery.
    pub fn with_gateway(&self, raw: &str) -> Result<Self> {
        let gateway = gateway_url(raw, cfg!(target_arch = "wasm32"))?;
        if self.uses_gateway(gateway) {
            Ok(self.clone())
        } else {
            Ok(Self::new("", gateway, ""))
        }
    }

    pub fn uses_gateway(&self, gateway: &str) -> bool {
        matches!((gateway_identity(&self.zeroclaw), gateway_identity(gateway)), (Ok(current), Ok(other)) if current == other)
    }

    /// Canonical scheme, authority, and base path of this gateway.
    pub fn account(&self) -> Result<String> {
        gateway_identity(&self.zeroclaw)
    }

    /// The gateway, signed in with this device's stored token when it has one.
    pub fn zeroclaw(&self) -> ZeroClaw {
        let token = self.account().ok().and_then(|account| token::load(&account));
        ZeroClaw::new(&self.zeroclaw, token)
    }

    /// Forget this device's stored pairing token for this gateway without
    /// deleting local offline space replicas.
    pub fn clear_token(&self) -> Result<()> {
        let account = self.account()?;
        token::clear(&account)
    }

    /// Record this gateway among those this device has paired with
    /// (`known_gateways`), when it holds a token for it.
    pub fn remember(&self) -> Result<()> {
        let account = self.account()?;
        match token::load(&account) {
            Some(_) => storage::known::remember(&account),
            None => Ok(()),
        }
    }

    /// The gateways this device has paired with, as full URLs, oldest first.
    /// Always empty in a browser.
    pub fn known_gateways() -> Vec<String> {
        storage::known::list()
    }

    /// Forget a gateway: its pairing token, and its place in
    /// `known_gateways`. Its offline copies stay on the device.
    pub fn forget_gateway(gateway: &str) -> Result<()> {
        let account = gateway_identity(gateway)?;
        token::clear(&account)?;
        storage::known::forget(&account)
    }

    /// Whether this device already has a stored pairing token for `gateway`.
    pub fn has_token_for(gateway: &str) -> bool {
        gateway_identity(gateway)
            .ok()
            .and_then(|account| token::load(&account))
            .is_some()
    }

    /// Return a copy of `self` bound to `space`'s isolated id, primary agent,
    /// and review agent (falling back to the current comment agent if unset).
    pub fn with_space(&self, space: &SpaceInfo) -> Self {
        let mut next = self.clone();
        next.space = space_id(&space.id);
        if !space.agent.is_empty() {
            next.agent = space.agent.clone();
        }
        next.comment_agent = space.review_agent_or(&self.comment_agent).to_string();
        next
    }

    /// Return a copy of `self` with no active space selected (preserving the
    /// gateway connection so spaces can still be discovered or created).
    pub fn without_space(&self) -> Self {
        let mut next = self.clone();
        next.space.clear();
        next.agent.clear();
        next
    }

    /// Directory holding local space replicas and offline index for this gateway.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn spaces_root(&self) -> Result<std::path::PathBuf> {
        Ok(storage::migration::spaces(&config_dir(), &self.account()?))
    }
}

fn gateway_identity(raw: &str) -> Result<String> {
    let base = gateway_url(raw, cfg!(target_arch = "wasm32"))?;
    let parsed = reqwest::Url::parse(&resolve_url(base)).map_err(|_| "Invalid gateway URL.")?;
    Ok(parsed.as_str().trim_end_matches('/').to_owned())
}

fn http_authority_and_path(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")).then_some(rest)
}

fn gateway_url(raw: &str, allow_relative: bool) -> Result<&str> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("Enter a gateway URL.".into());
    }
    let url = value.trim_end_matches('/');
    let relative = allow_relative && url.starts_with('/') && !url.starts_with("//");
    let absolute = http_authority_and_path(url)
        .is_some_and(|authority| !authority.is_empty() && !authority.starts_with('/'));
    if !(absolute || relative) {
        return Err(if allow_relative {
            "Use an HTTP or HTTPS URL, or a path on this site."
        } else {
            "Use an HTTP or HTTPS URL."
        }.into());
    }
    if value.contains(['\\', '?', '#']) || value.chars().any(char::is_whitespace) || value.chars().any(char::is_control) {
        return Err("Use a base URL without spaces, a query, or a fragment.".into());
    }
    if absolute {
        let parsed = reqwest::Url::parse(url).map_err(|_| "Enter a valid gateway URL.")?;
        if parsed.host_str().is_none_or(|host| host.trim_matches('.').is_empty()) {
            return Err("Enter a valid gateway hostname.".into());
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("Enter a gateway URL without credentials.".into());
        }
    }
    Ok(url)
}

fn default_true() -> bool {
    true
}

/// Convert a human-friendly space title into a valid lowercase space id slug
/// (1..=64 chars of `[a-z0-9-]`, starting with ASCII alphanumeric): the
/// name a topic of that title gets too.
pub fn slugify_space_id(raw: &str) -> String {
    osom_topics::slug(raw)
}

/// Extract the repository name from a git URL (e.g.
/// `git@github.com:org/climbing-notes.git` or
/// `https://github.com/org/climbing-notes/` → `climbing-notes`).
pub fn repo_name_from_git_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"));
    let tail = if let Some(rest) = without_scheme {
        // Must have a path after the host (e.g. `github.com/org/repo`).
        match rest.split_once('/') {
            Some((_, path)) => path.rsplit('/').next().unwrap_or(""),
            None => "",
        }
    } else if let Some((_, path)) = trimmed.split_once(':') {
        path.rsplit('/').next().unwrap_or("")
    } else {
        ""
    };
    tail.strip_suffix(".git").unwrap_or(tail).to_string()
}

/// The gateway's rules for a space's id and its agents, and the agents it
/// gives a new space by default: `osom-server` uses the same.
pub use osom_integrations::names;

/// Metadata for one isolated space returned by `GET /api/spaces`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceInfo {
    pub id: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default)]
    pub review_agent: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// Set by `POST /api/spaces` when it cloned the space from `git_url`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub imported: bool,
}

/// How long creating a space may take: longer than osom-server allows a
/// clone (at most 5 minutes), so an import never looks failed while the
/// server is still finishing it.
pub const CREATE_SPACE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

/// Payload for `POST /api/spaces`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateSpaceRequest {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// Payload for `PATCH /api/spaces/{id}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateSpaceRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl SpaceInfo {
    /// Its id and agents, to check a new space's names against.
    pub fn names(&self) -> names::SpaceNames<'_> {
        names::SpaceNames {
            id: &self.id,
            agent: &self.agent,
            review_agent: self.review_agent.as_deref().unwrap_or_default(),
        }
    }

    pub fn display_title(&self) -> &str {
        if self.title.is_empty() { &self.id } else { &self.title }
    }

    pub fn review_agent_or<'a>(&'a self, fallback: &'a str) -> &'a str {
        self.review_agent
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback)
    }
}

/// Multi-space discovery (with an offline `index.json` cache on native).
#[derive(Clone)]
pub struct SpaceRegistry {
    #[cfg(not(target_arch = "wasm32"))]
    root: std::path::PathBuf,
    zc: ZeroClaw,
}

impl SpaceRegistry {
    pub fn for_endpoints(endpoints: &Endpoints) -> Result<Self> {
        Ok(Self {
            #[cfg(not(target_arch = "wasm32"))]
            root: endpoints.spaces_root()?,
            zc: endpoints.zeroclaw(),
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn with(root: std::path::PathBuf, zc: ZeroClaw) -> Self {
        Self { root, zc }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn index_path(&self) -> std::path::PathBuf {
        self.root.join("index.json")
    }

    /// Read the cached space list without touching the network.
    pub fn cached(&self) -> Vec<SpaceInfo> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            match std::fs::read(self.index_path()) {
                Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.local_spaces(),
                Err(_) => Vec::new(),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Vec::new()
        }
    }

    // Some devices opened the space in their bundled config before they ever
    // downloaded an index. Their actual replicas are still available offline.
    #[cfg(not(target_arch = "wasm32"))]
    fn local_spaces(&self) -> Vec<SpaceInfo> {
        let Ok(entries) = std::fs::read_dir(&self.root) else { return Vec::new() };
        let mut spaces = Vec::new();
        for entry in entries.flatten() {
            let folder = entry.path();
            if !folder.join("files").is_dir() || !folder.join("outbox").is_dir() { continue; }
            let name = entry.file_name();
            let Some(encoded) = name.to_str() else { continue };
            let Ok(id) = percent_encoding::percent_decode_str(encoded).decode_utf8() else { continue };
            if space::safe_dir_segment(&id).as_deref() == Ok(encoded) {
                spaces.push(SpaceInfo { id: id.into_owned(), enabled: true, ..Default::default() });
            }
        }
        spaces.sort_by(|a, b| a.id.cmp(&b.id));
        spaces
    }

    /// Persist `spaces` atomically for offline startup on native.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_cache(&self, spaces: &[SpaceInfo]) -> Result<()> {
        let data = serde_json::to_vec_pretty(spaces).map_err(|e| e.to_string())?;
        spaces::write_atomic(&self.index_path(), &data)
    }

    /// Fetch active spaces from `GET /api/spaces`, updating the offline cache
    /// on native or falling back to it when unreachable.
    pub async fn discover(&self) -> (Vec<SpaceInfo>, Option<String>) {
        self.discover_all(false).await
    }

    /// Fetch spaces (optionally including archived spaces), caching active
    /// spaces on disk for offline startup on native.
    pub async fn discover_all(&self, include_archived: bool) -> (Vec<SpaceInfo>, Option<String>) {
        match self.zc.spaces_all(include_archived).await {
            Ok(list) => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let active: Vec<SpaceInfo> = list.iter().filter(|s| s.enabled).cloned().collect();
                    let _ = self.save_cache(&active);
                }
                (list, None)
            }
            Err(why) => (self.cached(), Some(why)),
        }
    }
}

/// Exchange a one-time pairing code for a device token and store it locally.
/// Returns the gateway, signed in.
pub async fn pair(endpoints: &Endpoints, code: &str) -> Result<ZeroClaw> {
    let account = endpoints.account()?;
    let token = ZeroClaw::new(&endpoints.zeroclaw, None).pair_code(code).await?;
    token::store(&account, &token)?;
    // A failed note only leaves this gateway out of "Used before".
    let _ = storage::known::remember(&account);
    Ok(ZeroClaw::new(&endpoints.zeroclaw, Some(token)))
}

/// Everything but unreserved characters (RFC 3986).
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// Percent-encode one URL component.
pub fn encode(s: &str) -> String {
    utf8_percent_encode(s, COMPONENT).to_string()
}

/// Percent-encode a path, keeping `/` between segments.
pub fn encode_path(path: &str) -> String {
    path.split('/').map(encode).collect::<Vec<_>>().join("/")
}

/// A page and its version: on the Mac, the hash of this Mac's copy (a write
/// over it fails once the copy changed); in a browser, the commit it was
/// read at (a write is sent on it, and the server merges).
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub path: String,
    pub text: String,
    pub etag: Option<String>,
}

/// Where a space's sync stands. In a browser nothing syncs: it stays empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// A sync is running.
    pub syncing: bool,
    /// Edits waiting for the server.
    pub pending: usize,
    /// Edits the server refused, kept in the copy's `rejected/` folder.
    pub rejected: usize,
    /// The copy has never been fully pulled.
    pub never_synced: bool,
    /// Why the last sync stopped early: the copy may be behind the server.
    pub offline: Option<String>,
    /// Files the server merged with overlapping edits since the app started
    /// (both sides kept).
    pub conflicts: Vec<String>,
    /// Server paths left out of the copy.
    pub skipped: Vec<String>,
}

/// What changed in a space's files, as [`Space::start_sync`] tells its
/// listener with each status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Changed {
    /// No file: only the status.
    #[default]
    Nothing,
    /// A pull brought the server's changes: the agent's, another device's.
    Pulled,
    /// This device saved or removed these files. Comment files are left
    /// out: they show in no list.
    Saved(Vec<String>),
}

impl Changed {
    /// A save of `path`, unless it is a comment file (`_margin/comments/…`).
    pub(crate) fn saved(path: &str) -> Self {
        let comments = format!("{}/comments/", margin_core::comments::ROOT);
        if path.starts_with(&comments) { Self::Nothing } else { Self::Saved(vec![path.to_string()]) }
    }
}

pub(crate) struct Reply {
    pub status: u16,
    pub body: String,
}

/// `r`, or why the gateway refused it. `osom-server` and ZeroClaw word
/// their JSON `error` for people, so it is the message as written; any
/// other body comes after its status (`HTTP 502: …`).
pub(crate) fn ok(r: Reply) -> Result<Reply> {
    if (200..300).contains(&r.status) {
        return Ok(r);
    }
    Err(said(&r).unwrap_or_else(|| {
        let detail: String = r.body.chars().take(240).collect();
        match detail.trim() {
            "" => format!("HTTP {}", r.status),
            detail => format!("HTTP {}: {detail}", r.status),
        }
    }))
}

/// The JSON `error` the gateway worded for people, if `r` holds one.
fn said(r: &Reply) -> Option<String> {
    serde_json::from_str::<Value>(&r.body)
        .ok()
        .and_then(|v| v["error"].as_str().map(|e| e.trim().to_owned()))
        .filter(|e| !e.is_empty())
}

/// Whether `r` came from what stands in front of the gateway, answering
/// for what behind it didn't: `tailscale serve` for a stopped osom-server,
/// osom-server for a stopped ZeroClaw. The gateway words its own 502s.
pub(crate) fn stood_in(r: &Reply) -> bool {
    matches!(r.status, 502..=504) && said(r).is_none()
}

/// Shared HTTP client builder: `reqwest` uses `rustls` + platform verifier on
/// native and browser `fetch` on wasm32.
pub(crate) fn http_client() -> reqwest::Client {
    #[cfg(not(target_arch = "wasm32"))]
    {
        reqwest::Client::builder()
            .user_agent("osom")
            .timeout(std::time::Duration::from_secs(30))
            .pool_max_idle_per_host(8)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    }
    #[cfg(target_arch = "wasm32")]
    {
        reqwest::Client::new()
    }
}

/// Resolve a URL that may be relative (e.g. `/_zeroclaw/api/…` in a browser) into
/// an absolute URL for `reqwest` and `WebSocket`.
pub(crate) fn resolve_url(url: &str) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        if http_authority_and_path(url).is_none() {
            let origin = web_sys::window()
                .and_then(|w| w.location().origin().ok())
                .unwrap_or_default();
            if url.starts_with('/') {
                return format!("{origin}{url}");
            }
            return format!("{origin}/{url}");
        }
    }
    url.to_string()
}

/// The browser page's `host` (e.g. `ctankerbook.tail9a2f.ts.net`), for showing
/// a readable server address instead of raw `/_zeroclaw`.
#[cfg(target_arch = "wasm32")]
pub fn browser_origin_host() -> Option<String> {
    web_sys::window()?
        .location()
        .host()
        .ok()
        .filter(|h| !h.is_empty())
}

/// Validate that an external gateway URL returned by discovery is strictly an
/// absolute `http://` or `https://` origin without credentials, query, or fragment.
pub fn safe_external_gateway_url(raw: &str) -> Option<String> {
    gateway_url(raw, false).ok().map(str::to_owned)
}

/// Navigate the browser tab to another Osom gateway's validated web origin.
#[cfg(target_arch = "wasm32")]
pub fn navigate_to_url(url: &str) -> bool {
    let Some(safe) = safe_external_gateway_url(url) else {
        return false;
    };
    web_sys::window()
        .and_then(|w| w.location().assign(&safe).ok())
        .is_some()
}

pub(crate) async fn request(
    client: &reqwest::Client,
    method: Method,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
) -> Result<Reply> {
    request_within(client, method, url, headers, body, None).await
}

/// [`request`], given `timeout` instead of the client's.
pub(crate) async fn request_within(
    client: &reqwest::Client,
    method: Method,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
    timeout: Option<std::time::Duration>,
) -> Result<Reply> {
    let at = url.clone();
    let reply = send_within(client, method, url, headers, body, timeout).await;
    if reply.as_ref().ok().is_none_or(stood_in) {
        reach::sign(reach::Sign::NoAnswer, &at);
    }
    reply
}

/// [`request_within`], giving no sign of what it saw.
pub(crate) async fn send_within(
    client: &reqwest::Client,
    method: Method,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
    timeout: Option<std::time::Duration>,
) -> Result<Reply> {
    let client = client.clone();
    let url = resolve_url(&url);
    ws::io(async move {
        let mut req = client.request(method, &url);
        if let Some(timeout) = timeout {
            req = req.timeout(timeout);
        }
        for (k, v) in headers {
            req = req.header(k, v);
        }
        if let Some(text) = body {
            req = req.body(text);
        }
        let resp = req.send().await.map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let body = resp.text().await.map_err(|e| e.to_string())?;
        Ok(Reply { status, body })
    })
    .await
}

#[derive(Deserialize)]
struct SessionList {
    sessions: Vec<Session>,
}

#[derive(Deserialize)]
struct MessageList {
    messages: Vec<Message>,
}

#[derive(Deserialize)]
struct JobList {
    jobs: Vec<CronJob>,
}

#[derive(Deserialize)]
struct RunList {
    runs: Vec<CronRun>,
}

/// The ZeroClaw gateway, authenticated with a paired device token.
#[derive(Clone)]
pub struct ZeroClaw {
    base: String,
    token: Option<String>,
    http: reqwest::Client,
}

pub use osom_integrations::{Access, ConnectionChoices, Connections, GatewayGmail, GoogleAccess, GoogleAccount, GoogleService, TelegramChannel, TelegramChannelId, TelegramClaim, TelegramInvite, VerifiedBot, TelegramHealth, sending_bot, telegram_person};
pub use osom_integrations::{Account, ClientSetup, MicrosoftAccess, MicrosoftService, PermissionGroup, ProviderAccess, ProviderStatus, ScopeState, Service, SignIn, asked};
pub use osom_integrations::{TelegramName, is_telegram_id};
mod integrations;
pub use integrations::microsoft_app;
pub use osom_integrations::TelegramChat;
mod telegram_chats;

impl ZeroClaw {
    /// `base` comes from `Endpoints`, without a trailing `/`.
    pub fn new(base: &str, token: Option<String>) -> Self {
        Self {
            base: base.trim_end_matches('/').into(),
            token,
            http: http_client(),
        }
    }

    pub fn paired(&self) -> bool {
        self.token.is_some()
    }

    /// What stands between this device and the gateway now, if anything.
    pub async fn trouble(&self) -> Option<reach::Trouble> {
        reach::check(&self.base, self.token.as_deref()).await
    }

    fn token(&self) -> Result<&str> {
        let device = if cfg!(target_arch = "wasm32") { "browser" } else { "Mac" };
        self.token
            .as_deref()
            .ok_or_else(|| format!("This {device} is not paired with ZeroClaw yet"))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let auth = format!("Bearer {}", self.token()?);
        let r = ok(request(
            &self.http,
            Method::GET,
            format!("{}{path}", self.base),
            vec![("Authorization".into(), auth)],
            None,
        )
        .await?)?;
        serde_json::from_str(&r.body).map_err(|e| format!("{path}: {e}"))
    }

    /// `method` on `path`, with no body, its answer only checked.
    async fn send(&self, method: Method, path: &str) -> Result<()> {
        let auth = format!("Bearer {}", self.token()?);
        ok(request(&self.http, method, format!("{}{path}", self.base), vec![("Authorization".into(), auth)], None).await?)?;
        Ok(())
    }

    async fn pair_code(&self, code: &str) -> Result<String> {
        let r = ok(request(
            &self.http,
            Method::POST,
            format!("{}/pair", self.base),
            vec![("X-Pairing-Code".into(), code.trim().into())],
            None,
        )
        .await?)?;
        let v: Value = serde_json::from_str(&r.body).map_err(|e| e.to_string())?;
        v["token"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("pairing refused: {}", v["message"]))
    }

    async fn send_json<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &impl Serialize,
        label: &str,
        timeout: Option<std::time::Duration>,
    ) -> Result<T> {
        let auth = format!("Bearer {}", self.token()?);
        let payload = serde_json::to_string(body).map_err(|e| e.to_string())?;
        let r = ok(request_within(
            &self.http,
            method,
            format!("{}{path}", self.base),
            vec![
                ("Authorization".into(), auth),
                ("Content-Type".into(), "application/json".into()),
            ],
            Some(payload),
            timeout,
        )
        .await?)?;
        serde_json::from_str(&r.body).map_err(|e| format!("{label}: {e}"))
    }

    /// List active spaces declared on the gateway (`GET /api/spaces`).
    pub async fn spaces(&self) -> Result<Vec<SpaceInfo>> {
        self.spaces_all(false).await
    }

    /// List spaces on the gateway, optionally including archived spaces.
    pub async fn spaces_all(&self, include_archived: bool) -> Result<Vec<SpaceInfo>> {
        let path = if include_archived {
            "/api/spaces?include_archived=true"
        } else {
            "/api/spaces"
        };
        self.get::<Vec<SpaceInfo>>(path).await
    }

    /// Ask this paired gateway for reachable Osom gateways on its tailnet
    /// (`GET /api/tailnet/gateways`). Useful on browsers (`osom-web`) and iOS
    /// where the client cannot run the local `tailscale` CLI.
    pub async fn tailnet_gateways(&self, refresh: bool) -> Result<discovery::TailnetDiscovery> {
        let path = if refresh {
            "/api/tailnet/gateways?refresh=true"
        } else {
            "/api/tailnet/gateways"
        };
        let mut found: discovery::TailnetDiscovery = self.get(path).await?;
        found.gateways = discovery::regroup(found.gateways, Endpoints::has_token_for);
        #[cfg(not(target_arch = "wasm32"))]
        discovery::save_cached_tailnet(&found);
        Ok(found)
    }

    /// The model agent `alias` answers with, as ZeroClaw resolves it
    /// (`GET /api/status?agent=<alias>`); `None` when none is configured.
    pub async fn agent_model(&self, alias: &str) -> Result<Option<String>> {
        #[derive(Deserialize)]
        struct Status {
            #[serde(default)]
            model: String,
        }
        let path = format!("/api/status?agent={}", encode(alias));
        let model = self.get::<Status>(&path).await?.model;
        Ok(Some(model.trim().to_string()).filter(|m| !m.is_empty()))
    }

    /// Create a new isolated space on the gateway (`POST /api/spaces`).
    /// Importing one clones a repository, so this waits longer than other
    /// calls: [`CREATE_SPACE_TIMEOUT`].
    pub async fn create_space(&self, req: &CreateSpaceRequest) -> Result<SpaceInfo> {
        let space: SpaceInfo = self
            .send_json(Method::POST, "/api/spaces", req, "create_space", Some(CREATE_SPACE_TIMEOUT))
            .await?;
        if req.git_url.is_some() && !space.imported {
            return Err(format!(
                "the server made an empty space '{}' instead of importing: update osom-server, then archive it",
                space.id
            ));
        }
        Ok(space)
    }

    /// Update a space's title, review agent, or enabled state (`PATCH /api/spaces/{id}`).
    pub async fn update_space(&self, id: &str, req: &UpdateSpaceRequest) -> Result<SpaceInfo> {
        let path = format!("/api/spaces/{}", encode(id));
        self.send_json(Method::PATCH, &path, req, "update_space", None).await
    }

    /// Archive (disable) a space without deleting its git repository (`DELETE /api/spaces/{id}`).
    pub async fn archive_space(&self, id: &str) -> Result<()> {
        self.send(Method::DELETE, &format!("/api/spaces/{}", encode(id))).await
    }

    pub async fn sessions(&self) -> Result<Vec<Session>> {
        Ok(self.get::<SessionList>("/api/sessions").await?.sessions)
    }

    /// A session's messages; none when the session does not exist yet.
    pub async fn messages(&self, key: &str) -> Result<Vec<Message>> {
        let auth = format!("Bearer {}", self.token()?);
        let r = request(
            &self.http,
            Method::GET,
            format!("{}/api/sessions/{}/messages", self.base, encode(key)),
            vec![("Authorization".into(), auth)],
            None,
        )
        .await?;
        if r.status == 404 {
            return Ok(Vec::new());
        }
        let r = ok(r)?;
        Ok(serde_json::from_str::<MessageList>(&r.body)
            .map_err(|e| format!("messages: {e}"))?
            .messages)
    }

    /// Every agent's scheduled jobs (`GET /api/cron`).
    pub async fn cron_jobs(&self) -> Result<Vec<CronJob>> {
        Ok(self.get::<JobList>("/api/cron").await?.jobs)
    }

    /// A job's last `limit` runs, newest first (`GET /api/cron/{id}/runs`).
    /// ZeroClaw keeps 50.
    pub async fn cron_runs(&self, job: &str, limit: usize) -> Result<Vec<CronRun>> {
        Ok(self.get::<RunList>(&format!("/api/cron/{}/runs?limit={limit}", encode(job))).await?.runs)
    }

    /// The entries of ZeroClaw's log about one run of the job `job`: its
    /// newest `limit` between the run's start and end (`GET /api/logs`).
    pub async fn run_log(&self, job: &str, run: &CronRun, limit: usize) -> Result<LogPage> {
        let (since, until) = run.log_window().ok_or("This run's times can't be read.")?;
        self.log(&format!("cron_job_id={}&since_ts={}&until_ts={}", encode(job), encode(&since), encode(&until)), limit).await
    }

    /// The newest `limit` entries of ZeroClaw's log about one conversation
    /// (`GET /api/logs`).
    pub async fn session_log(&self, key: &str, limit: usize) -> Result<LogPage> {
        self.log(&format!("session_key={}", encode(key)), limit).await
    }

    /// The newest `limit` entries of ZeroClaw's log that match `filter`, a
    /// query string; ZeroClaw's own entries are left out.
    async fn log(&self, filter: &str, limit: usize) -> Result<LogPage> {
        self.get(&format!("/api/logs?hide_internal=true&limit={limit}&{filter}")).await
    }

    /// Stop the turn the agent is running in session `key`
    /// (`POST /api/sessions/{key}/abort`). Hanging up the chat's socket
    /// does not: ZeroClaw lets a turn whose viewer left run to its end.
    pub async fn abort(&self, key: &str) -> Result<()> {
        self.send(Method::POST, &format!("/api/sessions/{}/abort", encode(key))).await
    }

    pub async fn delete_session(&self, key: &str) -> Result<()> {
        self.send(Method::DELETE, &format!("/api/sessions/{}", encode(key))).await
    }

    /// One turn over `/ws/chat`; shared protocol loop for both native and wasm32.
    async fn turn(
        &self,
        ask: &Ask,
        on: &mut (dyn FnMut(ChatEvent) -> bool + Send),
        decide: &mut (dyn FnMut() -> ChatFuture<bool> + Send),
    ) -> Result<Option<String>> {
        let token = self.token()?.to_string();
        let ws_base = gateway_identity(&self.base)?.replacen("http", "ws", 1);
        let url = format!(
            "{ws_base}/ws/chat?agent={}&session_id={}&name={}",
            encode(&ask.agent),
            encode(&ask.session),
            encode(&ask.name)
        );
        let mut socket = ws::Socket::connect(&url, &token).await.inspect_err(|_| reach::sign(reach::Sign::NoAnswer, &self.base))?;
        socket.send_text(json!({"type": "connect"}).to_string()).await?;
        let mut fresh = false;
        let mut sent = false;
        let mut streamed = String::new();
        #[cfg(not(target_arch = "wasm32"))]
        let mut quiet_ticks: u32 = 0;
        let result = loop {
            let frame = match socket.next_text().await {
                Ok(ws::Next::Text(t)) => {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        quiet_ticks = 0;
                    }
                    t
                }
                #[cfg(not(target_arch = "wasm32"))]
                Ok(ws::Next::Tick) => {
                    quiet_ticks += 1;
                    if !on(ChatEvent::Tick) {
                        break Ok(None);
                    }
                    // 120 × 5s = 10 quiet minutes (a turn running tools can pause for a while).
                    if quiet_ticks >= 120 {
                        break Err("The agent stopped answering".into());
                    }
                    continue;
                }
                Ok(ws::Next::Closed) => break Err("The agent closed the connection".into()),
                Err(e) => break Err(e),
            };
            let Ok(v) = serde_json::from_str::<Value>(&frame) else {
                continue;
            };
            let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
            let keep = match v["type"].as_str().unwrap_or_default() {
                "session_start" => {
                    fresh = v["message_count"].as_u64() == Some(0);
                    true
                }
                "connected" if !sent => {
                    sent = true;
                    let content = match &ask.preamble {
                        Some(p) if fresh => format!("{p}\n\n{}", ask.content),
                        _ => ask.content.clone(),
                    };
                    socket.send_text(json!({"type": "message", "content": content}).to_string()).await?;
                    on(ChatEvent::Sent)
                }
                "chunk" => {
                    let chunk = text("content");
                    streamed.push_str(&chunk);
                    on(ChatEvent::Chunk(chunk))
                }
                "tool_call" | "tool_use" => on(ChatEvent::Tool(text("name"))),
                "approval_request" => {
                    let keep = on(ChatEvent::Approval {
                        tool: text("tool"),
                        summary: text("arguments_summary"),
                    });
                    let decision = if keep && decide().await { "approve" } else { "deny" };
                    socket
                        .send_text(
                            json!({"type": "approval_response", "request_id": text("request_id"), "decision": decision})
                                .to_string(),
                        )
                        .await?;
                    keep
                }
                "done" => {
                    let full = text("full_response");
                    break Ok(Some(if full.trim().is_empty() { streamed } else { full }));
                }
                "aborted" => break Err("The turn was aborted".into()),
                "error" => {
                    let message = text("message");
                    break Err(if message.is_empty() { frame } else { message });
                }
                _ => true,
            };
            if !keep {
                break Ok(None);
            }
        };
        socket.close().await;
        result
    }
}

impl AgentChat for ZeroClaw {
    /// `POST /api/sessions/{id}/abort`, which also stops a turn whose
    /// viewer has gone.
    fn stop(self: Arc<Self>, session: &str) -> ChatFuture<Result<()>> {
        let session = session.to_string();
        Box::pin(async move { self.abort(&session).await })
    }

    fn chat(
        self: Arc<Self>,
        ask: Ask,
        mut on: Box<dyn FnMut(ChatEvent) -> bool + Send>,
        mut decide: Box<dyn FnMut() -> ChatFuture<bool> + Send>,
    ) -> ChatFuture<()> {
        Box::pin(ws::io(async move {
            match self.turn(&ask, &mut *on, &mut *decide).await {
                Ok(Some(full)) => {
                    on(ChatEvent::Done(full));
                }
                Ok(None) => {}
                Err(e) => {
                    on(ChatEvent::Error(e));
                }
            }
        }))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
