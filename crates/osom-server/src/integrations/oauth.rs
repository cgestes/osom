//! Signing a space in with Google or Microsoft: OAuth with PKCE, started on
//! one device for one space and confirmed there. The refresh token stays in
//! the space's private grant on the gateway. The space's agent gets tools
//! that use it (`tools`), through an MCP bundle no other agent has. What
//! differs between the providers is their [`Provider`]: `google`,
//! `microsoft`.
use super::tools::Listing;
use super::*;
use crate::api::ApiError;
use crate::config::{ConfigStore, ServerConfig, expand_home};
use axum::extract::Query;
use axum::response::{Html, IntoResponse, Response};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use osom_integrations::{Account, ClientSetup, ProviderAccess, ProviderStatus, Service, SignIn};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::ErrorKind;
use std::path::{Path as FsPath, PathBuf};
use std::time::Instant;

const TTL: Duration = Duration::from_secs(600);

/// The sign-ins under way for one provider, by space and device.
pub(super) type Flows<P> = Mutex<HashMap<(String, [u8; 32]), Flow<P>>>;

/// What the gateway needs of a provider to sign a space in with it and to
/// start its agent's tools.
pub(super) trait Provider: ProviderAccess {
    /// The `osom-server` command ZeroClaw runs for the agent's tools.
    const TOOLS_COMMAND: &'static str;
    /// The variable that gives the tools their key.
    const TOOL_KEY_ENV: &'static str;
    /// Each renewal gives a new refresh token to use next.
    const ROTATES: bool;
    /// Redeeming a code and renewing access name the scopes again.
    const TOKEN_SCOPE: bool;
    /// The provider's own parameters for its consent page.
    const AUTHORIZE: &'static [(&'static str, &'static str)];
    /// What to fix when the gateway's own client can't be used.
    const SETUP_HELP: &'static str;
    /// What to fix when the client a space supplied can't be used.
    const CLIENT_HELP: &'static str;
    /// What to fix when the client doesn't list this gateway's callback.
    const REDIRECT_HELP: &'static str;

    fn flows(integrations: &Integrations) -> &Flows<Self>;

    /// The gateway's own client, as its settings name it.
    fn client_file(config: &ServerConfig) -> Option<&PathBuf>;

    /// A client from the gateway's file, or one a space supplied. A client
    /// that lists no redirect URI gets `callback`.
    fn parse_client(raw: &[u8], callback: Option<&str>) -> Option<ClientConfig>;

    /// The provider's consent page for `client`.
    fn authorize_url(integrations: &Integrations, client: &ClientConfig) -> Option<Url>;

    fn token_url(integrations: &Integrations, client: &ClientConfig) -> String;

    /// Where to ask who an access token signs in.
    fn whoami(integrations: &Integrations) -> reqwest::RequestBuilder;

    /// The account's address in the answer to [`Provider::whoami`], as its
    /// provider confirms it.
    fn address(me: &Value) -> Result<String, String>;

    /// The scopes a token response says it grants.
    fn granted(oauth: &Value) -> Vec<String> {
        oauth["scope"].as_str().unwrap_or("").split_whitespace().map(str::to_owned).collect()
    }

    /// Why the provider refused a token request, in words, when it says
    /// something worth passing on.
    fn token_refused(_error: &Value) -> Option<String> {
        None
    }

    /// Why the provider sent the browser back without a code.
    fn refused(_error: &str, _description: &str) -> String {
        "Sign-in was canceled. You can start again in Osom.".into()
    }

    /// What the space keeps of the access it may use, besides its grant.
    fn keep(_space: &mut SpaceConfig, _access: Self) {}

    /// What [`Provider::keep`] kept.
    fn kept(_space: &SpaceConfig) -> Self {
        Self::default()
    }

