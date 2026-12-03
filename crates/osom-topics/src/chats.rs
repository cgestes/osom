//! The agent's conversations: sessions and where they came from, the threads
//! of a topic, and a transcript's turns.
use crate::routes::{Route, Source};
use crate::space::{Topic, find};
use serde::Deserialize;

/// One entry of ZeroClaw's `GET /api/sessions`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Session {
    pub session_id: String,
    #[serde(default)]
    pub session_key: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub last_activity: String,
    #[serde(default)]
    pub message_count: u64,
    #[serde(default)]
    pub name: Option<String>,
    /// The agent that answers it, when ZeroClaw says.
    #[serde(default)]
    pub agent_alias: Option<String>,
    /// Its channel (`telegram.home`), when ZeroClaw says.
    #[serde(default)]
    pub channel_id: Option<String>,
}

/// Where a session's messages come from, read from its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Margin's chat about one topic (`osom.<space>.topic-<slug>`, or
    /// `topic-<slug>` from before each space had its own).
    Topic(String),
    /// Margin's chat outside any topic (`osom.<space>.general`).
    General,
    /// Margin's chat outside any topic from before each space had its own
    /// (`margin-general`): every space of the gateway shared it, so it is
    /// read apart, as a chat to file.
    EarlierGeneral,
    /// A comment thread on a page (`margin-comment-<thread>`).
    Comment(String),
    /// `telegram_<alias>_<chat>_<user>`, or `telegram_<alias>_<chat>_<topic>_<topic>_<user>`
    /// in a forum topic.
    Telegram { chat: String, topic: Option<String> },
    /// `slack_<alias>_<channel>_<thread ts>_<user>`; each thread is a session.
    Slack { channel: String, thread: String },
    /// A ZeroClaw dashboard chat.
    Gateway,
    Other,
}

impl Origin {
    pub fn source(&self) -> Source {
        match self {
            Self::Telegram { .. } => Source::Telegram,
            Self::Slack { .. } => Source::Slack,
            Self::Topic(_) | Self::General | Self::EarlierGeneral | Self::Comment(_) | Self::Gateway => Source::Chat,
            Self::Other => Source::Other,
        }
    }

    /// One of Margin's own chats.
    pub fn margin(&self) -> bool {
        matches!(self, Self::Topic(_) | Self::General | Self::Comment(_))
    }
}

/// The session every space of a gateway chatted in outside any topic,
/// before each space had its own (`general_chat`).
pub const EARLIER_GENERAL_CHAT: &str = "margin-general";

/// The ZeroClaw session space `space` chats in outside any topic. Each
/// space has its own: ZeroClaw files a conversation, and gives its history
/// to whichever agent answers in it, by its session alone.
pub fn general_chat(space: &str) -> String {
    format!("osom.{}.general", space.to_ascii_lowercase())
}

/// The ZeroClaw session space `space` chats in about topic `topic_id`.
pub fn chat_session(space: &str, topic_id: &str) -> String {
    format!("osom.{}.topic-{}", space.to_ascii_lowercase(), topic_slug(topic_id))
}

/// A topic's id as its chat's session names it: `people/nikki` → `people-nikki`.
pub fn topic_slug(topic_id: &str) -> String {
    topic_id.replace('/', "-")
}

/// Whether `key` is a chat Margin had before each space had its own.
fn earlier(key: &str) -> bool {
    !key.strip_prefix("gw_").unwrap_or(key).starts_with("osom.")
}

/// The stored key of a session Margin opened through the gateway.
pub fn session_key(session_id: &str) -> String {
    format!("gw_{session_id}")
}

/// Parse a session key (or id); the inverse of `general_chat`,
/// `chat_session` and the channel keys.
pub fn origin(key: &str) -> Origin {
    let bare = key.strip_prefix("gw_").unwrap_or(key);
    // A space's own chat: space ids have no `.` (`osom_integrations::names`).
    if let Some((_, chat)) = bare.strip_prefix("osom.").and_then(|rest| rest.split_once('.')) {
        if chat == "general" {
            return Origin::General;
        }
        if let Some(slug) = chat.strip_prefix("topic-") {
            return Origin::Topic(slug.into());
        }
    }
    if let Some(slug) = bare.strip_prefix("topic-") {
        return Origin::Topic(slug.into());
    }
    if bare == EARLIER_GENERAL_CHAT {
        return Origin::EarlierGeneral;
    }
    if let Some(thread) = bare.strip_prefix(margin_core::comments::request::SESSION_PREFIX) {
        return Origin::Comment(thread.into());
    }
    let mut parts = key.split('_');
    match parts.next() {
        Some("telegram") => telegram_origin(parts.collect()),
        Some("slack") => {
            let slack_id = |p: &&str| {
                p.len() >= 9
                    && p.starts_with(['C', 'D', 'G'])
                    && p.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            };
            let channel = parts.find(slack_id).unwrap_or_default().to_string();
            let thread = parts
                .take_while(|p| p.chars().all(|c| c.is_ascii_digit() || c == '.'))
                .collect::<Vec<_>>()
                .join(".");
            Origin::Slack { channel, thread }
        }
        Some("gw") => Origin::Gateway,
        _ => Origin::Other,
    }
}

