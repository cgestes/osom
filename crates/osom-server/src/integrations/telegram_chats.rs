//! The names of the Telegram groups a space's bots are in.
//!
//! ZeroClaw keeps no group titles: its sessions carry only the chat id. So
//! the server asks Telegram (`getChat`) with each of the space's bots
//! (`bot_api`). Only the titles reach the app.
use super::*;
use futures_util::stream::{self, StreamExt};
use osom_integrations::TelegramChat;
use serde::Deserialize;
use std::collections::HashSet;

/// The most groups one request looks up.
const MAX_CHATS: usize = 100;
/// Lookups in flight at once, well under Telegram's limits.
const AT_ONCE: usize = 8;

#[derive(Deserialize)]
pub(super) struct Lookup {
    chats: Vec<String>,
}

/// Look up groups by chat id, with every Telegram bot of the space's agent.
pub(super) async fn chats(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<Lookup>,
) -> ApiResult<Json<Vec<TelegramChat>>> {
    let mut seen = HashSet::new();
    let mut chats: Vec<String> = Vec::new();
    for chat in body.chats.iter().map(|c| c.trim()) {
        // Groups only: a private chat's id is a person's.
        if !chat.parse::<i64>().is_ok_and(|n| n < 0) {
            return Err(fail(StatusCode::BAD_REQUEST, "Only Telegram groups can be looked up."));
        }
        if seen.insert(chat) {
            chats.push(chat.to_owned());
        }
        if chats.len() > MAX_CHATS {
            return Err(fail(StatusCode::BAD_REQUEST, "Too many groups to look up at once."));
        }
    }
    let bots = bot_api::space_bots(&state, &id, &device).await?;
    let channels: Vec<&str> = bots.iter().filter(|bot| bot.enabled).map(|bot| bot.channel.as_str()).collect();
    if channels.is_empty() {
        return Err(fail(StatusCode::CONFLICT, "This space has no Telegram bot."));
    }
    let tokens: Vec<String> = bot_api::bot_tokens(&state.config.get().zeroclaw.dir(), &channels).into_iter().map(|(_, token)| token).collect();
    if tokens.is_empty() {
        return Err(fail(
            StatusCode::CONFLICT,
            "Osom couldn't read the bot's token in ZeroClaw's config, so it can't ask Telegram for group names.",
        ));
    }
    let (state, tokens) = (&state, &tokens);
    let found = stream::iter(chats)
        .map(|chat| async move { look_up(state, tokens, chat).await })
        .buffered(AT_ONCE)
        .collect()
        .await;
    Ok(Json(found))
}

/// One group, as the first bot that is in it sees it.
async fn look_up(state: &AppState, tokens: &[String], chat: String) -> TelegramChat {
    let mut unsure = false;
    for token in tokens {
        match get_chat(state, token, &chat).await {
            Ok(Some(title)) => return TelegramChat { chat_id: chat, title: Some(title), left: false },
            Ok(None) => {}
            Err(()) => unsure = true,
        }
    }
    TelegramChat { chat_id: chat, title: None, left: !unsure }
}

/// The group's title, `None` when Telegram says this bot can't see it, and
/// an error when Telegram didn't answer.
async fn get_chat(state: &AppState, token: &str, chat: &str) -> Result<Option<String>, ()> {
    let id: i64 = chat.parse().map_err(|_| ())?;
    let reply = bot_api::call(state, token, "getChat", &json!({ "chat_id": id }), None).await?;
    match reply.status {
        // "chat not found", or "bot was kicked from the group".
        StatusCode::BAD_REQUEST | StatusCode::FORBIDDEN => Ok(None),
        status if status.is_success() => {
            let title = reply.body["result"]["title"].as_str().map(str::trim).filter(|t| !t.is_empty());
            title.map(|t| Some(t.to_owned())).ok_or(())
        }
        _ => Err(()),
    }
}
