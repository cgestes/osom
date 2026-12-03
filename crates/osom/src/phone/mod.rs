//! Osom on a phone: one screen at a time, under a bar with the way back,
//! over a tab bar (Today · Topics · Chat). Each tab keeps its own steps
//! (`router::PhoneTab`), and a screen is the window's route drawn for a
//! finger: inset grouped lists, iOS type sizes, a conversation or a page
//! full screen. Swiping from the screen's left edge goes back. The Mac's
//! panes are `lib.rs`'s; both draw the same `Workspace`.
use super::*;
use margin_ui::{BarButton, LargeTitle, ListRow, ListSection, NavBar, Sheet, TabBar, TabBarItem};

mod chats;
mod connection;
mod note;
mod settings;
mod spaces;
mod today;
mod topic;
mod topics;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use connection::ConnectionSetup;
pub(crate) use connection::{ConnectionSheet, PhoneConnection};

/// How far from the left edge a swipe back starts, and how far it goes.
const EDGE: f64 = 24.0;
const SWIPE: f64 = 70.0;
/// How far a screen scrolls before its large title has gone under the bar,
/// and how far a pull from the top goes before it refreshes.
const TITLE_GONE: f64 = 44.0;
const PULL: f64 = 70.0;

/// One of the phone's own sheets over the screen.
#[derive(Clone, Copy, PartialEq)]
enum PhoneSheet {
    /// The spaces, then the settings (`spaces::SpacesSheet`), from the
    /// round button and the Topics title.
    Spaces,
    /// The topic a new note goes in (`note::NoteSheet`), from Today's pencil.
    Note,
}

/// The phone's sheet that is open, if one is: there is one at a time.
#[derive(Clone, Copy)]
struct Sheets(Signal<Option<PhoneSheet>>);

impl Sheets {
    fn open(mut self, sheet: PhoneSheet) {
        self.0.set(Some(sheet));
    }

    fn close(mut self) {
        self.0.set(None);
    }
}

