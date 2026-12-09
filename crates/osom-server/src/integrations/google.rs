use super::*;
use crate::api::ApiError;
use crate::config::{ConfigStore, expand_home};
use axum::extract::Query;
use axum::response::{Html, IntoResponse, Response};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use osom_integrations::{GoogleAccess, GoogleAccount, GoogleSignIn};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::ErrorKind;
use std::path::{Path as FsPath, PathBuf};
use std::time::Instant;

const TTL: Duration = Duration::from_secs(600);
const CALLBACK: &str = "/_osom/google/callback";

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct ClientConfig {
    pub client_id: String,
    pub client_secret: String,
    redirect_uris: Vec<String>,
}

#[derive(Deserialize)]
struct Download {
    web: ClientConfig,
}

fn setup_error() -> ApiError {
    fail(
        StatusCode::SERVICE_UNAVAILABLE,
        "Set google_client_file on the gateway to a Google Web OAuth client with an Osom callback URL.",
    )
}

pub(super) fn client_config(store: &ConfigStore) -> ApiResult<ClientConfig> {
    let file = store
        .get()
        .google_client_file
        .clone()
        .ok_or_else(setup_error)?;
    let base = store
        .path()
        .and_then(FsPath::parent)
        .unwrap_or(FsPath::new("."));
    let data = std::fs::read(base.join(expand_home(&file))).map_err(|_| setup_error())?;
    let client = serde_json::from_slice::<Download>(&data)
        .map_err(|_| setup_error())?
        .web;
    if !client.valid() {
        return Err(setup_error());
    }
    Ok(client)
}
impl ClientConfig {
    fn valid(&self) -> bool {
        !self.client_id.trim().is_empty()
            && !self.client_secret.trim().is_empty()
            && self.redirect(None).is_some()
    }

    fn redirect(&self, requested: Option<&str>) -> Option<&str> {
        self.redirect_uris
            .iter()
            .find(|raw| {
                requested.is_none_or(|r| r == raw.as_str())
                    && Url::parse(raw).is_ok_and(|u| {
                        (u.scheme() == "https"
                            || (u.scheme() == "http"
                                && matches!(
                                    u.host_str(),
                                    Some("127.0.0.1" | "localhost" | "[::1]")
                                )))
                            && u.username().is_empty()
                            && u.password().is_none()
                            && u.query().is_none()
                            && u.fragment().is_none()
                            && u.path().ends_with(CALLBACK)
                    })
            })
            .map(String::as_str)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Grant {
    pub agent: String,
    pub binding: String,
    pub tool_key: String,
    pub account: GoogleAccount,
    pub refresh_token: String,
    pub client_id: String,
    /// Present only when the user supplied a client for this space during consent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) space_client: Option<ClientConfig>,
}

impl Grant {
    pub(super) fn client(&self, store: &ConfigStore) -> ApiResult<ClientConfig> {
        match &self.space_client {
            Some(client) => Ok(client.clone()),
            None => client_config(store),
        }
    }
}

fn grant_path(store: &ConfigStore, id: &str) -> ApiResult<PathBuf> {
    if !is_valid_id(id) {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid space ID."));
    }
    private_store::path(store, &format!("{id}.json")).ok_or_else(storage_error)
}
fn storage_error() -> ApiError {
    fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not access private connection storage on the gateway.",
    )
}
pub(super) fn read_grant(store: &ConfigStore, id: &str) -> ApiResult<Option<Grant>> {
    if store.path().is_none() {
        return Ok(None);
    }
    match std::fs::read(grant_path(store, id)?) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| storage_error()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(storage_error()),
    }
}
fn save_grant(store: &ConfigStore, id: &str, grant: &Grant) -> ApiResult<()> {
    private_store::write(&grant_path(store, id)?, grant).map_err(|_| storage_error())
}

/// Google's answer to renewing `grant`'s access with its `client`: the
/// status and the body (`null` when it isn't JSON). `Err` when Google didn't
/// answer.
pub(super) async fn renew(service: &Integrations, grant: &Grant, client: &ClientConfig) -> Result<(StatusCode, Value), ()> {
    let response = service
        .http
        .post(&service.google_token)
        .form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", &grant.refresh_token),
            ("client_id", &client.client_id),
            ("client_secret", &client.client_secret),
        ])
        .send()
        .await
        .map_err(|_| ())?;
    let status = response.status();
    Ok((status, response.json().await.unwrap_or(Value::Null)))
}

pub(super) fn random() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}
pub(super) fn fingerprint(token: &Token) -> [u8; 32] {
    Sha256::digest(token.0.as_bytes()).into()
}
fn binding(id: &str, agent: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(format!("{id}/{agent}")));
    format!("osom_google_{}", &digest[..20])
}

