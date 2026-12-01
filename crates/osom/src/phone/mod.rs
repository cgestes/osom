//! Osom on a phone: one screen at a time, under a bar with the way back,
//! over a tab bar (Today · Topics · Chat). Each tab keeps its own steps
//! (`router::PhoneTab`), and a screen is the window's route drawn for a
//! finger: inset grouped lists, iOS type sizes, a conversation or a page
//! full screen. Swiping from the screen's left edge goes back. The Mac's
//! panes are `lib.rs`'s; both draw the same `Workspace`.
use super::*;
use margin_ui::{BarButton, LargeTitle, ListRow, ListSection, NavBar, TabBar, TabBarItem};

mod chats;
mod note;
mod settings;
mod spaces;
mod today;
mod topic;
mod topics;

/// How far from the left edge a swipe back starts, and how far it goes.
const EDGE: f64 = 24.0;
const SWIPE: f64 = 70.0;
/// How far a screen scrolls before its large title has gone under the bar,
/// and how far a pull from the top goes before it refreshes.
const TITLE_GONE: f64 = 44.0;
const PULL: f64 = 70.0;

/// The phone's own sheets, over the screen.
#[derive(Clone, Copy)]
struct Sheets {
    /// The choice of space (`spaces::SpacesSheet`).
    spaces: Signal<bool>,
    /// The topic a new note goes in (`note::NoteSheet`).
    note: Signal<bool>,
}

#[component]
pub(super) fn PhoneShell() -> Element {
    let ui = use_context::<Ui>();
    let sheets = use_context_provider(|| Sheets { spaces: Signal::new(false), note: Signal::new(false) });
    let place = (ui.place)();
    let tab = (ui.tab)();
    let pane = (ui.pane)();
    let mut swipe = use_signal(|| None::<(f64, f64)>);
    let full = !tabs_shown(&ui);
    let loaded = ui.ws.read().is_some();
    let screen = match (pane, place) {
        // First-time setup draws its own rows; the other states are notes.
        _ if !loaded && ui.live().is_none() && !cfg!(target_arch = "wasm32") => rsx! { Screen { bar: rsx! { Bar { scroll_title: "Connect" } }, Center {} } },
        _ if !loaded => rsx! { Screen { bar: rsx! { Bar { title: "Osom", actions: settings_button(ui) } }, div { class: "px-4 pt-2", Center {} } } },
        (Pane::Chat(session), _) => rsx! { chats::ChatScreen { key: "{session}", session } },
        (Pane::Doc(path), _) => rsx! { PageScreen { DocPane { key: "{path}", path } } },
        (Pane::NewNote(topic, n), _) => rsx! { PageScreen { NewNotePane { key: "{n}", topic } } },
        (Pane::Thread(key, title), _) => rsx! {
            div { class: "flex flex-col flex-auto min-h-0 bg-page", TranscriptPane { key: "{key}", session_key: key, title } }
        },
        (Pane::Tab, Place::Today) => rsx! { today::TodayScreen {} },
        (Pane::Tab, Place::Topics) => rsx! { topics::TopicsScreen {} },
        (Pane::Tab, Place::Inbox) => rsx! { topics::InboxScreen {} },
        (Pane::Tab, Place::Chats) => rsx! { chats::ChatsScreen {} },
        (Pane::Tab, Place::Topic(id)) => match ui.ws.read().as_ref().and_then(|w| w.find(&id)).cloned() {
            Some(t) if tab == Tab::Overview => rsx! { topic::TopicScreen { key: "{t.id}", topic: t } },
            Some(t) => rsx! { topic::SectionScreen { key: "{t.id}-{tab:?}", topic: t, tab } },
            None => rsx! {
                Screen { bar: rsx! { Bar { back_label: back_label(ui), onback: move |_| ui.back() } },
                    div { class: "px-4 pt-4", div { class: EMPTY, "This topic is no longer in the space." } }
                }
            },
        },
    };
    // The screen comes in from the side the move went; a tab switched does
    // not slide. Keyed by the step, so each step's screen slides in once.
    let slide = match ui.motion() {
        Some(Way::Forward) => "animate-push",
        Some(Way::Back) => "animate-pop",
        None => "",
    };
    let step = format!("{:?}", ui.route());
    rsx! {
        div { id: "osom-phone", class: "relative flex flex-col w-full h-full min-h-0 overflow-hidden bg-rail text-ink [--screen:var(--rail)]",
            inert: ((ui.spaces_modal)() || (ui.settings_open)() || (sheets.spaces)() || (sheets.note)()).then_some(""),
            div { class: "flex flex-col flex-auto min-h-0",
                onpointerdown: move |e| {
                    let p = e.client_coordinates();
                    swipe.set((p.x <= EDGE && ui.can_go_back()).then_some((p.x, p.y)));
                },
                onpointerup: move |e| {
                    if let Some((x, y)) = swipe.take() {
                        let p = e.client_coordinates();
                        if p.x - x >= SWIPE && (p.y - y).abs() < SWIPE {
                            ui.back();
                        }
                    }
                },
                onpointercancel: move |_| swipe.set(None),
                div { key: "{step}", class: "flex flex-col flex-auto min-h-0 {slide}", {screen} }
            }
            // The tabs float over the bottom of the screen, the page fading out under them.
            if !full {
                div { class: "absolute bottom-0 inset-x-0 z-[3] px-5 pt-5 pb-2 edge-fade-bottom pointer-events-none [&>nav]:pointer-events-auto",
                    PhoneTabs {}
                }
            }
        }
        if (ui.settings_open)() {
            settings::SettingsSheet {}
        }
        if (sheets.spaces)() {
            spaces::SpacesSheet {}
        }
        if (sheets.note)() {
            note::NoteSheet {}
        }
    }
}

