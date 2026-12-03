//! Osom: the agent's topics, a window of their own over the editor. The
//! Topics window shows the agent's space as a notebook.
//!
//! `osom` reads the space and the agent's conversations (ZeroClaw) into a
//! `view::Workspace`, and the views render it from `ui` components. The window,
//! its state and the sidebar are here; `router` has where the window is and
//! its back and forward, `today` has Today and the Inbox, `topic`
//! a topic's page, `topic_notes` its notes, `pages` a document or transcript
//! in its own pane, `chat` the agent's chat and pairing, and
//! `space_dashboard` what the space's agent is set to do and did.
#[cfg(not(target_arch = "wasm32"))]
pub mod cli;
#[cfg(not(target_arch = "wasm32"))]
pub mod commands;
pub mod link;
mod live;
mod view;
mod answers;
mod appearance;
mod chat;
mod connection;
mod connection_settings;
mod new_space;
mod new_topic;
mod phone;
mod reach;
mod topic_telegram;
mod topic_notes;
mod pages;
mod parked;
mod remembered;
mod router;
mod spaces_ui;
mod space_dashboard;
mod space_settings;
mod status_menu;
mod today;
mod topic;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod test_support;
use margin_editor::CommentAgent;
use crate::live::{Chats, Live, Snapshot, first_line, load, load_saved, new_topic_view, space_key, sync_warning};
use crate::view::*;
pub use link::Link;
use link::OpenInApp;
use chat::*;
use connection_settings::ConnectionDialog;
#[cfg(not(target_arch = "wasm32"))]
use connection_settings::ConnectionOnboarding;
use new_topic::*;
use topic_telegram::*;
use topic_notes::*;
use pages::*;
use router::{HistoryButtons, PhoneTab, Route, Router, Way};
use spaces_ui::*;
use space_dashboard::*;
use status_menu::*;
use reach::{NeedsGateway, Reach, ReachCard};
use today::*;
use topic::*;
use margin_ui as ui;
use margin_ui::{
    self, Badge, Banner, Button, Card, CardTitle, CheckItem, CheckOption, Chip, Combobox, ComboboxItem, Composer, DateBox, Dialog, DialogFrame, Disclosure,
    CodeBlock, Facts, Field, Message, MessageStyle, NavItem, QrCode, Row, Rows, ChannelGlyph, Segment, Segmented, SubItem, TabItem, Tabs, Tag, TextField, Tile, TileSize,
    Tone, ToolCall, Variant,
};
use margin_runtime::worker::{ApprovalReply, batch, turn_with_approval};
use margin_editor::{Comments, Host, HostAction, HostBar, MarkdownView, NotebookOptions, View};
use margin_ui::prelude::*;
use margin_core::dates;
use osom_hub::{self as hub, Ask, ChatEvent, Endpoints, Page};
use osom_topics as model;
use osom_topics::calendar;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
#[cfg(all(test, not(target_arch = "wasm32")))]
use std::time::Duration;
use tokio::sync::watch;

// ── Shared layout classes ───────────────────────────────────────────────────
const SHELL_CSS: &str = include_str!("osom.css");
const CRUMB: &str = "min-h-4 mb-1 text-faint text-small";
const PAGE_H1: &str = "m-0 text-ink font-display text-display/[1.1] font-normal";
const PAGE_META: &str = "mt-[3px] text-faint text-small";
const EMPTY: &str = "py-7 px-4 border border-dashed border-line-strong rounded-lg text-faint text-center";
const EMPTY_SMALL: &str = "p-3 border border-dashed border-line-strong rounded-lg text-faint text-center";
const TWO_COL: &str = "flex flex-wrap items-start gap-3.5 [&>.ui-card]:flex-none [&>.ui-card]:w-[calc(50%-7px)] max-[1080px]:[&>.ui-card]:w-full";
const PANEBAR: &str = "sticky top-0 z-[6] flex items-center justify-start gap-2 min-h-10 pb-2 bg-page border-0 border-b border-solid border-line";
const PANEBAR_CRUMB: &str = "min-w-0 overflow-hidden text-muted type-mono-ui whitespace-nowrap";

pub(crate) const DEFAULT_LEFT_WIDTH: f64 = 220.0;
pub(crate) const MIN_LEFT_WIDTH: f64 = 170.0;
pub(crate) const MAX_LEFT_WIDTH: f64 = 420.0;
pub(crate) const DEFAULT_CHAT_WIDTH: f64 = 300.0;
pub(crate) const MIN_CHAT_WIDTH: f64 = 260.0;
pub(crate) const MAX_CHAT_WIDTH: f64 = 640.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DragEdge {
    Left { start_x: f64, start_width: f64 },
    Chat { start_x: f64, start_width: f64 },
}

/// Which conversation the right-hand chat panel is targeting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ChatScope {
    /// Follow the current topic (or General when outside a topic).
    #[default]
    Context,
    /// Pin to the active space's General chat without leaving the open topic/doc.
    General,
}

// ── Start ───────────────────────────────────────────────────────────────────

/// Where the window opens:
/// `osom [--open <topic|today|inbox|spaces>] [--tab <name>] [--doc <path>]`,
/// or a link it was opened with.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    place: Place,
    tab: Tab,
    doc: Option<String>,
    spaces_open: bool,
    link: Option<Link>,
}

impl Start {
    /// The window's start, from the parsed `osom` command line.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_cli(args: &crate::cli::TopicsArgs) -> Self {
        Self::build(args.open.as_deref(), args.tab.unwrap_or(Tab::Overview), args.doc.as_deref())
    }

    /// An iPhone's start, for development: `OSOM_OPEN`, `OSOM_TAB` and
    /// `OSOM_DOC` stand for `--open`, `--tab` and `--doc` (UIKit has launch
    /// arguments of its own). `xcrun simctl launch` passes them as
    /// `SIMCTL_CHILD_OSOM_OPEN`….
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok();
        Self::for_web(var("OSOM_OPEN").as_deref(), var("OSOM_TAB").as_deref(), var("OSOM_DOC").as_deref())
    }

    /// The browser app's start, from URL query parameters (`?open=…&tab=…&doc=…`).
    pub fn for_web(open: Option<&str>, tab: Option<&str>, doc: Option<&str>) -> Self {
        let tab = tab.and_then(Tab::parse).unwrap_or(Tab::Overview);
        Self::build(open, tab, doc)
    }

    fn build(open: Option<&str>, tab: Tab, doc: Option<&str>) -> Self {
        let (place, spaces_open) = match open.filter(|s| !s.is_empty()) {
            Some("today") => (Place::Today, false),
            Some("inbox") => (Place::Inbox, false),
            Some("topics") => (Place::Topics, false),
            Some("chats") => (Place::Chats, false),
            Some("dashboard") => (Place::Dashboard, false),
            Some("spaces") => (Place::Today, true),
            // `topic:dashboard` opens a topic named like a place.
            Some(id) => (Place::Topic(id.strip_prefix("topic:").unwrap_or(id).into()), false),
            None => (Place::Today, false),
        };
        Self {
            place,
            tab,
            doc: doc.filter(|d| !d.is_empty()).map(String::from),
            spaces_open,
            link: None,
        }
    }

    /// Then open `link`, once its space is read.
    pub fn with_link(self, link: Option<Link>) -> Self {
        Self { link, ..self }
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
    /// What the space's agent is set to do and did (`space_dashboard`).
    Dashboard,
    Topic(String),
    /// The phone's list of topics (on the Mac, the sidebar).
    Topics,
    /// The phone's list of conversations.
    Chats,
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
    Notes,
}

