//! Whether a space's bots see every message in their groups, and turning
//! Telegram's group privacy off for one.
//!
//! BotFather makes every bot with group privacy on: in a group, the bot sees
//! only the messages that mention it or reply to it, unless it is an admin
//! there. The space's agent then misses most of a topic's group. Telegram
//! says which it is in `getMe` (`can_read_all_group_messages`), and since Bot
//! API 10.5 a bot turns it off itself (`setMySettings`). Both calls use the
//! bot's token from ZeroClaw's config (`bot_api`), and only the answer leaves
//! the server.
use super::*;
use futures_util::future::join_all;
use osom_integrations::{TelegramChannel, TelegramChannelId};
use serde::Deserialize;

/// How long one bot's `getMe` may take before Space settings shows without
/// the answer.
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether the bot `me` (the `result` of `getMe`) reads every group
/// message; `None` when Telegram didn't say.
pub(super) fn reads_groups(me: &Value) -> Option<bool> {
    me["can_read_all_group_messages"].as_bool()
}

/// Ask Telegram whether the bot with `token` reads every group message.
async fn ask(state: &AppState, token: &str) -> Option<bool> {
    let reply = bot_api::call(state, token, "getMe", &json!({}), Some(CHECK_TIMEOUT)).await.ok()?;
    (reply.status.is_success() && reply.body["ok"] == true).then_some(())?;
    reads_groups(&reply.body["result"])
}

/// Fill in `reads_groups` for each of the `bots` that is on and whose token
/// is in ZeroClaw's config in `dir`, asking Telegram for all of them at once.
pub(super) async fn check(state: &AppState, dir: &std::path::Path, bots: &mut [TelegramChannel]) {
    let channels: Vec<&str> = bots.iter().filter(|b| b.enabled).map(|b| b.channel.as_str()).collect();
    let tokens = bot_api::bot_tokens(dir, &channels);
    let answers = join_all(tokens.iter().map(|(_, token)| ask(state, token))).await;
    for ((channel, _), answer) in tokens.iter().zip(answers) {
        if let Some(bot) = bots.iter_mut().find(|b| b.channel.as_str() == channel) {
            bot.reads_groups = answer;
        }
    }
}

#[derive(Deserialize)]
pub(super) struct ReadGroups {
    channel: TelegramChannelId,
}

/// What to do by hand when Osom can't change the setting.
fn by_hand(bot: &str) -> String {
    format!("In Telegram, send /setprivacy to @BotFather, choose {bot}, then Disable.")
}

/// `POST …/telegram/privacy`: turn group privacy off for `channel`'s bot, so
/// it sees every message in its groups. Answers `{"reads_groups": true}`
/// once Telegram confirms it. Telegram applies it to the groups the bot
/// joins afterwards: it has to be removed and added back to the others.
pub(super) async fn read_groups(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(body): Json<ReadGroups>,
) -> ApiResult<Json<Value>> {
    let bots = bot_api::space_bots(&state, &id, &device).await?;
    let bot = bots
        .iter()
        .find(|b| b.channel == body.channel)
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "This bot is not connected to this space."))?;
    let name = bot.display_name();
    let dir = state.config.get().zeroclaw.dir();
    let Some((_, token)) = bot_api::bot_tokens(&dir, &[bot.channel.as_str()]).into_iter().next() else {
        return Err(fail(
            StatusCode::CONFLICT,
            format!("Osom couldn't read {name}'s token in ZeroClaw's config, so it can't change the setting. {}", by_hand(&name)),
        ));
    };
    let changed = bot_api::call(&state, &token, "setMySettings", &json!({ "can_read_all_group_messages": true }), Some(CHECK_TIMEOUT))
        .await
        .is_ok_and(|reply| reply.status.is_success() && reply.body["ok"] == true);
    if !changed || ask(&state, &token).await != Some(true) {
        return Err(fail(StatusCode::BAD_GATEWAY, format!("Telegram didn't change the setting. {}", by_hand(&name))));
    }
    Ok(Json(json!({ "reads_groups": true })))
}