/// The tab bar. The Topics tab counts the chats waiting to be filed.
#[component]
fn PhoneTabs() -> Element {
    let ui = use_context::<Ui>();
    let shown = ui.phone_tab();
    let to_file = unfiled(&ui).len();
    let items = PhoneTab::ALL
        .into_iter()
        .map(|t| {
            let (id, label, icon) = match t {
                PhoneTab::Today => ("phone-tab-today", "Today", Icon::Calendar),
                PhoneTab::Topics => ("phone-tab-topics", "Topics", Icon::Folder),
                PhoneTab::Chat => ("phone-tab-chat", "Chat", Icon::Chat),
            };
            let badge = if t == PhoneTab::Topics { to_file } else { 0 };
            TabBarItem { id: id.into(), label, icon, selected: t == shown, badge }
        })
        .collect();
    rsx! { TabBar { label: "Osom", items, onselect: move |i: usize| ui.select_tab(PhoneTab::ALL[i]) } }
}

/// Whether a screen has scrolled its own title under its bar.
#[derive(Clone, Copy)]
struct Scrolled(Signal<bool>);

/// Whether the tab bar shows: a conversation and a page being written take
/// the whole screen.
fn tabs_shown(ui: &Ui) -> bool {
    !matches!((ui.pane)(), Pane::Chat(_) | Pane::Doc(_) | Pane::NewNote(..))
}

/// A screen's bar: `NavBar`, taking the screen's `scroll_title` once its
/// large title has scrolled under it.
#[component]
fn Bar(
    #[props(default)] title: String,
    #[props(default)] scroll_title: String,
    #[props(default)] back_label: Option<String>,
    #[props(default)] onback: Option<EventHandler<()>>,
    #[props(default)] actions: Option<Element>,
) -> Element {
    let scrolled = try_use_context::<Scrolled>().is_some_and(|s| (s.0)());
    let title = if scrolled && title.is_empty() { scroll_title } else { title };
    match onback {
        Some(onback) => rsx! { NavBar { id: "phone-nav", title, back_label, onback, actions } },
        None => rsx! { NavBar { id: "phone-nav", title, actions } },
    }
}

