//! Space-owned integrations. Only the owning agent receives a channel or tool bundle.
mod bot_api;
// Restart ZeroClaw's channels after a change to an agent's tools.
mod channel_restart;
mod gateway_gmail;
mod google;
mod group_privacy;
mod microsoft;
mod oauth;
mod private_store;
pub mod reminder_jobs;
mod telegram;
mod telegram_names;
mod telegram_chat;
// Add a person to a running bot with a one-time link.
mod telegram_invite;
mod tools;
// The names of the groups a space's bots are in.
mod telegram_chats;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{Method, StatusCode, header};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use osom_integrations::{Connections, GoogleAccess, MicrosoftAccess};
use serde_json::{Value, json};

use crate::AppState;
use crate::api::{ApiResult, Token, fail, is_valid_id};
use crate::config::{ServerConfig, SpaceConfig};
pub(crate) use channel_restart::change_spaces;
pub use tools::{serve_google_tools, serve_microsoft_tools};

type PendingClaims = HashMap<(String, [u8; 32]), telegram::Claim>;
type PendingInvites = HashMap<String, telegram_invite::Invite>;

#[derive(Clone)]
pub struct Integrations {
    http: reqwest::Client,
    google_flows: Arc<oauth::Flows<GoogleAccess>>,
    microsoft_flows: Arc<oauth::Flows<MicrosoftAccess>>,
    claims: Arc<Mutex<PendingClaims>>,
    invites: Arc<Mutex<PendingInvites>>,
    changes: Arc<tokio::sync::Mutex<()>>,
    telegram_api: String,
    gws: std::path::PathBuf,
    google_token: String,
    google_userinfo: String,
    google_apis: tools::google::Endpoints,
    /// Microsoft's sign-in, before the directory: `<it>/<tenant>/oauth2/v2.0/…`.
    microsoft_login: String,
    /// Microsoft Graph.
    graph: String,
}

impl Default for Integrations {
    fn default() -> Self {
        Self {
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            google_flows: Default::default(),
            microsoft_flows: Default::default(),
            claims: Default::default(),
            invites: Default::default(),
            changes: Default::default(),
            telegram_api: "https://api.telegram.org".into(),
            gws: "gws".into(),
            google_apis: Default::default(),
            google_token: "https://oauth2.googleapis.com/token".into(),
            google_userinfo: "https://www.googleapis.com/oauth2/v2/userinfo".into(),
            microsoft_login: "https://login.microsoftonline.com".into(),
            graph: "https://graph.microsoft.com/v1.0".into(),
        }
    }
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/spaces/{id}/connections", get(status))
        .route(
            "/api/spaces/{id}/connections/telegram",
            post(telegram::connect),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/verify",
            post(telegram::verify),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/status",
            get(telegram::health),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/claim",
            post(telegram::start_claim).get(telegram::claim_status),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/claim/cancel",
            post(telegram::cancel_claim),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/invite",
            post(telegram_invite::create),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/invite/{invite}",
            get(telegram_invite::status),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/invite/{invite}/cancel",
            post(telegram_invite::cancel),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/chats",
            post(telegram_chats::chats),
        )
        .route(
            "/api/spaces/{id}/connections/channels/restart",
            post(channel_restart::retry),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/disconnect",
            post(telegram::disconnect),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/people/remove",
            post(telegram::remove_person),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/people/names",
            post(telegram_names::names),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/test",
            post(telegram_chat::test_chat),
        )
        .route(
            "/api/spaces/{id}/connections/telegram/privacy",
            post(group_privacy::read_groups),
        )
        .merge(oauth::routes::<GoogleAccess>())
        .merge(oauth::routes::<MicrosoftAccess>())
        .layer(DefaultBodyLimit::max(8192))
}

/// The routes the providers send the browser back to, outside the API.
pub fn callback_routes() -> Router<AppState> {
    oauth::callback_route::<GoogleAccess>().merge(oauth::callback_route::<MicrosoftAccess>())
}

/// `s`, trimmed, when it looks like an email address.
fn email_address(s: &str) -> Option<&str> {
    let s = s.trim();
    let (local, domain) = s.split_once('@')?;
    (!local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && !s.starts_with('-')
        && s.len() <= 254
        && !s.chars().any(|c| c.is_control() || c.is_whitespace()))
    .then_some(s)
}

fn owner<'a>(config: &'a ServerConfig, id: &str) -> ApiResult<&'a SpaceConfig> {
    let space = config
        .spaces
        .get(id)
        .filter(|s| is_valid_id(id) && s.enabled)
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "This space is unavailable."))?;
    if !is_valid_id(&space.agent)
        || config.spaces.iter().any(|(other, s)| {
            (other != id && s.agent == space.agent) || s.review_agent == space.agent
        })
    {
        return Err(fail(
            StatusCode::CONFLICT,
            "This space needs its own agent to connect external accounts.",
        ));
    }
    Ok(space)
}

