use super::*;
use osom_integrations::{TelegramHealth, VerifiedBot};
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Setup {
    token: String,
    identity: String,
}

fn identity(raw: &str) -> Option<&str> {
    let raw = raw.trim();
    let name = raw.strip_prefix('@').unwrap_or(raw);
    let numeric =
        name.parse::<u64>().is_ok_and(|n| n > 0) && name.bytes().all(|c| c.is_ascii_digit());
    let username = (5..=32).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
    (numeric || username).then_some(name)
}

fn check_owner(cfg: &Value, agent: &str, channel: &str) -> ApiResult<()> {
    if cfg["agents"]
        .as_object()
        .into_iter()
        .flatten()
        .any(|(other, row)| {
            other != agent
                && strings(&row["channels"])
                    .iter()
                    .any(|bound| bound == channel)
        })
    {
        return Err(fail(
            StatusCode::CONFLICT,
            "This bot is also assigned to another agent.",
        ));
    }
    Ok(())
}

/// The first explicit agent binding switches ZeroClaw out of its legacy
/// routing mode. Give existing enabled channels to their previous owner in
/// the same update as binding the bot.
async fn bind_channel(
    state: &AppState,
    device: &Token,
    cfg: &Value,
    agent: &str,
    channel: &str,
) -> ApiResult<Vec<Value>> {
    let agents = cfg["agents"].as_object().expect("validated owning agent");
    if agents
        .values()
        .any(|row| !strings(&row["channels"]).is_empty())
    {
        return Ok(change_list(
            agent,
            "channels",
            strings(&agents[agent]["channels"]),
            channel,
            true,
        ));
    }
    let fallback = if agents
        .get("default")
        .is_some_and(|row| row["enabled"] != false)
    {
        "default"
    } else {
        agents
            .iter()
            .filter(|(_, row)| row["enabled"] != false)
            .map(|(name, _)| name.as_str())
            .min()
            .unwrap_or(agent)
    };
    let configured = gateway(state, device, Method::GET, "/api/channels", None).await?;
    let rows = configured["channels"].as_array().ok_or_else(|| {
        fail(
            StatusCode::BAD_GATEWAY,
            "ZeroClaw did not return its channel list.",
        )
    })?;
    let mut legacy: Vec<String> = rows
        .iter()
        .filter(|row| row["enabled"] == true)
        .filter_map(|row| row["name"].as_str())
        .filter(|name| *name != channel)
        .map(str::to_string)
        .collect();
    legacy.sort();
    legacy.dedup();
    if fallback == agent {
        legacy.push(channel.to_string());
        return Ok(replace_list(agent, "channels", &[], legacy));
    }
    let mut ops = change_list(agent, "channels", vec![], channel, true);
    if !legacy.is_empty() {
        ops.extend(replace_list(fallback, "channels", &[], legacy));
    }
    Ok(ops)
}

#[derive(Deserialize)]
pub(super) struct BotToken {
    token: String,
}

async fn verify_token(state: &AppState, token: &str) -> ApiResult<VerifiedBot> {
    let Some((number, secret)) = token.split_once(':') else {
        return Err(invalid_token());
    };
    if number.is_empty()
        || !number.bytes().all(|c| c.is_ascii_digit())
        || !(20..=128).contains(&secret.len())
        || !secret
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err(invalid_token());
    }
    let response = state
        .integrations
        .http
        .post(format!(
            "{}/bot{token}/getMe",
            state.integrations.telegram_api
        ))
        .send()
        .await
        .map_err(|_| {
            fail(
                StatusCode::BAD_GATEWAY,
                "Telegram is unavailable. Try again.",
            )
        })?;
    if response.status().is_server_error() || response.status() == StatusCode::TOO_MANY_REQUESTS {
        return Err(fail(
            StatusCode::BAD_GATEWAY,
            "Telegram is unavailable. Try again.",
        ));
    }
    if !response.status().is_success() {
        return Err(invalid_token());
    }
    let bot: Value = response.json().await.map_err(|_| invalid_token())?;
    let me = &bot["result"];
    let bot_id = me["id"].as_u64().filter(|n| n.to_string() == number);
    let username = me["username"].as_str().filter(|s| {
        (1..=32).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    });
    let (Some(bot_id), Some(username)) = (bot_id, username) else {
        return Err(invalid_token());
    };
    if me["is_bot"] != true || bot["ok"] != true {
        return Err(invalid_token());
    }
    Ok(VerifiedBot {
        channel: format!("telegram.osom_bot_{bot_id}"),
        username: username.to_owned(),
    })
}

pub(super) async fn verify(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<BotToken>,
) -> ApiResult<Json<VerifiedBot>> {
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let bot = verify_token(&state, body.token.trim()).await?;
    check_owner(&cfg, &agent, &bot.channel)?;
    Ok(Json(bot))
}

#[derive(Deserialize)]
pub(super) struct Check {
    channel: String,
}