    /// The name of a space's grant file.
    fn grant_file(id: &str) -> String {
        format!("{id}.{}.json", Self::KEY)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct ClientConfig {
    pub client_id: String,
    pub client_secret: String,
    pub(super) redirect_uris: Vec<String>,
    /// Microsoft's: the directory its accounts sign in from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant: Option<String>,
}

fn setup_error<P: Provider>() -> ApiError {
    fail(StatusCode::SERVICE_UNAVAILABLE, P::SETUP_HELP)
}

/// The gateway's own client for `P`.
pub(super) fn client_config<P: Provider>(store: &ConfigStore) -> ApiResult<ClientConfig> {
    let file = P::client_file(&store.get()).cloned().ok_or_else(setup_error::<P>)?;
    let base = store.path().and_then(FsPath::parent).unwrap_or(FsPath::new("."));
    let data = std::fs::read(base.join(expand_home(&file))).map_err(|_| setup_error::<P>())?;
    P::parse_client(&data, None).filter(ClientConfig::valid::<P>).ok_or_else(setup_error::<P>)
}

impl ClientConfig {
    fn valid<P: Provider>(&self) -> bool {
        !self.client_id.trim().is_empty() && !self.client_secret.trim().is_empty() && self.redirect::<P>(None).is_some()
    }

    fn redirect<P: Provider>(&self, requested: Option<&str>) -> Option<&str> {
        self.redirect_uris
            .iter()
            .find(|raw| requested.is_none_or(|r| r == raw.as_str()) && is_callback::<P>(raw))
            .map(String::as_str)
    }
}

/// Whether `raw` can be `P`'s callback on a gateway: HTTPS, or HTTP on this
/// machine, at Osom's path, with nothing a browser would not send back.
pub(super) fn is_callback<P: Provider>(raw: &str) -> bool {
    Url::parse(raw).is_ok_and(|u| {
        (u.scheme() == "https"
            || (u.scheme() == "http" && matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))))
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
            && u.path().ends_with(&P::callback_path())
    })
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(bound = "P: ProviderAccess")]
pub(super) struct Grant<P> {
    pub agent: String,
    pub binding: String,
    pub tool_key: String,
    pub account: Account<P>,
    /// The refresh token the sign-in gave. A provider that gives a new one
    /// on each renewal keeps the latest beside the grant ([`Renewed`]).
    pub refresh_token: String,
    pub client_id: String,
    /// Present only when the user supplied a client for this space during consent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) space_client: Option<ClientConfig>,
    /// The sign-in's own id, which a renewed refresh token names. Empty for
    /// a grant from before the gateway gave one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sign_in: String,
}

impl<P: Provider> Grant<P> {
    pub(super) fn client(&self, store: &ConfigStore) -> ApiResult<ClientConfig> {
        match &self.space_client {
            Some(client) => Ok(client.clone()),
            None => client_config::<P>(store),
        }
    }

    /// Whether `self` is still the sign-in `other` read: a reconnect in
    /// between is another.
    pub(super) fn same_sign_in(&self, other: &Self) -> bool {
        self.agent == other.agent && self.sign_in == other.sign_in && self.refresh_token == other.refresh_token
    }

    /// The refresh token to renew access with: the latest the provider gave
    /// this sign-in.
    fn latest_refresh_token(&self, store: &ConfigStore, id: &str) -> String {
        let renewed = P::ROTATES
            .then(|| renewed_path::<P>(store, id).ok())
            .flatten()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Renewed>(&bytes).ok())
            .filter(|r| !self.sign_in.is_empty() && r.sign_in == self.sign_in);
        renewed.map_or_else(|| self.refresh_token.clone(), |r| r.refresh_token)
    }
}

/// The refresh token a renewal gave, for a provider whose refresh tokens
/// change on each use. It has a file of its own: the agent's tools write it
/// as they renew, and must never write the grant, whose access the space's
/// settings narrow.
#[derive(Serialize, Deserialize)]
struct Renewed {
    sign_in: String,
    refresh_token: String,
}

fn grant_path<P: Provider>(store: &ConfigStore, id: &str) -> ApiResult<PathBuf> {
    private_path(store, id, &P::grant_file(id))
}

fn renewed_path<P: Provider>(store: &ConfigStore, id: &str) -> ApiResult<PathBuf> {
    private_path(store, id, &format!("{id}.{}.token.json", P::KEY))
}

fn private_path(store: &ConfigStore, id: &str, name: &str) -> ApiResult<PathBuf> {
    if !is_valid_id(id) {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid space ID."));
    }
    private_store::path(store, name).ok_or_else(storage_error)
}

fn storage_error() -> ApiError {
    fail(StatusCode::INTERNAL_SERVER_ERROR, "Could not access private connection storage on the gateway.")
}

pub(super) fn read_grant<P: Provider>(store: &ConfigStore, id: &str) -> ApiResult<Option<Grant<P>>> {
    if store.path().is_none() {
        return Ok(None);
    }
    match std::fs::read(grant_path::<P>(store, id)?) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|_| storage_error()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(storage_error()),
    }
}