// Always ask ZeroClaw with the device's own bearer. Upstream error bodies can contain
// patch values, including credentials. Only known error categories reach the app.
async fn gateway(
    state: &AppState,
    token: &Token,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> ApiResult<Value> {
    let zc = state.zeroclaw.as_ref().ok_or_else(|| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "Connect ZeroClaw to manage space integrations.",
        )
    })?;
    let headers = [
        (header::AUTHORIZATION, format!("Bearer {}", token.0)),
        (header::CONTENT_TYPE, "application/json".into()),
    ];
    if token.0.is_empty() {
        return Err(fail(
            StatusCode::UNAUTHORIZED,
            "Pair this device to manage integrations.",
        ));
    }
    let (status, bytes) = zc
        .send(
            method,
            path,
            &headers,
            body.as_ref().map(|v| v.to_string().into_bytes()),
            Duration::from_secs(20),
        )
        .await
        .map_err(|_| {
            fail(
                StatusCode::BAD_GATEWAY,
                "ZeroClaw is unavailable. Try again when the gateway is online.",
            )
        })?;
    if !status.is_success() {
        let error: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        let op = error["op_index"]
            .as_u64()
            .and_then(|index| body.as_ref()?.get(index as usize));
        let message = match (path, error["code"].as_str()) {
            (telegram_invite::INVITES, None)
                if matches!(status, StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED) =>
            {
                telegram_invite::OLD_ZEROCLAW
            }
            (channel_restart::RESTART, None)
                if matches!(status, StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED) =>
            {
                "This ZeroClaw can't restart its channels. Rebuild it with scripts/osom-server-zeroclaw.sh, or restart it."
            }
            (channel_restart::RESTART, _) if status == StatusCode::FORBIDDEN => {
                "ZeroClaw restarts its channels only for a caller on its own machine, or a paired one when gateway.allow_remote_admin is on."
            }
            (channel_restart::RESTART, _) if status == StatusCode::SERVICE_UNAVAILABLE => {
                "ZeroClaw runs as a gateway alone, which can't restart its channels. Restart ZeroClaw."
            }
            (telegram_invite::INVITES, Some("path_not_found")) => {
                "ZeroClaw doesn't run this bot. Check that it is set up under [channels.telegram] in ZeroClaw's config.toml."
            }
            ("/api/channels/bind", Some("validation_failed")) => {
                "ZeroClaw could not authorize this Telegram identity. Check the channel’s peer group and blocked users."
            }
            (_, Some("config_changed_externally")) => {
                "The ZeroClaw configuration changed. Reopen the space to load its current connections."
            }
            ("/api/config", Some("validation_failed"))
                if op.is_some_and(|op| op["op"] == "test") =>
            {
                "ZeroClaw could not confirm the current configuration list. Refresh the space. If this persists, rebuild ZeroClaw with the Osom build script for multi-item lists."
            }
            ("/api/config", Some("dangling_reference" | "path_not_found")) => {
                "A channel, agent or tool in this connection is missing from ZeroClaw. Check its gateway configuration."
            }
            _ if status == StatusCode::FORBIDDEN => {
                "This paired device does not have permission to manage these connections in ZeroClaw."
            }
            _ => {
                "ZeroClaw could not complete the connection request. Check the gateway’s configuration and logs."
            }
        };
        return Err(fail(status, message));
    }
    serde_json::from_slice(&bytes).map_err(|_| {
        fail(
            StatusCode::BAD_GATEWAY,
            "ZeroClaw returned an unreadable configuration response.",
        )
    })
}

