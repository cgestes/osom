use super::*;
use osom_integrations::{TelegramChannel, TelegramHealth, VerifiedBot};
use serde::Deserialize;
use std::collections::BTreeMap;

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

/// With no explicit channel bindings, ZeroClaw routes enabled channels to its default agent.
fn implicit_owner(cfg: &Value) -> Option<&str> {
    let agents = cfg["agents"].as_object()?;
    if agents
        .values()
        .any(|row| !strings(&row["channels"]).is_empty())
    {
        return None;
    }
    agents
        .get("default")
        .filter(|a| a["enabled"] != false)
        .map(|_| "default")
        .or_else(|| {
            agents
                .iter()
                .filter(|(_, a)| a["enabled"] != false)
                .map(|(k, _)| k.as_str())
                .min()
        })
}

pub(super) fn inventory(
    cfg: &Value,
    agent: &str,
    registry: &Value,
    usernames: &BTreeMap<String, String>,
) -> Vec<TelegramChannel> {
    let assigned = strings(&cfg["agents"][agent]["channels"]);
    let implicit = implicit_owner(cfg) == Some(agent);
    let mut channels: BTreeMap<_, _> = assigned
        .iter()
        .filter(|name| name.starts_with("telegram."))
        .map(|name| (name.clone(), None))
        .collect();
    // The config snapshot also works on older gateways and while a listener is down.
    if let Some(aliases) = cfg["channels"]["telegram"].as_object() {
        for (alias, row) in aliases {
            let name = format!("telegram.{alias}");
            let enabled = row["enabled"] == true;
            if assigned.contains(&name) || (implicit && enabled) {
                channels.insert(name, Some((enabled, None)));
            }
        }
    }
    // The registry reports ownership even when the serialized channel config is incomplete.
    for row in registry["channels"].as_array().into_iter().flatten() {
        let Some(name) = row["name"].as_str().filter(|s| s.starts_with("telegram.")) else {
            continue;
        };
        let enabled = row["enabled"] == true;
        let owned = row["owning_agent"].as_str().map_or_else(
            || assigned.iter().any(|a| a == name) || (implicit && enabled),
            |owner| owner == agent,
        );
        if owned {
            channels.insert(
                name.to_owned(),
                Some((enabled, row["telegram_bot_id"].as_u64())),
            );
        } else {
            channels.remove(name);
        }
    }
    channels
        .into_iter()
        .filter(|(name, _)| check_owner(cfg, agent, name).is_ok())
        .map(|(channel, state)| {
            let (enabled, bot_id) = state.unwrap_or_default();
            let key = bot_id.map(|id| format!("telegram.osom_bot_{id}"));
            TelegramChannel {
                username: usernames.get(key.as_ref().unwrap_or(&channel)).cloned(),
                channel,
                bot_id,
                enabled,
                unconfirmed: state.is_none(),
            }
        })
        .collect()
}

/// Resolve the verified Telegram ID against ZeroClaw's configured aliases.
/// An old gateway can mask the only evidence of a legacy bot's identity.
/// Refuse an ambiguous addition before it can start a duplicate listener.
fn configured_channel(
    cfg: &Value,
    registry: &Value,
    agent: &str,
    bot: &VerifiedBot,
) -> ApiResult<Option<String>> {
    let id = bot
        .channel
        .strip_prefix("telegram.osom_bot_")
        .and_then(|id| id.parse::<u64>().ok());
    let rows = registry["channels"].as_array().ok_or_else(|| {
        fail(
            StatusCode::BAD_GATEWAY,
            "ZeroClaw could not list its configured Telegram bots.",
        )
    })?;
    let mut ids = BTreeMap::new();
    if let Some(aliases) = cfg["channels"]["telegram"].as_object() {
        for (alias, row) in aliases {
            if row["enabled"] == true || row["bot_token"].as_str().is_some_and(|s| !s.is_empty()) {
                ids.insert(format!("telegram.{alias}"), None);
            }
        }
    }
    for row in rows {
        let Some(name) = row["name"].as_str().filter(|n| n.starts_with("telegram.")) else {
            continue;
        };
        let reported = row["telegram_bot_id"].as_u64().filter(|id| *id != 0);
        if reported.is_some() || row["enabled"] == true {
            ids.insert(name.to_owned(), reported);
        }
        if reported.is_some()
            && reported == id
            && row["owning_agent"]
                .as_str()
                .is_some_and(|owner| owner != agent)
        {
            return Err(fail(
                StatusCode::CONFLICT,
                "This bot belongs to another space agent.",
            ));
        }
    }
    if ids.values().any(Option::is_none) {
        return Err(fail(
            StatusCode::CONFLICT,
            "ZeroClaw could not identify a configured Telegram bot. Use Test chat for an assigned bot. To connect by token, rebuild ZeroClaw with the Osom build script and check the channel’s token.",
        ));
    }
    if ids.get(&bot.channel).is_some_and(|stored| *stored != id) {
        return Err(fail(
            StatusCode::CONFLICT,
            "The Telegram channel for this bot ID already contains a different bot. Review it in ZeroClaw.",
        ));
    }
    let mut matches = ids
        .into_iter()
        .filter(|(_, stored)| *stored == id)
        .map(|(name, _)| name);
    let found = matches.next();
    if matches.next().is_some() {
        return Err(fail(
            StatusCode::CONFLICT,
            "This bot has multiple channels in ZeroClaw. Keep one channel for the bot before connecting it.",
        ));
    }
    check_owner(cfg, agent, found.as_ref().unwrap_or(&bot.channel))?;
    if found.is_some() && implicit_owner(cfg).is_some_and(|owner| owner != agent) {
        return Err(fail(
            StatusCode::CONFLICT,
            "This bot belongs to another space agent.",
        ));
    }
    Ok(found)
}