fn save_grant<P: Provider>(store: &ConfigStore, id: &str, grant: &Grant<P>) -> ApiResult<()> {
    private_store::write(&grant_path::<P>(store, id)?, grant).map_err(|_| storage_error())
}

/// Remove the space's grant, then the refresh token renewals gave it: a
/// renewal under way checks the grant after it keeps a token ([`renew_once`]).
fn remove_grant<P: Provider>(store: &ConfigStore, id: &str) -> ApiResult<()> {
    for path in [grant_path::<P>(store, id)?, renewed_path::<P>(store, id)?] {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(storage_error()),
        }
    }
    Ok(())
}

/// Remove the refresh token renewals kept for space `id` when `stale`
/// says it belongs to a sign-in that no longer holds the grant. A file
/// that can't be read is stale.
fn forget_renewed<P: Provider>(store: &ConfigStore, id: &str, stale: impl Fn(&Renewed) -> bool) {
    let Ok(path) = renewed_path::<P>(store, id) else { return };
    let Ok(bytes) = std::fs::read(&path) else { return };
    if serde_json::from_slice::<Renewed>(&bytes).map_or(true, |renewed| stale(&renewed))
        && let Err(e) = std::fs::remove_file(path)
        && e.kind() != ErrorKind::NotFound
    {
        eprintln!("osom: could not remove {}'s old refresh token for space {id}", P::NAME);
    }
}

/// The provider's answer to renewing `grant`'s access, for space `id`,
/// with its `client`: the status and the body (`null` when it isn't JSON).
/// `Err` when the provider didn't answer. A new refresh token it gives is
/// kept for the next renewal.
///
/// A provider that has the scopes named again ([`Provider::TOKEN_SCOPE`])
/// gets those the sign-in asked for that it granted when last asked.
/// Microsoft refuses the whole renewal (`invalid_grant`) when one of them
/// is no longer granted, such as after an administrator withdrew consent
/// for it: the sign-in alone then says what is still granted, and access
/// is renewed for that.
pub(super) async fn renew<P: Provider>(
    service: &Integrations,
    store: &ConfigStore,
    id: &str,
    grant: &Grant<P>,
    client: &ClientConfig,
) -> Result<(StatusCode, Value), ()> {
    if !P::TOKEN_SCOPE {
        return renew_once(service, store, id, grant, client, None).await;
    }
    let account = &grant.account;
    let wanted = account.requested.unwrap_or(account.access);
    let asked = account.scopes.as_deref().map_or(wanted, |granted| wanted.granted_by(granted));
    let answer = renew_once(service, store, id, grant, client, Some(asked)).await?;
    if answer.1["error"] != "invalid_grant" || !asked.any() {
        return Ok(answer);
    }
    let signed_in = renew_once(service, store, id, grant, client, Some(P::default())).await?;
    let still = wanted.granted_by(&P::granted(&signed_in.1));
    if !signed_in.0.is_success() || !still.any() || still == asked {
        return Ok(signed_in);
    }
    renew_once(service, store, id, grant, client, Some(still)).await
}

/// One renewal of `grant`'s access, naming the scopes of `scope` when the
/// provider wants them, with the latest refresh token. One it gives in
/// return is kept for the next.
async fn renew_once<P: Provider>(
    service: &Integrations,
    store: &ConfigStore,
    id: &str,
    grant: &Grant<P>,
    client: &ClientConfig,
    scope: Option<P>,
) -> Result<(StatusCode, Value), ()> {
    let refresh = grant.latest_refresh_token(store, id);
    let mut form = vec![
        ("grant_type", "refresh_token".to_owned()),
        ("refresh_token", refresh.clone()),
        ("client_id", client.client_id.clone()),
        ("client_secret", client.client_secret.clone()),
    ];
    if let Some(access) = scope {
        form.push(("scope", access.scopes().join(" ")));
    }
    let response = service.http.post(P::token_url(service, client)).form(&form).send().await.map_err(|_| ())?;
    let status = response.status();
    let body = response.json().await.unwrap_or(Value::Null);
    if P::ROTATES
        && status.is_success()
        && let Some(next) = body["refresh_token"].as_str().filter(|t| !t.is_empty() && *t != refresh)
        && !grant.sign_in.is_empty()
    {
        let renewed = Renewed { sign_in: grant.sign_in.clone(), refresh_token: next.to_owned() };
        // The last token stays valid until it expires: failing to keep the
        // new one shortens the sign-in, it doesn't end it.
        let kept = renewed_path::<P>(store, id).is_ok_and(|path| private_store::write(&path, &renewed).is_ok());
        if !kept {
            eprintln!("osom: could not keep {}'s new refresh token for space {id}", P::NAME);
        }
        // A disconnect or another sign-in may have replaced the grant
        // meanwhile. Each changes the grant before it removes this file:
        // while the grant is still this sign-in's, that removal is to come.
        let current = read_grant::<P>(store, id).ok().flatten().is_some_and(|now| now.sign_in == grant.sign_in);
        if !current {
            forget_renewed::<P>(store, id, |r| r.sign_in == grant.sign_in);
        }
    }
    Ok((status, body))
}