pub(super) struct Flow {
    agent: String,
    state: String,
    expires: Instant,
    access: GoogleAccess,
    stage: Stage,
}
enum Stage {
    Waiting { url: String, consent: Consent },
    Exchanging,
    Ready(Grant),
    Failed(&'static str),
}

struct Consent {
    verifier: String,
    redirect: String,
    client: ClientConfig,
    save_client_in_space: bool,
}
pub(super) fn pending(
    service: &Integrations,
    id: &str,
    agent: &str,
    device: &Token,
) -> Option<GoogleSignIn> {
    let mut flows = service.flows.lock().expect("OAuth flows");
    flows.retain(|_, f| f.expires > Instant::now());
    let f = flows
        .get(&(id.to_owned(), fingerprint(device)))
        .filter(|f| f.agent == agent)?;
    match &f.stage {
        Stage::Waiting { url, .. } => Some(GoogleSignIn::Waiting {
            url: url.clone(),
            access: f.access,
        }),
        Stage::Ready(grant) => Some(GoogleSignIn::Ready {
            account: grant.account.clone(),
            ticket: f.state.clone(),
            requested: f.access,
        }),
        Stage::Failed(msg) => Some(GoogleSignIn::Failed {
            message: (*msg).into(),
        }),
        Stage::Exchanging => Some(GoogleSignIn::Checking),
    }
}

pub(super) async fn sign_in(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
) -> ApiResult<Json<Option<GoogleSignIn>>> {
    let config = state.config.get();
    let space = owner(&config, &id)?;
    Ok(Json(pending(
        &state.integrations,
        &id,
        &space.agent,
        &device,
    )))
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum SignInRequest {
    WithGateway {
        access: GoogleAccess,
        callback_url: String,
        client_json: Option<String>,
    },
    Permissions(GoogleAccess),
}

pub(super) async fn start(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(request): Json<SignInRequest>,
) -> ApiResult<Json<Value>> {
    let (access, callback_url, supplied) = match request {
        SignInRequest::WithGateway {
            access,
            callback_url,
            client_json,
        } => (access, Some(callback_url), client_json),
        SignInRequest::Permissions(access) => (access, None, None),
    };
    if !access.any() {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Choose at least one Google service.",
        ));
    }
    let _guard = state.integrations.changes.lock().await;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    if cfg["mcp"]["enabled"] == false {
        return Err(fail(
            StatusCode::CONFLICT,
            "Enable MCP in ZeroClaw to connect a space agent to Google.",
        ));
    }
    let saved = read_grant(&state.config, &id)?.filter(|grant| grant.agent == agent);
    let uploaded = supplied.is_some();
    let has_gateway_client = state.config.get().google_client_file.is_some();
    let space_client = match supplied {
        Some(raw) => {
            if has_gateway_client {
                return Err(fail(
                    StatusCode::CONFLICT,
                    "This gateway already specifies the OAuth client for sign-in. Check its Google setup and try again.",
                ));
            }
            let client = serde_json::from_str::<Download>(&raw).ok().map(|d| d.web)
                .filter(ClientConfig::valid).ok_or_else(|| fail(StatusCode::BAD_REQUEST,
                    "Choose the downloaded JSON for a Google Web application with an Osom redirect URI."))?;
            Some(client)
        }
        None if has_gateway_client => None,
        None => saved.and_then(|grant| grant.space_client),
    };
    let save_client_in_space = space_client.is_some();
    let mut client = match space_client {
        Some(c) => c,
        None => client_config(&state.config)?,
    };
    let redirect = client.redirect(callback_url.as_deref()).or_else(|| if uploaded { None } else { client.redirect(None) }).ok_or_else(|| fail(StatusCode::BAD_REQUEST,
        "The Web client does not list the redirect URI for this gateway. Add the URI shown in Osom to the client in Google Cloud, then download its JSON again."))?.to_owned();
    if uploaded {
        // Older apps use the registered default on subsequent sign-ins.
        client.redirect_uris.retain(|uri| uri != &redirect);
        client.redirect_uris.insert(0, redirect.clone());
    }
    let nonce = random();
    let verifier = random();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").expect("Google URL");
    url.query_pairs_mut().extend_pairs([
        ("client_id", client.client_id.as_str()),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        ("access_type", "offline"),
        ("prompt", "consent select_account"),
        ("scope", &access.scopes().join(" ")),
        ("state", &nonce),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ]);
    let mut flows = state.integrations.flows.lock().expect("OAuth flows");
    flows.retain(|_, f| f.expires > Instant::now());
    flows.insert(
        (id, fingerprint(&device)),
        Flow {
            agent,
            state: nonce,
            expires: Instant::now() + TTL,
            access,
            stage: Stage::Waiting {
                url: url.into(),
                consent: Consent {
                    verifier,
                    redirect,
                    client,
                    save_client_in_space,
                },
            },
        },
    );
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Callback {
    state: String,
    code: Option<String>,
    error: Option<String>,
}

pub async fn callback(State(state): State<AppState>, Query(q): Query<Callback>) -> Response {
    fn page(ok: bool, message: &'static str) -> Response {
        let body = format!(
            "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width, initial-scale=1'><title>Osom · Google sign-in</title><main><h1>Google sign-in</h1><p>{message}</p></main></html>"
        );
        (
            if ok {
                StatusCode::OK
            } else {
                StatusCode::BAD_REQUEST
            },
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::REFERRER_POLICY, "no-referrer"),
            ],
            Html(body),
        )
            .into_response()
    }
    let (key, agent, access, consent) = {
        let mut flows = state.integrations.flows.lock().expect("OAuth flows");
        let Some((id, f)) = flows.iter_mut().find(|(_, f)| {
            f.state == q.state
                && f.expires > Instant::now()
                && matches!(f.stage, Stage::Waiting { .. })
        }) else {
            return page(
                false,
                "This sign-in link has expired or was already used. Return to Osom to start again.",
            );
        };
        let Stage::Waiting { consent, .. } = std::mem::replace(&mut f.stage, Stage::Exchanging)
        else {
            unreachable!()
        };
        (id.clone(), f.agent.clone(), f.access, consent)
    };
    let result = match (q.error, q.code) {
        (None, Some(code)) => exchange(&state, &key.0, &agent, access, consent, &code).await,
        _ => Err("Sign-in was canceled. You can start again in Osom."),
    };
    let mut flows = state.integrations.flows.lock().expect("OAuth flows");
    let Some(flow) = flows
        .get_mut(&key)
        .filter(|f| f.state == q.state && f.expires > Instant::now())
    else {
        return page(
            false,
            "This sign-in has expired. Return to Osom to start again.",
        );
    };
    match result {
        Ok(grant) => {
            flow.stage = Stage::Ready(grant);
            page(
                true,
                "Return to the space in Osom to confirm this Google account.",
            )
        }
        Err(msg) => {
            flow.stage = Stage::Failed(msg);
            page(false, msg)
        }
    }
}