/// A screen: what it shows, scrolling under its bar, which floats over its
/// top with the page fading out under it, and an optional `footer` floating
/// over its bottom, above the tab bar (Ask about …). With `refresh`, a pull
/// down from its top reads the space again.
#[component]
fn Screen(
    bar: Element,
    #[props(default)] id: Option<String>,
    #[props(default)] footer: Option<Element>,
    #[props(default)] refresh: bool,
    children: Element,
) -> Element {
    let ui = use_context::<Ui>();
    let mut scrolled = use_signal(|| false);
    use_context_provider(|| Scrolled(scrolled));
    // How far down the screen is, read by the pull; drawing does not follow it.
    let mut top = use_signal(|| 0.0_f64);
    // Where a pull started, and how far it has come.
    let mut pull = use_signal(|| None::<(f64, f64)>);
    let refreshing = use_signal(|| false);
    let drawn = pull().map_or(0.0, |(_, d)| d);
    let shelf = if refreshing() { 40.0 } else { (drawn * 0.5).min(56.0) };
    // Room at the bottom for what floats there: the tab bar, the footer, both.
    let tabs = tabs_shown(&ui);
    let room = match (tabs, footer.is_some()) {
        (true, true) => "pb-36",
        (true, false) | (false, true) => "pb-24",
        (false, false) => "pb-8",
    };
    rsx! {
        div { class: "relative flex-auto min-h-0",
            div { id, class: "absolute inset-0 overflow-y-auto pt-14 {room}",
                onscroll: move |e| {
                    let t = e.data().scroll_top();
                    top.set(t);
                    if *scrolled.peek() != (t > TITLE_GONE) {
                        scrolled.set(t > TITLE_GONE);
                    }
                },
                onpointerdown: move |e| {
                    if refresh && *top.peek() <= 0.5 && !*refreshing.peek() {
                        pull.set(Some((e.client_coordinates().y, 0.0)));
                    }
                },
                onpointermove: move |e| {
                    let start = (*pull.peek()).map(|(y, _)| y);
                    if let Some(y) = start {
                        pull.set(Some((y, (e.client_coordinates().y - y).max(0.0))));
                    }
                },
                onpointerup: move |_| {
                    if let Some((_, d)) = pull.take()
                        && d >= PULL
                    {
                        refresh_now(ui, refreshing);
                    }
                },
                onpointercancel: move |_| pull.set(None),
                if shelf > 0.0 {
                    div { id: "phone-pull", class: "flex items-end justify-center pb-2 overflow-hidden text-small text-faint", style: "height: {shelf}px;",
                        if refreshing() { "Refreshing…" } else if drawn >= PULL { "Release to refresh" } else { "Pull to refresh" }
                    }
                }
                div { class: "flex flex-col [&>.ui-banner]:mx-4 [&>.ui-banner]:mt-2",
                    WindowBanners {}
                }
                {children}
            }
            div { class: "absolute top-0 inset-x-0 z-[2] pb-4 edge-fade-top pointer-events-none [&>*]:pointer-events-auto", {bar} }
            if let Some(footer) = footer {
                div { class: "absolute inset-x-0 z-[4] px-4 pointer-events-none [&>*]:pointer-events-auto",
                    class: if tabs { "bottom-[78px]" } else { "bottom-0 pt-6 pb-3 edge-fade-bottom" },
                    {footer}
                }
            }
        }
    }
}

/// Read the space and the list of spaces again, saying so for a moment.
fn refresh_now(ui: Ui, mut refreshing: Signal<bool>) {
    margin_runtime::haptic::play(margin_runtime::haptic::Haptic::Tap);
    refreshing.set(true);
    ui.refresh.call(());
    ui.refresh_spaces();
    spawn(async move {
        hub::pause(std::time::Duration::from_millis(900)).await;
        refreshing.set(false);
    });
}

/// A page or a new note, full screen. The editor draws a phone's bar
/// (`page_bar`) and its tools at the bottom, and scrolls the page between.
#[component]
fn PageScreen(children: Element) -> Element {
    rsx! {
        div { class: "flex flex-col flex-auto min-h-0 bg-page", {children} }
    }
}

/// The bar the editor draws over a page on a phone: the way back, named
/// after the step before (or the place the page is over, when it opened
/// first), and the page's title.
pub(super) fn page_bar(ui: Ui, title: String, onback: EventHandler<()>) -> HostBar {
    let label = back_label(ui).unwrap_or_else(|| route_title(&ui, &Route { pane: Pane::Tab, ..ui.route() }));
    HostBar { back: Some(HostAction { label, icon: Icon::Back, onclick: onback }), crumb: title, actions: Vec::new() }
}

