//! Osom: the agent's topics, a window of their own over the editor. The
//! Topics window shows the agent's space as a notebook.
//!
//! `osom` reads the space and the agent's conversations (ZeroClaw) into a
//! `view::Workspace`, and the views render it from `ui` components. The window,
//! its state and the sidebar are here; `today` has Today and the Inbox, `topic`
//! a topic's page, `pages` a document or transcript in its own pane, and `chat`
//! the agent's chat and pairing.
#[cfg(not(target_arch = "wasm32"))]
pub mod cli;
#[cfg(not(target_arch = "wasm32"))]
pub mod commands;
mod live;
mod view;
mod chat;
mod pages;
mod spaces_ui;
mod today;
mod topic;
use margin_editor::CommentAgent;
use crate::live::{Live, load, sync_warning};
use crate::view::*;
use chat::*;
use pages::*;
use spaces_ui::*;
use today::*;
use topic::*;
use margin_ui as ui;
use margin_ui::{
    self, Badge, Banner, Button, Card, CardTitle, CheckItem, Chip, Composer, DateBox, Message,
    MessageStyle, NavItem, Row, Rows, ChannelGlyph, SubItem, TabItem, Tabs, TextField, Tile, TileSize, Tone, Variant,
};
use margin_runtime::worker::{ApprovalReply, batch, turn_with_approval};
use margin_editor::{Comments, Host, HostAction, HostBar, MarkdownView, NotebookOptions, View};
use margin_ui::prelude::*;
use margin_core::dates;
use osom_hub::{self as hub, Ask, ChatEvent, Endpoints, Page};
use osom_topics as model;
use osom_topics::calendar;
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(all(test, not(target_arch = "wasm32")))]
use std::time::Duration;
use tokio::sync::watch;

// ── Shared layout classes ───────────────────────────────────────────────────
const SHELL_CSS: &str = include_str!("osom.css");
const CRUMB: &str = "min-h-4 mb-1 text-faint text-[11.5px]";
const PAGE_H1: &str = "m-0 text-ink font-display text-[34px]/[1.1] font-normal";
const PAGE_META: &str = "mt-[3px] text-faint text-[12px]";
const EMPTY: &str = "py-7 px-4 border border-dashed border-line-strong rounded-lg text-faint text-center";
const EMPTY_SMALL: &str = "p-3 border border-dashed border-line-strong rounded-lg text-faint text-center";
const TWO_COL: &str = "flex flex-wrap items-start gap-3.5 [&>.ui-card]:flex-none [&>.ui-card]:w-[calc(50%-7px)] max-[1080px]:[&>.ui-card]:w-full";
const PANEBAR: &str = "sticky top-0 z-[6] flex items-center justify-start gap-2 min-h-10 pb-2 bg-page border-0 border-b border-solid border-line";
const PANEBAR_CRUMB: &str = "min-w-0 overflow-hidden text-muted type-mono-ui whitespace-nowrap";

// ── Start ───────────────────────────────────────────────────────────────────

/// Where the window opens:
/// `osom [--open <topic|today|inbox>] [--tab <name>] [--doc <path>]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    place: Place,
    tab: Tab,
    doc: Option<String>,
}

impl Start {
    /// The window's start, from the parsed `osom` command line.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_cli(args: &crate::cli::TopicsArgs) -> Self {
        Self::build(args.open.as_deref(), args.tab.unwrap_or(Tab::Overview), args.doc.as_deref())
    }

    /// The browser app's start, from URL query parameters (`?open=…&tab=…&doc=…`).
    pub fn for_web(open: Option<&str>, tab: Option<&str>, doc: Option<&str>) -> Self {
        let tab = tab.and_then(Tab::parse).unwrap_or(Tab::Overview);
        Self::build(open, tab, doc)
    }

    fn build(open: Option<&str>, tab: Tab, doc: Option<&str>) -> Self {
        let place = match open.filter(|s| !s.is_empty()) {
            Some("today") => Place::Today,
            Some("inbox") => Place::Inbox,
            Some("spaces") => Place::Spaces,
            Some(id) => Place::Topic(id.into()),
            None => Place::Today,
        };
        Self {
            place,
            tab,
            doc: doc.filter(|d| !d.is_empty()).map(String::from),
        }
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    fn new(open: Option<&str>, tab: Option<&str>, doc: Option<&str>) -> Self {
        let tab = tab.and_then(Tab::parse).unwrap_or(Tab::Overview);
        Self::build(open, tab, doc)
    }
}

// ── Window state ────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
enum Place {
    Today,
    Inbox,
    Spaces,
    Topic(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(clap::ValueEnum))]
