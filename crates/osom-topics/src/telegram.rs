//! A topic's own Telegram group, and the chats the agent's bot is in.
//!
//! Telegram bots cannot create groups, so Osom asks the agent to have its
//! bot send the user a button that creates one, with Topics on and the bot
//! as an admin (`channel_room create_room` with no parent and the user as
//! the only invite, and a request id Osom picks), and leaves a request row
//! with that id in the channel map (`request_group`). ZeroClaw writes the
//! group the user made into the bot's private chat with them, as
//! `[Shared chat · chat_id <id> · request <n> · title "<title>"]`, and Osom
//! fills in the row of the request with that id (`link_group`).
use crate::chats::{Origin, Session, Turn};
use crate::routes::GroupRequest;
use osom_integrations::TelegramChannelId;

/// How ZeroClaw's line for a shared chat starts.
const SHARED: &str = "[Shared chat · chat_id ";

/// The Telegram chat of a session: its bot's channel key (`telegram.home`)
/// and the chat id. Keys are `telegram_<alias>_<chat>_…`.
fn telegram_chat(s: &Session) -> Option<(String, String)> {
    let Origin::Telegram { chat, .. } = s.origin() else { return None };
    if chat.is_empty() {
        return None;
    }
    let bot = s.channel_id.clone().filter(|c| c.starts_with("telegram")).unwrap_or_else(|| key_bot(s.key(), &chat));
    Some((bot, chat))
}

/// The bot's channel key read from a session key: the parts between
/// `telegram` and the chat.
fn key_bot(key: &str, chat: &str) -> String {
    let alias: Vec<&str> = key.split('_').skip(1).take_while(|p| *p != chat).collect();
    match alias.join("_") {
        a if a.is_empty() => "telegram".into(),
        a => TelegramChannelId::from_alias(&a).into(),
    }
}

/// Where Telegram opens a session's chat.
#[derive(Clone, Debug, PartialEq)]
pub enum TelegramOpen {
    /// A link to a supergroup: at the session's forum topic, or at message 1,
    /// which in a group with Topics on is its General topic.
    Group(String),
    /// The user's private chat with the bot of this channel
    /// (`telegram.home`). Its link needs the bot's username:
    /// [`bot_link`].
    Bot(String),
}

/// Where Telegram opens the chat of session `s`: read past its channel's
/// alias when ZeroClaw names it, as `telegram_chat` does. A basic group has
/// no link, so it has none.
pub fn telegram_open(s: &Session) -> Option<TelegramOpen> {
    let Origin::Telegram { topic, .. } = s.origin() else { return None };
    let (bot, chat) = telegram_chat(s)?;
    if chat.parse::<i64>().ok()? > 0 {
        return Some(TelegramOpen::Bot(bot));
    }
    group_link(&chat, topic.as_deref()).map(TelegramOpen::Group)
}

/// The link that opens Telegram group `chat` (its Bot API id) at forum topic
/// `topic`, or at message 1 without one: in a group with Topics on, its
/// General topic. Only a supergroup has links: a basic group and a private
/// chat have none.
pub fn group_link(chat: &str, topic: Option<&str>) -> Option<String> {
    let id: i64 = chat.trim().parse().ok()?;
    // The Bot API writes a supergroup's id as -(10^12 + its id in links).
    let channel = id.checked_neg()?.checked_sub(1_000_000_000_000).filter(|c| *c > 0)?;
    Some(format!("https://t.me/c/{channel}/{}", topic.unwrap_or("1")))
}

/// The link to a bot's private chat.
pub fn bot_link(username: &str) -> String {
    format!("https://t.me/{}", username.trim_start_matches('@'))
}

/// The Telegram sessions `agent` answers (all of them where ZeroClaw does
/// not say), with their bot and chat, that have messages.
fn agent_chats<'s>(sessions: &'s [Session], agent: &'s str) -> impl Iterator<Item = (&'s Session, String, String)> {
    sessions
        .iter()
        .filter(move |s| s.message_count > 0 && s.agent_alias.as_deref().is_none_or(|a| a == agent))
        .filter_map(|s| telegram_chat(s).map(|(bot, chat)| (s, bot, chat)))
}

/// A chat the user shared with the bot through its button.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedChat {
    pub chat_id: String,
    pub title: String,
    /// The request it answers.
    pub request: i32,
    /// The bot it was shared with (`telegram.home`).
    pub bot: String,
}

/// Read ZeroClaw's line for a shared chat, as (chat id, request, title):
/// `[Shared chat · chat_id -1001234567890 · request 7 · title "Car"]`. The
/// user named the group, so its title comes last, as a JSON string.
pub fn shared_chat(text: &str) -> Option<(String, i32, String)> {
    let rest = &text[text.find(SHARED)? + SHARED.len()..];
    let (chat_id, rest) = rest.split_once(" · request ")?;
    chat_id.parse::<i64>().ok()?;
    let (request, title) = rest.split_once(" · title ")?;
    let title = serde_json::Deserializer::from_str(title).into_iter::<String>().next()?.ok()?;
    Some((chat_id.into(), request.parse().ok()?, title.trim().to_string()))
}