/// The first explicit agent binding switches ZeroClaw out of its legacy
/// routing mode. Give existing enabled channels to their previous owner in
/// the same update as binding the bot.
fn bind_channel(
    cfg: &Value,
    registry: &Value,
    agent: &str,
    channel: &str,
) -> ApiResult<Vec<Value>> {
    let Some(fallback) = implicit_owner(cfg) else {
        return Ok(change_list(
            agent,
            "channels",
            strings(&cfg["agents"][agent]["channels"]),
            channel,
            true,
        ));
    };
    let rows = registry["channels"].as_array().ok_or_else(|| {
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
    let mut bot = verify_token(&state, body.token.trim()).await?;
    let registry = gateway(&state, &device, Method::GET, "/api/channels", None).await?;
    if let Some(channel) = configured_channel(&cfg, &registry, &agent, &bot)? {
        bot.channel = channel;
    }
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
    let channels = gateway(&state, &device, Method::GET, "/api/channels", None).await?;
    if !inventory(&cfg, &agent, &channels, &BTreeMap::new())
        .iter()
        .any(|bot| bot.channel == *channel)
    {
        return Err(fail(
            StatusCode::NOT_FOUND,
            "This bot is not connected to this space.",
        ));
    }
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
    let registry = gateway(&state, &device, Method::GET, "/api/channels", None).await?;
    if let Some(channel) = configured_channel(&cfg, &registry, &agent, &verified)? {
        let assigned = inventory(&cfg, &agent, &registry, &BTreeMap::new());
        if !assigned
            .iter()
            .any(|bot| bot.channel == channel && bot.enabled)
        {
            return Err(fail(
                StatusCode::CONFLICT,
                "This bot already has a channel in ZeroClaw. Enable it and assign it to this space’s agent to use it here.",
            ));
        }
        gateway(&state, &device, Method::POST, "/api/channels/bind", Some(json!({
            "channel_type": "telegram", "alias": &channel["telegram.".len()..], "identity": peer,
            "space_bot": {"agent": agent, "token": token},
        }))).await?;
        return remember_bot(&state, &id, &agent, &channel, verified).await;
    }
    let channel = verified.channel.clone();
    let alias = channel.trim_start_matches("telegram.");
    let channels = strings(&cfg["agents"][&agent]["channels"]);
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
    let mut ops = bind_channel(&cfg, &registry, &agent, &channel)?;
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
    remember_bot(&state, &id, &agent, &channel, verified).await
}

async fn remember_bot(
    state: &AppState,
    id: &str,
    agent: &str,
    channel: &str,
    verified: VerifiedBot,
) -> ApiResult<Json<Value>> {
    update_choices(state, id, agent, |s| {
        s.connections.telegram = true;
        s.telegram_usernames
            .insert(verified.channel, verified.username.clone());
    })
    .await?;
    Ok(Json(
        json!({"channel":channel, "username":verified.username}),
    ))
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