pub(super) fn random() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}
pub(super) fn fingerprint(token: &Token) -> [u8; 32] {
    Sha256::digest(token.0.as_bytes()).into()
}

/// The name of the space agent's MCP server and bundle for `P`.
fn binding<P: Provider>(id: &str, agent: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(format!("{id}/{agent}")));
    format!("osom_{}_{}", P::KEY, &digest[..20])
}

pub(super) struct Flow<P> {
    agent: String,
    state: String,
    expires: Instant,
    access: P,
    stage: Stage<P>,
}
enum Stage<P> {
    Waiting { url: String, consent: Consent },
    Exchanging,
    Ready(Grant<P>),
    Failed(String),
}

struct Consent {
    verifier: String,
    redirect: String,
    client: ClientConfig,
    save_client_in_space: bool,
}

pub(super) fn pending<P: Provider>(service: &Integrations, id: &str, agent: &str, device: &Token) -> Option<SignIn<P>> {
    let mut flows = P::flows(service).lock().expect("OAuth flows");
    flows.retain(|_, f| f.expires > Instant::now());
    let f = flows.get(&(id.to_owned(), fingerprint(device))).filter(|f| f.agent == agent)?;
    match &f.stage {
        Stage::Waiting { url, .. } => Some(SignIn::Waiting { url: url.clone(), access: f.access }),
        Stage::Ready(grant) => Some(SignIn::Ready { account: grant.account.clone(), ticket: f.state.clone(), requested: f.access }),
        Stage::Failed(msg) => Some(SignIn::Failed { message: msg.clone() }),
        Stage::Exchanging => Some(SignIn::Checking),
    }
}

/// `P`'s connection of space `id`, whose agent is `agent`, as ZeroClaw's
/// `cfg` and this `device` see it. A grant the gateway can't read shows as
/// paused, without its account, so the rest of the space's connections
/// still load and Disconnect can remove it.
pub(super) fn status<P: Provider>(state: &AppState, id: &str, space: &SpaceConfig, agent: &str, cfg: &Value, device: &Token) -> ProviderStatus<P> {
    let (saved, unreadable) = match read_grant::<P>(&state.config, id) {
        Ok(saved) => (saved, false),
        Err(_) => (None, true),
    };
    let current = saved.as_ref().filter(|g| g.agent == agent);
    let gateway_client = client_config::<P>(&state.config).ok();
    let client = current.and_then(|g| g.space_client.as_ref()).or(gateway_client.as_ref());
    let setup = if cfg["mcp"]["enabled"] == false {
        ClientSetup::McpDisabled
    } else if gateway_client.is_some() {
        ClientSetup::Ready
    } else if P::client_file(&state.config.get()).is_some() {
        ClientSetup::InvalidGatewayClient
    } else if client.is_some() {
        ClientSetup::Ready
    } else {
        ClientSetup::NeedsWebClient
    };
    ProviderStatus {
        setup: Some(setup),
        detached: unreadable
            || saved.as_ref().is_some_and(|g| {
                g.agent != agent || client.is_none_or(|c| c.client_id != g.client_id) || !has_mcp_bundle(cfg, agent, &g.binding)
            }),
        account: saved.filter(|g| g.agent == agent).map(|g| g.account),
        sign_in: pending::<P>(&state.integrations, id, agent, device),
        choice: P::kept(space),
        services: P::SERVICES.iter().map(|s| s.key().to_owned()).collect(),
        legacy: false,
    }
}