#[component]
pub(super) fn PhoneShell() -> Element {
    let ui = use_context::<Ui>();
    let sheets = use_context_provider(|| Sheets(Signal::new(None)));
    let place = (ui.place)();
    let tab = (ui.tab)();
    let pane = (ui.pane)();
    let mut swipe = use_signal(|| None::<(f64, f64)>);
    let full = !tabs_shown(&ui);
    let loaded = ui.ws.read().is_some();
    let screen = match (pane, place) {
        // First-time setup draws its own rows; the other states are notes.
        _ if !loaded && ui.live().is_none() && !cfg!(target_arch = "wasm32") => rsx! { Screen { bar: rsx! { Bar { scroll_title: "Connect", bare: true } }, Center {} } },
        _ if !loaded => rsx! { Screen { bar: rsx! { Bar { title: "Osom" } }, div { class: "px-4 pt-2", Center {} } } },
        (Pane::Chat(session), _) => rsx! { chats::ChatScreen { key: "{session}", session } },
        // A page draws its own bars (`page_bar`), a transcript its `PaneBar`.
        (Pane::Doc(path), _) => rsx! { div { class: FULL_SCREEN, DocPane { key: "{path}", path } } },
        (Pane::NewNote(topic, n), _) => rsx! { div { class: FULL_SCREEN, NewNotePane { key: "{n}", topic, n } } },
        (Pane::Thread(key, title), _) => rsx! { div { class: FULL_SCREEN, TranscriptPane { key: "{key}", session_key: key, title } } },
        (Pane::Tab, Place::Today) => rsx! { today::TodayScreen {} },
        (Pane::Tab, Place::Topics) => rsx! { topics::TopicsScreen {} },
        (Pane::Tab, Place::Inbox) => rsx! { topics::InboxScreen {} },
        (Pane::Tab, Place::Chats) => rsx! { chats::ChatsScreen {} },
        // A Mac's and a browser's: a browser as narrow as a phone shows it too.
        (Pane::Tab, Place::Dashboard) => rsx! {
            Screen { bar: rsx! { Bar { title: "Dashboard", back: true } },
                div { class: "px-4 pt-2", SpaceDashboard { key: "{Ui::active_space_key(ui.live().as_ref())}" } }
            }
        },
        (Pane::Tab, Place::Topic(id)) => match ui.ws.read().as_ref().is_some_and(|w| w.find(&id).is_some()) {
            true if tab == Tab::Overview => rsx! { topic::TopicScreen { key: "{id}", id } },
            true => rsx! { topic::SectionScreen { key: "{id}-{tab:?}", id, tab } },
            false => rsx! {
                Screen { bar: rsx! { Bar { back: true } },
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
            inert: ((ui.spaces_modal)() || (sheets.0)().is_some()).then_some(""),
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
                div { class: "float-bottom z-[3] px-5 pt-5 pb-2",
                    PhoneTabs {}
                }
            }
        }
        match (sheets.0)() {
            Some(PhoneSheet::Spaces) => rsx! { spaces::SpacesSheet {} },
            Some(PhoneSheet::Note) => rsx! { note::NoteSheet {} },
            None => rsx! {},
        }
    }
}

/// The tab bar. The Topics tab counts the chats waiting to be filed.
#[component]
fn PhoneTabs() -> Element {
    let ui = use_context::<Ui>();
    let shown = ui.phone_tab();
    let to_file = ui.unfiled_count();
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
/// large title has scrolled under it. With `back`, its way back returns to
/// the step before, named after it. Its `actions` end with the space shown
/// (`space_button`), so another space is two taps away from any screen; a
/// `bare` bar (first-time setup) has none.
#[component]
fn Bar(
    #[props(default)] title: String,
    #[props(default)] scroll_title: String,
    #[props(default)] back: bool,
    #[props(default)] actions: Option<Element>,
    #[props(default)] bare: bool,
) -> Element {
    let ui = use_context::<Ui>();
    let scrolled = try_use_context::<Scrolled>().is_some_and(|s| (s.0)());
    let title = if scrolled && title.is_empty() { scroll_title } else { title };
    let (back_label, onback) = if back { (back_label(ui), Some(EventHandler::new(move |()| ui.back()))) } else { (None, None) };
    let actions = if bare { actions } else { Some(rsx! { {actions} {space_button(ui)} }) };
    rsx! { NavBar { id: "phone-nav", title, back_label, onback, actions } }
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
    // Where a pull started, read by the handlers only, so a tap or a scroll
    // draws nothing; and how far it has come, which the shelf shows.
    let mut start = use_signal(|| None::<f64>);
    let mut pulled = use_signal(|| 0.0_f64);
    let refreshing = use_signal(|| false);
    let drawn = pulled();
    let mut draw = move |d: f64| {
        if *pulled.peek() != d {
            pulled.set(d);
        }
    };
    let mut pull_from = move |y: f64| {
        if refresh && *top.peek() <= 0.5 && !*refreshing.peek() {
            start.set(Some(y));
        }
    };
    let mut pull_to = move |y: f64| {
        if let Some(from) = *start.peek() {
            draw((y - from).max(0.0));
        }
    };
    let mut release = move || {
        if start.take().is_some() && *pulled.peek() >= PULL {
            refresh_now(ui, refreshing);
        }
        draw(0.0);
    };
    let mut cancel = move || {
        start.set(None);
        draw(0.0);
    };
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
            // `overscroll-y-contain`: a phone's browser keeps its own pull
            // (a reload) and its bounce off this list.
            div { id, class: "absolute inset-0 overflow-y-auto overscroll-y-contain pt-14 {room}",
                onscroll: move |e| {
                    let t = e.data().scroll_top();
                    top.set(t);
                    if *scrolled.peek() != (t > TITLE_GONE) {
                        scrolled.set(t > TITLE_GONE);
                    }
                },
                // A pull: a mouse's, or natively a finger's, as pointer events.
                onpointerdown: move |e| {
                    if !browser_finger(&e) {
                        pull_from(e.client_coordinates().y);
                    }
                },
                onpointermove: move |e| {
                    if !browser_finger(&e) {
                        pull_to(e.client_coordinates().y);
                    }
                },
                onpointerup: move |e| {
                    if !browser_finger(&e) {
                        release();
                    }
                },
                onpointercancel: move |e| {
                    if !browser_finger(&e) {
                        cancel();
                    }
                },
                // A finger in a browser, as touches: the browser cancels a
                // finger's pointer events once it pans, its touches go on.
                ontouchstart: move |e| {
                    if let Some(t) = e.data().touches().first() {
                        pull_from(t.client_coordinates().y);
                    }
                },
                ontouchmove: move |e| {
                    if let Some(t) = e.data().touches().first() {
                        pull_to(t.client_coordinates().y);
                    }
                },
                ontouchend: move |_| release(),
                ontouchcancel: move |_| cancel(),
                if shelf > 0.0 {
                    div { id: "phone-pull", class: "flex items-end justify-center pb-2 overflow-hidden text-small text-faint", style: "height: {shelf}px;",
                        if refreshing() { "Refreshing…" } else if drawn >= PULL { "Release to refresh" } else { "Pull to refresh" }
                    }
                }
                div { class: "flex flex-col [&>.ui-banner]:mx-4 [&>.ui-banner]:mt-2",
                    OfflineStrip {}
                    WindowBanners {}
                }
                {children}
            }
            div { class: "float-top z-[2]", {bar} }
            if let Some(footer) = footer {
                // Above the tabs, whose own fade it sits in; without them, over its own.
                div { class: if tabs { "absolute inset-x-0 bottom-[78px] z-[4] px-4 pointer-events-none [&>*]:pointer-events-auto" } else { "float-bottom z-[4] px-4 pt-6 pb-3" },
                    {footer}
                }
            }
        }
    }
}

