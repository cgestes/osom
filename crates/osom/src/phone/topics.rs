//! The Topics tab: the space as its title (tap to switch spaces), a search,
//! the Inbox, the topics, and the people the space knows. A topic with
//! sub-topics lists them on its own screen.
use super::*;

#[component]
pub(super) fn TopicsScreen() -> Element {
    let ui = use_context::<Ui>();
    let query = use_signal(String::new);
    let mut spaces = use_context::<Sheets>().spaces;
    let q = query.read().trim().to_lowercase();
    let ws = ui.ws.read();
    let Some(w) = ws.as_ref() else { return rsx! {} };
    let title = Some(ui.active_space_title()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Topics".into());
    let to_file = unfiled(&ui).len();
    let people = w.find("people");
    let topics: Vec<&TopicView> = w.topics.iter().filter(|t| t.id != "people").collect();
    let found: Vec<&TopicView> = if q.is_empty() {
        Vec::new()
    } else {
        w.all().filter(|t| [&t.title, &t.subtitle, &t.id].iter().any(|s| s.to_lowercase().contains(&q))).collect()
    };
    rsx! {
        Screen { id: "phone-topics", refresh: true,
            bar: rsx! { Bar { scroll_title: title.clone(),
                actions: rsx! {
                    BarButton { id: "phone-new-topic", label: "New topic", icon: Icon::Plus, onclick: move |_| ui.open_new_topic() }
                    {settings_button(ui)}
                } } },
            LargeTitle { id: "phone-space", title, onclick: move |_| spaces.set(true) }
            div { class: "flex items-center gap-1.5 h-9 mx-4 mt-1.5 px-2.5 rounded-[10px] bg-surface text-faint text-phone [&_input]:text-phone [&_.ui-field-ph]:text-phone",
                {ui::icon(Icon::Search)}
                TextField { id: "phone-topic-search", value: query, placeholder: "Search topics" }
            }
            if !q.is_empty() {
                ListSection { title: "Results",
                    if found.is_empty() { ListRow { title: "No topic matches." } }
                    for t in found { TopicItem { key: "{t.id}", topic: t.clone() } }
                }
            } else {
                ListSection {
                    ListRow { id: "phone-inbox", title: w.inbox_title.clone(), trailing: if to_file > 0 { to_file.to_string() } else { String::new() },
                        leading: rsx! { Tile { icon: Icon::Inbox, hue: Hue::Slate } },
                        onclick: move |_| ui.go(Place::Inbox) }
                }
                ListSection { id: "phone-topic-list", title: "Topics",
                    if topics.is_empty() { ListRow { title: "No topics yet: + makes one." } }
                    for t in topics { TopicItem { key: "{t.id}", topic: t.clone() } }
                }
                if let Some(people) = people.filter(|p| !p.children.is_empty()) {
                    ListSection { title: people.title.clone(),
                        for t in people.children.iter() { TopicItem { key: "{t.id}", topic: t.clone() } }
                    }
                }
            }
        }
    }
}

/// A topic as a row: its tile, its title, what is next for it, and whether
/// something in it is unread.
#[component]
pub(super) fn TopicItem(topic: TopicView) -> Element {
    let ui = use_context::<Ui>();
    let t = topic;
    let id = t.id.clone();
    let subs = t.descendant_count();
    let subtitle = [
        Some(if t.next.is_empty() { t.subtitle.clone() } else { t.next.clone() }).filter(|s| !s.is_empty()),
        (subs > 0).then(|| format!("{subs} sub-topic{}", if subs == 1 { "" } else { "s" })),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    rsx! {
        ListRow { id: topic_dom_id("phone-topic", &t.id), title: t.title.clone(), subtitle, dot: t.unread || t.has_unread_descendant(),
            leading: rsx! { Tile { icon: t.icon, hue: t.hue } },
            onclick: move |_| ui.go(Place::Topic(id.clone())) }
    }
}

/// The Inbox: the chats no route files, each with its best guesses.
#[component]
pub(super) fn InboxScreen() -> Element {
    let ui = use_context::<Ui>();
    let ws = ui.ws.read();
    let Some(w) = ws.as_ref() else { return rsx! {} };
    let waiting = unfiled(&ui);
    let filed: Vec<(InboxItem, String)> = {
        let done = ui.filed.read();
        w.inbox.iter().filter_map(|i| done.get(&i.key).map(|to| (i.clone(), to.clone()))).collect()
    };
    rsx! {
        Screen { id: "phone-inbox-screen", refresh: true, bar: rsx! { Bar { scroll_title: w.inbox_title.clone(), back_label: back_label(ui), onback: move |_| ui.back() } },
            LargeTitle { title: w.inbox_title.clone() }
            p { class: "m-0 px-5 text-heading text-muted", "{w.inbox_note}" }
            ListSection { title: "To file",
                if waiting.is_empty() { ListRow { title: "Every chat is filed under a topic." } }
                for item in waiting { ToFileRow { key: "{item.key}", item, guesses: 3 } }
            }
            if !filed.is_empty() {
                ListSection { title: "Filed",
                    for (item, to) in filed {
                        ListRow { key: "{item.key}", title: item.text.clone(),
                            subtitle: if to == "none" { "Not a topic".to_string() } else { format!("Filed in {}", w.find(&to).map(|t| t.title.clone()).unwrap_or(to)) },
                            leading: rsx! { ChannelGlyph { channel: channel(item.source) } } }
                    }
                }
            }
        }
    }
}