/// A Telegram key's parts after `telegram`: the bot's alias, the chat, and
/// in a forum topic its id twice (ZeroClaw's reply target `<chat>:<topic>`,
/// then the thread), then the sender. Without the session's channel the
/// alias is guessed: the chat is the first number, past the bot id in the
/// alias Osom gives its bots (`osom_bot_<bot id>`).
fn telegram_origin(parts: Vec<&str>) -> Origin {
    let number = |p: &&str| p.parse::<i64>().is_ok();
    let skip = match parts.as_slice() {
        ["osom", "bot", id, _, ..] if number(id) => 3,
        _ => 0,
    };
    let at = parts.iter().skip(skip).position(|p| number(p)).map_or(parts.len(), |i| i + skip);
    telegram_chat(&parts[at..])
}

/// A Telegram key's parts from the chat on. A group whose sessions are
/// shared (`per_user_session = false`) has no sender, so there a lone
/// number after the chat could be a topic or a sender: it is taken for
/// neither.
fn telegram_chat(parts: &[&str]) -> Origin {
    let Some(chat) = parts.first().filter(|p| p.parse::<i64>().is_ok()) else {
        return Origin::Telegram { chat: String::new(), topic: None };
    };
    let topic = match &parts[1..] {
        [a, b, _, ..] if a == b && a.bytes().all(|c| c.is_ascii_digit()) => Some(a.to_string()),
        _ => None,
    };
    Origin::Telegram { chat: chat.to_string(), topic }
}

impl Session {
    /// What kind of conversation it is: `Telegram group`, `Slack DM`,
    /// `Margin chat · car`; a dashboard chat or an unknown one by its name.
    pub fn label(&self) -> String {
        match self.origin() {
            Origin::Topic(slug) => format!("Margin chat · {slug}"),
            Origin::General => "General chat".into(),
            Origin::EarlierGeneral => "Earlier general chat".into(),
            Origin::Comment(_) => "Comment thread".into(),
            Origin::Telegram { chat, .. } if chat.starts_with('-') => "Telegram group".into(),
            Origin::Telegram { .. } => "Telegram DM".into(),
            Origin::Slack { channel, .. } if channel.starts_with('D') => "Slack DM".into(),
            Origin::Slack { .. } => "Slack".into(),
            Origin::Gateway => self.name.clone().unwrap_or_else(|| "Dashboard chat".into()),
            Origin::Other => self.name.clone().unwrap_or_else(|| self.key().into()),
        }
    }

    pub fn key(&self) -> &str {
        if self.session_key.is_empty() {
            &self.session_id
        } else {
            &self.session_key
        }
    }

    /// Where its messages come from. A Telegram session whose channel
    /// ZeroClaw names (`telegram.home`) is read past exactly that alias,
    /// when a chat follows it.
    pub fn origin(&self) -> Origin {
        let key = self.key();
        let alias = self.channel_id.as_deref().filter(|c| *c == "telegram" || c.starts_with("telegram."));
        let rest = alias.and_then(|c| key.strip_prefix(&format!("{}_", c.replace('.', "_"))));
        match rest.map(|rest| telegram_chat(&rest.split('_').collect::<Vec<_>>())) {
            Some(Origin::Telegram { chat, topic }) if !chat.is_empty() => Origin::Telegram { chat, topic },
            _ => origin(key),
        }
    }
}

/// One turn of `GET /api/sessions/{key}/messages`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Message {
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub created_at: Option<String>,
}

/// A conversation filed under a topic.
#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub session: Session,
    pub origin: Origin,
    pub label: String,
}

impl Thread {
    fn new(session: &Session, origin: Origin, label: String) -> Self {
        Self {
            session: session.clone(),
            origin,
            label,
        }
    }
}

fn by_activity(threads: &mut [Thread]) {
    threads.sort_by(|a, b| b.session.last_activity.cmp(&a.session.last_activity));
}