pub enum Tab {
    Overview,
    Discussions,
    Calendar,
    Questions,
    Docs,
    Procedures,
    Lists,
    Code,
}

impl Tab {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "overview" => Some(Self::Overview),
            "discussions" => Some(Self::Discussions),
            "calendar" => Some(Self::Calendar),
            "questions" => Some(Self::Questions),
            "docs" => Some(Self::Docs),
            "procedures" => Some(Self::Procedures),
            "lists" => Some(Self::Lists),
            "code" => Some(Self::Code),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Pane {
    Tab,
    Doc(String),
    Thread(String, String),
}

/// The pane a phone shows; a wider window shows all three.
#[derive(Clone, Copy, PartialEq)]
enum Column {
    Topics,
    Workspace,
    Chat,
}

impl Column {
    /// Each pane with its button's label and icon.
    const ALL: [(Self, &'static str, Icon); 3] = [
        (Self::Topics, "Topics", Icon::Folder),
        (Self::Workspace, "Workspace", Icon::Book),
        (Self::Chat, "Chat", Icon::Chat),
    ];

    /// The shell's class is `show-{name}` (`osom.css` keys on it) and the
    /// pane's button is `osom-show-{name}`.
    fn name(self) -> &'static str {
        match self {
            Self::Topics => "topics",
            Self::Workspace => "workspace",
            Self::Chat => "chat",
        }
    }
}

/// The conversation in the chat panel. The reply being written is apart,
/// in `Ui::pending`, so a streamed chunk re-renders that reply only.
#[derive(Clone, Debug, Default)]
struct ChatState {
    /// Session these lines belong to.
    session: String,
    lines: Vec<ChatLine>,
    loading: bool,
    /// A tool the agent asks to run: (tool, summary).
    approval: Option<(String, String)>,
    /// Answers the agent's approval request for the turn in flight.
    reply: Option<ApprovalReply>,
    error: Option<String>,
}

#[derive(Clone, Copy)]
struct Ui {
    /// What the window talks to; `None` when Osom is not set up.
    live: Signal<Option<Live>>,
    ws: Signal<Option<Workspace>>,
    place: Signal<Place>,
    tab: Signal<Tab>,
    pane: Signal<Pane>,
    column: Signal<Column>,
    filter: Signal<Option<Source>>,
    filed: Signal<HashMap<String, String>>,
    error: Signal<Option<String>>,
    refresh: Callback<()>,
    chat: Signal<ChatState>,
    /// The agent's reply while it streams in.
    pending: Signal<Option<ChatLine>>,
    /// Transcripts by session key, read with the workspace.
    turns: Signal<HashMap<String, Vec<ChatLine>>>,
    /// Where the space's background sync stands.
    sync: Signal<hub::Status>,
    /// Discovered spaces on the gateway (active + archived when online).
    spaces: Signal<Vec<hub::SpaceInfo>>,
}

impl Ui {
    fn live(&self) -> Option<Live> {
        self.live.read().clone()
    }

    /// The current topic's title and chat context.
    fn topic_brief(&self) -> Option<(String, String)> {
        let Place::Topic(id) = (self.place)() else {
            return None;
        };
        let ws = self.ws.read();
        let t = ws.as_ref()?.find(&id)?;
        Some((t.title.clone(), t.chat_context.clone()))
    }

    fn go(mut self, place: Place) {
        if *self.column.peek() != Column::Workspace {
            self.column.set(Column::Workspace);
        }
        if place == Place::Today
            && *self.place.peek() == Place::Today
            && *self.pane.peek() == Pane::Tab
        {
            return;
        }
        self.place.set(place);
        self.tab.set(Tab::Overview);
        self.open(Pane::Tab);
        self.filter.set(None);
    }

    fn open(mut self, pane: Pane) {
        if pane == Pane::Tab && *self.place.peek() == Place::Today {
            self.refresh.call(());
        }
        self.pane.set(pane);
    }

    /// Show a tab of the topic page; any open doc or conversation closes.
    fn set_tab(mut self, tab: Tab) {
        self.tab.set(tab);
        self.pane.set(Pane::Tab);
    }

    fn session(&self) -> String {
        match (self.place)() {
            Place::Topic(id) => model::chat_session(&id),
            _ => model::GENERAL_CHAT.into(),
        }
    }

