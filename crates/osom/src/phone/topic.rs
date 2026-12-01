//! A topic on a phone: its tile and title, its main actions, then a section
//! for each kind of thing it holds (sub-topics, next up, discussions, notes,
//! questions, docs, lists), the first few of each with See all for the rest
//! on a screen of its own. "Ask about …" at the bottom opens its chat.
use super::*;
use margin_ui::{ActionTile, AskBar};

/// How many of each kind a topic's screen shows before See all.
const FIRST: usize = 3;

#[component]
pub(super) fn TopicScreen(topic: TopicView) -> Element {
    let ui = use_context::<Ui>();
    let t = topic;
    let today = ui.ws.read().as_ref().map(|w| w.today.clone()).unwrap_or_default();
    let open_q: Vec<QuestionRow> = t.questions.iter().filter(|q| q.open).cloned().collect();
    let see_all = move |tab: Tab| move |_| ui.set_tab(tab);
    let (id, note_id) = (t.id.clone(), t.id.clone());
    let session = model::chat_session(&t.id);
    let page = t.overview_path.clone();
    let subtitle = if t.subtitle.is_empty() { t.next.clone() } else { t.subtitle.clone() };
    let checklists: Vec<(Tab, &Checklist)> =
        t.lists.iter().map(|l| (Tab::Lists, l)).chain(t.procedures.iter().map(|p| (Tab::Procedures, p))).collect();
    rsx! {
        Screen { id: "phone-topic",
            refresh: true,
            bar: rsx! { Bar { scroll_title: t.title.clone(), back_label: back_label(ui), onback: move |_| ui.back() } },
            footer: rsx! { AskBar { id: "phone-ask", label: format!("Ask about {}…", t.title), onclick: move |_| ui.open(Pane::Chat(session.clone())) } },
            div { class: "flex items-center gap-3.5 px-5 pt-1 pb-4",
                Tile { icon: t.icon, hue: t.hue, size: TileSize::Large }
                div { class: "min-w-0",
                    h1 { class: "m-0 truncate text-phone-title/[1.2] font-bold tracking-[-0.02em]", "{t.title}" }
                    if !subtitle.is_empty() { div { class: "truncate text-heading text-muted", "{subtitle}" } }
                }
            }
            div { class: "flex gap-2 mx-4",
                ActionTile { id: "phone-topic-note", label: "Note", icon: Icon::Pencil, disabled: !ui.can_write(), onclick: move |_| ui.new_note(&note_id) }
                ActionTile { id: "phone-topic-page", label: "Page", icon: Icon::File, disabled: page.is_none(),
                    onclick: move |_| if let Some(p) = page.clone() { ui.open(Pane::Doc(p)) } }
                ActionTile { id: "phone-topic-chat", label: "Chat", icon: Icon::Chat, onclick: move |_| ui.open(Pane::Chat(model::chat_session(&id))) }
                div { class: "flex-1 flex [&>div]:flex-1",
                    TopicTelegram { id: t.id.clone(), title: t.title.clone(), links: t.telegram.clone(), requested: t.telegram_requested, tile: true }
                }
            }
            if !t.children.is_empty() {
                ListSection { title: "Sub-topics",
                    for c in t.children.iter() { topics::TopicItem { key: "{c.id}", topic: c.clone() } }
                }
            }
            ListSection { id: "phone-topic-agenda", title: "Next up", action_label: "See all", onaction: see_all(Tab::Calendar),
                if t.agenda.is_empty() { ListRow { title: "No reminders." } }
                for (i, a) in t.agenda.iter().take(FIRST).enumerate() { AgendaItem { key: "{i}", today: today.clone(), agenda: a.clone() } }
            }
            if !t.threads.is_empty() {
                ListSection { id: "phone-topic-threads", action_id: "phone-topic-threads-all", title: "Discussions", action_label: format!("See all {}", t.threads.len()), onaction: see_all(Tab::Discussions),
                    for th in t.threads.iter().take(FIRST) { ThreadRowItem { key: "{th.key}", thread: th.clone() } }
                }
            }
            if !t.notes.is_empty() {
                ListSection { title: "Notes", action_label: format!("See all {}", t.notes.len()), onaction: see_all(Tab::Notes),
                    for n in t.notes.iter().take(FIRST) { NoteItem { key: "{n.path}", note: n.clone() } }
                }
            }
            if !open_q.is_empty() {
                ListSection { title: "Open questions", action_label: format!("See all {}", open_q.len()), onaction: see_all(Tab::Questions),
                    for q in open_q.into_iter().take(FIRST) { QuestionItem { key: "{q.id}", question: q } }
                }
            }
            if !t.docs.is_empty() {
                ListSection { title: "Docs", action_label: format!("See all {}", t.docs.len()), onaction: see_all(Tab::Docs),
                    for (i, d) in t.docs.iter().take(FIRST).enumerate() { DocItem { key: "{i}", doc: d.clone() } }
                }
            }
            if !checklists.is_empty() {
                ListSection { title: "Lists",
                    for (i, (tab, l)) in checklists.into_iter().enumerate() {
                        ListRow { key: "{i}", title: l.title.clone(), subtitle: progress(l), onclick: see_all(tab) }
                    }
                }
            }
            if !t.facts.is_empty() {
                ListSection { title: "Known facts", footer: "What the agent remembers about this topic.",
                    for (k, v) in t.facts.iter() { ListRow { key: "{k}", title: v.clone(), subtitle: k.clone(), wrap: true } }
                }
            }
        }
    }
}

