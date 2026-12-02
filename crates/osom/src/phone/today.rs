//! Today on a phone: what is coming up across every topic, the chats
//! waiting to be filed, and what was said since yesterday.
use super::*;

#[component]
pub(super) fn TodayScreen() -> Element {
    let ui = use_context::<Ui>();
    let data = use_memo(move || ui.ws.read().as_ref().map(today_data));
    let sheets = use_context::<Sheets>();
    let Some(d) = data() else { return rsx! {} };
    let waiting = ui.unfiled_count();
    let to_file = ui.unfiled(3);
    let summary = [
        (!d.reminders_unavailable).then(|| plural(d.agenda.len(), "reminder", "reminders")),
        Some(plural(d.threads.len(), if d.unread { "new discussion" } else { "recent discussion" }, if d.unread { "new discussions" } else { "recent discussions" })),
        (waiting > 0).then(|| format!("{waiting} to file")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    rsx! {
        Screen { id: "phone-today", refresh: true,
            bar: rsx! { Bar { scroll_title: "Today",
                actions: rsx! {
                    BarButton { id: "phone-new-note", label: "New note", icon: Icon::Pencil, disabled: !ui.can_write(), onclick: move |_| sheets.open(PhoneSheet::Note) }
                    {settings_button(ui)}
                } } },
            LargeTitle { eyebrow: d.label.clone(), title: "Today" }
            p { class: "m-0 px-5 text-heading text-muted", "{summary}" }
            if !d.key_dates.is_empty() {
                ListSection { title: "Key dates", action_label: "Planning",
                    onaction: move |_| ui.open(Pane::Doc(model::PLANNING_PAGE.into())),
                    for entry in d.key_dates.iter() {
                        ListRow { title: "", div { class: "text-heading", MarkdownView { text: entry.markdown.clone(), compact: true } } }
                    }
                }
            }
            ListSection { id: "phone-coming-up", title: "Coming up",
                if d.reminders_unavailable {
                    ListRow { title: "Reminders are unavailable." }
                } else if d.agenda.is_empty() {
                    ListRow { title: "Nothing due in the next three weeks." }
                }
                for (a, t) in d.agenda.iter() {
                    AgendaItem { today: d.today.clone(), agenda: a.clone(), topic: t.clone() }
                }
            }
            if !to_file.is_empty() {
                ListSection { id: "phone-to-file", title: "To file", action_label: "Inbox", action_id: "phone-open-inbox",
                    onaction: move |_| ui.go(Place::Inbox),
                    for item in to_file {
                        ToFileRow { key: "{item.key}", item }
                    }
                }
            }
            if !d.threads.is_empty() {
                ListSection { id: "phone-discussions", title: if d.unread { "New since yesterday" } else { "Recent discussions" },
                    for (th, topic) in d.threads.iter() {
                        ThreadRowItem { key: "{th.key}", thread: th.clone(), topic: topic.clone() }
                    }
                }
            }
            if !d.shopping.is_empty() {
                ListSection { title: "Shopping",
                    for s in d.shopping.iter().cloned() {
                        ListRow { title: s.text.clone(), subtitle: s.topic.title.clone(), chevron: false,
                            leading: rsx! { margin_ui::Checkbox { checked: s.done } },
                            onclick: move |_| toggle(ui, &s.topic.id, false, s.list, s.item, s.path.clone()) }
                    }
                }
            }
        }
    }
}