/// Back from a page: to the step before, or to the place it is over when
/// it opened first.
pub(super) fn leave_page(ui: Ui) {
    if ui.can_go_back() { ui.back() } else { ui.close_pane() }
}

/// A page's title: the topic's name on its own page, a note's, a list's or
/// a document's title, or else the file's name without `.md`.
pub(super) fn page_title(ui: &Ui, path: &str) -> String {
    let path = path.split('#').next().unwrap_or_default();
    let ws = ui.ws.read();
    let named = ws.as_ref().and_then(|w| {
        w.all().find_map(|t| {
            if t.overview_path.as_deref() == Some(path) {
                return Some(t.title.clone());
            }
            let note = t.notes.iter().find(|n| n.path == path).map(|n| n.title.clone());
            let list = t.lists.iter().chain(t.procedures.iter()).find(|l| l.path.as_deref() == Some(path)).map(|l| l.title.clone());
            let doc = t.docs.iter().find(|d| d.path.as_deref() == Some(path)).map(|d| d.name.clone());
            note.or(list).or(doc)
        })
    });
    named.filter(|t| !t.is_empty()).unwrap_or_else(|| model::basename(path).trim_end_matches(".md").to_string())
}

/// The bar of a page, a new note or a transcript on a phone: back to the
/// step before (or, when it opened first, to the place it is over), its
/// title, and its `actions`.
#[component]
pub(super) fn PaneBar(title: String, #[props(default)] subtitle: String, #[props(default)] actions: Option<Element>) -> Element {
    let ui = use_context::<Ui>();
    let label = back_label(ui).unwrap_or_else(|| route_title(&ui, &Route { pane: Pane::Tab, ..ui.route() }));
    rsx! {
        NavBar { id: "phone-nav", title, subtitle, actions, back_label: label,
            onback: move |_| if ui.can_go_back() { ui.back() } else { ui.close_pane() } }
    }
}

/// The round button that opens Settings, marked with the space's initial.
fn settings_button(mut ui: Ui) -> Element {
    let title = ui.active_space_title();
    let mark = title.chars().next().map_or_else(|| "O".to_string(), |c| c.to_uppercase().to_string());
    rsx! { BarButton { id: "phone-settings", label: "Settings", mark, onclick: move |_| ui.settings_open.set(true) } }
}

/// What the back button names: the step it returns to.
fn back_label(ui: Ui) -> Option<String> {
    ui.previous_route().map(|r| route_title(&ui, &r))
}

/// A step's title, as a back button or a bar names it.
fn route_title(ui: &Ui, route: &Route) -> String {
    let ws = ui.ws.read();
    match (&route.pane, &route.place) {
        (Pane::Doc(path), _) => {
            drop(ws);
            page_title(ui, path)
        }
        (Pane::Thread(_, title), _) => title.clone(),
        (Pane::NewNote(..), _) => "New note".into(),
        (Pane::Chat(session), _) => chat_title(ui, session),
        (Pane::Tab, Place::Today) => "Today".into(),
        (Pane::Tab, Place::Topics) => "Topics".into(),
        (Pane::Tab, Place::Chats) => "Chats".into(),
        (Pane::Tab, Place::Inbox) => ws.as_ref().map(|w| w.inbox_title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Inbox".into()),
        (Pane::Tab, Place::Topic(id)) => match route.tab {
            Tab::Overview => ws.as_ref().and_then(|w| w.find(id)).map_or_else(|| id.clone(), |t| t.title.clone()),
            tab => tab_label(tab).into(),
        },
    }
}

/// A conversation's title: General, or the topic it is about.
fn chat_title(ui: &Ui, session: &str) -> String {
    if session == model::GENERAL_CHAT {
        return "General".into();
    }
    ui.ws
        .read()
        .as_ref()
        .and_then(|w| w.all().find(|t| model::chat_session(&t.id) == session).map(|t| t.title.clone()))
        .unwrap_or_else(|| "Chat".into())
}

fn tab_label(tab: Tab) -> &'static str {
    match tab {
        Tab::Overview => "Overview",
        Tab::Discussions => "Discussions",
        Tab::Calendar => "Calendar",
        Tab::Questions => "Questions",
        Tab::Docs => "Docs",
        Tab::Procedures => "Procedures",
        Tab::Lists => "Lists",
        Tab::Code => "Code",
        Tab::Notes => "Notes",
    }
}

