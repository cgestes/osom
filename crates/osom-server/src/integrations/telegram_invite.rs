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
#[derive(Clone)]
pub(super) struct Invite {
    space: String,
    channel: TelegramChannelId,
    username: String,
    link: String,
    forget_at: Instant,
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
/// ZeroClaw's config. The space keeps it, so the next link needs neither.
async fn username_from_token(state: &AppState, id: &str, channel: &TelegramChannelId) -> Option<String> {
    let dir = state.config.get().zeroclaw.dir();
    let (_, token) = bot_api::bot_tokens(&dir, &[channel.as_str()]).into_iter().next()?;
    let bot = telegram::verify_token(state, &token).await.ok()?;
    if bot.channel != *channel && channel.osom_bot_id().is_some() {
        return None;
    }
    let agent = owner(&state.config.get(), id).ok()?.agent.clone();
    let _ = update_choices(state, id, &agent, |s| {
        s.telegram_usernames.insert(channel.clone().into(), bot.username.clone());
    })
    .await;
    Some(bot.username)
}

/// ZeroClaw's `method` on invite `invite`; `None` when ZeroClaw no longer
/// knows it (it expired over an hour ago, or ZeroClaw restarted).
async fn zeroclaw_invite(state: &AppState, device: &Token, method: Method, invite: &str) -> ApiResult<Option<Value>> {
    match gateway(state, device, method, &format!("{INVITES}/{invite}"), None).await {
        Ok(reply) => Ok(Some(reply)),
        Err(e) if e.status() == StatusCode::NOT_FOUND => Ok(None),
        Err(e) => Err(e),
    }
}

/// The gateway's invite `invite`, when the space `id` made it.
fn known(state: &AppState, id: &str, invite: &str) -> Option<Invite> {
    let invites = state.integrations.invites.lock().expect("Telegram invites");
    invites.get(invite).filter(|i| i.space == id).cloned()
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
    bot_api::enabled_channels(std::slice::from_ref(bot))?;
    let username = match bot.username.clone() {
        Some(name) => name,
        None => username_from_token(&state, &id, &bot.channel).await.ok_or_else(|| {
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
    let expires_in = reply["expires_in_secs"].as_u64().unwrap_or(INVITE_TTL.as_secs());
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
                forget_at: Instant::now() + INVITE_TTL + KEEP,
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
    let Some(Invite { channel, username, link, .. }) = known(&state, &id, &invite) else {
        return Ok(Json(TelegramClaim::Expired));
    };
    let Some(reply) = zeroclaw_invite(&state, &device, Method::GET, &invite).await? else {
        return Ok(Json(TelegramClaim::Expired));
    };
    Ok(Json(match reply["status"].as_str() {
        Some("waiting") => TelegramClaim::Waiting {
            link,
            expires_in: reply["expires_in_secs"].as_u64().unwrap_or_default(),
        },
        Some("joined") => {
            let identity = reply["identity"].as_str().unwrap_or_default().to_owned();
            let name = telegram_names::name_of(&reply);
            if let Some(name) = name.clone() {
                // Kept once: keeping the same name again writes nothing.
                telegram_names::remember(&state, &id, &device, &identity, name).await;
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
    if known(&state, &id, &invite).is_some() {
        zeroclaw_invite(&state, &device, Method::DELETE, &invite).await?;
        state.integrations.invites.lock().expect("Telegram invites").remove(&invite);
    }
    Ok(Json(json!({})))
}

/// ZeroClaw's invites.
pub(super) const INVITES: &str = "/api/channels/invites";

/// What a ZeroClaw without invites gets.
pub(super) const OLD_ZEROCLAW: &str =
    "This ZeroClaw can't make invite links. Rebuild it with scripts/osom-server-zeroclaw.sh, or choose Enter a username instead.";
