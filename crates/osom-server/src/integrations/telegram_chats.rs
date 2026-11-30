//! The names of the Telegram groups a space's bots are in.
//!
//! ZeroClaw keeps no group titles: its sessions carry only the chat id. So
//! the server asks Telegram (`getChat`) with each of the space's bots, whose
//! tokens it reads from ZeroClaw's `config.toml`. The tokens stay here; only
//! the titles reach the app.
use super::*;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use futures_util::stream::{self, StreamExt};
use osom_integrations::TelegramChat;
use serde::Deserialize;
use std::collections::BTreeMap;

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
    let mut chats: Vec<String> = Vec::new();
    for chat in body.chats.iter().map(|c| c.trim()) {
        // Groups only: a private chat's id is a person's.
        if !chat.parse::<i64>().is_ok_and(|n| n < 0) {
            return Err(fail(StatusCode::BAD_REQUEST, "Only Telegram groups can be looked up."));
        }
        if !chats.iter().any(|c| c == chat) {
            chats.push(chat.to_owned());
        }
    }
    if chats.len() > MAX_CHATS {
        return Err(fail(StatusCode::BAD_REQUEST, "Too many groups to look up at once."));
    }
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let registry = gateway(&state, &device, Method::GET, "/api/channels", None).await?;
    let bots: Vec<String> = telegram::inventory(&cfg, &agent, &registry, &BTreeMap::new())
        .into_iter()
        .filter(|bot| bot.enabled)
        .map(|bot| bot.channel)
        .collect();
    if bots.is_empty() {
        return Err(fail(StatusCode::CONFLICT, "This space has no Telegram bot."));
    }
    let tokens = bot_tokens(&state.config.get().zeroclaw.dir(), &bots);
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
    let response = state
        .integrations
        .http
        .post(format!("{}/bot{token}/getChat", state.integrations.telegram_api))
        .json(&json!({ "chat_id": id }))
        .send()
        .await
        .map_err(|_| ())?;
    match response.status() {
        // "chat not found", or "bot was kicked from the group".
        StatusCode::BAD_REQUEST | StatusCode::FORBIDDEN => Ok(None),
        status if status.is_success() => {
            let body: Value = response.json().await.map_err(|_| ())?;
            let title = body["result"]["title"].as_str().map(str::trim).filter(|t| !t.is_empty());
            title.map(|t| Some(t.to_owned())).ok_or(())
        }
        _ => Err(()),
    }
}

/// The tokens of `channels` (`telegram.<alias>`) in ZeroClaw's
/// `config.toml` in `dir`: as written, or opened with ZeroClaw's
/// `.secret_key` beside it when ZeroClaw encrypted them. A token that can't
/// be read is left out.
pub(super) fn bot_tokens(dir: &std::path::Path, channels: &[String]) -> Vec<String> {
    let Some(cfg) = std::fs::read_to_string(dir.join("config.toml")).ok().and_then(|t| t.parse::<toml::Table>().ok()) else {
        return Vec::new();
    };
    let key = std::fs::read_to_string(dir.join(".secret_key"))
        .ok()
        .and_then(|hex| <[u8; 32]>::try_from(decode_hex(hex.trim())?).ok());
    channels
        .iter()
        .filter_map(|channel| {
            let alias = channel.strip_prefix("telegram.")?;
            let stored = cfg.get("channels")?.get("telegram")?.get(alias)?.get("bot_token")?.as_str()?;
            reveal(stored, key.as_ref())
        })
        .filter(|token| is_token(token))
        .collect()
}

/// A secret as ZeroClaw writes it: `enc2:` and the hex of a 12-byte nonce
/// and its ChaCha20-Poly1305 ciphertext under the install key, or the plain
/// value. Its older `enc:` cipher and 1Password references (`op://`) aren't
/// read.
fn reveal(stored: &str, key: Option<&[u8; 32]>) -> Option<String> {
    let Some(hex) = stored.strip_prefix("enc2:") else {
        return (!stored.starts_with("enc:") && !stored.starts_with("op://")).then(|| stored.to_owned());
    };
    let blob = decode_hex(hex)?;
    if blob.len() <= 12 {
        return None;
    }
    let (nonce, sealed) = blob.split_at(12);
    let cipher = ChaCha20Poly1305::new_from_slice(key?).ok()?;
    String::from_utf8(cipher.decrypt(Nonce::from_slice(nonce), sealed).ok()?).ok()
}

/// A bot token's shape (`<bot id>:<secret>`), checked before it goes in a URL.
fn is_token(token: &str) -> bool {
    token.split_once(':').is_some_and(|(id, secret)| {
        !id.is_empty()
            && id.bytes().all(|c| c.is_ascii_digit())
            && !secret.is_empty()
            && secret.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    })
}

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if hex.len() % 2 != 0 {
        return None;
    }
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()).collect()
}
