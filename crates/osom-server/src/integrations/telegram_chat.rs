//! Posting in a Telegram chat as one of the space's bots: the test message a
//! topic's Telegram menu sends.
//!
//! ZeroClaw has no API that posts to a chat, and masks a bot's token in
//! `GET /api/config`, so the server reads the tokens from ZeroClaw's
//! `config.toml`, as the group names do (`telegram_chats::bot_tokens`), and
//! calls the Bot API's `sendMessage` itself. The tokens stay here.
use super::*;
use osom_integrations::TelegramChannel;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct TestChat {
    chat_id: String,
    /// The title of the topic the chat is linked to, named in the message.
    #[serde(default)]
    topic: String,
}

/// `POST …/telegram/test`: have the space's bot post a short message in a
/// chat, to show that a topic's link reaches it. A group with Topics on gets
/// it in its General topic, where Open in Telegram lands. Answers which bot
/// posted it; with several bots, the first one in the chat does.
pub(super) async fn test_chat(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<TestChat>,
) -> ApiResult<Json<Value>> {
    let chat = body
        .chat_id
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|c| *c != 0)
        .ok_or_else(|| fail(StatusCode::BAD_REQUEST, "This isn't a Telegram chat ID."))?;
    let (agent, cfg) = config_for(&state, &id, &device).await?;
    let registry = gateway(&state, &device, Method::GET, "/api/channels", None).await?;
    let (bots, space) = {
        let config = state.config.get();
        let space = owner(&config, &id)?;
        let title = Some(space.title.trim()).filter(|t| !t.is_empty()).unwrap_or(&id).to_owned();
        (telegram::inventory(&cfg, &agent, &registry, &space.telegram_usernames), title)
    };
    if bots.is_empty() {
        return Err(fail(StatusCode::NOT_FOUND, "This space has no Telegram bot. Add one in Spaces."));
    }
    let dir = state.config.get().zeroclaw.dir();
    let ready: Vec<(&TelegramChannel, String)> = bots
        .iter()
        .filter(|bot| bot.enabled)
        .filter_map(|bot| Some((bot, telegram_chats::bot_tokens(&dir, std::slice::from_ref(&bot.channel)).pop()?)))
        .collect();
    if ready.is_empty() {
        return Err(fail(
            StatusCode::CONFLICT,
            "Osom couldn't read the bot's token in ZeroClaw's config, so it can't post as the bot.",
        ));
    }
    let text = test_text(&body.topic, &space);
    let mut refusals = Vec::new();
    for (bot, token) in &ready {
        match send(&state, token, chat, &text).await {
            Ok(()) => return Ok(Json(json!({"bot": bot.display_name()}))),
            Err(why) => refusals.push((bot.display_name(), why)),
        }
    }
    // A bot that is in the chat knows best what went wrong.
    let (bot, why) = refusals
        .iter()
        .find(|(_, why)| *why != Refusal::NotInChat)
        .unwrap_or(&refusals[0]);
    Err(why.error(bot, ready.len()))
}

/// What the bot says in the chat.
fn test_text(topic: &str, space: &str) -> String {
    let topic: String = topic.chars().filter(|c| !c.is_control()).take(80).collect();
    match topic.trim() {
        "" => format!("✅ Osom test: this chat is linked to {space}."),
        topic => format!("✅ Osom test: this chat is linked to “{topic}” in {space}."),
    }
}

async fn send(state: &AppState, token: &str, chat: i64, text: &str) -> Result<(), Refusal> {
    let reply = state
        .integrations
        .http
        .post(format!("{}/bot{token}/sendMessage", state.integrations.telegram_api))
        .json(&json!({"chat_id": chat, "text": text}))
        .send()
        .await
        // The error names the URL, and so the token: keep only that it failed.
        .map_err(|_| Refusal::Unavailable)?;
    let status = reply.status().as_u16();
    let body: Value = reply.json().await.unwrap_or_default();
    if (200..300).contains(&status) && body["ok"] == true {
        return Ok(());
    }
    Err(refusal(status, &body))
}

/// Why Telegram did not post a bot's message.
#[derive(Clone, Debug, PartialEq)]
enum Refusal {
    /// The bot can't see the chat: never added, or a person who never
    /// started it.
    NotInChat,
    Removed,
    Blocked,
    /// In the group, but not allowed to post.
    NoRights,
    /// The General topic of a group with Topics on is closed.
    TopicClosed,
    /// A basic group that became a supergroup, with its new id.
    Upgraded(i64),
    /// Revoked or replaced in BotFather.
    Token,
    /// Wait this many seconds.
    Slow(u64),
    Unavailable,
    Other(String),
}