/// The routes of `P`'s connections: `/api/spaces/{id}/connections/<key>/…`.
pub(super) fn routes<P: Provider>() -> Router<AppState> {
    let at = |action: &str| format!("/api/spaces/{{id}}/connections/{}/{action}", P::KEY);
    Router::new()
        .route(&at("sign-in"), get(sign_in::<P>))
        .route(&at("start"), post(start::<P>))
        .route(&at("confirm"), post(confirm::<P>))
        .route(&at("access"), post(narrow::<P>))
        .route(&at("check"), post(check::<P>))
        .route(&at("disconnect"), post(disconnect::<P>))
}

async fn sign_in<P: Provider>(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
) -> ApiResult<Json<Option<SignIn<P>>>> {
    let config = state.config.get();
    let space = owner(&config, &id)?;
    Ok(Json(pending::<P>(&state.integrations, &id, &space.agent, &device)))
}

#[derive(Deserialize)]
#[serde(untagged, bound = "P: ProviderAccess")]
enum SignInRequest<P> {
    WithGateway { access: P, callback_url: String, client_json: Option<String> },
    Permissions(P),
}

async fn start<P: Provider>(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(request): Json<SignInRequest<P>>,
) -> ApiResult<Json<Value>> {
    let (access, callback_url, supplied) = match request {
        SignInRequest::WithGateway { access, callback_url, client_json } => (access, Some(callback_url), client_json),
        SignInRequest::Permissions(access) => (access, None, None),
    };
    if !access.any() {
        return Err(fail(StatusCode::BAD_REQUEST, format!("Choose at least one {} service.", P::NAME)));
    }
    let _guard = state.integrations.changes.lock().await;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    if cfg["mcp"]["enabled"] == false {
        return Err(fail(StatusCode::CONFLICT, format!("Enable MCP in ZeroClaw to connect a space agent to {}.", P::NAME)));
    }
    // A grant the gateway can't read shows as paused: signing in again replaces it.
    let saved = read_grant::<P>(&state.config, &id).ok().flatten().filter(|grant| grant.agent == agent);
    let uploaded = supplied.is_some();
    let has_gateway_client = P::client_file(&state.config.get()).is_some();
    let space_client = match supplied {
        Some(raw) => {
            if has_gateway_client {
                return Err(fail(
                    StatusCode::CONFLICT,
                    format!("This gateway already specifies the {} client for sign-in. Check its setup and try again.", P::NAME),
                ));
            }
            // Only a callback this gateway could serve may stand for one the client didn't list.
            let callback = callback_url.as_deref().filter(|url| is_callback::<P>(url));
            let client = P::parse_client(raw.as_bytes(), callback)
                .filter(ClientConfig::valid::<P>)
                .ok_or_else(|| fail(StatusCode::BAD_REQUEST, P::CLIENT_HELP))?;
            Some(client)
        }
        None if has_gateway_client => None,
        None => saved.and_then(|grant| grant.space_client),
    };
    let save_client_in_space = space_client.is_some();
    let mut client = match space_client {
        Some(c) => c,
        None => client_config::<P>(&state.config)?,
    };
    let redirect = client
        .redirect::<P>(callback_url.as_deref())
        .or_else(|| if uploaded { None } else { client.redirect::<P>(None) })
        .ok_or_else(|| fail(StatusCode::BAD_REQUEST, P::REDIRECT_HELP))?
        .to_owned();
    if uploaded {
        // Older apps use the registered default on subsequent sign-ins.
        client.redirect_uris.retain(|uri| uri != &redirect);
        client.redirect_uris.insert(0, redirect.clone());
    }
    let nonce = random();
    let verifier = random();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = P::authorize_url(&state.integrations, &client).ok_or_else(|| fail(StatusCode::BAD_REQUEST, P::CLIENT_HELP))?;
    url.query_pairs_mut()
        .extend_pairs([("client_id", client.client_id.as_str()), ("redirect_uri", &redirect), ("response_type", "code")])
        .extend_pairs(P::AUTHORIZE.iter().copied())
        .extend_pairs([
            ("scope", access.scopes().join(" ").as_str()),
            ("state", &nonce),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]);
    let mut flows = P::flows(&state.integrations).lock().expect("OAuth flows");
    flows.retain(|_, f| f.expires > Instant::now());
    flows.insert(
        (id, fingerprint(&device)),
        Flow {
            agent,
            state: nonce,
            expires: Instant::now() + TTL,
            access,
            stage: Stage::Waiting { url: url.into(), consent: Consent { verifier, redirect, client, save_client_in_space } },
        },
    );
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Callback {
    state: String,
    code: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// The route `P` sends the browser back to, outside the API.
pub(super) fn callback_route<P: Provider>() -> Router<AppState> {
    Router::new().route(&P::callback_path(), get(callback::<P>))
}

async fn callback<P: Provider>(State(state): State<AppState>, Query(q): Query<Callback>) -> Response {
    let page = |ok: bool, message: &str| {
        let message = message.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let name = P::NAME;
        let body = format!(
            "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width, initial-scale=1'><title>Osom · {name} sign-in</title><main><h1>{name} sign-in</h1><p>{message}</p></main></html>"
        );
        (
            if ok { StatusCode::OK } else { StatusCode::BAD_REQUEST },
            [(header::CACHE_CONTROL, "no-store"), (header::REFERRER_POLICY, "no-referrer")],
            Html(body),
        )
            .into_response()
    };
    let (key, agent, access, consent) = {
        let mut flows = P::flows(&state.integrations).lock().expect("OAuth flows");
        let Some((id, f)) = flows
            .iter_mut()
            .find(|(_, f)| f.state == q.state && f.expires > Instant::now() && matches!(f.stage, Stage::Waiting { .. }))
        else {
            return page(false, "This sign-in link has expired or was already used. Return to Osom to start again.");
        };
        let Stage::Waiting { consent, .. } = std::mem::replace(&mut f.stage, Stage::Exchanging) else { unreachable!() };
        (id.clone(), f.agent.clone(), f.access, consent)
    };
    let result = match (q.error, q.code) {
        (None, Some(code)) => exchange::<P>(&state, &key.0, &agent, access, consent, &code).await,
        (error, _) => Err(P::refused(error.as_deref().unwrap_or(""), q.error_description.as_deref().unwrap_or(""))),
    };
    let mut flows = P::flows(&state.integrations).lock().expect("OAuth flows");
    let Some(flow) = flows.get_mut(&key).filter(|f| f.state == q.state && f.expires > Instant::now()) else {
        return page(false, "This sign-in has expired. Return to Osom to start again.");
    };
    match result {
        Ok(grant) => {
            flow.stage = Stage::Ready(grant);
            page(true, &format!("Return to the space in Osom to confirm this {} account.", P::NAME))
        }
        Err(msg) => {
            let shown = page(false, &msg);
            flow.stage = Stage::Failed(msg);
            shown
        }
    }
}

async fn exchange<P: Provider>(state: &AppState, id: &str, agent: &str, access: P, consent: Consent, code: &str) -> Result<Grant<P>, String> {
    let client = consent.client;
    let err = || format!("{} could not complete sign-in. Return to Osom and try again.", P::NAME);
    let mut form = vec![
        ("code", code.to_owned()),
        ("code_verifier", consent.verifier),
        ("client_id", client.client_id.clone()),
        ("client_secret", client.client_secret.clone()),
        ("redirect_uri", consent.redirect),
        ("grant_type", "authorization_code".to_owned()),
    ];
    if P::TOKEN_SCOPE {
        form.push(("scope", access.scopes().join(" ")));
    }
    let integrations = &state.integrations;
    let response = integrations.http.post(P::token_url(integrations, &client)).form(&form).send().await.map_err(|_| err())?;
    let status = response.status();
    let oauth: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(P::token_refused(&oauth).unwrap_or_else(err));
    }
    let granted = P::granted(&oauth);
    // Google lets people untick permissions on its screen: keep what it granted.
    let requested = access;
    let access = requested.granted_by(&granted);
    if !access.any() {
        return Err(format!("{} did not grant any of the selected permissions. Start again and allow at least one.", P::NAME));
    }
    let refresh = oauth["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{} did not grant offline access. Start sign-in again.", P::NAME))?;
    let token = oauth["access_token"].as_str().ok_or_else(err)?;
    let me: Value = async { P::whoami(integrations).bearer_auth(token).send().await?.error_for_status()?.json().await }
        .await
        .map_err(|_: reqwest::Error| err())?;
    let email = P::address(&me)?;
    Ok(Grant {
        agent: agent.into(),
        binding: binding::<P>(id, agent),
        tool_key: random(),
        account: Account { email, access, scopes: Some(granted), requested: Some(requested) },
        refresh_token: refresh.into(),
        client_id: client.client_id.clone(),
        space_client: consent.save_client_in_space.then_some(client),
        sign_in: random(),
    })
}