/// A phone has no status menu: while the gateway can't be used, a line at
/// the top of each screen says why, and Details opens the sheet of spaces,
/// whose settings say more. For a moment after it answers again, the line says so. A screen
/// with nothing to show yet says why itself (`Center`).
#[component]
fn OfflineStrip() -> Element {
    let ui = use_context::<Ui>();
    let sheets = use_context::<Sheets>();
    if ui.ws.read().is_none() || !ui.live().is_some_and(|l| l.paired()) {
        return rsx! {};
    }
    if (ui.back)() && ui.reach.read().trouble().is_none() {
        return rsx! { Banner { id: "phone-back-online", text: "Back online", tone: Tone::Ok } };
    }
    let Some(words) = ui.reach_words() else {
        return rsx! {};
    };
    rsx! {
        Banner { id: "phone-offline", text: words.headline, tone: Tone::Neutral,
            actions: rsx! {
                Button { id: "phone-offline-details", label: "Connection details", text: "Details", variant: Variant::Touch,
                    onclick: move |_| sheets.open(PhoneSheet::Spaces) }
            },
        }
    }
}

/// A finger's pointer event in a browser, which the browser cancels once the
/// finger pans: its touches drive a pull there instead.
fn browser_finger(e: &PointerEvent) -> bool {
    cfg!(target_arch = "wasm32") && e.data().pointer_type() == "touch"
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

/// A page, a new note or a transcript, on a page's paper.
const FULL_SCREEN: &str = "flex flex-col flex-auto min-h-0 bg-page";

/// The bar the editor draws over a page on a phone: the way back, named
/// after the step before (or the place the page is over, when it opened
/// first), and the page's title.
pub(super) fn page_bar(ui: Ui, title: String, onback: EventHandler<()>) -> HostBar {
    HostBar { back: Some(HostAction { label: back_to(ui), icon: Icon::Back, onclick: onback }), crumb: title, actions: Vec::new() }
}

/// What the way back from a page or a transcript names: the step before,
/// or, when it opened first, the place it is over.
fn back_to(ui: Ui) -> String {
    back_label(ui).unwrap_or_else(|| route_title(&ui, &Route { pane: Pane::Tab, ..ui.route() }))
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
/// title, and its `actions`, then the space shown (`space_button`). A page
/// being opened has a `bare` one: on its page the editor's bar has room
/// for its own.
#[component]
pub(super) fn PaneBar(
    title: String,
    #[props(default)] subtitle: String,
    #[props(default)] actions: Option<Element>,
    #[props(default)] bare: bool,
) -> Element {
    let ui = use_context::<Ui>();
    let actions = if bare { actions } else { Some(rsx! { {actions} {space_button(ui)} }) };
    rsx! { NavBar { id: "phone-nav", title, subtitle, actions, back_label: back_to(ui), onback: move |_| leave_page(ui) } }
}

/// The space shown, by name, at the end of every bar but a page's: what
/// the screen belongs to, and a tap away from the others (the sheet of
/// spaces, then the settings).
fn space_button(ui: Ui) -> Element {
    let name = Some(ui.active_space_title()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Spaces".into());
    let sheets = consume_context::<Sheets>();
    rsx! { BarButton { id: "phone-settings", label: "Spaces and settings", text: name, icon: Icon::ChevronDown, onclick: move |_| sheets.open(PhoneSheet::Spaces) } }
}

/// What the back button names: the step it returns to.
fn back_label(ui: Ui) -> Option<String> {
    ui.previous_route().map(|r| route_title(&ui, &r))
}

/// A step's title, as a back button or a bar names it.
fn route_title(ui: &Ui, route: &Route) -> String {
    match (&route.pane, &route.place) {
        (Pane::Doc(path), _) => page_title(ui, path),
        (Pane::Thread(_, title), _) => title.clone(),
        (Pane::NewNote(..), _) => "New note".into(),
        (Pane::Chat(session), _) => chat_title(ui, session),
        // A topic's other tabs are named by the tab.
        (Pane::Tab, Place::Topic(_)) if route.tab != Tab::Overview => route.tab.label().into(),
        (Pane::Tab, place) => ui.place_title(place),
    }
}

/// A conversation's title: General, or the topic it is about.
fn chat_title(ui: &Ui, session: &str) -> String {
    if model::origin(session) == model::Origin::General {
        return "General".into();
    }
    ui.ws
        .read()
        .as_ref()
        .and_then(|w| w.find_by_session(session).map(|t| t.title.clone()))
        .unwrap_or_else(|| "Chat".into())
}

/// File the Inbox's chat `key` under topic `to`, with a tap you feel.
fn file(ui: Ui, key: &str, to: &str) {
    margin_runtime::haptic::play(margin_runtime::haptic::Haptic::Tap);
    ui.file(key, to);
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
                        onclick: { let key = key.clone(); move |_| file(ui, &key, NOT_A_TOPIC) } }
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
    let onclick = topic.map(|t| EventHandler::new(move |()| ui.go(Place::Topic(t.id.clone()))));
    rsx! { ListRow { title: a.title.clone(), leading: date_box(&a.sort, &today), subtitle, onclick } }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