/// Read Telegram's answer to `sendMessage`: `{"ok":false,"error_code":403,
/// "description":"Forbidden: bot is not a member of the supergroup chat"}`.
fn refusal(status: u16, reply: &Value) -> Refusal {
    let said = reply["description"].as_str().unwrap_or_default();
    let text = said.to_ascii_lowercase();
    let has = |s: &str| text.contains(s);
    if let Some(chat) = reply["parameters"]["migrate_to_chat_id"].as_i64() {
        return Refusal::Upgraded(chat);
    }
    match status {
        401 | 404 => Refusal::Token,
        429 => Refusal::Slow(reply["parameters"]["retry_after"].as_u64().unwrap_or(30)),
        500.. => Refusal::Unavailable,
        _ if has("kicked") => Refusal::Removed,
        _ if has("blocked by the user") || has("user is deactivated") => Refusal::Blocked,
        _ if has("chat not found") || has("not a member") || has("can't initiate") => Refusal::NotInChat,
        _ if has("topic_closed") => Refusal::TopicClosed,
        _ if has("rights") || has("chat_write_forbidden") || has("chat_restricted") => Refusal::NoRights,
        _ if said.trim().is_empty() => Refusal::Other(format!("HTTP {status}")),
        _ => Refusal::Other(said.chars().take(120).collect()),
    }
}

impl Refusal {
    /// What the app shows, `bot` naming the bot (`@family_bot`); `bots` is
    /// how many of the space's bots tried.
    fn error(&self, bot: &str, bots: usize) -> crate::api::ApiError {
        let conflict = |text: String| fail(StatusCode::CONFLICT, text);
        match self {
            Self::NotInChat if bots > 1 => conflict("None of this space's bots is in this chat. Add one to the group in Telegram, then test again.".into()),
            Self::NotInChat => conflict(format!("{bot} isn't in this chat. Add it to the group in Telegram, then test again.")),
            Self::Removed => conflict(format!("{bot} was removed from this group. Add it again in Telegram, then test again.")),
            Self::Blocked => conflict(format!("This person blocked {bot} in Telegram.")),
            Self::NoRights => conflict(format!("{bot} is in the group but can't post there. Let members send messages, or make the bot an admin, in the group's settings.")),
            Self::TopicClosed => conflict(format!("The group's General topic is closed, so {bot} can't post there. Reopen it, or make the bot an admin.")),
            Self::Upgraded(chat) => conflict(format!("This group became a supergroup, with the ID {chat}. Unlink it, then link the new one with Link Telegram…")),
            Self::Token => conflict(format!("Telegram refused {bot}'s token: it was revoked or replaced in BotFather. In Spaces, under Telegram bot, choose Add a person and paste the new one.")),
            Self::Slow(seconds) => fail(StatusCode::TOO_MANY_REQUESTS, format!("Telegram asks {bot} to slow down. Try again in {seconds} seconds.")),
            Self::Unavailable => fail(StatusCode::BAD_GATEWAY, "Telegram is unavailable. Try again."),
            Self::Other(said) => fail(StatusCode::BAD_GATEWAY, format!("Telegram didn't post the test message: {said}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telegram_refusals_say_what_to_fix() {
        let said = |status, description: &str| refusal(status, &json!({"ok":false,"error_code":status,"description":description}));
        assert_eq!(said(403, "Forbidden: bot is not a member of the supergroup chat"), Refusal::NotInChat);
        assert_eq!(said(400, "Bad Request: chat not found"), Refusal::NotInChat);
        assert_eq!(said(403, "Forbidden: bot can't initiate conversation with a user"), Refusal::NotInChat);
        assert_eq!(said(403, "Forbidden: bot was kicked from the supergroup chat"), Refusal::Removed);
        assert_eq!(said(403, "Forbidden: bot was blocked by the user"), Refusal::Blocked);
        assert_eq!(said(400, "Bad Request: not enough rights to send text messages to the chat"), Refusal::NoRights);
        assert_eq!(said(403, "Forbidden: CHAT_WRITE_FORBIDDEN"), Refusal::NoRights);
        assert_eq!(said(400, "Bad Request: TOPIC_CLOSED"), Refusal::TopicClosed);
        assert_eq!(said(401, "Unauthorized"), Refusal::Token);
        assert_eq!(said(502, "Bad Gateway"), Refusal::Unavailable);
        assert_eq!(said(400, "Bad Request: message is too long"), Refusal::Other("Bad Request: message is too long".into()));
        assert_eq!(
            refusal(400, &json!({"ok":false,"description":"Bad Request: group chat was upgraded to a supergroup chat","parameters":{"migrate_to_chat_id":-1009000000009_i64}})),
            Refusal::Upgraded(-1009000000009)
        );
        assert_eq!(refusal(429, &json!({"ok":false,"parameters":{"retry_after":7}})), Refusal::Slow(7));
    }

    #[test]
    fn the_test_message_names_the_topic_and_the_space() {
        assert_eq!(test_text("Car", "Family"), "✅ Osom test: this chat is linked to “Car” in Family.");
        assert_eq!(test_text(" \n", "Family"), "✅ Osom test: this chat is linked to Family.");
        assert_eq!(test_text(&"x".repeat(200), "F").chars().filter(|c| *c == 'x').count(), 80);
    }
}