/// One of a topic's sections on a screen of its own: every discussion,
/// reminder, note, question, doc, list or snippet.
#[component]
pub(super) fn SectionScreen(topic: TopicView, tab: Tab) -> Element {
    let ui = use_context::<Ui>();
    let t = topic;
    let today = ui.ws.read().as_ref().map(|w| w.today.clone()).unwrap_or_default();
    let body = match tab {
        Tab::Overview => rsx! {},
        Tab::Discussions => rsx! { PhoneDiscussions { topic: t.clone() } },
        Tab::Calendar => rsx! {
            ListSection {
                for (i, a) in t.agenda.iter().enumerate() { AgendaItem { key: "{i}", today: today.clone(), agenda: a.clone() } }
            }
        },
        Tab::Notes => rsx! {
            ListSection { for n in t.notes.iter() { NoteItem { key: "{n.path}", note: n.clone() } } }
        },
        Tab::Questions => {
            let (open, answered): (Vec<&QuestionRow>, Vec<&QuestionRow>) = t.questions.iter().partition(|q| q.open);
            rsx! {
                ListSection { title: "Open", footer: "The agent asks them only when a conversation touches them.",
                    for q in open { QuestionItem { key: "{q.id}", question: q.clone() } }
                }
                if !answered.is_empty() {
                    ListSection { title: "Answered",
                        for q in answered { ListRow { key: "{q.id}", title: q.question.clone(), subtitle: q.answer.clone(), wrap: true,
                            leading: rsx! { Badge { text: q.id.clone(), tone: Tone::Neutral } } } }
                    }
                }
            }
        }
        Tab::Docs => rsx! {
            ListSection { for (i, d) in t.docs.iter().enumerate() { DocItem { key: "{i}", doc: d.clone() } } }
        },
        Tab::Lists | Tab::Procedures => {
            let procedure = tab == Tab::Procedures;
            let lists = if procedure { &t.procedures } else { &t.lists };
            rsx! {
                for (i, l) in lists.iter().enumerate() {
                    ChecklistSection { key: "{i}", topic: t.id.clone(), list: l.clone(), index: i, procedure }
                }
            }
        }
        Tab::Code => rsx! {
            for s in t.code.iter() {
                ListSection { key: "{s.file}", title: s.file.clone(),
                    pre { class: "m-0 p-4 overflow-x-auto text-ink font-mono text-small/[1.55] whitespace-pre", "{s.code}" }
                }
            }
        },
    };
    rsx! {
        Screen { id: "phone-section",
            refresh: true,
            bar: rsx! { Bar { title: tab_label(tab), back_label: back_label(ui), onback: move |_| ui.back() } },
            {body}
        }
    }
}