/// `POST …/<provider>/check`: ask the provider which scopes the space's
/// account still grants, by renewing its access, and keep the answer. An
/// account connected before the gateway kept the scopes gets them this way.
/// When the provider ended the sign-in, it grants none.
async fn check<P: Provider>(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(_): Json<serde_json::Map<String, Value>>,
) -> ApiResult<Json<Account<P>>> {
    let name = P::NAME;
    let (agent, _) = config_for(&state, &id, &device).await?;
    let grant = read_grant::<P>(&state.config, &id)?
        .filter(|grant| grant.agent == agent)
        .ok_or_else(|| fail(StatusCode::CONFLICT, format!("Connect a {name} account to this space first.")))?;
    let client = grant
        .client(&state.config)
        .ok()
        .filter(|client| client.client_id == grant.client_id)
        .ok_or_else(|| fail(StatusCode::CONFLICT, format!("The {name} client changed. Reconnect the account.")))?;
    let (status, oauth) = renew(&state.integrations, &state.config, &id, &grant, &client)
        .await
        .map_err(|()| fail(StatusCode::BAD_GATEWAY, format!("{name} is unavailable. Try again.")))?;
    let granted = if oauth["error"] == "invalid_grant" {
        Vec::new()
    } else if status.is_success() && oauth["scope"].is_string() {
        P::granted(&oauth)
    } else if let Some(message) = P::token_refused(&oauth) {
        return Err(fail(StatusCode::BAD_GATEWAY, message));
    } else {
        return Err(fail(
            StatusCode::BAD_GATEWAY,
            format!("{name} did not say what it grants (HTTP {}). Try again.", status.as_u16()),
        ));
    };
    // The provider answered without `changes` held, which every connection
    // change waits on. Keep its answer only for the grant it was asked about.
    let _guard = state.integrations.changes.lock().await;
    let mut current = read_grant::<P>(&state.config, &id)?
        .filter(|now| now.same_sign_in(&grant))
        .ok_or_else(|| fail(StatusCode::CONFLICT, format!("The {name} account changed meanwhile. Check again.")))?;
    current.account.scopes = Some(granted);
    save_grant(&state.config, &id, &current)?;
    Ok(Json(current.account))
}