/// Sessions whose chat is routed to this topic, plus Margin's own topic chat,
/// most recent first.
pub fn threads(topic: &Topic, routes: &[Route], sessions: &[Session]) -> Vec<Thread> {
    let own = Origin::Topic(topic_slug(&topic.id));
    let routes: Vec<&Route> = routes.iter().filter(|r| r.target == topic.id).collect();
    let mut out: Vec<Thread> = sessions
        .iter()
        .filter_map(|s| {
            let origin = s.origin();
            if origin == own {
                let label = if earlier(s.key()) { "Earlier Margin chat" } else { "Margin chat" };
                return Some(Thread::new(s, origin, label.into()));
            }
            let route = routes.iter().find(|r| r.matches(s.key()))?;
            Some(Thread::new(s, origin, route.label.clone()))
        })
        .collect();
    by_activity(&mut out);
    out
}

/// Chats no route files under a topic: the Telegram DM, dashboard chats,
/// channels missing from the README map, and channels routed to a folder
/// that is not a topic (`_planning/`, a folder not created yet). Margin's
/// own chats are never unfiled. Most recent first.
pub fn unfiled(topics: &[Topic], routes: &[Route], sessions: &[Session]) -> Vec<Thread> {
    let filing: Vec<&Route> = routes.iter().filter(|r| find(topics, &r.target).is_some()).collect();
    let mut out: Vec<Thread> = sessions
        .iter()
        .filter(|s| s.message_count > 0 && !filing.iter().any(|r| r.matches(s.key())))
        .filter_map(|s| {
            let origin = s.origin();
            (!origin.margin()).then(|| Thread::new(s, origin, s.label()))
        })
        .collect();
    by_activity(&mut out);
    out
}

/// What Margin tells the agent about a fresh topic chat, before the first
/// message. The chat panel shows the same text.
pub fn chat_context(title: &str, path: &str, reminders: usize, open_questions: usize) -> String {
    format!("{title} · space path {path} · {reminders} reminders · {open_questions} open questions")
}

const PREAMBLE: &str = "[Margin · ";

/// The context line as sent ahead of a fresh session's first message.
pub fn preamble(context: &str) -> String {
    format!("{PREAMBLE}{context}]")
}

/// Details of one tool invocation attached to an assistant turn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolUse {
    pub name: String,
    /// Space-relative file path when the tool targeted a file (e.g. `car/maintenance.md`).
    pub path: Option<String>,
    /// Compact argument summary for inspection when expanded.
    pub summary: Option<String>,
}

/// A turn a person would read: text from the user or the agent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turn {
    pub from_user: bool,
    pub text: String,
    /// `2026-11-24 14:56` when known.
    pub at: String,
    /// Exact Unix timestamp in seconds when known (used for local-timezone display).
    pub timestamp: Option<i64>,
    /// Tools the agent ran since the previous visible turn.
    pub tools: Vec<String>,
    /// Structured tool invocations (with optional file path & argument summary).
    pub tool_calls: Vec<ToolUse>,
}

/// User and agent text from a stored session. Tool results, tool-calling
/// steps, Margin's context preamble and silent `NO_REPLY` answers are
/// dropped; the tools an agent used are attached to its next visible answer.
pub fn transcript(messages: &[Message]) -> Vec<Turn> {
    let mut out = Vec::new();
    let mut tools = Vec::new();
    let mut tool_calls = Vec::new();
    for m in messages {
        let created_ts = m.created_at.as_deref().and_then(margin_core::dates::parse_time);
        let at = m
            .created_at
            .as_deref()
            .map(|t| t.get(..16).unwrap_or(t).replace('T', " "))
            .unwrap_or_default();
        match m.role.as_str() {
            "user" => {
                let (stamp, stamp_ts, text) = strip_user_prefixes(&m.content);
                out.push(Turn {
                    from_user: true,
                    text: text.trim().into(),
                    at: stamp.unwrap_or(at),
                    timestamp: stamp_ts.or(created_ts),
                    tools: Vec::new(),
                    tool_calls: Vec::new(),
                });
            }
            "assistant" => {
                let trimmed = m.content.trim();
                let text = match trimmed
                    .starts_with('{')
                    .then(|| serde_json::from_str::<serde_json::Value>(trimmed).ok())
                    .flatten()
                {
                    Some(v) if v.is_object() => {
                        for call in v["tool_calls"].as_array().into_iter().flatten() {
                            if let Some(name) = call["name"].as_str().or_else(|| call["function"]["name"].as_str()) {
                                tools.push(name.to_string());
                                tool_calls.push(parse_tool_use(name, call));
                            }
                        }
                        v["content"].as_str().unwrap_or_default().trim().to_string()
                    }
                    _ => trimmed.to_string(),
                };
                if text.is_empty() || text == "NO_REPLY" {
                    continue;
                }
                out.push(Turn {
                    from_user: false,
                    text,
                    at,
                    timestamp: created_ts,
                    tools: std::mem::take(&mut tools),
                    tool_calls: std::mem::take(&mut tool_calls),
                });
            }
            _ => {}
        }
    }
    out
}