/// A list or a procedure: its items to tick, and Edit for the page that
/// holds it.
#[component]
fn ChecklistSection(topic: String, list: Checklist, index: usize, procedure: bool) -> Element {
    let ui = use_context::<Ui>();
    let l = list;
    let items = rsx! {
        for (j, (text, done)) in l.items.iter().enumerate() {
            ListRow { key: "{j}", title: text.clone(), chevron: false, wrap: true,
                leading: rsx! { margin_ui::Checkbox { checked: *done } },
                onclick: { let (topic, path) = (topic.clone(), l.path.clone()); move |_| toggle(ui, &topic, procedure, index, j, path.clone()) } }
        }
    };
    match l.path.clone() {
        Some(p) => rsx! { ListSection { title: l.title.clone(), footer: l.meta.clone(), action_label: "Edit", onaction: move |_| ui.open(Pane::Doc(p.clone())), {items} } },
        None => rsx! { ListSection { title: l.title.clone(), footer: l.meta.clone(), {items} } },
    }
}

/// Every discussion of a topic, filtered by where it happened.
#[component]
fn PhoneDiscussions(topic: TopicView) -> Element {
    let ui = use_context::<Ui>();
    let filter = (ui.filter)();
    let set = move |f: Option<Source>| {
        let mut sig = ui.filter;
        sig.set(f);
    };
    let rows: Vec<&ThreadRow> = topic.threads.iter().filter(|t| filter.is_none_or(|f| t.source == f)).collect();
    rsx! {
        div { class: "flex gap-2 px-4 pt-3 overflow-x-auto [&_.ui-chip]:h-8 [&_.ui-chip]:px-3.5 [&_.ui-chip]:text-heading",
            Chip { label: "All", selected: filter.is_none(), onclick: move |_| set(None) }
            for s in topic.sources() {
                Chip { label: s.name(), icon: Icon::for_channel(channel(s)), selected: filter == Some(s), onclick: move |_| set(Some(s)) }
            }
        }
        ListSection {
            if rows.is_empty() { ListRow { title: "Nothing from this source yet." } }
            for th in rows { ThreadRowItem { key: "{th.key}", thread: th.clone() } }
        }
    }
}

/// A note: its title, the line under it, when it was written.
#[component]
fn NoteItem(note: NoteRow) -> Element {
    let ui = use_context::<Ui>();
    let path = note.path.clone();
    rsx! { ListRow { title: note.title.clone(), subtitle: note.snippet.clone(), trailing: note.when.clone(), onclick: move |_| ui.open(Pane::Doc(path.clone())) } }
}

/// An open question: its id, the question, why it matters.
#[component]
fn QuestionItem(question: QuestionRow) -> Element {
    let q = question;
    let subtitle = if q.why.is_empty() { q.ask_when.clone() } else { q.why.clone() };
    rsx! { ListRow { title: q.question.clone(), subtitle, wrap: true, leading: rsx! { Badge { text: q.id.clone(), tone: Tone::Accent } } } }
}

/// A document: its kind, its name, its size and date. It opens in the
/// editor when it is a page of the space.
#[component]
fn DocItem(doc: DocRow) -> Element {
    let ui = use_context::<Ui>();
    let leading = rsx! { Badge { text: doc.kind.clone(), tone: kind_tone(&doc.kind) } };
    match doc.path.clone() {
        Some(p) => rsx! { ListRow { title: doc.name.clone(), subtitle: doc.meta.clone(), leading, onclick: move |_| ui.open(Pane::Doc(p.clone())) } },
        None => rsx! { ListRow { title: doc.name.clone(), subtitle: doc.meta.clone(), leading } },
    }
}

/// How far a list is: `2 of 5 done`.
fn progress(list: &Checklist) -> String {
    let done = list.items.iter().filter(|(_, d)| *d).count();
    format!("{done} of {} done", list.items.len())
}