async fn attach<P: Provider>(state: &AppState, id: &str, token: &Token, grant: &Grant<P>, cfg: &Value) -> ApiResult<()> {
    let agent = &grant.agent;
    let name = &grant.binding;
    if cfg["mcp"]["enabled"] == false {
        return Err(fail(StatusCode::CONFLICT, "Enable MCP in ZeroClaw first."));
    }
    let config_path = std::path::absolute(state.config.path().ok_or_else(storage_error)?).map_err(|_| storage_error())?;
    let args = json!(["--config", config_path, P::TOOLS_COMMAND, id, agent]);
    let command = std::env::current_exe().map_err(|_| storage_error())?;
    let conflict = || {
        fail(
            StatusCode::CONFLICT,
            format!("The {} tool name is already assigned in ZeroClaw. Review the space's MCP bundle.", P::NAME),
        )
    };
    // A pre-existing grant of our server through another bundle must never turn
    // into access to a newly linked account.
    if bound_to_other_agent(cfg, agent, name) {
        return Err(conflict());
    }
    if strings(&cfg["agents"][agent]["mcp_bundles"]).iter().any(|alias| strings(&cfg["mcp_bundles"][alias]["exclude"]).contains(name)) {
        return Err(fail(
            StatusCode::CONFLICT,
            format!("This agent has a bundle that excludes its {} connection. Review its MCP bundles in ZeroClaw.", P::NAME),
        ));
    }
    let bundle = &cfg["mcp_bundles"][name];
    if !bundle.is_null() && (strings(&bundle["servers"]) != [name.clone()] || !strings(&bundle["exclude"]).is_empty()) {
        return Err(conflict());
    }
    let row = cfg["mcp"]["servers"].as_array().into_iter().flatten().find(|r| r["name"] == **name);
    if let Some(row) = row {
        if row["transport"].as_str().is_some_and(|t| t != "stdio")
            || row["env"].as_object().is_some_and(|env| env.keys().any(|k| k != P::TOOL_KEY_ENV))
        {
            return Err(conflict());
        }
        if row["command"].as_str().is_some_and(|s| !s.is_empty()) && (row["command"] != json!(command) || row["args"] != args) {
            return Err(conflict());
        }
    } else {
        gateway(state, token, Method::POST, &format!("/api/config/map-key?path=mcp.servers&key={name}"), None).await?;
    }
    let mut ops = change_list(agent, "mcp_bundles", strings(&cfg["agents"][agent]["mcp_bundles"]), name, true);
    ops.extend([
        field(format!("/mcp/servers/{name}/command"), command),
        field(format!("/mcp/servers/{name}/args"), args),
        field(format!("/mcp/servers/{name}/env/{}", P::TOOL_KEY_ENV), &grant.tool_key),
        field(format!("/mcp_bundles/{name}/servers"), [name]),
    ]);
    apply(state, token, ops).await
}