/// Chats the user shared in `agent`'s private Telegram chats.
pub fn shared_chats<'t>(sessions: &[Session], agent: &str, turns: impl Fn(&str) -> Option<&'t [Turn]>) -> Vec<SharedChat> {
    agent_chats(sessions, agent)
        .filter(|(_, _, chat)| !chat.starts_with('-'))
        .filter_map(|(s, bot, _)| Some((turns(s.key())?, bot)))
        .flat_map(|(turns, bot)| {
            turns.iter().filter(|t| t.from_user).filter_map(move |t| {
                shared_chat(&t.text).map(|(chat_id, request, title)| SharedChat { chat_id, title, request, bot: bot.clone() })
            })
        })
        .collect()
}

/// The group each request got: (request, chat), the chat its bot shared
/// with its id.
pub fn answered_requests(requests: &[GroupRequest], shared: &[SharedChat]) -> Vec<(GroupRequest, SharedChat)> {
    requests
        .iter()
        .filter_map(|req| {
            let chat = shared.iter().find(|s| s.request == req.id && s.bot == req.bot)?;
            Some((req.clone(), chat.clone()))
        })
        .collect()
}

/// A request id for a group: any positive 32-bit number the bot's other
/// open requests are unlikely to have. `seed` is the time in milliseconds.
pub fn request_id(seed: u64) -> i32 {
    i32::try_from(seed % (i32::MAX as u64)).unwrap_or(1).max(1)
}

/// The bot's private chat with the user, where its buttons go.
#[derive(Clone, Debug, PartialEq)]
pub struct TelegramDm {
    /// ZeroClaw's channel key: `telegram.<alias>`.
    pub channel: String,
    /// The user's Telegram id, which is also the chat's.
    pub user: String,
}

/// `agent`'s most recently active private Telegram chat.
pub fn telegram_dm(sessions: &[Session], agent: &str) -> Option<TelegramDm> {
    agent_chats(sessions, agent)
        .filter(|(_, _, chat)| !chat.starts_with('-'))
        .max_by(|a, b| a.0.last_activity.cmp(&b.0.last_activity))
        .map(|(_, channel, user)| TelegramDm { channel, user })
}

/// The private chat the bot of `channel` (`telegram.home`) has with
/// `username`: its id, which is also the person's Telegram id. Telegram
/// tells no bot the ID behind a username; the bot's DM with them says it.
pub fn private_chat_with(sessions: &[Session], channel: &str, username: &str) -> Option<String> {
    let username = username.trim().trim_start_matches('@').to_ascii_lowercase();
    sessions.iter().find_map(|s| {
        let (bot, chat) = telegram_chat(s)?;
        let sender = s.key().to_ascii_lowercase();
        (bot == channel && !chat.starts_with('-') && sender.ends_with(&format!("_{chat}_{username}"))).then_some(chat)
    })
}

/// Whether the bot of `channel` has talked in `chat` (`-100…`, or
/// `-100…:<topic>` for one of its forum topics).
pub fn bot_talked_in(sessions: &[Session], channel: &str, chat: &str) -> bool {
    let chat = chat.split(':').next().unwrap_or(chat);
    sessions.iter().filter_map(telegram_chat).any(|(bot, c)| bot == channel && c == chat)
}

/// A Telegram group `agent`'s bot is in, from the sessions there.
#[derive(Clone, Debug, PartialEq)]
pub struct TelegramGroup {
    pub chat_id: String,
    /// The most recently active session in it.
    pub key: String,
    pub last_activity: String,
}

/// The groups `agent`'s bot talked in, most recently active first.
pub fn telegram_groups(sessions: &[Session], agent: &str) -> Vec<TelegramGroup> {
    let mut out: Vec<TelegramGroup> = Vec::new();
    for (s, _, chat) in agent_chats(sessions, agent).filter(|(_, _, chat)| chat.starts_with('-')) {
        match out.iter_mut().find(|g| g.chat_id == chat) {
            Some(g) if g.last_activity >= s.last_activity => {}
            Some(g) => {
                g.key = s.key().into();
                g.last_activity = s.last_activity.clone();
            }
            None => out.push(TelegramGroup { chat_id: chat, key: s.key().into(), last_activity: s.last_activity.clone() }),
        }
    }
    out.sort_by(|a, b| b.last_activity.cmp(&a.last_activity));
    out
}

/// What Osom asks the agent, in the topic's chat, to get the topic a
/// Telegram group. `page` is the topic's README.
pub fn group_ask(title: &str, page: &str, dm: &TelegramDm, request: i32) -> String {
    format!(
        "Please get the topic \"{title}\" ({page}) its own Telegram group. \
         Telegram bots can't create groups, so call `channel_room` with action `create_room`, \
         channel `{channel}`, name \"{title}\", invites [\"{user}\"] and request_id {request}: the bot then sends me a button \
         in our Telegram chat that creates the group (or picks one of mine), with the bot as an admin \
         and Topics on. Osom links the group to this topic once I've chosen it, so leave the channel map \
         as it is. Then tell me in one line to check Telegram.",
        channel = dm.channel,
        user = dm.user,
    )
}