pub(super) async fn health(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    axum::extract::Query(query): axum::extract::Query<Check>,
) -> ApiResult<Json<TelegramHealth>> {
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let channel = &query.channel;
    if !channel.starts_with("telegram.")
        || !strings(&cfg["agents"][&agent]["channels"]).contains(channel)
    {
        return Err(fail(
            StatusCode::NOT_FOUND,
            "This bot is not connected to this space.",
        ));
    }
    let channels = gateway(&state, &device, Method::GET, "/api/channels", None).await?;
    let row = channels["channels"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["name"] == channel.as_str()));
    let health = match row.and_then(|r| r["status"].as_str()) {
        Some("active") => TelegramHealth::Listening,
        Some("inactive") => TelegramHealth::Inactive,
        Some("error") => TelegramHealth::Error,
        Some("not_compiled") => TelegramHealth::Unsupported,
        _ => TelegramHealth::Unknown,
    };
    Ok(Json(health))
}

pub(super) async fn connect(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<Setup>,
) -> ApiResult<Json<Value>> {
    let peer = identity(&body.identity).ok_or_else(|| {
        fail(
            StatusCode::BAD_REQUEST,
            "Enter your Telegram username or numeric user ID.",
        )
    })?;
    let token = body.token.trim();
    let _guard = state.integrations.changes.lock().await;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let verified = verify_token(&state, token).await?;
    if verified.is_bot_identity(peer) {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Enter your personal Telegram username or numeric ID. This identity belongs to the bot.",
        ));
    }
    let VerifiedBot { channel, username } = verified;
    let alias = channel.trim_start_matches("telegram.");
    let channels = strings(&cfg["agents"][&agent]["channels"]);
    check_owner(&cfg, &agent, &channel)?;
    let group = format!("telegram_{alias}");
    let groups = &cfg["peer_groups"];
    let own_group = &groups[&group];
    let applies = |row: &Value| row["channel"] == "telegram" || row["channel"] == channel;
    if groups.as_object().into_iter().flatten().any(|(_, row)| {
        applies(row)
            && strings(&row["ignore"]).iter().any(|p| {
                let denied = p.trim().trim_start_matches('@');
                denied == "*" || denied.eq_ignore_ascii_case(peer)
            })
    }) {
        return Err(fail(
            StatusCode::CONFLICT,
            "A Telegram peer group blocks this identity. Review it in ZeroClaw first.",
        ));
    }
    if strings(&own_group["external_peers"])
        .iter()
        .any(|p| p.trim() == "*")
        || (!own_group.is_null() && own_group["channel"] != channel)
        || groups.as_object().into_iter().flatten().any(|(key, row)| {
            key != &group && applies(row) && !strings(&row["external_peers"]).is_empty()
        })
    {
        return Err(fail(
            StatusCode::CONFLICT,
            "An existing Telegram peer group grants access to this bot. Review that group in ZeroClaw first.",
        ));
    }
    let root = format!("/channels/telegram/{alias}");
    let mut ops = bind_channel(&state, &device, &cfg, &agent, &channel).await?;
    let peer_path = format!("/peer_groups/{group}/external_peers");
    let mut peers = strings(&own_group["external_peers"]);
    if own_group.is_object() {
        ops.push(json!({"op":"test", "path":&peer_path, "value": &peers}));
    }
    if !channels.contains(&channel) {
        peers.clear();
    }
    if !peers.iter().any(|p| p.eq_ignore_ascii_case(peer)) {
        peers.push(peer.to_owned());
    }
    ops.extend([
        field(format!("{root}/bot_token"), token),
        field(format!("{root}/enabled"), true),
        field(format!("/peer_groups/{group}/channel"), &channel),
        field(peer_path, peers),
    ]);
    apply(&state, &device, ops).await?;
    update_choices(&state, &id, &agent, |s| {
        s.connections.telegram = true;
        s.telegram_usernames
            .insert(channel.clone(), username.clone());
    })
    .await?;
    Ok(Json(json!({"username":username})))
}

fn invalid_token() -> crate::api::ApiError {
    fail(
        StatusCode::BAD_REQUEST,
        "Telegram could not verify this bot token. Copy it again from BotFather.",
    )
}

#[derive(Deserialize)]
pub(super) struct Remove {
    channel: String,
}

pub(super) async fn disconnect(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<Remove>,
) -> ApiResult<Json<Value>> {
    let _guard = state.integrations.changes.lock().await;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let channels = strings(&cfg["agents"][&agent]["channels"]);
    let alias = body
        .channel
        .strip_prefix("telegram.osom_bot_")
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| {
            fail(
                StatusCode::BAD_REQUEST,
                "Only bots added here can be disconnected here.",
            )
        })?;
    if !channels.contains(&body.channel) {
        return Err(fail(
            StatusCode::NOT_FOUND,
            "This bot is not assigned to this space.",
        ));
    }
    check_owner(&cfg, &agent, &body.channel)?;
    let mut ops = change_list(&agent, "channels", channels, &body.channel, false);
    ops.extend([
        field(
            format!("/channels/telegram/osom_bot_{alias}/enabled"),
            false,
        ),
        json!({"op":"remove","path":format!("/channels/telegram/osom_bot_{alias}/bot_token")}),
        field(
            format!("/peer_groups/telegram_osom_bot_{alias}/external_peers"),
            Vec::<String>::new(),
        ),
    ]);
    apply(&state, &device, ops).await?;
    update_choices(&state, &id, &agent, |s| {
        s.telegram_usernames.remove(&body.channel);
        s.connections.telegram = !s.telegram_usernames.is_empty();
    })
    .await?;
    Ok(Json(json!({})))
}
