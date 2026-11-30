use super::*;
use osom_integrations::{TelegramChannel, TelegramClaim, TelegramHealth, TelegramName, VerifiedBot, telegram_person};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::time::Instant;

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

/// The peer groups that let people chat with `channel`: its own
/// `telegram_<alias>` group, and any other group naming the channel.
fn peer_groups<'a>(cfg: &'a Value, channel: &'a str) -> impl Iterator<Item = (&'a String, &'a Value)> + 'a {
    let own = format!("telegram_{}", channel.trim_start_matches("telegram."));
    cfg["peer_groups"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(move |(key, row)| row["channel"] == channel || **key == own)
}

/// Who may chat with `channel`, as written in its peer groups.
fn people(cfg: &Value, channel: &str) -> Vec<String> {
    let mut people: Vec<String> = peer_groups(cfg, channel).flat_map(|(_, row)| strings(&row["external_peers"])).collect();
    people.sort();
    people.dedup();
    people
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
                people: people(cfg, &channel),
                names: BTreeMap::new(),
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

pub(super) async fn verify_token(state: &AppState, token: &str) -> ApiResult<VerifiedBot> {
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
    let _guard = state.integrations.changes.lock().await;
    bind_bot(&state, &id, &device, body.token.trim(), peer, None).await
}

/// Give the space's agent this bot, and let `peer` (a username or numeric
/// ID) chat with it: a new channel, or a person added to the bot's existing
/// channel, its token updated. Then ask Telegram what the bot's people are
/// called; `known` is what the Start tap said about `peer`. The caller holds
/// `changes`.
async fn bind_bot(
    state: &AppState,
    id: &str,
    device: &Token,
    token: &str,
    peer: &str,
    known: Option<TelegramName>,
) -> ApiResult<Json<Value>> {
    let (state, id, device) = (state.clone(), id.to_owned(), device.clone());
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
        let done = remember_bot(&state, &id, &agent, &channel, verified).await?;
        return Ok(telegram_names::after_bind(&state, &id, &agent, &device, token, peer, known, done).await);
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
    let done = remember_bot(&state, &id, &agent, &channel, verified).await?;
    Ok(telegram_names::after_bind(&state, &id, &agent, &device, token, peer, known, done).await)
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
    telegram_names::forget_unlisted(&state, &id, &telegram_names::listed_without(&cfg, &agent, &body.channel, None));
    update_choices(&state, &id, &agent, |s| {
        s.telegram_usernames.remove(&body.channel);
        s.connections.telegram = !s.telegram_usernames.is_empty();
    })
    .await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub(super) struct RemovePerson {
    channel: String,
    person: String,
}

/// `POST …/telegram/people/remove`: stop one person from chatting with one
/// of the space's bots. The bot and everyone else stay.
pub(super) async fn remove_person(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<RemovePerson>,
) -> ApiResult<Json<Value>> {
    let _guard = state.integrations.changes.lock().await;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let registry = gateway(&state, &device, Method::GET, "/api/channels", None).await?;
    if !inventory(&cfg, &agent, &registry, &BTreeMap::new()).iter().any(|bot| bot.channel == body.channel) {
        return Err(fail(StatusCode::NOT_FOUND, "This bot is not connected to this space."));
    }
    let mut ops = Vec::new();
    for (key, row) in peer_groups(&cfg, &body.channel) {
        let peers = strings(&row["external_peers"]);
        let kept: Vec<_> = peers.iter().filter(|p| !p.eq_ignore_ascii_case(&body.person)).cloned().collect();
        if kept.len() != peers.len() {
            let path = format!("/peer_groups/{key}/external_peers");
            ops.push(json!({"op":"test","path":&path,"value":peers}));
            ops.push(field(path, kept));
        }
    }
    if ops.is_empty() {
        return Err(fail(StatusCode::NOT_FOUND, "This person can't chat with this bot."));
    }
    apply(&state, &device, ops).await?;
    telegram_names::forget_unlisted(&state, &id, &telegram_names::listed_without(&cfg, &agent, &body.channel, Some(&body.person)));
    Ok(Json(json!({})))
}

/// How long a one-time Start link waits for its tap.
const CLAIM_TTL: Duration = Duration::from_secs(600);
/// How long one `getUpdates` call waits for a message.
const POLL: Duration = Duration::from_secs(15);

/// A one-time Start link for a bot ZeroClaw does not run yet. Until someone
/// sends `/start <code>`, the gateway reads the bot's messages itself (a bot
/// has one reader at a time), then gives the bot to the space's agent with
/// that sender allowed by numeric ID. The token stays in memory.
pub(super) struct Claim {
    code: String,
    link: String,
    expires: Instant,
    stage: ClaimStage,
}

#[derive(Clone)]
enum ClaimStage {
    Waiting,
    Connected { channel: String, username: String, person: String },
    Failed(String),
}

impl Claim {
    fn view(&self) -> TelegramClaim {
        match &self.stage {
            ClaimStage::Waiting if self.expires <= Instant::now() => TelegramClaim::Expired,
            ClaimStage::Waiting => TelegramClaim::Waiting {
                link: self.link.clone(),
                expires_in: self.expires.saturating_duration_since(Instant::now()).as_secs(),
            },
            ClaimStage::Connected { channel, username, person } => TelegramClaim::Connected {
                channel: channel.clone(),
                username: username.clone(),
                person: person.clone(),
            },
            ClaimStage::Failed(message) => TelegramClaim::Failed { message: message.clone() },
        }
    }
}

/// `POST …/telegram/claim`: verify the token and start a one-time Start link.
pub(super) async fn start_claim(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<BotToken>,
) -> ApiResult<Json<TelegramClaim>> {
    let token = body.token.trim().to_owned();
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let bot = verify_token(&state, &token).await?;
    let registry = gateway(&state, &device, Method::GET, "/api/channels", None).await?;
    if configured_channel(&cfg, &registry, &agent, &bot)?.is_some() {
        return Err(fail(
            StatusCode::CONFLICT,
            "ZeroClaw already runs this bot, so it can't wait for a Start here. Enter the person's Telegram username instead.",
        ));
    }
    let code = google::random();
    let claim = Claim {
        link: format!("https://t.me/{}?start={code}", bot.username),
        code: code.clone(),
        expires: Instant::now() + CLAIM_TTL,
        stage: ClaimStage::Waiting,
    };
    let view = claim.view();
    {
        let mut claims = state.integrations.claims.lock().expect("Telegram claims");
        claims.retain(|_, c| c.expires > Instant::now());
        claims.insert((id.clone(), google::fingerprint(&device)), claim);
    }
    tokio::spawn(watch_for_start(state, id, device, token, code, bot));
    Ok(Json(view))
}

/// `GET …/telegram/claim`: where this device's Start link stands, if any.
pub(super) async fn claim_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
) -> ApiResult<Json<Option<TelegramClaim>>> {
    owner(&state.config.get(), &id)?;
    let claims = state.integrations.claims.lock().expect("Telegram claims");
    Ok(Json(claims.get(&(id, google::fingerprint(&device))).map(Claim::view)))
}

/// `POST …/telegram/claim/cancel`: stop waiting for a Start.
pub(super) async fn cancel_claim(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(_): Json<serde_json::Map<String, Value>>,
) -> ApiResult<Json<Value>> {
    state
        .integrations
        .claims
        .lock()
        .expect("Telegram claims")
        .remove(&(id, google::fingerprint(&device)));
    Ok(Json(json!({})))
}

/// The text of `/start <code>` from a person in a private chat: their numeric
/// ID and what Telegram calls them.
fn start_sender(message: &Value, code: &str) -> Option<(u64, Option<TelegramName>)> {
    let text = message["text"].as_str()?.trim();
    let (command, param) = text.split_once(' ')?;
    if message["chat"]["type"] != "private"
        || message["from"]["is_bot"] == true
        || command.split('@').next() != Some("/start")
        || param.trim() != code
    {
        return None;
    }
    let from = &message["from"];
    Some((from["id"].as_u64()?, telegram_names::name_of(from)))
}

async fn watch_for_start(state: AppState, id: String, device: Token, token: String, code: String, bot: VerifiedBot) {
    let key = (id.clone(), google::fingerprint(&device));
    let api = format!("{}/bot{token}", state.integrations.telegram_api);
    let set = |stage: ClaimStage| {
        if let Some(claim) = state.integrations.claims.lock().expect("Telegram claims").get_mut(&key)
            && claim.code == code
        {
            claim.stage = stage;
        }
    };
    let waiting = || {
        state.integrations.claims.lock().expect("Telegram claims").get(&key).is_some_and(|c| {
            c.code == code && matches!(c.stage, ClaimStage::Waiting) && c.expires > Instant::now()
        })
    };
    let mut offset = 0i64;
    while waiting() {
        let reply = state
            .integrations
            .http
            .post(format!("{api}/getUpdates"))
            .timeout(POLL + Duration::from_secs(10))
            .json(&json!({"offset": offset, "timeout": POLL.as_secs(), "allowed_updates": ["message"]}))
            .send()
            .await;
        let updates = match reply {
            Ok(r) if r.status() == StatusCode::CONFLICT => {
                set(ClaimStage::Failed(
                    "Something else reads this bot's messages (a webhook or another server). Enter the person's Telegram username instead.".into(),
                ));
                return;
            }
            Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
            _ => None,
        };
        let list = updates.as_ref().and_then(|u| u["result"].as_array()).cloned().unwrap_or_default();
        if list.is_empty() {
            // A long poll waits by itself; this only paces errors and quick replies.
            tokio::time::sleep(Duration::from_millis(300)).await;
            continue;
        }
        for update in list {
            offset = offset.max(update["update_id"].as_i64().unwrap_or(0) + 1);
            let Some((sender, name)) = start_sender(&update["message"], &code) else { continue };
            let person = name.as_ref().and_then(TelegramName::display).unwrap_or_else(|| telegram_person(&sender.to_string()));
            // Mark everything read, so ZeroClaw does not answer the code once it takes over.
            let _ = state
                .integrations
                .http
                .post(format!("{api}/getUpdates"))
                .json(&json!({"offset": offset, "timeout": 0}))
                .send()
                .await;
            let bound = {
                let _guard = state.integrations.changes.lock().await;
                bind_bot(&state, &id, &device, &token, &sender.to_string(), name).await
            };
            match bound {
                Ok(Json(done)) => {
                    let title = state.config.get().spaces.get(&id).map(|s| s.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| id.clone());
                    let _ = state
                        .integrations
                        .http
                        .post(format!("{api}/sendMessage"))
                        .json(&json!({"chat_id": sender, "text": format!("Hi! I'm the assistant of {title} in Osom. Ask me anything here.")}))
                        .send()
                        .await;
                    set(ClaimStage::Connected {
                        channel: done["channel"].as_str().unwrap_or(&bot.channel).to_owned(),
                        username: bot.username.clone(),
                        person,
                    });
                }
                Err(e) => set(ClaimStage::Failed(error_text(e).await)),
            }
            return;
        }
    }
}

/// The message of an `ApiError`, for a step that finished in the background.
async fn error_text(e: crate::api::ApiError) -> String {
    use axum::response::IntoResponse;
    let body = axum::body::to_bytes(e.into_response().into_body(), 64 * 1024).await.unwrap_or_default();
    serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "The bot couldn't be connected. Try again.".into())
}