/// The Inbox's chats not filed yet.
fn unfiled(ui: &Ui) -> Vec<InboxItem> {
    let filed = ui.filed.read();
    ui.ws.read().as_ref().map_or_else(Vec::new, |w| w.inbox.iter().filter(|i| !filed.contains_key(&i.key)).cloned().collect())
}

/// File the Inbox's chat `key` under topic `to` (`none`: not a topic).
fn file(ui: Ui, key: &str, to: &str) {
    margin_runtime::haptic::play(margin_runtime::haptic::Haptic::Tap);
    let mut filed = ui.filed;
    filed.write().insert(key.to_string(), to.to_string());
}

/// A chat waiting to be filed: what was said, where, and the answers: the
/// best guesses, Not a topic when there is a guess, and Read.
#[component]
fn ToFileRow(item: InboxItem, #[props(default)] guesses: usize) -> Element {
    let ui = use_context::<Ui>();
    let ws = ui.ws.read();
    let suggested: Vec<(String, String)> = item
        .suggestions
        .iter()
        .filter_map(|(id, _)| ws.as_ref()?.find(id).map(|t| (id.clone(), t.title.clone())))
        .take(guesses.max(1))
        .collect();
    let key = item.key.clone();
    rsx! {
        ListRow { title: item.text.clone(), wrap: true, chevron: false,
            leading: rsx! { ChannelGlyph { channel: channel(item.source) } },
            subtitle: format!("{} · {} · {}", item.source.name(), item.place, item.when),
            div { class: "flex flex-wrap gap-2 mt-2.5",
                for (id, title) in suggested.iter().cloned() {
                    Button { key: "{id}", label: format!("File in {title}"), variant: Variant::Touch,
                        onclick: { let (key, id) = (key.clone(), id.clone()); move |_| file(ui, &key, &id) } }
                }
                if !suggested.is_empty() {
                    Button { id: format!("phone-not-topic-{key}"), label: "Not a topic", variant: Variant::Touch,
                        onclick: { let key = key.clone(); move |_| file(ui, &key, "none") } }
                }
                Button { label: "Read", variant: Variant::Touch,
                    onclick: { let (key, place) = (item.key.clone(), item.place.clone()); move |_| ui.open(Pane::Thread(key.clone(), place.clone())) } }
            }
        }
    }
}

/// A conversation as a row: where it comes from, what was last said, when.
#[component]
fn ThreadRowItem(thread: ThreadRow, #[props(default)] topic: String) -> Element {
    let ui = use_context::<Ui>();
    let th = thread;
    let (key, title) = (th.key.clone(), th.title.clone());
    let subtitle = if topic.is_empty() { th.snippet.clone() } else { format!("{topic} · {}", th.snippet) };
    rsx! {
        ListRow { title: th.title.clone(), dot: th.unread, trailing: th.when.clone(), subtitle,
            leading: rsx! { ChannelGlyph { channel: channel(th.source) } },
            onclick: move |_| ui.open(Pane::Thread(key.clone(), title.clone())) }
    }
}

/// A row for each reminder: its date, what it is, and where it pings.
#[component]
fn AgendaItem(agenda: Agenda, today: String, #[props(default)] topic: Option<TopicTag>) -> Element {
    let ui = use_context::<Ui>();
    let a = agenda;
    let subtitle = [topic.as_ref().map(|t| t.title.clone()), a.repeats.then(|| "repeats".to_string()), (!a.deliver_to.is_empty()).then(|| a.deliver_to.clone())]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    match topic {
        Some(t) => rsx! { ListRow { title: a.title.clone(), leading: date_box(&a.sort, &today), subtitle, onclick: move |_| ui.go(Place::Topic(t.id.clone())) } },
        None => rsx! { ListRow { title: a.title.clone(), leading: date_box(&a.sort, &today), subtitle } },
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
