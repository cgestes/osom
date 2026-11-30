//! What the people who can chat with a space's bots are called. ZeroClaw
//! lists a person by username or numeric user ID, and Telegram tells a
//! person's name only to a bot they started (`getChat`). So the gateway asks
//! while it holds a bot's token: on the Start tap, on Connect, and on Show
//! names. It never keeps the token.
//!
//! The names are kept beside the settings, in the owner-only folder git
//! ignores (`server.toml.connections-private/telegram-names.json`), by space
//! and then by ID. Telegram can give them again, so a file that can't be read
//! counts as empty.
use super::*;
use crate::config::ConfigStore;
use osom_integrations::{TelegramChannel, TelegramName, is_telegram_id, osom_bot_id};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// How many people one lookup asks Telegram about.
const MAX_LOOKUPS: usize = 30;
/// How long Telegram has to answer for one person.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);
/// Telegram's longest name.
const MAX_NAME: usize = 64;

type Names = BTreeMap<String, TelegramName>;

/// Where the names are kept, in the private folder.
const NAMES_FILE: &str = "telegram-names.json";

/// A Telegram `User`, or the private `Chat` with one, as a name. `None`
/// when it has neither a name nor a username. Control and text-direction
/// characters are dropped, so a name can't reorder the text around it.
pub(super) fn name_of(user: &Value) -> Option<TelegramName> {
    let shown = |c: &char| {
        !c.is_control()
            && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let field = |key: &str| -> String {
        let text = user[key].as_str().unwrap_or_default();
        text.chars()
            .filter(shown)
            .take(MAX_NAME)
            .collect::<String>()
            .trim()
            .to_owned()
    };
    let username = Some(field("username"))
        .filter(|u| !u.is_empty() && u.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
    let name = TelegramName {
        first: field("first_name"),
        last: field("last_name"),
        username,
    };
    name.display().map(|_| name)
}

/// Ask Telegram, as the bot with `token`, what the numeric `ids` are called.
/// An ID Telegram doesn't name (that person never started the bot) is left out.
pub(super) async fn look_up(
    state: &AppState,
    token: &str,
    ids: impl IntoIterator<Item = String>,
) -> Names {
    let ids: BTreeSet<u64> = ids
        .into_iter()
        .filter(|id| is_telegram_id(id))
        .filter_map(|id| id.trim().parse().ok())
        .collect();
    let asks = ids.into_iter().take(MAX_LOOKUPS).map(|id| async move {
        let reply = bot_api::call(state, token, "getChat", &json!({ "chat_id": id }), Some(LOOKUP_TIMEOUT)).await.ok()?;
        let chat = &reply.body["result"];
        let private = reply.status.is_success()
            && reply.body["ok"] == true
            && chat["type"] == "private"
            && chat["id"].as_u64() == Some(id);
        Some((id.to_string(), name_of(chat).filter(|_| private)?))
    });
    futures_util::future::join_all(asks)
        .await
        .into_iter()
        .flatten()
        .collect()
}

fn read_all(store: &ConfigStore) -> BTreeMap<String, Names> {
    let bytes = private_store::path(store, NAMES_FILE).and_then(|path| std::fs::read(path).ok());
    bytes
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The names kept for the space `id`.
pub(super) fn read(store: &ConfigStore, id: &str) -> Names {
    read_all(store).remove(id).unwrap_or_default()
}

/// Keep `found` for the space `id`, and forget whoever is no longer
/// `listed`. Names are a nicety: a failed write loses only what Telegram can
/// give again, so it is not an error.
fn keep(store: &ConfigStore, id: &str, listed: &BTreeSet<String>, found: Names) {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Some(path) = private_store::path(store, NAMES_FILE) else {
        return;
    };
    let _writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read_all(store);
    let names = all.entry(id.to_owned()).or_default();
    let before = names.clone();
    names.extend(found);
    names.retain(|person, _| listed.contains(person));
    if *names == before {
        return;
    }
    if names.is_empty() {
        all.remove(id);
    }
    let _ = private_store::write(&path, &all);
}

/// Forget the name of `person` on `channel`, or of everyone on it when
/// `person` is `None`, once `cfg` (`agent`'s config before the change) no
/// longer lists them with another of the space's bots.
pub(super) fn forget(state: &AppState, id: &str, cfg: &Value, agent: &str, channel: &str, person: Option<&str>) {
    let listed: BTreeSet<String> = telegram::inventory(cfg, agent, &Value::Null, &BTreeMap::new())
        .into_iter()
        .flat_map(|bot| {
            let gone = bot.channel == channel;
            bot.people
                .into_iter()
                .filter(move |p| !(gone && person.is_none_or(|x| p.eq_ignore_ascii_case(x))))
        })
        .collect();
    keep(&state.config, id, &listed, Names::new());
}

/// Each bot's people with the names kept for them.
pub(super) fn attach(bots: &mut [TelegramChannel], names: &Names) {
    for bot in bots {
        bot.names = bot
            .people
            .iter()
            .filter_map(|p| Some((p.clone(), names.get(p)?.clone())))
            .collect();
    }
}

/// After `peer` was let in to chat with the bot in `done` (the reply to
/// Connect): ask Telegram what that bot's people are called, keep it, and
/// add `peer`'s name to the reply. `known` is what the Start tap already
/// said about `peer`. The bot is connected either way: names don't fail it.
/// Runs after the change is made, outside `changes`.
pub(super) async fn after_bind(
    state: &AppState,
    id: &str,
    device: &Token,
    token: &str,
    peer: &str,
    known: Option<TelegramName>,
    Json(mut done): Json<Value>,
) -> Json<Value> {
    let peer = peer.trim().trim_start_matches('@').to_owned();
    let mut found: Names = known.into_iter().map(|name| (peer.clone(), name)).collect();
    if let Ok((agent, cfg)) = config_for(state, id, device).await {
        let bots = telegram::inventory(&cfg, &agent, &Value::Null, &BTreeMap::new());
        let channel = done["channel"].as_str().unwrap_or_default();
        let unknown: Vec<String> = bots
            .iter()
            .filter(|b| b.channel == channel)
            .flat_map(|b| b.people.iter().filter(|p| !found.contains_key(*p)).cloned())
            .collect();
        found.extend(look_up(state, token, unknown).await);
        let listed: BTreeSet<String> = bots.into_iter().flat_map(|b| b.people).collect();
        keep(&state.config, id, &listed, found.clone());
    }
    if let Some(name) = found.remove(&peer) {
        done["name"] = json!(name);
    }
    Json(done)
}

#[derive(Deserialize)]
pub(super) struct LookUp {
    channel: String,
    token: String,
}

/// `POST …/telegram/people/names`: with `channel`'s bot token, ask Telegram
/// what the people who can chat with that bot are called. Answers the names
/// it found, by ID. The token serves this request only.
pub(super) async fn names(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<LookUp>,
) -> ApiResult<Json<Names>> {
    let token = body.token.trim();
    let bots = bot_api::space_bots(&state, &id, &device).await?;
    let bot = bots
        .iter()
        .find(|b| b.channel == body.channel)
        .ok_or_else(|| {
            fail(
                StatusCode::NOT_FOUND,
                "This bot is not connected to this space.",
            )
        })?;
    let verified = telegram::verify_token(&state, token).await?;
    let token_bot = osom_bot_id(&verified.channel);
    if verified.channel != bot.channel && (bot.bot_id.is_none() || bot.bot_id != token_bot) {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "This token belongs to another bot. Copy this bot's token from BotFather.",
        ));
    }
    let found = look_up(&state, token, bot.people.clone()).await;
    let listed: BTreeSet<String> = bots.iter().flat_map(|b| b.people.iter().cloned()).collect();
    keep(&state.config, &id, &listed, found.clone());
    Ok(Json(found))
}
