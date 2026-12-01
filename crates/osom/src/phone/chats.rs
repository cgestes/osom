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
    /// Local time, `YYYY-MM-DD HH:MM`, for the order.
    sort: String,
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
fn last_said(lines: &[ChatLine], today: &str) -> (String, String, String) {
    let Some(last) = lines.last() else { return Default::default() };
    let at = display_at(last);
    let when = match day_of(&at) {
        Some(day) if day == today => clock_of(&at).unwrap_or_default(),
        Some(day) => day_divider_label(day, today),
        None => String::new(),
    };
    let line = last.text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
    let line = line.replace("**", "").replace('`', "").trim_start_matches(['-', '*', '#', ' ']).to_string();
    (line, when, at)
}

fn conversations(w: &Workspace, today: &str) -> Vec<Conversation> {
    let mut seen = std::collections::HashSet::new();
    let mut all: Vec<Conversation> = w
        .all()
        .filter(|t| !t.chat.is_empty())
        .map(|t| {
            let (subtitle, when, sort) = last_said(&t.chat, today);
            Conversation { title: t.title.clone(), subtitle, when, sort, unread: false, open: Open::Topic { id: t.id.clone(), icon: t.icon, hue: t.hue } }
        })
        .collect();
    for t in w.all() {
        for th in t.threads.iter().filter(|th| seen.insert(th.key.clone())) {
            all.push(Conversation {
                title: th.title.clone(),
                subtitle: format!("{} · {}", t.title, th.snippet),
                when: th.when.clone(),
                sort: th.sort.replacen('T', " ", 1),
                unread: th.unread,
                open: Open::Thread { key: th.key.clone(), source: th.source },
            });
        }
    }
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
    rsx! { ListRow { title: c.title, subtitle: c.subtitle, trailing: c.when, dot: c.unread, leading, onclick: move |_| open.call(()) } }
}

/// A conversation with the agent: who it is with in the bar, the turns, and
/// the composer at the bottom.
#[component]
pub(super) fn ChatScreen(session: String) -> Element {
    let ui = use_context::<Ui>();
    let title = chat_title(&ui, &session);
    let busy = ui.pending.read().is_some();
    let agent = ui.agent_name();
    let subtitle = if busy { format!("{} is answering…", if agent.is_empty() { "The agent" } else { &agent }) } else { agent };
    rsx! {
        // The bar floats over the conversation, which scrolls under it; the
        // composer floats over its bottom (`ChatBody`).
        div { id: "phone-chat", class: "relative flex flex-col flex-auto min-h-0 bg-page [--screen:var(--page)]",
            div { class: "relative flex flex-col flex-auto min-h-0 [&_.ui-msg]:text-phone", ChatBody { phone: true } }
            div { class: "absolute top-0 inset-x-0 z-[3] pb-4 edge-fade-top pointer-events-none [&>*]:pointer-events-auto",
                NavBar { id: "phone-nav", title, subtitle, back_label: back_label(ui), onback: move |_| ui.back() }
            }
        }
    }
}