/// Extract optional file path and compact argument summary from a stored tool call object.
fn parse_tool_use(name: &str, call: &serde_json::Value) -> ToolUse {
    let raw_args = call
        .get("arguments")
        .or_else(|| call.get("function").and_then(|f| f.get("arguments")));
    let parsed_args = match raw_args {
        Some(serde_json::Value::String(s)) => serde_json::from_str::<serde_json::Value>(s).ok(),
        Some(v @ serde_json::Value::Object(_)) => Some(v.clone()),
        _ => None,
    };
    let path = parsed_args.as_ref().and_then(|obj| {
        ["path", "file_path", "file", "filename", "page", "target"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_str()))
            .map(|p| p.trim().trim_start_matches("./").trim_start_matches('/').to_string())
            .filter(|p| !p.is_empty())
    });
    let summary = parsed_args.as_ref().and_then(|obj| {
        if let Some(p) = &path {
            return Some(p.clone());
        }
        let map = obj.as_object()?;
        let parts: Vec<String> = map
            .iter()
            .take(2)
            .filter_map(|(k, v)| match v {
                serde_json::Value::String(s) if !s.trim().is_empty() => {
                    let s = s.trim();
                    let short: String = s.chars().take(48).collect();
                    let suffix = if s.chars().count() > 48 { "…" } else { "" };
                    Some(format!("{k}: {short}{suffix}"))
                }
                serde_json::Value::Number(n) => Some(format!("{k}: {n}")),
                serde_json::Value::Bool(b) => Some(format!("{k}: {b}")),
                _ => None,
            })
            .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    });
    ToolUse {
        name: name.to_string(),
        path,
        summary,
    }
}

/// Strip leading timestamp tags and Margin context preambles in either order.
fn strip_user_prefixes(mut text: &str) -> (Option<String>, Option<i64>, &str) {
    let mut stamp = None;
    let mut stamp_ts = None;
    loop {
        let trimmed = text.trim_start();
        if let (Some((found, ts)), rest) = split_stamp(trimmed) {
            if stamp.is_none() {
                stamp = Some(found);
                stamp_ts = ts;
            }
            text = rest;
            continue;
        }
        let after = strip_preamble(trimmed);
        if after.len() < trimmed.len() {
            text = after;
            continue;
        }
        return (stamp, stamp_ts, trimmed);
    }
}

/// Margin's context ahead of a message: the topic line or a comment's page.
fn strip_preamble(text: &str) -> &str {
    if let Some(rest) = margin_core::comments::request::strip_preamble(text) {
        return rest;
    }
    text.strip_prefix(PREAMBLE)
        .and_then(|rest| rest.split_once(']'))
        .map_or(text, |(_, after)| after)
}

/// `[2026-11-24 14:56:19 +01:00] Done` or
/// `[CURRENT DATE & TIME: 2026-11-29 03:11:14 +01:00] Done`
/// → (`("2026-11-29 03:11", Some(unix))`, `Done`).
fn split_stamp(s: &str) -> (Option<(String, Option<i64>)>, &str) {
    let Some(rest) = s.strip_prefix('[') else {
        return (None, s);
    };
    let Some(end) = rest.find(']') else {
        return (None, s);
    };
    let after = &rest[end + 1..];
    if !after.is_empty() && !after.starts_with(char::is_whitespace) {
        return (None, s);
    }
    let inside = rest[..end].trim();
    let candidate = if inside.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        inside
    } else if let Some((label, value)) = inside.split_once(':')
        && label.trim().eq_ignore_ascii_case("CURRENT DATE & TIME")
        && value.trim_start().as_bytes().first().is_some_and(u8::is_ascii_digit)
    {
        value.trim()
    } else {
        return (None, s);
    };
    // Require a leading `YYYY-MM-DD` date prefix so arbitrary `[123]` brackets are left alone.
    let b = candidate.as_bytes();
    let is_iso_date = b.len() >= 10
        && b[0..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit);
    if !is_iso_date {
        return (None, s);
    }
    let stamp = candidate.get(..16).unwrap_or(candidate).replace('T', " ");
    let ts = margin_core::dates::parse_time(candidate);
    (Some((stamp, ts)), after.trim_start())
}