#[derive(Deserialize)]
struct Confirm {
    ticket: String,
}

async fn confirm<P: Provider>(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<Confirm>,
) -> ApiResult<Json<Value>> {
    let _guard = state.integrations.changes.lock().await;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let mut grant = {
        let flows = P::flows(&state.integrations).lock().expect("OAuth flows");
        flows
            .get(&(id.clone(), fingerprint(&device)))
            .filter(|f| f.agent == agent && f.state == body.ticket && f.expires > Instant::now())
            .and_then(|f| if let Stage::Ready(g) = &f.stage { Some(g.clone()) } else { None })
            .ok_or_else(|| {
                fail(StatusCode::CONFLICT, format!("Finish {} sign-in on this device, then confirm the account.", P::NAME))
            })?
    };
    if let Some(old) = read_grant::<P>(&state.config, &id).ok().flatten().filter(|old| old.agent == agent) {
        grant.tool_key = old.tool_key;
    }
    let before = Listing::now(&state.config);
    attach(&state, &id, &device, &grant, &cfg).await?;
    let saved = async {
        save_grant(&state.config, &id, &grant)?;
        forget_renewed::<P>(&state.config, &id, |r| r.sign_in != grant.sign_in);
        let access = grant.account.access;
        update_choices(&state, &id, &agent, |s| P::keep(s, access)).await?;
        P::flows(&state.integrations).lock().expect("OAuth flows").retain(|(space, _), _| space != &id);
        Ok::<_, ApiError>(())
    }
    .await;
    channel_restart::after_change(&state, &device, &before).await;
    saved.map(|()| Json(json!({})))
}

/// `POST …/<provider>/access`: save less access for the connected account.
/// The account already granted more, so the provider is not asked again;
/// the tools read the saved access on every call. Adding access goes
/// through `start`.
async fn narrow<P: Provider>(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(access): Json<P>,
) -> ApiResult<Json<Value>> {
    let name = P::NAME;
    if !access.any() {
        return Err(fail(StatusCode::BAD_REQUEST, format!("To remove all {name} access, disconnect the account.")));
    }
    let _guard = state.integrations.changes.lock().await;
    let (agent, _) = config_for(&state, &id, &device).await?;
    let mut grant = read_grant::<P>(&state.config, &id)?
        .filter(|grant| grant.agent == agent)
        .ok_or_else(|| fail(StatusCode::CONFLICT, format!("Connect a {name} account to this space first.")))?;
    if !access.within(grant.account.access) {
        return Err(fail(StatusCode::CONFLICT, format!("Adding {name} access needs {name} sign-in. Choose Change access.")));
    }
    let before = Listing::now(&state.config);
    grant.account.access = access;
    save_grant(&state.config, &id, &grant)?;
    let saved = update_choices(&state, &id, &agent, |s| P::keep(s, access)).await;
    channel_restart::after_change(&state, &device, &before).await;
    saved.map(|()| Json(json!({})))
}

async fn disconnect<P: Provider>(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(_): Json<serde_json::Map<String, Value>>,
) -> ApiResult<Json<Value>> {
    let _guard = state.integrations.changes.lock().await;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let name = binding::<P>(&id, &agent);
    let before = Listing::now(&state.config);
    apply(&state, &device, change_list(&agent, "mcp_bundles", strings(&cfg["agents"][&agent]["mcp_bundles"]), &name, false)).await?;
    let removed = async {
        remove_grant::<P>(&state.config, &id)?;
        update_choices(&state, &id, &agent, |s| P::keep(s, P::default())).await?;
        P::flows(&state.integrations).lock().expect("OAuth flows").retain(|(space, _), _| space != &id);
        Ok::<_, ApiError>(())
    }
    .await;
    channel_restart::after_change(&state, &device, &before).await;
    removed.map(|()| Json(json!({})))
}