impl Tab {
    /// Its name on screen: a topic's tab, a phone's section.
    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Discussions => "Discussions",
            Self::Calendar => "Calendar",
            Self::Questions => "Questions",
            Self::Docs => "Docs",
            Self::Procedures => "Procedures",
            Self::Lists => "Lists",
            Self::Code => "Code",
            Self::Notes => "Notes",
        }
    }

    /// What `parse` reads back.
    pub fn name(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Discussions => "discussions",
            Self::Calendar => "calendar",
            Self::Questions => "questions",
            Self::Docs => "docs",
            Self::Procedures => "procedures",
            Self::Lists => "lists",
            Self::Code => "code",
            Self::Notes => "notes",
        }
    }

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
            "notes" => Some(Self::Notes),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Pane {
    Tab,
    Doc(String),
    Thread(String, String),
    /// A new note of a topic, not saved yet; the number tells one from the next.
    NewNote(String, u64),
    /// A conversation with the agent, by its session (the space's own,
    /// `model::chat_session`, `model::general_chat`): the phone's chat screen.
    Chat(String),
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

/// The conversation in the chat panel. An answer coming in is apart, in
/// `Ui::answers`: it is its conversation's, wherever the window goes.
#[derive(Clone, Debug, Default)]
struct ChatState {
    /// Session these lines belong to.
    session: String,
    lines: Vec<ChatLine>,
    loading: bool,
    /// Prompt of the most recent failed turn, enabling one-click retry.
    failed_prompt: Option<String>,
    error: Option<String>,
}

/// What the window was asked to reload: counters, so requests made during
/// a load merge into one more. A save never hides a full reload.
#[derive(Clone, Copy, Debug, Default)]
struct Reloads {
    full: u64,
    /// Saves made on this device; their paths wait in `SavedPaths`.
    saved: u64,
}

/// The files this device saved that the window has not read again yet
/// (`hub::Changed::Saved`).
type SavedPaths = Arc<std::sync::Mutex<BTreeSet<String>>>;

/// What the last load of a space read, for the next one to start from.
struct LastLoad {
    endpoints: Endpoints,
    /// The full reload it answered: a later one reads the conversations too.
    full: u64,
    chats: Arc<Chats>,
    read: Snapshot,
    /// Transcripts it read for a workspace that was never shown.
    unshown: Option<HashMap<String, Vec<ChatLine>>>,
}

#[derive(Clone, Copy)]
struct Ui {
    /// What the window talks to; `None` when Osom is not set up.
    live: Signal<Option<Live>>,
    /// Sync a space (by `space_key`), the one shown from now on;
    /// `None` stops it (`parked::sync`).
    start_sync: Callback<Option<(String, hub::Space)>>,
    /// The spaces of the gateway shown since the window opened, kept as
    /// they were left, each with its sync (`parked`).
    parked: Signal<HashMap<String, parked::Parked>>,
    /// The shown space's sync.
    syncing: parked::ShownSync,
    ws: Signal<Option<Workspace>>,
    /// Where the window is and has been; `place`, `tab` and `pane` read its
    /// current step (`router`).
    router: Router,
    place: ReadSignal<Place>,
    tab: ReadSignal<Tab>,
    pane: ReadSignal<Pane>,
    column: Signal<Column>,
    filter: Signal<Option<Source>>,
    filed: Signal<HashMap<String, String>>,
    error: Signal<Option<String>>,
    /// Why the last link couldn't open. Apart from `error`, which each load
    /// of the space sets: a load finishing must not hide it.
    link_error: Signal<Option<String>>,
    /// Reload the space and the agent's conversations.
    refresh: Callback<()>,
    chat: Signal<ChatState>,
    /// The agent's answers on their way, in every conversation of every
    /// space, and those that ended out of view (`answers`).
    answers: Signal<BTreeMap<answers::Convo, answers::Answer>>,
    /// Transcripts by space (`space_key`), then by session key, read with
    /// each space's workspace: a space set aside keeps its own here.
    turns: Signal<HashMap<String, HashMap<String, Vec<ChatLine>>>>,
    /// Where the space's background sync stands.
    sync: Signal<hub::Status>,
    /// Discovered spaces on the gateway (active + archived when online).
    spaces: Signal<Vec<hub::SpaceInfo>>,
    /// Whether the left sidebar is open on desktop.
    left_open: Signal<bool>,
    /// Whether the right chat panel is open on desktop.
    chat_open: Signal<bool>,
    /// Desktop width of the left sidebar in logical pixels.
    left_width: Signal<f64>,
    /// Desktop width of the right chat panel in logical pixels.
    chat_width: Signal<f64>,
    /// Folded topic ids per space (lowercased for case-insensitive matching).
    folded_topics: Signal<BTreeMap<String, BTreeSet<String>>>,
    /// Appearance preference: follow system, light, or dark.
    theme: Signal<hub::ThemePreference>,
    /// Active panel resize drag, if any.
    dragging: Signal<Option<DragEdge>>,
    /// Whether the titlebar status & settings menu popover is open.
    status_menu_open: Signal<bool>,
    /// Whether chat follows the active topic or is pinned to General.
    chat_scope: Signal<ChatScope>,
    /// Whether the "Manage & create spaces" dialog is open on top of the window.
    spaces_modal: Signal<bool>,
    /// Whether the Connection settings & pairing dialog is open on top of the window.
    connection_modal: Signal<bool>,
    /// Whether the window is a phone's (`phone::PhoneShell`).
    phone: Signal<bool>,
    /// The model the window's agent answers with, as `(alias, model)`.
    agent_model: Signal<Option<(String, String)>>,
    /// Whether the New topic dialog is open on top of the window.
    new_topic_modal: Signal<bool>,
    /// A link to open once its space is shown and read (`follow_link`).
    link: Signal<Option<Link>>,
    /// In a browser opened by a link: that link in the apps' scheme, offered
    /// until it is used or set aside (`OpenInApp`).
    app_link: Signal<Option<String>>,
    /// A message for the agent waiting for the chat panel to show its session.
    queued_ask: Signal<Option<QueuedAsk>>,
    /// Whether the gateway answers, and why not (`reach`).
    reach: Signal<Reach>,
    /// The window is asking whether the gateway answers.
    checking: Signal<bool>,
    /// The gateway answers again: for a moment, the window says so.
    back: Signal<bool>,
    /// Ask whether the gateway answers (`reach::follow`).
    reach_kick: Callback<()>,
    /// The gateway whose signs the window hears (`reach::listen`).
    watched: Signal<reach::Watched>,
    /// Messages for the agent waiting for it to be reached (`chat::send_waiting`).
    outbox: Signal<hub::ChatOutbox>,
    /// The waiting message on its way now.
    sending: Signal<Option<String>>,
}

/// What the Inbox files a chat under when it is not about a topic.
const NOT_A_TOPIC: &str = "none";

impl Ui {
    /// How many of the Inbox's chats wait to be filed.
    fn unfiled_count(&self) -> usize {
        let filed = self.filed.read();
        self.ws.read().as_ref().map_or(0, |w| w.inbox.iter().filter(|i| !filed.contains_key(&i.key)).count())
    }

    /// The first `n` of the Inbox's chats waiting to be filed.
    fn unfiled(&self, n: usize) -> Vec<InboxItem> {
        let filed = self.filed.read();
        self.ws.read().as_ref().map_or_else(Vec::new, |w| w.inbox.iter().filter(|i| !filed.contains_key(&i.key)).take(n).cloned().collect())
    }

    /// File the Inbox's chat `key` under topic `to`, or `NOT_A_TOPIC`.
    fn file(self, key: &str, to: &str) {
        let mut filed = self.filed;
        filed.write().insert(key.to_string(), to.to_string());
    }

    fn save_layout(&self) {
        #[cfg(not(test))]
        {
            let layout = hub::UiLayout {
                left_open: *self.left_open.peek(),
                chat_open: *self.chat_open.peek(),
                left_width: *self.left_width.peek(),
                chat_width: *self.chat_width.peek(),
                folded_topics: self.folded_topics.peek().clone(),
                theme: *self.theme.peek(),
            };
            let _ = layout.save();
        }
    }

    fn set_theme(mut self, theme: hub::ThemePreference) {
        if *self.theme.peek() != theme {
            self.theme.set(theme);
            self.save_layout();
        }
    }

    /// The space's id alone, whatever its case: what this device saves of a
    /// space (`UiLayout::folded_topics`) outlives its gateway's address,
    /// unlike what the window keeps while it runs (`space_key`).
    fn active_space_key(live: Option<&Live>) -> String {
        live.map(|l| l.endpoints.space.to_ascii_lowercase()).unwrap_or_default()
    }

    #[cfg(test)]
    fn is_topic_folded(&self, id: &str) -> bool {
        let space = Self::active_space_key(self.live.read().as_ref());
        let key = id.to_ascii_lowercase();
        self.folded_topics.read().get(&space).is_some_and(|set| set.contains(&key))
    }

    fn update_folded(mut self, edit: impl FnOnce(&mut BTreeSet<String>) -> bool) {
        let space = Self::active_space_key(self.live.peek().as_ref());
        let changed = {
            let mut map = self.folded_topics.write();
            let entry = map.entry(space.clone()).or_default();
            let changed = edit(entry);
            if entry.is_empty() {
                map.remove(&space);
            }
            changed
        };
        if changed {
            self.save_layout();
        }
    }

    fn toggle_topic_folded(self, id: &str) {
        let key = id.to_ascii_lowercase();
        self.update_folded(|set| {
            if !set.remove(&key) {
                set.insert(key);
            }
            true
        });
    }

    fn unfold_ancestors(self, id: &str) {
        if !id.contains('/') {
            return;
        }
        self.update_folded(|set| {
            let mut changed = false;
            for ancestor in topic_ancestors(id) {
                changed |= set.remove(&ancestor.to_ascii_lowercase());
            }
            changed
        });
    }

    fn unfold_current_place(self) {
        if let Place::Topic(id) = self.place.peek().clone() {
            self.unfold_ancestors(&id);
        }
    }

    fn toggle_left(mut self) {
        let next = !*self.left_open.peek();
        self.left_open.set(next);
        self.save_layout();
    }

    fn toggle_chat(mut self) {
        let next = !*self.chat_open.peek();
        self.chat_open.set(next);
        self.save_layout();
    }

    /// A place's name: Today, the Inbox's title, a topic's.
    fn place_title(&self, place: &Place) -> String {
        let ws = self.ws.read();
        match place {
            Place::Today => "Today".into(),
            Place::Dashboard => "Dashboard".into(),
            Place::Topics => "Topics".into(),
            Place::Chats => "Chats".into(),
            Place::Inbox => ws.as_ref().map(|w| w.inbox_title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Inbox".into()),
            Place::Topic(id) => ws.as_ref().and_then(|w| w.find(id)).map_or_else(|| id.clone(), |t| t.title.clone()),
        }
    }

    /// The current topic's title and chat context (or `None` when pinned to General).
    fn topic_brief(&self) -> Option<(String, String)> {
        if (self.chat_scope)() == ChatScope::General {
            return None;
        }
        let Place::Topic(id) = (self.place)() else {
            return None;
        };
        let ws = self.ws.read();
        let t = ws.as_ref()?.find(&id)?;
        Some((t.title.clone(), t.chat_context.clone()))
    }

    /// The agent the window chats with: the space's, else the gateway's.
    fn agent_name(&self) -> String {
        self.ws
            .read()
            .as_ref()
            .map(|w| w.agent.clone())
            .filter(|a| !a.is_empty())
            .or_else(|| self.live().map(|l| l.endpoints.agent))
            .unwrap_or_default()
    }

    /// Title of the currently open topic (ignoring `chat_scope`), for the scope switcher.
    fn current_topic_title(&self) -> Option<String> {
        let Place::Topic(id) = (self.place)() else {
            return None;
        };
        let ws = self.ws.read();
        let title = ws.as_ref().and_then(|w| w.find(&id)).map(|t| t.title.clone()).unwrap_or(id);
        Some(title)
    }

    /// Show `place` as it opens (`Route::of`).
    fn go(self, place: Place) {
        self.go_to(Route::of(place));
    }

    /// Show `route`: a topic's chat follows it, and the Discussions filter
    /// starts again.
    fn go_to(mut self, route: Route) {
        if let Place::Topic(_) = route.place {
            self.chat_scope.set(ChatScope::Context);
        }
        self.filter.set(None);
        self.navigate(route);
    }

    /// Open `pane` over the current place and tab.
    fn open(self, pane: Pane) {
        self.navigate(Route { pane, ..self.route() });
    }

    /// Show a tab of the topic page; any open doc or conversation closes.
    fn set_tab(self, tab: Tab) {
        self.navigate(Route { tab, pane: Pane::Tab, ..self.route() });
    }

    fn session(&self) -> String {
        if let Pane::Chat(session) = (self.pane)() {
            return session;
        }
        match ((self.place)(), (self.chat_scope)()) {
            (Place::Topic(id), ChatScope::Context) => self.topic_session(&id),
            _ => self.general_session(),
        }
    }

    /// The id of the space shown, as its chats name it.
    fn space_id(&self) -> String {
        self.live.read().as_ref().map(|l| l.endpoints.space.clone()).unwrap_or_default()
    }

    /// The session the space shown chats in outside any topic: its own,
    /// apart from every other space's (`model::general_chat`).
    fn general_session(&self) -> String {
        model::general_chat(&self.space_id())
    }

    /// The session the space shown chats in about topic `id`.
    fn topic_session(&self, id: &str) -> String {
        model::chat_session(&self.space_id(), id)
    }

    /// Load the workspace on each request, reading again only what changed
    /// since the last load of the same space: after a save on this device,
    /// the pages it saved (`load_saved`); otherwise the pages whose listing
    /// entry changed, and the agent's conversations (`load`).
    async fn load_workspaces(mut self, mut requests: watch::Receiver<Reloads>, saved: SavedPaths) {
        requests.mark_changed(); // Load once when the window opens.
        // Each space's, by `space_key`: one shown again starts from it.
        let mut last: HashMap<String, LastLoad> = HashMap::new();
        while requests.changed().await.is_ok() {
            let asked = *requests.borrow_and_update();
            let paths: Vec<String> = std::mem::take(&mut *saved.lock().unwrap_or_else(|e| e.into_inner())).into_iter().collect();
            let Some(live) = self.live() else { continue };
            let key = space_key(&live.endpoints);
            if live.space.is_none() {
                self.ws.set(None);
                self.turns.write().remove(&key);
                continue;
            }
            // Only the spaces the window keeps start from their last load.
            last.retain(|k, _| *k == key || self.parked.peek().contains_key(k));
            let result = match last.get(&key).filter(|l| l.endpoints == live.endpoints) {
                Some(l) if l.full == asked.full => load_saved(&live, l.chats.clone(), &l.read, &paths).await,
                Some(l) => load(&live, None, &l.read, Some(&l.chats)).await,
                None => load(&live, None, &Snapshot::default(), None).await,
            };
            if !self.is_current(&live) {
                continue;
            }
            // Requests received during the read become one follow-up load,
            // which starts from this one.
            let shown = !requests.has_changed().unwrap_or(true);
            match result {
                Ok(loaded) => {
                    let turns = loaded.turns.or_else(|| last.remove(&key).and_then(|l| l.unshown));
                    let (turns, unshown) = if shown { (turns, None) } else { (None, turns) };
                    last.insert(key.clone(), LastLoad { endpoints: live.endpoints.clone(), full: asked.full, chats: loaded.chats, read: loaded.read, unshown });
                    if !shown {
                        continue;
                    }
                    self.ws.set(Some(loaded.ws));
                    if let Some(turns) = turns {
                        self.turns.write().insert(key, turns);
                    }
                    self.error.set(loaded.warning);
                }
                Err(e) => {
                    // For the next load to read again.
                    saved.lock().unwrap_or_else(|e| e.into_inner()).extend(paths);
                    if shown {
                        self.error.set(Some(e));
                        self.suspect();
                    }
                }
            }
        }
    }

    /// Show a topic the next load will read, until it does.
    fn show_topic(mut self, topic: TopicView) {
        let mut ws = self.ws.write();
        let Some(w) = ws.as_mut() else { return };
        let siblings = match topic.id.rsplit_once('/').and_then(|(parent, _)| w.find_mut(parent)) {
            Some(parent) => &mut parent.children,
            None => &mut w.topics,
        };
        if !siblings.iter().any(|t| t.id == topic.id) {
            siblings.push(topic);
            siblings.sort_by(|a, b| a.id.cmp(&b.id));
        }
    }

    async fn follow_sync(mut self, mut statuses: watch::Receiver<hub::Status>) {
        while statuses.changed().await.is_ok() {
            let status = statuses.borrow_and_update().clone();
            let before = self.sync.replace(status.clone());
            self.sync_changed(&before, &status);
        }
    }

    /// Where the agent's bot can reach the user on Telegram, once paired.
    fn telegram_dm(&self) -> Option<model::TelegramDm> {
        let paired = self.live().is_some_and(|l| l.paired());
        self.ws.read().as_ref().and_then(|w| w.telegram.clone()).filter(|_| paired)
    }

    fn open_new_topic(mut self) {
        self.new_topic_modal.set(true);
    }

    fn close_new_topic(mut self) {
        self.new_topic_modal.set(false);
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
    #[cfg(all(test, not(target_arch = "wasm32")))]
    test_support::isolate();
    #[cfg(not(target_arch = "wasm32"))]
    let (initial, boot_error) = use_hook(|| {
        match Endpoints::load().and_then(Live::new) {
            // With a conflict there is nothing to confirm; settings name both copies.
            Ok(live) if live.endpoints.can_recover_gateway().unwrap_or(false)
                && matches!(live.endpoints.gateway_recovery_conflict(), Ok(None)) => (
                Some(live), Some("Previous device data is available. Open Connection settings to confirm its original gateway URL.".into())
            ),
            Ok(live) => (Some(live), None),
            Err(error) => (None, Some(error)),
        }
    });
    #[cfg(target_arch = "wasm32")]
    let boot_error = None;
    let initial_layout = use_hook(|| {
        #[cfg(not(test))]
        {
            hub::UiLayout::load()
        }
        #[cfg(test)]
        {
            hub::UiLayout::default()
        }
    });
    let (request, refreshes) = use_hook(|| watch::channel(Reloads::default()));
    let (status_tx, statuses) = use_hook(|| watch::channel(hub::Status::default()));
    let (reach_tx, reach_kicks) = use_hook(|| watch::channel(0u64));
    let (signs_tx, signs) = use_hook(|| {
        let (tx, rx) = watch::channel(reach::Signs::default());
        (Arc::new(tx), rx)
    });
    // The hub's signs of the gateway, while the window lives.
    let watched: reach::Watched = use_hook(Default::default);
    use_hook(|| std::rc::Rc::new(reach::listen(signs_tx.clone(), watched.clone())));
    let saved = use_hook(SavedPaths::default);
    let changed = request.clone();
    let syncing = use_signal(|| None);
    let start_sync = use_callback({
        let saved = saved.clone();
        move |space: Option<(String, hub::Space)>| {
            // The channel starts from the shown space's status, so that its
            // next change is told even when it is the space before's.
            if let Some((_, space)) = &space {
                status_tx.send_replace(space.status());
            }
            let (status_tx, changed, saved) = (status_tx.clone(), changed.clone(), saved.clone());
            parked::sync(syncing, space, move |status, files| {
                status_tx.send_if_modified(|seen| {
                    let new = seen != status;
                    if new {
                        *seen = status.clone();
                    }
                    new
                });
                match files {
                    hub::Changed::Nothing => {}
                    hub::Changed::Pulled => changed.send_modify(|r| r.full += 1),
                    hub::Changed::Saved(paths) => {
                        saved.lock().unwrap_or_else(|e| e.into_inner()).extend(paths.iter().cloned());
                        changed.send_modify(|r| r.saved += 1);
                    }
                }
            });
        }
    });
    let (router, place, tab, pane) = Router::use_new(Route {
        place: start.place.clone(),
        tab: start.tab,
        pane: start.doc.clone().map_or(Pane::Tab, Pane::Doc),
    });
    let mut ui = Ui {
        ws: use_signal(|| None),
        error: use_signal(|| boot_error),
        link_error: use_signal(|| None),
        live: use_signal(|| None),
        start_sync,
        parked: use_signal(HashMap::new),
        syncing,
        router,
        place,
        tab,
        pane,
        column: use_signal(|| Column::Workspace),
        filter: use_signal(|| None),
        filed: use_signal(HashMap::new),
        refresh: use_callback(move |()| request.send_modify(|r| r.full += 1)),
        chat: use_signal(ChatState::default),
        answers: use_signal(BTreeMap::new),
        turns: use_signal(HashMap::new),
        sync: use_signal(hub::Status::default),
        spaces: use_signal(Vec::new),
        left_open: use_signal(|| initial_layout.left_open),
        chat_open: use_signal(|| initial_layout.chat_open),
        left_width: use_signal(|| initial_layout.left_width),
        chat_width: use_signal(|| initial_layout.chat_width),
        folded_topics: use_signal(|| initial_layout.folded_topics.clone()),
        theme: use_signal(|| initial_layout.theme),
        dragging: use_signal(|| None),
        status_menu_open: use_signal(|| false),
        chat_scope: use_signal(|| ChatScope::Context),
        spaces_modal: use_signal(|| start.spaces_open),
        connection_modal: use_signal(|| false),
        agent_model: use_signal(|| None),
        new_topic_modal: use_signal(|| false),
        phone: margin_runtime::form::use_phone(),
        queued_ask: use_signal(|| None),
        reach: use_signal(Reach::default),
        checking: use_signal(|| false),
        back: use_signal(|| false),
        reach_kick: use_callback(move |()| reach_tx.send_modify(|n| *n += 1)),
        watched: use_signal(|| watched.clone()),
        outbox: use_signal(hub::ChatOutbox::default),
        sending: use_signal(|| None),
        link: use_signal(|| start.link.clone()),
        app_link: use_signal(|| start.link.as_ref().filter(|_| cfg!(target_arch = "wasm32")).map(Link::app_url)),
    };
    use_context_provider(|| ui);
    chat::use_chat_view(ui);
    answers::use_seen(ui);
    router::use_forget_gone_topics(ui);
    router::use_phone_tabs(ui);
    router::use_browser_back(ui);
    use_hook(move || {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(live) = initial {
            ui.bind_live(live);
            ui.unfold_current_place();
        }
        // Read the site's gateway before any space discovery can persist a selection.
        #[cfg(target_arch = "wasm32")]
        {
            spawn(async move {
                let loaded = Endpoints::load_web().await.and_then(Live::new);
                if ui.live.peek().is_some() {
                    return; // A gateway was saved while config.json was loading.
                }
                match loaded {
                    Ok(live) => {
                        ui.bind_live(live);
                        ui.unfold_current_place();
                        ui.refresh.call(());
                    }
                    Err(error) => ui.error.set(Some(error)),
                }
            });
        }
    });
    use_future(move || ui.load_workspaces(refreshes.clone(), saved.clone()));
    use_future(move || ui.follow_sync(statuses.clone()));
    use_future(move || reach::follow(ui, reach_kicks.clone(), signs.clone()));
    // A link opens when its space is shown and read; it may switch spaces.
    use_effect(move || {
        let _ = (ui.link.read(), ui.live.read(), ui.spaces.read(), ui.ws.read());
        ui.follow_link();
    });
    // The links the system opens the app with, the first one included.
    use_future(move || async move {
        let Some(mut urls) = margin_runtime::opened::take() else { return };
        while let Some(url) = futures_util::StreamExt::next(&mut urls).await {
            if let Some(link) = Link::parse(&url) {
                ui.link.set(Some(link));
            }
        }
    });
    // The chat panel follows the current place and scope, and sends what was
    // asked in its chat (`QueuedAsk`). A turn started here belongs to the
    // window, so closing the dialog that asked does not end it.
    use_effect(move || {
        let live = ui.live();
        let session = ui.session();
        let asked = ui.queued_ask.read().as_ref().is_some_and(|q| q.session == session);
        let mut chat = ui.chat;
        if chat.peek().session != session {
            // An answer on its way stays with its conversation, which shows
            // it again when it opens (`answers`).
            let key = model::session_key(&session);
            let known = ui.transcript(&key);
            let fetch = known.is_none() && !asked;
            let mut lines = known.unwrap_or_default();
            if let Some(c) = ui.convo(&session) {
                answers::with_question(&ui, &c, &mut lines);
            }
            chat.set(ChatState {
                session: session.clone(),
                lines,
                ..Default::default()
            });
            if let Some(live) = live.filter(|l| fetch && l.paired() && l.space.is_some()) {
                chat.write().loading = true;
                let session = session.clone();
                spawn(async move {
                    let result = live.zc.messages(&key).await;
                    if chat.peek().session != session || !ui.is_current(&live) {
                        return;
                    }
                    let mut c = chat.write();
                    c.loading = false;
                    match result {
                        Ok(messages) => {
                            c.lines = model::transcript(&messages);
                            answers::with_question(&ui, &answers::Convo::of(&live, &session), &mut c.lines);
                        }
                        Err(e) => c.error = Some(e),
                    }
                });
            }
        }
        let mut queued = ui.queued_ask;
        if asked && let Some(q) = queued.take() {
            chat::send(ui, q.text);
        }
    });
    let resolved_theme = appearance::use_theme(ui.theme);
    let shown = (ui.column)().name();
    let left_closed = !(ui.left_open)();
    let chat_closed = !(ui.chat_open)();
    let is_dragging = (ui.dragging)().is_some();
    rsx! {
        style { "{ui::CSS}" }
        style { "{SHELL_CSS}" }
        div {
            id: "osom-shell",
            "data-theme": resolved_theme.as_str(),
            // margin-ui's `phone:` looks follow the layout, not only the width.
            "data-form": if (ui.phone)() { "phone" } else { "window" },
            class: "show-{shown} flex flex-col w-full h-screen overflow-hidden font-sans text-body/[1.45] font-normal text-ink bg-page",
            class: if left_closed { "left-closed" },
            class: if chat_closed { "chat-closed" },
            class: if is_dragging { "select-none cursor-col-resize" },
            onpointermove: move |e| {
                if let Some(edge) = *ui.dragging.peek() {
                    let x = e.client_coordinates().x;
                    match edge {
                        DragEdge::Left { start_x, start_width } => {
                            let next = (start_width + (x - start_x)).clamp(MIN_LEFT_WIDTH, MAX_LEFT_WIDTH);
                            ui.left_width.set(next);
                        }
                        DragEdge::Chat { start_x, start_width } => {
                            let next = (start_width - (x - start_x)).clamp(MIN_CHAT_WIDTH, MAX_CHAT_WIDTH);
                            ui.chat_width.set(next);
                        }
                    }
                }
            },
            onpointerup: move |_| {
                if ui.dragging.peek().is_some() {
                    ui.dragging.set(None);
                    ui.save_layout();
                }
            },
            onpointercancel: move |_| {
                if ui.dragging.peek().is_some() {
                    ui.dragging.set(None);
                }
            },
            onkeydown: move |e| {
                if e.is_composing() {
                    return;
                }
                // In a browser, ⌘[ and ⌘] are the browser's own.
                if !cfg!(target_arch = "wasm32")
                    && let Some(way) = router::history_key(&e)
                {
                    e.prevent_default();
                    ui.step(way);
                    return;
                }
                let mods = e.modifiers();
                if matches!(e.key(), Key::Named(NamedKey::Escape)) && *ui.connection_modal.peek() {
                    e.prevent_default();
                    ui.close_connection();
                    return;
                }
                let primary = mods.intersects(Modifiers::META | Modifiers::CONTROL) && !mods.alt() && !mods.shift();
                if primary && !e.is_auto_repeating() {
                    match e.key() {
                        Key::Character(ref k) if k == "\\" => {
                            e.prevent_default();
                            ui.toggle_left();
                        }
                        Key::Character(ref k) if k.eq_ignore_ascii_case("l") => {
                            e.prevent_default();
                            ui.toggle_chat();
                        }
                        _ => {}
                    }
                }
            },
            if (ui.phone)() {
                phone::PhoneShell {}
            } else {
                Titlebar {}
                div { id: "osom-panes", class: "flex flex-row flex-auto min-h-0 overflow-hidden",
                    inert: (ui.spaces_modal)().then_some(""),
                    Sidebar {}
                    main { id: "osom-main", class: "flex-auto min-w-0 h-full pt-4 px-[26px] pb-8 overflow-y-auto [&>.ui-banner]:mb-3",
                        WindowBanners {}
                        Center {}
                    }
                    ChatPanel {}
                }
            }
            if (ui.spaces_modal)() {
                SpacesDialog {}
            }
            if (ui.new_topic_modal)() {
                NewTopicDialog {}
            }
            if (ui.connection_modal)() {
                ConnectionDialog {}
            }
        }
    }
}

/// What the window says across its page: an error, a link it could not
/// open, a sync that needs attention, an offer to open the app.
#[component]
fn WindowBanners() -> Element {
    let ui = use_context::<Ui>();
    // While the gateway can't be used, the status menu (a phone's strip)
    // says why: what fails meanwhile says nothing of its own.
    let explained = ui.reach.read().explains_failures();
    rsx! {
        if let Some(e) = ui.error.read().clone()
            && (ui.live().is_some() || ui.ws.read().is_some())
            && !explained
        {
            Banner { text: e, tone: Tone::Alert }
        }
        if let Some(e) = ui.link_error.read().clone() {
            Banner { id: "osom-link-error", text: e, tone: Tone::Alert }
        }
        answers::Notices {}
        if let Some(w) = ui.live().and_then(|l| l.space.as_ref().and_then(|s| sync_warning(&ui.sync.read(), s.rejected_dir().as_deref(), explained))) {
            Banner { id: "osom-sync-warning", text: w, tone: Tone::Warn }
        }
        OpenInApp {}
    }
}

// ── Titlebar ────────────────────────────────────────────────────────────────

#[component]
fn Titlebar() -> Element {
    let ui = use_context::<Ui>();
    let mut column = ui.column;
    let left_open = (ui.left_open)();
    let chat_open = (ui.chat_open)();
    let integrated = margin_runtime::integrated_titlebar();
    let space_title = ui.active_space_title();
    let place_title = ui.place_title(&(ui.place)());
    let doc_crumb = match (ui.pane)() {
        Pane::Doc(path) => Some(model::basename(path.split('#').next().unwrap_or_default()).to_string()),
        Pane::Thread(_, title) => Some(title),
        Pane::NewNote(..) => Some("New note".into()),
        Pane::Chat(_) => Some("Chat".into()),
        Pane::Tab => None,
    };
    let bar_pad = if integrated { "h-[34px] pb-[1px] pl-[82px] pr-2.5" } else { "h-10 px-2.5" };
    rsx! {
        header {
            id: "osom-titlebar",
            inert: (ui.spaces_modal)().then_some(""),
            class: "relative z-[15] flex items-center justify-between gap-2 flex-none {bar_pad} bg-rail border-0 border-b border-solid border-line select-none",
            onpointerdown: move |e| {
                if integrated && e.trigger_button().is_some_and(|b| b.into_web_code() == 0) {
                    margin_runtime::drag_window();
                }
            },
            ondoubleclick: move |_| {
                if integrated {
                    margin_runtime::toggle_zoom();
                }
            },
            // Narrow / phone pane switcher (hidden on desktop by `osom.css`).
            nav {
                aria_label: "Osom navigation",
                onpointerdown: move |e| e.stop_propagation(),
                ondoubleclick: move |e| e.stop_propagation(),
                for (mode, label, icon) in Column::ALL {
                    Button { key: "{label}", id: format!("osom-show-{}", mode.name()), label, text: label, icon,
                        variant: Variant::Segment, selected: Some(column() == mode), onclick: move |_| column.set(mode) }
                }
            }
            // Desktop left controls: sidebar toggle + calm place breadcrumb (breadcrumb stays draggable).
            div { class: "osom-desktop-only flex items-center gap-2 min-w-0",
                span {
                    class: "flex items-center",
                    onpointerdown: move |e| e.stop_propagation(),
                    ondoubleclick: move |e| e.stop_propagation(),
                    Button {
                        id: "osom-toggle-sidebar",
                        label: if left_open { "Hide sidebar" } else { "Show sidebar" },
                        icon: Icon::PanelLeft,
                        variant: Variant::Icon,
                        selected: Some(left_open),
                        tip: Some(if left_open { "Hide sidebar (⌘\\)".into() } else { "Show sidebar (⌘\\)".into() }),
                        onclick: move |_| ui.toggle_left(),
                    }
                    HistoryButtons {}
                }
                div { class: "flex items-center gap-1.5 min-w-0 text-control truncate",
                    if !space_title.is_empty() {
                        span { class: "text-muted font-medium truncate", "{space_title}" }
                        span { class: "text-faint", "/" }
                    }
                    span { class: "text-ink font-medium truncate", "{place_title}" }
                    if let Some(sub) = doc_crumb {
                        span { class: "text-faint", "›" }
                        span { class: "text-muted font-mono text-small truncate", "{sub}" }
                    }
                }
            }
            // Right controls: cute status/refresh/settings menu + desktop chat toggle.
            div {
                class: "flex items-center gap-1 flex-none",
                ondoubleclick: move |e| e.stop_propagation(),
                StatusMenu {}
                span {
                    class: "osom-desktop-only flex items-center",
                    onpointerdown: move |e| e.stop_propagation(),
                    Button {
                        id: "osom-toggle-chat",
                        label: if chat_open { "Hide chat" } else { "Show chat" },
                        icon: Icon::PanelRight,
                        variant: Variant::Icon,
                        selected: Some(chat_open),
                        tip: Some(if chat_open { "Hide chat (⌘L)".into() } else { "Show chat (⌘L)".into() }),
                        onclick: move |_| ui.toggle_chat(),
                    }
                }
            }
        }
    }
}

/// `https://box.tail0b.ts.net:8443` → `box :8443`. An IP address stays
/// whole: `http://127.0.0.1:18845` → `127.0.0.1 :18845`.
fn host(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let (host, port) = match hostport.strip_prefix('[') {
        Some(v6) => v6.split_once(']').map_or((v6, ""), |(h, p)| (h, p.trim_start_matches(':'))),
        None => hostport.split_once(':').unwrap_or((hostport, "")),
    };
    let name = hub::discovery::short_host(host);
    if port.is_empty() { name.into() } else { format!("{name} :{port}") }
}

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

/// Which panel border a `ResizeHandle` drags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResizeSide {
    Left,
    Chat,
}

/// Edge drag handle for resizing the sidebar or chat panel; double-clicking resets to default width.
#[component]
pub(crate) fn ResizeHandle(side: ResizeSide) -> Element {
    let mut ui = use_context::<Ui>();
    let (id, pos_cls, title, active) = match side {
        ResizeSide::Left => (
            "osom-resize-left",
            "right-[-3px]",
            "Drag to resize sidebar · double-click to reset",
            matches!((ui.dragging)(), Some(DragEdge::Left { .. })),
        ),
        ResizeSide::Chat => (
            "osom-resize-chat",
            "left-[-3px]",
            "Drag to resize chat · double-click to reset",
            matches!((ui.dragging)(), Some(DragEdge::Chat { .. })),
        ),
    };
    let line_cls = if active { "bg-accent" } else { "bg-transparent group-hover:bg-accent/60" };
    rsx! {
        div {
            id,
            class: "osom-resize-handle absolute top-0 {pos_cls} bottom-0 z-10 w-[7px] cursor-col-resize select-none group",
            title,
            onpointerdown: move |e| {
                e.prevent_default();
                e.stop_propagation();
                let start_x = e.client_coordinates().x;
                let edge = match side {
                    ResizeSide::Left => DragEdge::Left { start_x, start_width: *ui.left_width.peek() },
                    ResizeSide::Chat => DragEdge::Chat { start_x, start_width: *ui.chat_width.peek() },
                };
                ui.dragging.set(Some(edge));
            },
            ondoubleclick: move |_| {
                match side {
                    ResizeSide::Left => ui.left_width.set(DEFAULT_LEFT_WIDTH),
                    ResizeSide::Chat => ui.chat_width.set(DEFAULT_CHAT_WIDTH),
                }
                ui.save_layout();
            },
            div { class: "mx-auto w-[2px] h-full {line_cls}" }
        }
    }
}

// ── Sidebar ─────────────────────────────────────────────────────────────────

fn topic_dom_id(prefix: &str, id: &str) -> String {
    format!("{prefix}-{}", id.replace('/', "--"))
}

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
    let space_key = Ui::active_space_key(ui.live.read().as_ref());
    let folded_map = ui.folded_topics.read();
    let folded_in_space = folded_map.get(&space_key);
    let place = (ui.place)();
    let width_px = (ui.left_width)().round() as i32;
    let hint_chars = (((width_px - 80).max(80)) / 6) as usize;
    let inbox_left = ui.unfiled_count();
    let row = |t: &TopicView, depth: usize, expanded: Option<bool>| {
        let id = t.id.clone();
        let toggle_target = t.id.clone();
        let on = place == Place::Topic(id.clone());
        let folded = expanded == Some(false);
        let dot = t.unread || (folded && t.has_unread_descendant());
        let count = folded.then(|| (t.descendant_count(), Tone::Neutral));
        let room = hint_chars
            .saturating_sub(depth * 2)
            .saturating_sub(if expanded.is_some() { 4 } else { 0 })
            .saturating_sub(if count.is_some() { 3 } else { 0 })
            .saturating_sub(if dot { 3 } else { 0 })
            .max(10);
        let hint = fit(if depth > 0 { &t.subtitle } else { &t.next }, room);
        let (icon, hue) = (t.icon, t.hue);
        rsx! {
            NavItem {
                key: "{t.id}",
                id: Some(topic_dom_id("osom-topic", &t.id)),
                toggle_id: expanded.map(|_| topic_dom_id("osom-topic-fold", &t.id)),
                label: t.title.clone(),
                hint,
                count,
                dot,
                selected: on,
                depth,
                expanded,
                leading: rsx! { Tile { icon, hue } },
                ontoggle: move |_| ui.toggle_topic_folded(&toggle_target),
                onclick: move |_| ui.go(Place::Topic(id.clone())),
            }
        }
    };
    rsx! {
        aside {
            id: "osom-sidebar",
            class: "relative flex flex-col gap-0.5 h-full pt-3.5 px-2.5 pb-3 overflow-hidden bg-rail border-0 border-r border-solid border-line",
            style: "flex: 0 0 {width_px}px; width: {width_px}px;",
            SpaceSwitcher {}
            div { class: "flex items-center gap-2 w-full h-8 mb-2 px-2.5 border border-solid border-line rounded-md bg-surface text-faint leading-[22px] [&_input]:h-[22px]",
                {ui::icon(Icon::Search)}
                TextField { id: "osom-topic-search", value: query, placeholder: "Search topics" }
            }
            NavItem { label: "Today", selected: place == Place::Today, count: (today_count(), Tone::Accent),
                leading: ui::icon(Icon::Calendar), onclick: move |_| ui.go(Place::Today) }
            NavItem { label: ws.as_ref().map(|w| w.inbox_title.clone()).unwrap_or_default(), selected: place == Place::Inbox,
                count: (inbox_left, Tone::Alert), leading: ui::icon(Icon::Inbox), onclick: move |_| ui.go(Place::Inbox) }
            // For whoever develops Osom: a Mac and a browser have it, an iPhone doesn't.
            if cfg!(not(target_os = "ios")) {
                NavItem { label: "Dashboard", id: "nav-dashboard", selected: place == Place::Dashboard,
                    leading: ui::icon(Icon::Bug), onclick: move |_| ui.go(Place::Dashboard) }
            }
            div { class: "flex items-center justify-between mt-2 mb-0.5 ml-2",
                span { class: "text-faint type-label uppercase", "Topics" }
                Button {
                    label: "New topic",
                    icon: Icon::Plus,
                    variant: Variant::Icon,
                    id: "new-topic",
                    disabled: ws.is_none(),
                    onclick: move |_| ui.open_new_topic(),
                }
            }
            div { class: "flex flex-col gap-0.5 flex-auto min-h-0 overflow-y-auto",
                if let Some(w) = ws.as_ref() {
                    if q.is_empty() {
                        for item in w.visible_topics(&|id| folded_in_space.is_some_and(|s| s.contains(&id.to_ascii_lowercase()))) {
                            {row(item.topic, item.depth, item.expanded)}
                        }
                    } else {
                        for t in w.all().filter(|t| t.matches(&q)) {
                            {row(t, 0, None)}
                        }
                    }
                } else if ui.live().is_some_and(|l| l.space.is_none()) || ui.error.read().is_none() {
                    div { class: "py-6 text-faint",
                        if ui.live().is_some_and(|l| l.space.is_none()) { "No active space." } else { "Loading the space…" }
                    }
                }
            }
            ResizeHandle { side: ResizeSide::Left }
        }
    }
}

// ── Center ──────────────────────────────────────────────────────────────────

#[component]
fn Center() -> Element {
    let ui = use_context::<Ui>();
    if ui.ws.read().is_none() {
        let live = ui.live();
        if live.is_none() {
            #[cfg(not(target_arch = "wasm32"))]
            return rsx! { ConnectionOnboarding {} };
            #[cfg(target_arch = "wasm32")]
            return rsx! { div { class: EMPTY, if ui.error.read().is_some() { "Nothing to show yet." } else { "Loading the space…" } } };
        }
        if let Some(l) = live.as_ref()
            && l.space.is_none()
        {
            if !l.paired() {
                return rsx! {
                    div { class: "{EMPTY} flex flex-col items-center gap-2.5",
                        div { "No space configured yet. Pair this device with your gateway to load spaces." }
                        Button {
                            label: "Connect & pair",
                            text: "Connect & pair",
                            icon: Icon::Spark,
                            variant: Variant::Primary,
                            onclick: move |_| ui.open_connection(),
                        }
                    }
                };
            }
            return rsx! {
                div { class: "{EMPTY} flex flex-col items-center gap-2.5",
                    div { "No space configured yet." }
                    Button {
                        label: "Manage spaces",
                        text: "Manage spaces",
                        icon: Icon::Sliders,
                        variant: Variant::Primary,
                        onclick: move |_| ui.open_spaces(),
                    }
                }
            };
        }
        if ui.reach.read().trouble().is_some() {
            return rsx! { div { class: "{EMPTY} flex justify-center", ReachCard { id: "osom-reach-center" } } };
        }
        return rsx! { div { class: EMPTY, if ui.error.read().is_some() { "Nothing to show yet." } else { "Loading the space…" } } };
    }
    let place = (ui.place)();
    // Under a topic, its panes open below its header (see `TopicPage`).
    if let Place::Topic(id) = place {
        return match ui.ws.read().as_ref().and_then(|w| w.find(&id)).cloned() {
            Some(t) => rsx! { TopicPage { topic: t } },
            None => rsx! { div { class: EMPTY, "This topic is no longer in the space." } },
        };
    }
    match (ui.pane)() {
        Pane::Doc(path) => rsx! { DocPane { key: "{path}", path } },
        // On the Dashboard, a conversation shows each answer's steps.
        Pane::Thread(key, title) => rsx! { TranscriptPane { key: "{key}", session_key: key, title, steps: place == Place::Dashboard } },
        Pane::Chat(session) => {
            let key = model::session_key(&session);
            rsx! { TranscriptPane { key: "{key}", session_key: key, title: "Chat" } }
        }
        // The phone's lists: the sidebar shows them on a Mac.
        _ if place == Place::Inbox => rsx! { Inbox {} },
        // A new space opens its own dashboard.
        _ if place == Place::Dashboard => rsx! { SpaceDashboard { key: "{Ui::active_space_key(ui.live().as_ref())}" } },
        _ => rsx! { Today {} },
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
