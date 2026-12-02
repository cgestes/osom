//! The Chat tab: every conversation, newest first (the general one, each
//! topic's chat with the agent, and the Telegram, Slack and Margin
//! discussions the space files), and a conversation with the agent, full
//! screen. The tab opens on the general conversation; its back button
//! leads here.
use super::*;

/// A conversation in the list.
#[derive(Clone, Debug, PartialEq)]
struct Conversation {
    title: String,
    subtitle: String,
    when: String,
    /// When it last moved, in Unix seconds, for the order.
    sort: i64,
    unread: bool,
    open: Open,
}

#[derive(Clone, Debug, PartialEq)]
enum Open {
    /// A topic's chat with the agent.
    Topic { id: String, icon: Icon, hue: Hue },
    /// A discussion's transcript.
    Thread { key: String, source: Source },
}

/// The last thing said in a chat, as a line, and when.
fn last_said(lines: &[ChatLine], today: &str) -> (String, String, i64) {
    let Some(last) = lines.last() else { return Default::default() };
    let at = display_at(last);
    let when = match day_of(&at) {
        Some(day) if day == today => clock_of(&at).unwrap_or_default(),
        Some(day) => day_divider_label(day, today),
        None => String::new(),
    };
    // Its own time when it has one; else its local time, put back in UTC.
    let sort = last
        .timestamp
        .or_else(|| dates::parse_time(&last.at).map(|t| t - hub::local_tz_offset_secs(t)))
        .unwrap_or_default();
    // A row shows one line; it ends in … where it is cut.
    (crate::live::first_line(&last.text, 160), when, sort)
}

fn conversations(w: &Workspace, today: &str) -> Vec<Conversation> {
    let mut all: Vec<Conversation> = w
        .all()
        .filter(|t| !t.chat.is_empty())
        .map(|t| {
            let (subtitle, when, sort) = last_said(&t.chat, today);
            Conversation { title: t.title.clone(), subtitle, when, sort, unread: false, open: Open::Topic { id: t.id.clone(), icon: t.icon, hue: t.hue } }
        })
        .collect();
    all.extend(crate::today::all_threads(w).into_iter().map(|(th, topic)| Conversation {
        subtitle: format!("{topic} · {}", th.snippet),
        sort: dates::parse_time(&th.sort).unwrap_or_default(),
        unread: th.unread,
        open: Open::Thread { key: th.key.clone(), source: th.source },
        title: th.title,
        when: th.when,
    }));
    all.sort_by(|a, b| b.sort.cmp(&a.sort));
    all
}

#[component]
pub(super) fn ChatsScreen() -> Element {
    let ui = use_context::<Ui>();
    let today = local_today();
    let ws = ui.ws.read();
    let Some(w) = ws.as_ref() else { return rsx! {} };
    let (general, when, _) = last_said(&w.general_chat, &today);
    let list = conversations(w, &today);
    rsx! {
        Screen { id: "phone-chats", refresh: true, bar: rsx! { Bar { scroll_title: "Chats", actions: settings_button(ui) } },
            LargeTitle { title: "Chats" }
            ListSection {
                ListRow { id: "phone-chat-general", title: "General", trailing: when,
                    subtitle: if general.is_empty() { "Ask the agent about anything in the space.".to_string() } else { general },
                    leading: rsx! { Tile { icon: Icon::Spark, hue: Hue::Pine } },
                    onclick: move |_| ui.open(Pane::Chat(model::GENERAL_CHAT.into())) }
            }
            ListSection { id: "phone-chat-list", title: "Recent",
                if list.is_empty() { ListRow { title: "No conversations yet." } }
                for (i, c) in list.into_iter().enumerate() { ConversationRow { key: "{i}", conversation: c } }
            }
        }
    }
}

#[component]
fn ConversationRow(conversation: Conversation) -> Element {
    let ui = use_context::<Ui>();
    let c = conversation;
    let (leading, open) = match c.open.clone() {
        Open::Topic { id, icon, hue } => (
            rsx! { Tile { icon, hue } },
            EventHandler::new(move |()| {
                let session = model::chat_session(&id);
                ui.navigate(Route { pane: Pane::Chat(session), ..Route::of(Place::Topic(id.clone())) });
            }),
        ),
        Open::Thread { key, source } => {
            let title = c.title.clone();
            (rsx! { ChannelGlyph { channel: channel(source) } }, EventHandler::new(move |()| ui.open(Pane::Thread(key.clone(), title.clone()))))
        }
    };
    rsx! { ListRow { title: c.title, subtitle: c.subtitle, trailing: c.when, dot: c.unread, leading, onclick: open } }
}

/// A conversation with the agent: who it is with in the bar, the turns, and
/// the composer at the bottom.
#[component]
pub(super) fn ChatScreen(session: String) -> Element {
    let ui = use_context::<Ui>();
    let title = chat_title(&ui, &session);
    // Whether a reply is on its way, not each chunk of it.
    let busy = use_memo(move || ui.pending.read().is_some());
    let agent = ui.agent_name();
    let subtitle = if busy() { format!("{} is answering…", if agent.is_empty() { "The agent" } else { &agent }) } else { agent };
    rsx! {
        // The bar floats over the conversation, which scrolls under it; the
        // composer floats over its bottom (`ChatBody`).
        div { id: "phone-chat", class: "relative flex flex-col flex-auto min-h-0 bg-page [--screen:var(--page)]",
            div { class: "relative flex flex-col flex-auto min-h-0 [&_.ui-msg]:text-phone", ChatBody { phone: true } }
            div { class: "float-top z-[3]",
                NavBar { id: "phone-nav", title, subtitle, back_label: back_label(ui), onback: move |_| ui.back() }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversations_are_in_the_order_they_moved_whatever_the_zone_of_their_times() {
        // A topic's chat at 10:00 UTC; a discussion at 11:30 UTC, stamped in a
        // zone twelve hours behind, which a string sort puts first in any zone.
        let chat = ChatLine { text: "Booked".into(), at: "2026-12-01 10:00".into(), timestamp: dates::parse_time("2026-12-01T10:00:00Z"), ..Default::default() };
        let thread = ThreadRow { key: "tg".into(), title: "Car group".into(), sort: "2026-11-30T23:30:00-12:00".into(), ..Default::default() };
        let w = Workspace {
            topics: vec![TopicView { id: "car".into(), title: "Mazda".into(), chat: vec![chat], threads: vec![thread], ..Default::default() }],
            ..Default::default()
        };
        let order: Vec<String> = conversations(&w, "2026-12-01").into_iter().map(|c| c.title).collect();
        assert_eq!(order, ["Car group", "Mazda"]);
    }
}
