//! Space-owned integrations. Only the owning agent receives a channel or tool bundle.
mod google;
mod telegram;
mod tools;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{Method, StatusCode, header};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use osom_integrations::Connections;
use serde_json::{Value, json};

use crate::AppState;
use crate::api::{ApiResult, Token, fail, is_valid_id};
use crate::config::{ServerConfig, SpaceConfig};
pub use google::callback as google_callback;
pub use tools::serve_tools;

type PendingSignIns = HashMap<(String, [u8; 32]), google::Flow>;

#[derive(Clone)]
pub struct Integrations {
    http: reqwest::Client,
    flows: Arc<Mutex<PendingSignIns>>,
    changes: Arc<tokio::sync::Mutex<()>>,
    telegram_api: String,
    google_token: String,
    google_userinfo: String,
    google_apis: tools::Endpoints,
}

impl Default for Integrations {
    fn default() -> Self {
        Self {
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            flows: Default::default(),
            changes: Default::default(),
            telegram_api: "https://api.telegram.org".into(),
            google_apis: Default::default(),
            google_token: "https://oauth2.googleapis.com/token".into(),
            google_userinfo: "https://www.googleapis.com/oauth2/v2/userinfo".into(),
        }
    }
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/spaces/{id}/connections", get(status))
        .route(
            "/api/spaces/{id}/connections/google/sign-in",
            get(google::sign_in),
        )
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
            "/api/spaces/{id}/connections/telegram/disconnect",
            post(telegram::disconnect),
        )
        .route(
            "/api/spaces/{id}/connections/google/start",
            post(google::start),
        )
        .route(
            "/api/spaces/{id}/connections/google/confirm",
            post(google::confirm),
        )
        .route(
            "/api/spaces/{id}/connections/google/disconnect",
            post(google::disconnect),
        )
        .layer(DefaultBodyLimit::max(8192))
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
// patch values, including credentials. Only the HTTP status comes back to the app.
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
            body.map(|v| v.to_string().into_bytes()),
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
        return Err(fail(
            status,
            format!(
                "ZeroClaw refused the configuration request ({status}). Refresh and try again."
            ),
        ));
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

async fn status(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(token): Extension<Token>,
) -> ApiResult<Json<Connections>> {
    let (agent, cfg) = config_for(&state, &id, &token).await?;
    let config = state.config.get();
    let space = owner(&config, &id)?;
    let telegram = strings(&cfg["agents"][&agent]["channels"])
        .into_iter()
        .filter(|channel| {
            channel
                .strip_prefix("telegram.")
                .is_some_and(|a| cfg["channels"]["telegram"][a]["enabled"] == true)
        })
        .map(|channel| osom_integrations::TelegramChannel {
            username: space.telegram_usernames.get(&channel).cloned(),
            channel,
        })
        .collect();
    let saved = google::read_grant(&state.config, &id)?;
    let client = google::client_config(&state.config).ok();
    Ok(Json(Connections {
        choices: space.connections,
        telegram,
        google_available: client.is_some() && cfg["mcp"]["enabled"] != false,
        google_detached: saved.as_ref().is_some_and(|g| {
            g.agent != agent
                || client.as_ref().is_none_or(|c| c.client_id != g.client_id)
                || !has_mcp_bundle(&cfg, &agent, &g.binding)
        }),
        google: saved.filter(|g| g.agent == agent).map(|g| g.account),
        sign_in: google::pending(&state.integrations, &id, &agent, &token),
    }))
}

#[cfg(test)]
mod tests;
