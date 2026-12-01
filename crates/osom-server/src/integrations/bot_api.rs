//! Calling Telegram's Bot API as one of a space's bots.
//!
//! ZeroClaw masks a bot's token in `GET /api/config`, so the tokens are read
//! from its `config.toml`, opened with the `.secret_key` beside it when
//! ZeroClaw encrypted them. They stay in the server: only what Telegram
//! answers reaches the app.
use super::*;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use osom_integrations::TelegramChannel;

/// A bot token's shape (`<bot id>:<secret>`), checked before it goes in a URL.
pub(super) fn token_shape(token: &str) -> bool {
    token.split_once(':').is_some_and(|(id, secret)| {
        !id.is_empty()
            && id.bytes().all(|c| c.is_ascii_digit())
            && (20..=128).contains(&secret.len())
            && secret.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    })
}

/// The Telegram bots of the space `id`'s agent, as `telegram::inventory`
/// lists them, enabled or not.
pub(super) async fn space_bots(state: &AppState, id: &str, device: &Token) -> ApiResult<Vec<TelegramChannel>> {
    let ((agent, cfg), registry) = tokio::try_join!(
        config_for(state, id, device),
        gateway(state, device, Method::GET, "/api/channels", None)
    )?;
    let config = state.config.get();
    let space = owner(&config, id)?;
    let mut bots = telegram::inventory(&cfg, &agent, &registry, &space.telegram_usernames);
    note_owners(&mut bots, space);
    Ok(bots)
}

/// Who connected each of `bots`, as `space` noted it.
pub(super) fn note_owners(bots: &mut [TelegramChannel], space: &crate::config::SpaceConfig) {
    for bot in bots {
        bot.connected_by = space.telegram_owners.get(bot.channel.as_str()).cloned();
    }
}

/// The channels of the `bots` that are on in ZeroClaw; none when there is
/// no bot. When there are bots but each is turned off, an error that says
/// so and where to turn one on.
pub(super) fn enabled_channels(bots: &[TelegramChannel]) -> ApiResult<Vec<&str>> {
    let on: Vec<&str> = bots.iter().filter(|bot| bot.enabled).map(|bot| bot.channel.as_str()).collect();
    match bots {
        [] => Ok(on),
        [bot] if on.is_empty() => Err(fail(
            StatusCode::CONFLICT,
            format!(
                "{} is turned off in ZeroClaw. Turn it on there (enabled = true under [channels.telegram.{}] in its config.toml), then try again.",
                bot.display_name(),
                bot.channel.alias(),
            ),
        )),
        _ if on.is_empty() => Err(fail(
            StatusCode::CONFLICT,
            "This space's Telegram bots are all turned off in ZeroClaw. Turn one on there (enabled = true under its [channels.telegram.<name>] in its config.toml), then try again.",
        )),
        _ => Ok(on),
    }
}

/// Each of `channels` (`telegram.<alias>`) with its token in ZeroClaw's
/// `config.toml` in `dir`: as written, or opened with ZeroClaw's
/// `.secret_key` beside it when ZeroClaw encrypted them. A channel whose
/// token can't be read is left out. The files are read once.
pub(super) fn bot_tokens(dir: &std::path::Path, channels: &[&str]) -> Vec<(String, String)> {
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
            let token = reveal(stored, key.as_ref()).filter(|t| token_shape(t))?;
            Some((channel.to_string(), token))
        })
        .collect()
}

/// A secret as ZeroClaw writes it: `enc2:` and the hex of a 12-byte nonce
/// and its ChaCha20-Poly1305 ciphertext under the install key, or the plain
/// value. Its older `enc:` cipher and 1Password references (`op://`) aren't
/// read.
pub(super) fn reveal(stored: &str, key: Option<&[u8; 32]>) -> Option<String> {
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

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if hex.len() % 2 != 0 {
        return None;
    }
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()).collect()
}

/// Telegram's answer to one call: its status, and its body (`null` when it
/// isn't JSON).
pub(super) struct Reply {
    pub status: StatusCode,
    pub body: Value,
}

/// Call the Bot API's `method` as the bot with `token`. `Err` when Telegram
/// didn't answer: the error names the URL, and so the token, so only the
/// failure is kept.
pub(super) async fn call(state: &AppState, token: &str, method: &str, body: &Value, timeout: Option<Duration>) -> Result<Reply, ()> {
    let mut request = state.integrations.http.post(format!("{}/bot{token}/{method}", state.integrations.telegram_api)).json(body);
    if let Some(timeout) = timeout {
        request = request.timeout(timeout);
    }
    let response = request.send().await.map_err(|_| ())?;
    let status = response.status();
    Ok(Reply { status, body: response.json().await.unwrap_or_default() })
}