    async fn load_workspaces(mut self, mut requests: watch::Receiver<()>) {
        requests.mark_changed(); // Load once when the window opens.
        while requests.changed().await.is_ok() {
            let Some(live) = self.live() else { continue };
            let result = load(&live).await;
            // Requests received during the read become one follow-up load.
            if requests.has_changed().unwrap_or(true) {
                continue;
            }
            match result {
                Ok(loaded) => {
                    self.ws.set(Some(loaded.ws));
                    self.turns.set(loaded.turns);
                    self.error.set(loaded.warning);
                }
                Err(e) => self.error.set(Some(e)),
            }
        }
    }

    async fn follow_sync(mut self, mut statuses: watch::Receiver<hub::Status>) {
        while statuses.changed().await.is_ok() {
            let status = statuses.borrow_and_update().clone();
            self.sync.set(status);
        }
    }

    /// Refresh the list of spaces from ZeroClaw (falling back to the local cache).
    fn refresh_spaces(mut self) {
        let Some(live) = self.live() else { return };
        spawn(async move {
            let list = load_spaces_list(&live).await;
            self.spaces.set(list);
        });
    }

    /// Switch the active isolated space, clearing all space-scoped UI state so
    /// nothing bleeds across space boundaries.
    fn switch_space(mut self, target: hub::SpaceInfo) {
        let Some(current) = self.live() else { return };
        let next_endpoints = current.endpoints.with_space(&target);
        let next_live = match Live::new(next_endpoints.clone()) {
            Ok(l) => l,
            Err(e) => {
                self.error.set(Some(e));
                return;
            }
        };
        let _ = next_endpoints.save();
        self.ws.set(None);
        self.turns.set(HashMap::new());
        self.filed.set(HashMap::new());
        self.chat.set(ChatState::default());
        self.pending.set(None);
        self.error.set(None);
        self.sync.set(next_live.space.status());
        self.live.set(Some(next_live));
        if *self.place.peek() == Place::Today {
            self.pane.set(Pane::Tab);
            self.refresh.call(());
        } else {
            self.go(Place::Today);
        }
    }
}

/// A topic as shown beside an entry that belongs to it.
#[derive(Clone, Debug, PartialEq)]
struct TopicTag {
    id: String,
    title: String,
    icon: Icon,
}

impl From<&TopicView> for TopicTag {
    fn from(t: &TopicView) -> Self {
        Self {
            id: t.id.clone(),
            title: t.title.clone(),
            icon: t.icon,
        }
    }
}

// ── Root ────────────────────────────────────────────────────────────────────

#[component]
pub fn Shell(start: Start) -> Element {
    #[cfg(not(target_arch = "wasm32"))]
    let boot = use_hook(|| Endpoints::load().and_then(Live::new));
    #[cfg(target_arch = "wasm32")]
    let boot = use_hook(|| Live::new(Endpoints::load_saved().unwrap_or_else(Endpoints::web_defaults)));
    let (request, refreshes) = use_hook(|| watch::channel(()));
    let (status_tx, statuses) = use_hook(|| watch::channel(hub::Status::default()));
    let pulled = request.clone();
    let ui = Ui {
        ws: use_signal(|| None),
        error: use_signal(|| boot.clone().err()),
        live: use_signal(|| boot.clone().ok()),
        place: use_signal(|| start.place.clone()),
        tab: use_signal(|| start.tab),
        pane: use_signal(|| start.doc.clone().map_or(Pane::Tab, Pane::Doc)),
        column: use_signal(|| Column::Workspace),
        filter: use_signal(|| None),
        filed: use_signal(HashMap::new),
        refresh: use_callback(move |()| request.send_replace(())),
        chat: use_signal(ChatState::default),
        pending: use_signal(|| None),
        turns: use_signal(HashMap::new),
        sync: use_signal(|| boot.as_ref().map(|l| l.space.status()).unwrap_or_default()),
        spaces: use_signal(Vec::new),
    };
    use_context_provider(|| ui);
    #[cfg(target_arch = "wasm32")]
    use_hook(move || {
        // If the browser has no saved override, check `config.json` next to the page.
        if Endpoints::load_saved().is_none() {
            spawn(async move {
                if let Ok(endpoints) = Endpoints::load_web().await {
                    let current = ui.live().map(|l| l.endpoints);
                    if current.as_ref() != Some(&endpoints) {
                        let mut live_sig = ui.live;
                        live_sig.set(Live::new(endpoints).ok());
                        ui.refresh.call(());
                    }
                }
            });
        }
    });
    // The space syncs in the background while the window shows it, and
    // again from scratch after pairing: each new status reaches the window,
    // and pulled files reload the workspace.
    let mut syncing = use_signal(|| None::<hub::SyncHandle>);
    use_effect(move || {
        let handle = ui.live.read().as_ref().map(|live| {
            let (status_tx, pulled) = (status_tx.clone(), pulled.clone());
            live.space.start_sync(move |status, files_changed| {
                status_tx.send_if_modified(|seen| {
                    let new = seen != status;
                    if new {
                        *seen = status.clone();
                    }
                    new
                });
                if files_changed {
                    pulled.send_replace(());
                }
            })
        });
        syncing.set(handle);
    });
    // Refresh the discovered spaces list on boot, pairing, or gateway change.
    use_effect(move || {
        let _ = ui.live.read();
        ui.refresh_spaces();
    });
    use_future(move || ui.load_workspaces(refreshes.clone()));
    use_future(move || ui.follow_sync(statuses.clone()));
    // The chat panel follows the current place.
    use_effect(move || {
        let session = ui.session();
        let mut chat = ui.chat;
        if chat.peek().session == session {
            return;
        }
        let key = model::session_key(&session);
        let known = ui.turns.read().get(&key).cloned();
        let fetch = known.is_none();
        chat.set(ChatState {
            session: session.clone(),
            lines: known.unwrap_or_default(),
            ..Default::default()
        });
        let Some(live) = ui.live().filter(|l| fetch && l.zc.paired()) else {
            return;
        };
        chat.write().loading = true;
        spawn(async move {
            let result = live.zc.messages(&key).await;
            if chat.peek().session != session {
                return;
            }
            let mut c = chat.write();
            c.loading = false;
            match result {
                Ok(messages) => c.lines = model::transcript(&messages),
                Err(e) => c.error = Some(e),
            }
        });
    });
    let mut column = ui.column;
    let shown = column().name();
    rsx! {
        style { "{ui::CSS}" }
        style { "{SHELL_CSS}" }
        div { id: "osom-shell", class: "show-{shown} flex flex-row w-full h-screen overflow-hidden font-sans text-[13px]/[1.45] font-normal text-ink bg-page",
            nav { aria_label: "Osom navigation", class: "items-center gap-1 px-2 bg-rail",
                for (mode, label, icon) in Column::ALL {
                    Button { key: "{label}", id: format!("osom-show-{}", mode.name()), label, text: label, icon,
                        variant: Variant::Segment, selected: Some(column() == mode), onclick: move |_| column.set(mode) }
                }
            }
            Sidebar {}
            main { class: "flex-auto min-w-0 h-full pt-4 px-[26px] pb-8 overflow-y-auto [&>.ui-banner]:mb-3",
                if let Some(e) = ui.error.read().clone() { Banner { text: e, tone: Tone::Alert } }
                if let Some(w) = ui.live().and_then(|l| sync_warning(&ui.sync.read(), l.space.rejected_dir().as_deref())) { Banner { text: w, tone: Tone::Warn } }
                Center {}
            }
            ChatPanel {}
        }
    }
}

/// `https://box.tail0b.ts.net:8443` → `box :8443`.
fn host(url: &str) -> String {
    let hostport = url.split("://").nth(1).unwrap_or(url);
    let (host, port) = hostport.split_once(':').unwrap_or((hostport, ""));
    let name = host.split('.').next().unwrap_or(host);
    if port.is_empty() { name.into() } else { format!("{name} :{port}") }
}

/// How many characters of a hint's mono type fit beside a topic's tile in
/// the rail. A nested topic has 2 fewer and an unread dot takes 3.
const HINT_CHARS: usize = 23;

/// `hint` in at most `n` characters, ending in "…" when it is cut. A
/// trailing `· date` stays whole; the text before it gives way.
fn fit(hint: &str, n: usize) -> String {
    if hint.chars().count() <= n {
        return hint.into();
    }
    let (text, tail) = match hint.rsplit_once(" · ") {
        Some((text, when)) if when.chars().count() < n / 2 => (text, format!(" · {when}")),
        _ => (hint, String::new()),
    };
    let cut: String = text.chars().take(n.saturating_sub(tail.chars().count() + 1)).collect();
    let cut = cut.trim_end_matches(|c: char| c.is_whitespace() || ",;:(-—–+&".contains(c));
    format!("{cut}…{tail}")
}

fn date_box(iso: &str, today: &str) -> Element {
    let (top, day) = calendar::chip(iso, today).unwrap_or_default();
    rsx! { DateBox { top, day } }
}

// ── Sidebar ─────────────────────────────────────────────────────────────────

#[component]
fn Sidebar() -> Element {
    let ui = use_context::<Ui>();
    let query = use_signal(String::new);
    let today_count = use_memo(move || {
        ui.ws.read().as_ref().map_or(0, |w| {
            upcoming_reminders(w, 7).count() + upcoming_key_dates(w, 7).count()
        })
    });
    let q = query.read().trim().to_lowercase();
    let ws = ui.ws.read();
    let place = (ui.place)();
    let inbox_left = ws.as_ref().map_or(0, |w| {
        let filed = ui.filed.read();
        w.inbox.iter().filter(|i| !filed.contains_key(&i.key)).count()
    });
    let row = |t: &TopicView, child: bool| {
        let id = t.id.clone();
        let on = place == Place::Topic(id.clone());
        let room = if child { HINT_CHARS - 2 } else { HINT_CHARS } - if t.unread { 3 } else { 0 };
        let hint = fit(if child { &t.subtitle } else { &t.next }, room);
        let (icon, hue) = (t.icon, t.hue);
        rsx! {
            NavItem { key: "{t.id}", label: t.title.clone(), hint, dot: t.unread, selected: on, indent: child,
                leading: rsx! { Tile { icon, hue } },
                onclick: move |_| ui.go(Place::Topic(id.clone())) }
        }
    };
    let footer = match ui.live() {
        Some(l) => {
            let paired = l.zc.paired();
            let sync = ui.sync.read();
            let state = match (&sync.offline, sync.syncing) {
                (_, true) => " · syncing…",
                (Some(_), _) => " · offline",
                _ => "",
            };
            let space_dot = if sync.pending == 0 && sync.offline.is_none() { "bg-ok" } else { "bg-warn" };
            let zc_dot = if paired { "bg-ok" } else { "bg-alert" };
            rsx! {
                span { class: "inline-block w-[7px] h-[7px] mr-1.5 rounded-sm {space_dot}" } strong { "Space" } " · " strong { "{l.endpoints.space}" }
                "{state}"
                if sync.pending > 0 { {format!(" · {} pending", sync.pending)} }
                br {}
                span { class: "inline-block w-[7px] h-[7px] mr-1.5 rounded-sm {zc_dot}" } strong { "ZeroClaw" } " · agent " strong { "{l.endpoints.agent}" } br {}
                if paired { {format!("{} · paired", host(&l.endpoints.zeroclaw))} } else { "not paired" }
            }
        }
        None => rsx! {},
    };
    rsx! {
        aside { class: "flex flex-col gap-0.5 flex-[0_0_220px] w-[220px] h-full pt-4 px-2.5 pb-3 overflow-hidden bg-rail border-0 border-r border-solid border-line",
            SpaceSwitcher {}
            div { class: "flex items-center gap-2 w-full h-8 mb-2 px-2.5 border border-solid border-line rounded-md bg-surface text-faint leading-[22px] [&_input]:h-[22px]",
                {ui::icon(Icon::Search)}
                TextField { value: query, placeholder: "Search topics" }
            }
            NavItem { label: "Today", selected: place == Place::Today, count: (today_count(), Tone::Accent),
                leading: ui::icon(Icon::Calendar), onclick: move |_| ui.go(Place::Today) }
            NavItem { label: ws.as_ref().map(|w| w.inbox_title.clone()).unwrap_or_default(), selected: place == Place::Inbox,
                count: (inbox_left, Tone::Alert), leading: ui::icon(Icon::Inbox), onclick: move |_| ui.go(Place::Inbox) }
            div { class: "mt-3.5 mx-2 mb-1 text-faint type-label uppercase", "Topics" }
            // Only the topics scroll: the search, Today and the footer stay put.
            div { class: "flex flex-col gap-0.5 flex-auto min-h-0 overflow-y-auto",
                if let Some(w) = ws.as_ref() {
                    if q.is_empty() {
                        for t in w.topics.iter() {
                            {row(t, false)}
                            for c in t.children.iter() { {row(c, true)} }
                        }
                    } else {
                        for t in w.all().filter(|t| [&t.title, &t.subtitle, &t.id].iter().any(|s| s.to_lowercase().contains(&q))) {
                            {row(t, false)}
                        }
                    }
                } else if ui.error.read().is_none() {
                    div { class: "py-6 text-faint", "Loading the space…" }
                }
            }
            div { class: "flex-none mt-1 pt-2.5 px-2 pb-0.5 border-0 border-t border-solid border-line text-faint font-mono text-[10.5px]/[1.6] font-normal [&_strong]:text-ink [&_strong]:font-semibold",
                {footer}
                div { class: "flex items-center gap-1 mt-1",
                    Button { label: "Refresh", variant: Variant::Ghost, onclick: ui.refresh }
                    {web_settings_control()}
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn web_settings_control() -> Element {
    rsx! {}
}

#[cfg(target_arch = "wasm32")]
fn web_settings_control() -> Element {
    rsx! { WebSettings {} }
}

#[cfg(target_arch = "wasm32")]
#[component]
fn WebSettings() -> Element {
    let ui = use_context::<Ui>();
    let mut open = use_signal(|| false);
    let current = ui.live().map(|l| l.endpoints).unwrap_or_else(Endpoints::web_defaults);
    let mut space = use_signal(|| current.space.clone());
    let mut zeroclaw = use_signal(|| current.zeroclaw.clone());
    let mut agent = use_signal(|| current.agent.clone());
    let mut comment_agent = use_signal(|| current.comment_agent.clone());
    let save = move |_| {
        let mut next = Endpoints::new(space.peek().trim(), zeroclaw.peek().trim(), agent.peek().trim());
        let ca = comment_agent.peek().trim().to_string();
        if !ca.is_empty() {
            next.comment_agent = ca;
        }
        if next.space.is_empty() || next.zeroclaw.is_empty() {
            return;
        }
        let _ = next.save();
        let mut live_sig = ui.live;
        live_sig.set(Live::new(next).ok());
        open.set(false);
        ui.refresh.call(());
    };
    let reset = move |_| {
        Endpoints::clear_saved();
        let mut live_sig = ui.live;
        open.set(false);
        spawn(async move {
            if let Ok(e) = Endpoints::load_web().await {
                space.set(e.space.clone());
                zeroclaw.set(e.zeroclaw.clone());
                agent.set(e.agent.clone());
                comment_agent.set(e.comment_agent.clone());
                live_sig.set(Live::new(e).ok());
                ui.refresh.call(());
            }
        });
    };
    rsx! {
        Button {
            label: if open() { "Close" } else { "Settings" },
            variant: Variant::Ghost,
            onclick: move |_| {
                if !open() {
                    if let Some(l) = ui.live() {
                        space.set(l.endpoints.space);
                        zeroclaw.set(l.endpoints.zeroclaw);
                        agent.set(l.endpoints.agent);
                        comment_agent.set(l.endpoints.comment_agent);
                    }
                }
                open.toggle();
            }
        }
        if open() {
            div { class: "fixed bottom-12 left-3 z-[20] flex flex-col gap-2 w-[260px] p-3 border border-solid border-line rounded-lg bg-surface text-ink font-sans text-[12px] shadow-pop",
                div { class: "font-semibold", "Connection" }
                div { class: "flex h-[30px] px-[9px] border border-solid border-line-strong rounded-md bg-surface font-mono text-[12px]/[30px]",
                    TextField { value: space, placeholder: "Space (home)" }
                }
                div { class: "flex h-[30px] px-[9px] border border-solid border-line-strong rounded-md bg-surface font-mono text-[12px]/[30px]",
                    TextField { value: zeroclaw, placeholder: "ZeroClaw URL (/_zeroclaw)" }
                }
                div { class: "flex h-[30px] px-[9px] border border-solid border-line-strong rounded-md bg-surface font-mono text-[12px]/[30px]",
                    TextField { value: agent, placeholder: "Agent alias (home)" }
                }
                div { class: "flex h-[30px] px-[9px] border border-solid border-line-strong rounded-md bg-surface font-mono text-[12px]/[30px]",
                    TextField { value: comment_agent, placeholder: "Comment agent (scribe)" }
                }
                div { class: "flex gap-1.5 pt-0.5",
                    Button { label: "Save", variant: Variant::Primary, onclick: save }
                    Button { label: "Reset", variant: Variant::Ghost, onclick: reset }
                }
            }
        }
    }
}

// ── Center ──────────────────────────────────────────────────────────────────

#[component]
fn Center() -> Element {
    let ui = use_context::<Ui>();
    if (ui.place)() == Place::Spaces {
        return rsx! { SpacesPage {} };
    }
    if ui.ws.read().is_none() {
        return rsx! { div { class: EMPTY, if ui.error.read().is_some() { "Nothing to show yet." } else { "Loading the space…" } } };
    }
    match ((ui.pane)(), (ui.place)()) {
        // Under a topic, they open below its header (see `TopicPage`).
        (Pane::Doc(path), Place::Today | Place::Inbox) => rsx! { DocPane { key: "{path}", path } },
        (Pane::Thread(key, title), Place::Today | Place::Inbox) => rsx! { TranscriptPane { key: "{key}", session_key: key, title } },
        (_, Place::Today) => rsx! { Today {} },
        (_, Place::Inbox) => rsx! { Inbox {} },
        (_, Place::Spaces) => rsx! { SpacesPage {} },
        (_, Place::Topic(id)) => match ui.ws.read().as_ref().and_then(|w| w.find(&id)).cloned() {
            Some(t) => rsx! { TopicPage { topic: t } },
            None => rsx! { div { class: EMPTY, "This topic is no longer in the space." } },
        },
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn a_cut_hint_keeps_its_date_and_ends_in_an_ellipsis() {
        assert_eq!(fit("WOF · 14 Dec", 23), "WOF · 14 Dec");
        assert_eq!(fit("Upload the SNS CDI form · 27 Nov", 23), "Upload the SN… · 27 Nov");
        assert_eq!(fit("Antalya trip: book the bungalow · 29 Dec", 23), "Antalya trip… · 29 Dec");
        assert_eq!(fit("Ex-girlfriend; main co-owner of the Mazda", 21), "Ex-girlfriend; main…");
        assert_eq!(fit("Sebag-Peyrelevade-Kergozou", 10), "Sebag-Pey…");
    }

    /// Paint the live window for each view into `target/topics-shots`.
    /// `cargo test -p osom topics_shots -- --ignored --nocapture`
    #[test]
    #[ignore = "writes screenshots; live mode needs the tailnet"]
    fn topics_shots() {
        use blitz_dom::Document;
        use blitz_traits::shell::Viewport;
        use dioxus_native::DioxusDocument;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("crates/<name> sits two levels below the workspace").join("target/topics-shots");
        std::fs::create_dir_all(&dir).unwrap();
        let views: &[(&str, &str, &str, &str)] = &[
            ("live-today", "today", "", ""),
            ("live-car", "car", "", ""),
            ("live-wedding-questions", "wedding", "questions", ""),
            ("live-unfiled", "inbox", "", ""),
            ("live-doc", "car", "", "car/maintenance.md"),
        ];
        for (name, open, tab, doc) in views {
            let start = Start::new(Some(open), Some(tab), Some(doc));
            let (w, h) = (1320u32, 860u32);
            let config = dioxus_native::DocumentConfig {
                font_ctx: Some(margin_ui::typefaces::fonts()),
                viewport: Some(Viewport { window_size: (w, h), ..Default::default() }),
                ..Default::default()
            };
            let mut doc = DioxusDocument::new(VirtualDom::new_with_props(Shell, ShellProps { start }), config);
            doc.initial_build();
            let settle = Duration::from_millis(4000);
            let started = std::time::Instant::now();
            while started.elapsed() < settle {
                doc.poll(None);
                doc.inner.borrow_mut().resolve(0.0);
                std::thread::sleep(Duration::from_millis(40));
            }
            let pixels = anyrender::render_to_buffer::<anyrender_vello_cpu::VelloCpuImageRenderer, _>(
                |scene| blitz_paint::paint_scene(scene, &mut doc.inner.borrow_mut(), 1.0, w, h, 0, 0),
                w,
                h,
            );
            let path = dir.join(format!("{name}.png"));
            let mut enc = png::Encoder::new(std::fs::File::create(&path).unwrap(), w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&pixels).unwrap();
            println!("{}", path.display());
        }
    }

    #[test]
    fn start_options_choose_where_the_window_opens() {
        let s = Start::new(None, None, None);
        assert_eq!((s.place, s.tab, s.doc), (Place::Today, Tab::Overview, None));
        let s = Start::new(Some("inbox"), Some("questions"), Some("car/log.md"));
        assert_eq!((s.place, s.tab, s.doc.as_deref()), (Place::Inbox, Tab::Questions, Some("car/log.md")));
        let s = Start::new(Some("spaces"), None, None);
        assert_eq!(s.place, Place::Spaces);
    }

    #[test]
    fn spaces_page_rerenders_cleanly_when_space_count_changes() {
        use blitz_dom::Document;
        use dioxus_native::DioxusDocument;

        let start = Start::new(Some("spaces"), None, None);
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
        let mut doc = DioxusDocument::new(dom, Default::default());
        doc.initial_build();
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.spaces.set(vec![hub::SpaceInfo {
                id: "personal".into(),
                title: "Personal".into(),
                agent: "personal".into(),
                enabled: true,
                ..Default::default()
            }]);
        });
        doc.poll(None);
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.spaces.set(vec![
                hub::SpaceInfo {
                    id: "personal".into(),
                    title: "Personal".into(),
                    agent: "personal".into(),
                    enabled: true,
                    ..Default::default()
                },
                hub::SpaceInfo {
                    id: "family".into(),
                    title: "Family".into(),
                    agent: "family".into(),
                    enabled: true,
                    ..Default::default()
                },
            ]);
        });
        doc.poll(None);
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.spaces.set(vec![]);
        });
        doc.poll(None);
    }

    #[test]
    fn phone_navigation_gives_each_pane_the_screen() {
        use blitz_traits::shell::Viewport;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use margin_editor::testing::{render, tap};

        let viewport = |width| Viewport { window_size: (width, 812), ..Default::default() };
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) });
        let mut doc = DioxusDocument::new(dom, DocumentConfig {
            viewport: Some(viewport(375)),
            ..Default::default()
        });
        doc.initial_build();
        render(&mut doc);
        let width = |doc: &DioxusDocument, selector: &str| {
            let dom = doc.inner.borrow();
            let id = dom.query_selector(selector).unwrap().unwrap();
            dom.get_client_bounding_rect(id).map_or(0.0, |rect| rect.width)
        };
        assert_eq!(width(&doc, "#osom-shell > main"), 375.0, "Today fills the mini at launch");
        tap(&mut doc, "osom-show-chat");
        assert_eq!(width(&doc, "#osom-shell > section"), 375.0);
        tap(&mut doc, "osom-show-topics");
        assert_eq!(width(&doc, "aside"), 375.0);
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().go(Place::Today));
        render(&mut doc);
        assert_eq!(width(&doc, "#osom-shell > main"), 375.0, "reselecting Today opens the page");

        doc.inner.borrow_mut().set_viewport(viewport(1320));
        render(&mut doc);
        assert_eq!(width(&doc, "aside"), 220.0);
        assert_eq!(width(&doc, "#osom-shell > section"), 300.0);
        assert_eq!(width(&doc, "#osom-shell > main"), 800.0);
    }

    #[test]
    fn returning_to_today_requests_a_refresh_once_per_navigation() {
        use dioxus_native::DioxusDocument;

        let start = Start::new(Some("today"), None, None);
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
        let mut doc = DioxusDocument::new(dom, Default::default());
        doc.initial_build();
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            let mut requests = Signal::new(0);
            ui.refresh = Callback::new(move |()| *requests.write() += 1);

            ui.go(Place::Today);
            ui.go(Place::Inbox);
            assert_eq!(*requests.peek(), 0);
            ui.go(Place::Today);
            ui.go(Place::Today);
            assert_eq!(*requests.peek(), 1);
            ui.open(Pane::Doc(model::PLANNING_PAGE.into()));
            ui.open(Pane::Tab);
            assert_eq!(*requests.peek(), 2);
        });
    }

    #[test]
    fn today_shows_planning_dates_even_without_a_deadline_reminder() {
        let md = "## Key dates\n- 2031-04-07 Old\n- 2031-04-08 Appointment\n- 2031-04-14 Visit\n- 2031-04-28 Concert\n- 2031-04-29 Later";
        let w = Workspace {
            today: "2031-04-08".into(),
            key_dates: model::key_dates(md),
            ..Default::default()
        };
        let today = today_data(&w);
        assert!(today.agenda.is_empty());
        assert_eq!(today.key_dates.iter().map(|d| d.markdown.as_str()).collect::<Vec<_>>(),
            ["2031-04-08 Appointment", "2031-04-14 Visit", "2031-04-28 Concert"]);
        assert_eq!(upcoming_key_dates(&w, 7).count(), 2);
    }

    #[test]
    fn workspace_flattens_nested_topics_and_deduplicates_primary_agenda() {
        let w = Workspace {
            today: "2026-11-26".into(),
            topics: vec![
                TopicView {
                    id: "house".into(),
                    title: "House".into(),
                    agenda: vec![Agenda { title: "Plumber".into(), sort: "2026-11-28".into(), primary: true, ..Default::default() }],
                    children: vec![TopicView {
                        id: "house/hot-water".into(),
                        title: "Hot water".into(),
                        agenda: vec![
                            Agenda { title: "Plumber".into(), sort: "2026-11-28".into(), primary: false, ..Default::default() },
                            Agenda { title: "Cylinder check".into(), sort: "2026-11-30".into(), primary: true, ..Default::default() },
                        ],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                TopicView {
                    id: "car".into(),
                    title: "Car".into(),
                    agenda: vec![Agenda { title: "WOF".into(), sort: "2026-12-20".into(), primary: true, ..Default::default() }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let ids: Vec<_> = w.all().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["house", "house/hot-water", "car"]);
        let soon: Vec<_> = upcoming(&w, 7).into_iter().map(|(a, _)| a.title).collect();
        assert_eq!(soon, ["Plumber", "Cylinder check"]);
    }
}
