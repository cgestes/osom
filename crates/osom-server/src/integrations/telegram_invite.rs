//! Add a person with a link instead of their username: for a bot ZeroClaw
//! already runs, ZeroClaw makes a one-time invite (`POST
//! /api/channels/invites`), and Osom hands its deep link
//! `https://t.me/<bot>?start=<code>` to the owner to send on. Whoever opens it
//! and taps Start is let in by numeric ID, and the bot greets them. ZeroClaw
//! keeps the invites; the gateway remembers which space each one is for.
use super::*;
use osom_integrations::{TelegramChannelId, TelegramClaim, TelegramInvite, telegram_person};
use serde::Deserialize;
use std::time::Instant;

/// How long an invite link works.
const INVITE_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// How long the gateway remembers an invite after it stopped working.
const KEEP: Duration = Duration::from_secs(60 * 60);

/// An invite the gateway asked ZeroClaw for, by ZeroClaw's id.
pub(super) struct Invite {
    space: String,
    channel: TelegramChannelId,
    username: String,
    link: String,
    forget_at: Instant,
    /// The name of whoever used it is kept.
    named: bool,
}

#[derive(Deserialize)]
pub(super) struct NewInvite {
    channel: TelegramChannelId,
}

/// Telegram's deep-link parameter: `A-Z a-z 0-9 _ -`, up to 64 characters.
fn start_parameter(code: &str) -> bool {
    (1..=64).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The @username of the bot on `channel`, from Telegram, with its token in
/// ZeroClaw's config.
async fn username_from_token(state: &AppState, channel: &TelegramChannelId) -> Option<String> {
    let dir = state.config.get().zeroclaw.dir();
    let (_, token) = bot_api::bot_tokens(&dir, &[channel.as_str()]).into_iter().next()?;
    let bot = telegram::verify_token(state, &token).await.ok()?;
    (bot.channel == *channel || channel.osom_bot_id().is_none()).then_some(bot.username)
}

/// `POST …/telegram/invite`: a one-time invite link to `channel`, one of the
/// space's bots that ZeroClaw runs.
pub(super) async fn create(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<NewInvite>,
) -> ApiResult<Json<TelegramInvite>> {
    let bots = bot_api::space_bots(&state, &id, &device).await?;
    let bot = bots
        .iter()
        .find(|b| b.channel == body.channel)
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "This bot is not connected to this space."))?;
    if !bot.enabled {
        return Err(fail(
            StatusCode::CONFLICT,
            format!(
                "{} is turned off in ZeroClaw. Turn it on there (enabled = true under [channels.telegram.{}] in its config.toml), then try again.",
                bot.display_name(),
                bot.channel.alias()
            ),
        ));
    }
    let username = match bot.username.clone() {
        Some(name) => name,
        None => username_from_token(&state, &bot.channel).await.ok_or_else(|| {
            fail(
                StatusCode::CONFLICT,
                "Osom doesn't know this bot's @username, so it can't make its link. Choose Enter a username instead.",
            )
        })?,
    };
    let reply = gateway(
        &state,
        &device,
        Method::POST,
        INVITES,
        Some(json!({
            "channel_type": "telegram",
            "alias": bot.channel.alias(),
            "ttl_secs": INVITE_TTL.as_secs(),
            "welcome": telegram::greeting(&state, &id),
        })),
    )
    .await?;
    // Only ZeroClaw's ids, checked here, go back into a path to it.
    let invite = reply["id"].as_str().filter(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_alphanumeric()));
    let (Some(invite), Some(code)) = (invite, reply["code"].as_str().filter(|c| start_parameter(c))) else {
        return Err(fail(StatusCode::BAD_GATEWAY, OLD_ZEROCLAW));
    };
    // ZeroClaw keeps invites a week at most.
    let expires_in = reply["expires_in_secs"].as_u64().unwrap_or(INVITE_TTL.as_secs()).min(7 * 24 * 60 * 60);
    let link = format!("https://t.me/{username}?start={code}");
    {
        let mut invites = state.integrations.invites.lock().expect("Telegram invites");
        invites.retain(|_, i| i.forget_at > Instant::now());
        invites.insert(
            invite.to_owned(),
            Invite {
                space: id,
                channel: bot.channel.clone(),
                username,
                link: link.clone(),
                forget_at: Instant::now() + Duration::from_secs(expires_in) + KEEP,
                named: false,
            },
        );
    }
    Ok(Json(TelegramInvite { id: invite.to_owned(), link, expires_in }))
}