async fn config_for(state: &AppState, id: &str, token: &Token) -> ApiResult<(String, Value)> {
    let alias = owner(&state.config.get(), id)?.agent.clone();
    let cfg = gateway(state, token, Method::GET, "/api/config", None).await?;
    let agent = &cfg["agents"][&alias];
    if !agent.is_object() || agent["enabled"] == false {
        return Err(fail(
            StatusCode::CONFLICT,
            "The space agent is unavailable in ZeroClaw.",
        ));
    }
    Ok((alias, cfg))
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

fn bound_to_other_agent(cfg: &Value, owner: &str, name: &str) -> bool {
    cfg["agents"]
        .as_object()
        .into_iter()
        .flatten()
        .any(|(agent, row)| {
            agent != owner
                && strings(&row["mcp_bundles"]).iter().any(|bundle| {
                    bundle == name
                        || strings(&cfg["mcp_bundles"][bundle]["servers"])
                            .iter()
                            .any(|s| s == name)
                })
        })
}

pub(crate) fn has_mcp_bundle(cfg: &Value, agent: &str, name: &str) -> bool {
    let owner = &cfg["agents"][agent];
    let mcp = &cfg["mcp"];
    let bundles = &cfg["mcp_bundles"];
    let selected = strings(&owner["mcp_bundles"]);
    let contains = |v: &Value| {
        v.as_array()
            .is_some_and(|items| items.iter().any(|item| item == name))
    };
    owner.is_object()
        && owner["enabled"] != false
        && mcp["enabled"] != false
        && mcp["servers"].as_array().is_some_and(|servers| {
            servers
                .iter()
                .any(|s| s["name"] == name && s["transport"].as_str().is_none_or(|t| t == "stdio"))
        })
        && selected.iter().any(|alias| alias == name)
        && !bound_to_other_agent(cfg, agent, name)
        && contains(&bundles[name]["servers"])
        && !selected
            .iter()
            .any(|alias| contains(&bundles[alias]["exclude"]))
}

fn field(path: String, value: impl serde::Serialize) -> Value {
    json!({"op":"add","path":path,"value":value})
}

fn change_list(
    agent: &str,
    key: &str,
    current: Vec<String>,
    item: &str,
    include: bool,
) -> Vec<Value> {
    let mut next = current.clone();
    if include && !next.iter().any(|s| s == item) {
        next.push(item.into());
    }
    if !include {
        next.retain(|s| s != item);
    }
    replace_list(agent, key, &current, next)
}

fn replace_list(agent: &str, key: &str, current: &[String], next: Vec<String>) -> Vec<Value> {
    let path = format!("/agents/{agent}/{key}");
    vec![
        json!({"op":"test","path":path,"value":current}),
        field(path, next),
    ]
}

async fn apply(state: &AppState, token: &Token, ops: Vec<Value>) -> ApiResult<()> {
    gateway(
        state,
        token,
        Method::PATCH,
        "/api/config",
        Some(Value::Array(ops)),
    )
    .await?;
    Ok(())
}

async fn update_choices(
    state: &AppState,
    id: &str,
    agent: &str,
    edit: impl FnOnce(&mut SpaceConfig),
) -> ApiResult<()> {
    state.config.update(|cfg| {
        let space = cfg.spaces.get_mut(id).filter(|s| s.agent == agent).ok_or("The space changed.")?;
        edit(space);
        Ok(())
    }).await.map_err(|_| fail(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the connection preferences. Reopen the space to check its current connections."))
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct StatusQuery {
    /// Ask Telegram whether each bot reads its groups (`getMe`): Space
    /// settings asks; the others, which want only the bots' names, don't wait on it.
    telegram_privacy: bool,
}

async fn status(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(token): Extension<Token>,
    axum::extract::Query(query): axum::extract::Query<StatusQuery>,
) -> ApiResult<Json<Connections>> {
    let (agent, cfg) = config_for(&state, &id, &token).await?;
    let (registry, gateway_gmail, channels_outdated) = tokio::join!(
        gateway(&state, &token, Method::GET, "/api/channels", None),
        gateway_gmail::discover(&state, &token, &cfg, &agent),
        channel_restart::outdated(&state),
    );
    let config = state.config.get();
    let space = owner(&config, &id)?;
    if space.agent != agent {
        return Err(fail(
            StatusCode::CONFLICT,
            "The space agent changed. Refresh its connections.",
        ));
    }
    let mut telegram = telegram::inventory(
        &cfg,
        &agent,
        &registry.unwrap_or_default(),
        &space.telegram_usernames,
    );
    telegram_names::attach(&mut telegram, &telegram_names::read(&state.config, &id));
    bot_api::note_owners(&mut telegram, space);
    let channels: Vec<&str> = telegram.iter().map(|b| b.channel.as_str()).collect();
    let tokens = bot_api::bot_tokens(&config.zeroclaw.dir(), &channels);
    telegram_names::mark_readable(&tokens, &mut telegram);
    if query.telegram_privacy {
        group_privacy::check(&state, &tokens, &mut telegram).await;
    }
    let mut connections = Connections {
        choices: space.connections,
        telegram,
        google_available: false,
        google_setup: None,
        google_detached: false,
        google: None,
        gateway_gmail,
        sign_in: None,
        google_services: Vec::new(),
        microsoft: Some(oauth::status::<MicrosoftAccess>(&state, &id, space, &agent, &cfg, &token)),
        channels_outdated,
    };
    connections.set_google(oauth::status::<GoogleAccess>(&state, &id, space, &agent, &cfg, &token));
    Ok(Json(connections))
}

#[cfg(test)]
mod tests;