async fn exchange(
    state: &AppState,
    id: &str,
    agent: &str,
    access: GoogleAccess,
    consent: Consent,
    code: &str,
) -> Result<Grant, &'static str> {
    let client = consent.client;
    let err = "Google could not complete sign-in. Return to Osom and try again.";
    let oauth: Value = state
        .integrations
        .http
        .post(&state.integrations.google_token)
        .form(&[
            ("code", code),
            ("code_verifier", &consent.verifier),
            ("client_id", &client.client_id),
            ("client_secret", &client.client_secret),
            ("redirect_uri", &consent.redirect),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await
        .map_err(|_| err)?
        .error_for_status()
        .map_err(|_| err)?
        .json()
        .await
        .map_err(|_| err)?;
    let granted = scopes(&oauth);
    // Google lets people untick permissions on its screen: keep what it granted.
    let requested = access;
    let access = requested.granted_by(&granted);
    if !access.any() {
        return Err(
            "Google did not grant any of the selected permissions. Start again and allow at least one.",
        );
    }
    let refresh = oauth["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Google did not grant offline access. Start sign-in again.")?;
    let user: Value = state
        .integrations
        .http
        .get(&state.integrations.google_userinfo)
        .bearer_auth(oauth["access_token"].as_str().ok_or(err)?)
        .send()
        .await
        .map_err(|_| err)?
        .error_for_status()
        .map_err(|_| err)?
        .json()
        .await
        .map_err(|_| err)?;
    let email = user["email"]
        .as_str()
        .filter(|s| !s.is_empty() && user["verified_email"] == true)
        .ok_or("Google did not confirm the account email address.")?;
    Ok(Grant {
        agent: agent.into(),
        binding: binding(id, agent),
        tool_key: random(),
        account: GoogleAccount {
            email: email.into(),
            access,
            scopes: Some(granted),
            requested: Some(requested),
        },
        refresh_token: refresh.into(),
        client_id: client.client_id.clone(),
        space_client: consent.save_client_in_space.then_some(client),
    })
}

/// The scopes a Google token response says it grants.
fn scopes(oauth: &Value) -> Vec<String> {
    oauth["scope"]
        .as_str()
        .unwrap_or("")
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// `POST …/google/check`: ask Google which scopes the space's account still
/// grants, by renewing its access, and keep the answer. An account connected
/// before the gateway kept the scopes gets them this way. When Google ended
/// the sign-in, it grants none.
pub(super) async fn check(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(_): Json<serde_json::Map<String, Value>>,
) -> ApiResult<Json<GoogleAccount>> {
    let (agent, _) = config_for(&state, &id, &device).await?;
    let grant = read_grant(&state.config, &id)?
        .filter(|grant| grant.agent == agent)
        .ok_or_else(|| fail(StatusCode::CONFLICT, "Connect a Google account to this space first."))?;
    let client = grant
        .client(&state.config)
        .ok()
        .filter(|client| client.client_id == grant.client_id)
        .ok_or_else(|| fail(StatusCode::CONFLICT, "The Google client changed. Reconnect the account."))?;
    let (status, oauth) = renew(&state.integrations, &grant, &client)
        .await
        .map_err(|()| fail(StatusCode::BAD_GATEWAY, "Google is unavailable. Try again."))?;
    let granted = if oauth["error"] == "invalid_grant" {
        Vec::new()
    } else if status.is_success() && oauth["scope"].is_string() {
        scopes(&oauth)
    } else {
        return Err(fail(
            StatusCode::BAD_GATEWAY,
            format!("Google did not say what it grants (HTTP {}). Try again.", status.as_u16()),
        ));
    };
    // Google answered without `changes` held, which every connection
    // change waits on. Keep its answer only for the grant it was asked about.
    let _guard = state.integrations.changes.lock().await;
    let mut current = read_grant(&state.config, &id)?
        .filter(|now| now.agent == agent && now.refresh_token == grant.refresh_token)
        .ok_or_else(|| fail(StatusCode::CONFLICT, "The Google account changed meanwhile. Check again."))?;
    current.account.scopes = Some(granted);
    save_grant(&state.config, &id, &current)?;
    Ok(Json(current.account))
}

/// Give `grant`'s agent the space's Google tools in ZeroClaw: whether it
/// hadn't got them as they are now.
async fn attach(
    state: &AppState,
    id: &str,
    token: &Token,
    grant: &Grant,
    cfg: &Value,
) -> ApiResult<bool> {
    let agent = &grant.agent;
    let name = &grant.binding;
    if cfg["mcp"]["enabled"] == false {
        return Err(fail(StatusCode::CONFLICT, "Enable MCP in ZeroClaw first."));
    }
    let config_path = std::path::absolute(state.config.path().ok_or_else(storage_error)?)
        .map_err(|_| storage_error())?;
    let args = json!(["--config", config_path, "google-tools", id, agent]);
    let command = std::env::current_exe().map_err(|_| storage_error())?;
    let conflict = || {
        fail(
            StatusCode::CONFLICT,
            "The Google tool name is already assigned in ZeroClaw. Review the space's MCP bundle.",
        )
    };
    // A pre-existing grant of our server through another bundle must never turn
    // into access to a newly linked account.
    if bound_to_other_agent(cfg, agent, name) {
        return Err(conflict());
    }
    if strings(&cfg["agents"][agent]["mcp_bundles"])
        .iter()
        .any(|alias| strings(&cfg["mcp_bundles"][alias]["exclude"]).contains(name))
    {
        return Err(fail(
            StatusCode::CONFLICT,
            "This agent has a bundle that excludes its Google connection. Review its MCP bundles in ZeroClaw.",
        ));
    }
    let bundle = &cfg["mcp_bundles"][name];
    if !bundle.is_null()
        && (strings(&bundle["servers"]) != [name.clone()]
            || !strings(&bundle["exclude"]).is_empty())
    {
        return Err(conflict());
    }
    let row = cfg["mcp"]["servers"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["name"] == **name);
    let had = has_mcp_bundle(cfg, agent, name)
        && row.is_some_and(|row| {
            row["command"] == json!(command)
                && row["args"] == args
                && row["env"]["OSOM_GOOGLE_TOOL_KEY"] == *grant.tool_key
        });
    if let Some(row) = row {
        if row["transport"].as_str().is_some_and(|t| t != "stdio")
            || row["env"]
                .as_object()
                .is_some_and(|env| env.keys().any(|k| k != "OSOM_GOOGLE_TOOL_KEY"))
        {
            return Err(conflict());
        }
        if row["command"].as_str().is_some_and(|s| !s.is_empty())
            && (row["command"] != json!(command) || row["args"] != args)
        {
            return Err(conflict());
        }
    } else {
        gateway(
            state,
            token,
            Method::POST,
            &format!("/api/config/map-key?path=mcp.servers&key={name}"),
            None,
        )
        .await?;
    }
    let mut ops = change_list(
        agent,
        "mcp_bundles",
        strings(&cfg["agents"][agent]["mcp_bundles"]),
        name,
        true,
    );
    ops.extend([
        field(format!("/mcp/servers/{name}/command"), command),
        field(format!("/mcp/servers/{name}/args"), args),
        field(
            format!("/mcp/servers/{name}/env/OSOM_GOOGLE_TOOL_KEY"),
            &grant.tool_key,
        ),
        field(format!("/mcp_bundles/{name}/servers"), [name]),
    ]);
    apply(state, token, ops).await?;
    Ok(!had)
}

#[derive(Deserialize)]
pub(super) struct Confirm {
    ticket: String,
}

pub(super) async fn confirm(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<Confirm>,
) -> ApiResult<Json<Value>> {
    let _guard = state.integrations.changes.lock().await;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let mut grant = {
        let flows = state.integrations.flows.lock().expect("OAuth flows");
        flows
            .get(&(id.clone(), fingerprint(&device)))
            .filter(|f| f.agent == agent && f.state == body.ticket && f.expires > Instant::now())
            .and_then(|f| {
                if let Stage::Ready(g) = &f.stage {
                    Some(g.clone())
                } else {
                    None
                }
            })
            .ok_or_else(|| {
                fail(
                    StatusCode::CONFLICT,
                    "Finish Google sign-in on this device, then confirm the account.",
                )
            })?
    };
    let previous = read_grant(&state.config, &id)?.filter(|old| old.agent == agent);
    if let Some(old) = &previous {
        grant.tool_key = old.tool_key.clone();
    }
    let attached = attach(&state, &id, &device, &grant, &cfg).await?;
    // Signing in again with the same access only renews the account: the
    // agent's tools read it on every call.
    let changed = attached || previous.is_none_or(|old| old.account.access != grant.account.access);
    let saved = async {
        save_grant(&state.config, &id, &grant)?;
        update_choices(&state, &id, &agent, |s| {
            s.connections.google = grant.account.access
        })
        .await?;
        state
            .integrations
            .flows
            .lock()
            .expect("OAuth flows")
            .retain(|(space, _), _| space != &id);
        Ok::<_, ApiError>(())
    }
    .await;
    channel_restart::after_change(&state, &cfg, &agent, changed).await;
    saved.map(|()| Json(json!({})))
}

/// `POST …/google/access`: save less access for the connected account. The
/// account already granted more, so Google is not asked again; the tools
/// read the saved access on every call. Adding access goes through `start`.
pub(super) async fn narrow(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(access): Json<GoogleAccess>,
) -> ApiResult<Json<Value>> {
    if !access.any() {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "To remove all Google access, disconnect the account.",
        ));
    }
    let _guard = state.integrations.changes.lock().await;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let mut grant = read_grant(&state.config, &id)?
        .filter(|grant| grant.agent == agent)
        .ok_or_else(|| fail(StatusCode::CONFLICT, "Connect a Google account to this space first."))?;
    if !access.within(grant.account.access) {
        return Err(fail(
            StatusCode::CONFLICT,
            "Adding Google access needs Google sign-in. Choose Change access.",
        ));
    }
    let changed = grant.account.access != access;
    grant.account.access = access;
    save_grant(&state.config, &id, &grant)?;
    let saved = update_choices(&state, &id, &agent, |s| s.connections.google = access).await;
    channel_restart::after_change(&state, &cfg, &agent, changed).await;
    saved.map(|()| Json(json!({})))
}

pub(super) async fn disconnect(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(_): Json<serde_json::Map<String, Value>>,
) -> ApiResult<Json<Value>> {
    let _guard = state.integrations.changes.lock().await;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let name = binding(&id, &agent);
    let attached = has_mcp_bundle(&cfg, &agent, &name);
    apply(
        &state,
        &device,
        change_list(
            &agent,
            "mcp_bundles",
            strings(&cfg["agents"][&agent]["mcp_bundles"]),
            &name,
            false,
        ),
    )
    .await?;
    let removed = async {
        match std::fs::remove_file(grant_path(&state.config, &id)?) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(storage_error()),
        }
        update_choices(&state, &id, &agent, |s| {
            s.connections.google = Default::default()
        })
        .await?;
        state
            .integrations
            .flows
            .lock()
            .expect("OAuth flows")
            .retain(|(space, _), _| space != &id);
        Ok(())
    }
    .await;
    channel_restart::after_change(&state, &cfg, &agent, attached).await;
    removed.map(|()| Json(json!({})))
}