/// `GET …/telegram/invite/{invite}`: whether someone used it, and who.
/// An invite the gateway or ZeroClaw no longer knows (either restarted)
/// has expired.
pub(super) async fn status(
    State(state): State<AppState>,
    Path((id, invite)): Path<(String, String)>,
    Extension(device): Extension<Token>,
) -> ApiResult<Json<TelegramClaim>> {
    owner(&state.config.get(), &id)?;
    let known = {
        let invites = state.integrations.invites.lock().expect("Telegram invites");
        invites
            .get(&invite)
            .filter(|i| i.space == id)
            .map(|i| (i.channel.clone(), i.username.clone(), i.link.clone(), i.named))
    };
    let Some((channel, username, link, named)) = known else {
        return Ok(Json(TelegramClaim::Expired));
    };
    let reply = match gateway(&state, &device, Method::GET, &format!("{INVITES}/{invite}"), None).await {
        Ok(reply) => reply,
        Err(e) if e.status() == StatusCode::NOT_FOUND => return Ok(Json(TelegramClaim::Expired)),
        Err(e) => return Err(e),
    };
    Ok(Json(match reply["status"].as_str() {
        Some("waiting") => TelegramClaim::Waiting {
            link,
            expires_in: reply["expires_in_secs"].as_u64().unwrap_or_default(),
        },
        Some("joined") => {
            let identity = reply["identity"].as_str().unwrap_or_default().to_owned();
            let name = telegram_names::name_of(&reply);
            if !named && let Some(name) = name.clone() {
                telegram_names::remember(&state, &id, &device, &identity, name).await;
                if let Some(i) = state.integrations.invites.lock().expect("Telegram invites").get_mut(&invite) {
                    i.named = true;
                }
            }
            let person = name.as_ref().and_then(|n| n.display()).unwrap_or_else(|| telegram_person(&identity));
            TelegramClaim::Connected { channel, username, person }
        }
        _ => TelegramClaim::Expired,
    }))
}

/// `POST …/telegram/invite/{invite}/cancel`: stop the link from working.
pub(super) async fn cancel(
    State(state): State<AppState>,
    Path((id, invite)): Path<(String, String)>,
    Extension(device): Extension<Token>,
    Json(_): Json<serde_json::Map<String, Value>>,
) -> ApiResult<Json<Value>> {
    owner(&state.config.get(), &id)?;
    let ours = state
        .integrations
        .invites
        .lock()
        .expect("Telegram invites")
        .get(&invite)
        .is_some_and(|i| i.space == id);
    if ours {
        match gateway(&state, &device, Method::DELETE, &format!("{INVITES}/{invite}"), None).await {
            Ok(_) => {}
            Err(e) if e.status() == StatusCode::NOT_FOUND => {}
            Err(e) => return Err(e),
        }
        state.integrations.invites.lock().expect("Telegram invites").remove(&invite);
    }
    Ok(Json(json!({})))
}

/// ZeroClaw's invites.
pub(super) const INVITES: &str = "/api/channels/invites";

/// What a ZeroClaw without invites gets.
pub(super) const OLD_ZEROCLAW: &str =
    "This ZeroClaw can't make invite links. Rebuild it with scripts/osom-server-zeroclaw.sh, or choose Enter a username instead.";
