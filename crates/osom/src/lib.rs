//! Osom: the agent's topics, a window of their own over the editor. The
//! Topics window shows the agent's space as a notebook.
//!
//! `osom` reads the space and the agent's conversations (ZeroClaw) into a
//! `view::Workspace`, and the views render it from `ui` components. The window,
//! its state and the sidebar are here; `today` has Today and the Inbox, `topic`
//! a topic's page, `topic_notes` its notes, `pages` a document or transcript
//! in its own pane, and `chat` the agent's chat and pairing.
#[cfg(not(target_arch = "wasm32"))]
pub mod cli;
#[cfg(not(target_arch = "wasm32"))]
pub mod commands;
pub mod link;
mod live;
mod view;
mod chat;
mod connection_settings;
mod new_space;
mod new_topic;
mod topic_telegram;
mod topic_notes;
mod pages;
mod remembered;
mod spaces_ui;
mod space_settings;
mod status_menu;
mod today;
mod topic;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod test_support;
use margin_editor::CommentAgent;
use crate::live::{Chats, Live, Snapshot, load, load_saved, new_topic_view, sync_warning};
use crate::view::*;
pub use link::Link;
use chat::*;
use connection_settings::ConnectionDialog;
#[cfg(not(target_arch = "wasm32"))]
use connection_settings::ConnectionOnboarding;
use new_topic::*;
use topic_telegram::*;
use topic_notes::*;
use pages::*;
use spaces_ui::*;
use status_menu::*;
use today::*;
use topic::*;
use margin_ui as ui;
use margin_ui::{
    self, Badge, Banner, Button, Card, CardTitle, CheckItem, CheckOption, Chip, Combobox, ComboboxItem, Composer, DateBox, Dialog, DialogFrame, Disclosure,
    Field, Message, MessageStyle, NavItem, QrCode, Row, Rows, ChannelGlyph, Segment, Segmented, SubItem, TabItem, Tabs, Tag, TextField, Tile, TileSize,
    Tone, Variant,
};
use margin_runtime::worker::{ApprovalReply, batch, turn_with_approval};
use margin_editor::{Comments, Host, HostAction, HostBar, MarkdownView, NotebookOptions, View};
use margin_ui::prelude::*;
use margin_core::dates;
use osom_hub::{self as hub, Ask, ChatEvent, Endpoints, Page};
use osom_topics as model;
use osom_topics::calendar;
use std::collections::{BTreeSet, HashMap};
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

    /// The browser app's start, from URL query parameters (`?open=…&tab=…&doc=…`).
    pub fn for_web(open: Option<&str>, tab: Option<&str>, doc: Option<&str>) -> Self {
        let tab = tab.and_then(Tab::parse).unwrap_or(Tab::Overview);
        Self::build(open, tab, doc)
    }

    fn build(open: Option<&str>, tab: Tab, doc: Option<&str>) -> Self {
        let (place, spaces_open) = match open.filter(|s| !s.is_empty()) {
            Some("today") => (Place::Today, false),
            Some("inbox") => (Place::Inbox, false),
            Some("spaces") => (Place::Today, true),
            Some(id) => (Place::Topic(id.into()), false),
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
    Notes,
}

impl Tab {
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
    /// Signals the in-flight streaming turn to stop early.
    cancel: Option<watch::Sender<bool>>,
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
}

#[derive(Clone, Copy)]
struct Ui {
    /// What the window talks to; `None` when Osom is not set up.
    live: Signal<Option<Live>>,
    start_sync: Callback<Option<hub::Space>>,
    ws: Signal<Option<Workspace>>,
    place: Signal<Place>,
    tab: Signal<Tab>,
    pane: Signal<Pane>,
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
    /// The agent's reply while it streams in.
    pending: Signal<Option<ChatLine>>,
    /// Transcripts by session key, read with the workspace.
    turns: Signal<HashMap<String, Vec<ChatLine>>>,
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
}

impl Ui {
    fn save_layout(&self) {
        #[cfg(not(test))]
        {
            let layout = hub::UiLayout {
                left_open: *self.left_open.peek(),
                chat_open: *self.chat_open.peek(),
                left_width: *self.left_width.peek(),
                chat_width: *self.chat_width.peek(),
            };
            let _ = layout.save();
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

    fn live(&self) -> Option<Live> {
        self.live.read().clone()
    }

    /// Space changes and re-pairing create a new client. Agent metadata updates keep it.
    fn is_current(&self, live: &Live) -> bool {
        self.live.peek().as_ref().is_some_and(|now| std::sync::Arc::ptr_eq(&now.zc, &live.zc))
    }

    /// A refresh belongs to the window even when the menu that started it closes.
    fn spawn_refresh(&self, task: impl Future<Output = ()> + 'static) {
        dioxus_vdom::Runtime::current().spawn(self.live.origin_scope(), task);
    }

    /// Display title of the currently active space (or empty when unconfigured).
    fn active_space_title(&self) -> String {
        let active_id = self.live().map(|l| l.endpoints.space).unwrap_or_default();
        self.spaces
            .read()
            .iter()
            .find(|s| s.enabled && s.id == active_id)
            .map(|s| s.display_title().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(active_id)
    }

    /// The model `agent` answers with, once ZeroClaw has said.
    fn model_of(&self, agent: &str) -> Option<String> {
        self.agent_model
            .read()
            .as_ref()
            .filter(|(alias, _)| alias == agent)
            .map(|(_, model)| model.clone())
    }

    /// Ask ZeroClaw which model the window's agent answers with.
    fn refresh_agent_model(mut self) {
        let Some(live) = self.live().filter(|l| l.zc.paired() && !l.endpoints.agent.is_empty()) else {
            self.agent_model.set(None);
            return;
        };
        let agent = live.endpoints.agent.clone();
        self.spawn_refresh(async move {
            let model = live.zc.agent_model(&agent).await.ok().flatten();
            if self.is_current(&live) && self.live.peek().as_ref().is_some_and(|l| l.endpoints.agent == agent) {
                self.agent_model.set(model.map(|m| (agent, m)));
            }
        });
    }

    fn bind_live(mut self, live: Live) {
        let space = live.space.clone();
        self.chat.set(ChatState::default());
        self.sync.set(space.as_ref().map(hub::Space::status).unwrap_or_default());
        self.live.set(Some(live));
        self.start_sync.call(space);
        self.refresh_spaces();
        self.agent_model.set(None);
        self.refresh_agent_model();
    }

    /// Reset all space-scoped state and bind the window to `next_live`.
    fn apply_live(mut self, next_live: Live, go_today: bool) {
        let changed_gateway = self.live.peek().as_ref().is_none_or(|old| old.endpoints.zeroclaw != next_live.endpoints.zeroclaw);
        let needs_pairing = changed_gateway && !next_live.paired();
        if changed_gateway {
            self.spaces.set(Vec::new());
        }
        chat::stop(self);
        self.ws.set(None);
        self.turns.set(HashMap::new());
        self.filed.set(HashMap::new());
        self.pending.set(None);
        self.chat_scope.set(ChatScope::Context);
        self.error.set(None);
        self.link_error.set(None);
        self.bind_live(next_live);
        if go_today && *self.place.peek() != Place::Today {
            self.go(Place::Today);
        } else {
            if go_today {
                self.pane.set(Pane::Tab);
            }
            self.refresh.call(());
        }
        if needs_pairing {
            self.open_pairing();
        }
    }

    fn open_pairing(mut self) {
        self.connection_modal.set(true);
    }

    fn open_connection(mut self) {
        self.connection_modal.set(true);
    }

    fn close_connection(mut self) {
        self.connection_modal.set(false);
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

    /// Title of the currently open topic (ignoring `chat_scope`), for the scope switcher.
    fn current_topic_title(&self) -> Option<String> {
        let Place::Topic(id) = (self.place)() else {
            return None;
        };
        let ws = self.ws.read();
        let title = ws.as_ref().and_then(|w| w.find(&id)).map(|t| t.title.clone()).unwrap_or(id);
        Some(title)
    }

    fn go(mut self, place: Place) {
        if *self.column.peek() != Column::Workspace {
            self.column.set(Column::Workspace);
        }
        if matches!(place, Place::Topic(_)) {
            self.chat_scope.set(ChatScope::Context);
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
        if *self.column.peek() != Column::Workspace {
            self.column.set(Column::Workspace);
        }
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
        match ((self.place)(), (self.chat_scope)()) {
            (Place::Topic(id), ChatScope::Context) => model::chat_session(&id),
            _ => model::GENERAL_CHAT.into(),
        }
    }

    /// Load the workspace on each request, reading again only what changed
    /// since the last load of the same space: after a save on this device,
    /// the pages it saved (`load_saved`); otherwise the pages whose listing
    /// entry changed, and the agent's conversations (`load`).
    async fn load_workspaces(mut self, mut requests: watch::Receiver<Reloads>, saved: SavedPaths) {
        requests.mark_changed(); // Load once when the window opens.
        let mut last: Option<LastLoad> = None;
        // Transcripts read by a load whose workspace was never shown.
        let mut unshown = None;
        while requests.changed().await.is_ok() {
            let asked = *requests.borrow_and_update();
            let paths: Vec<String> = std::mem::take(&mut *saved.lock().unwrap_or_else(|e| e.into_inner())).into_iter().collect();
            let Some(live) = self.live() else { continue };
            if live.space.is_none() {
                self.ws.set(None);
                self.turns.set(HashMap::new());
                continue;
            }
            let result = match last.as_ref().filter(|l| l.endpoints == live.endpoints) {
                Some(l) if l.full == asked.full => load_saved(&live, l.chats.clone(), &l.read, &paths).await,
                Some(l) => load(&live, None, &l.read).await,
                None => load(&live, None, &Snapshot::default()).await,
            };
            if !self.is_current(&live) {
                continue;
            }
            // Requests received during the read become one follow-up load,
            // which starts from this one.
            let shown = !requests.has_changed().unwrap_or(true);
            match result {
                Ok(loaded) => {
                    last = Some(LastLoad { endpoints: live.endpoints.clone(), full: asked.full, chats: loaded.chats, read: loaded.read });
                    let turns = loaded.turns.or_else(|| unshown.take());
                    if !shown {
                        unshown = turns;
                        continue;
                    }
                    self.ws.set(Some(loaded.ws));
                    if let Some(turns) = turns {
                        self.turns.set(turns);
                    }
                    self.error.set(loaded.warning);
                }
                Err(e) => {
                    // For the next load to read again.
                    saved.lock().unwrap_or_else(|e| e.into_inner()).extend(paths);
                    if shown {
                        self.error.set(Some(e));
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
            self.sync.set(status);
        }
    }

    /// Refresh the list of spaces from ZeroClaw (falling back to the local cache)
    /// and reconcile the active space when the server answers authoritatively.
    fn refresh_spaces(mut self) {
        let Some(live) = self.live() else { return };
        let expected_gateway = live.endpoints.zeroclaw.clone();
        let expected_space = live.endpoints.space.clone();
        self.spawn_refresh(async move {
            let (list, online) = load_spaces_list(&live).await;
            if !self.is_current(&live) {
                return;
            }
            self.spaces.set(list.clone());
            self.reconcile_spaces(&expected_gateway, &expected_space, &list, online);
        });
    }

    fn open_spaces(mut self) {
        self.spaces_modal.set(true);
    }

    fn close_spaces(mut self) {
        self.spaces_modal.set(false);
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

    /// Keep the active space aligned with an authoritative server list:
    /// if the saved space is missing or archived on the server, switch to the
    /// first active space or clear the active space when none exist.
    fn reconcile_spaces(mut self, expected_gateway: &str, expected_space: &str, list: &[hub::SpaceInfo], online: bool) {
        if !online {
            return;
        }
        let Some(current) = self.live() else { return };
        if current.endpoints.zeroclaw != expected_gateway || current.endpoints.space != expected_space {
            return;
        }
        match resolve_active_space(&current.endpoints, current.space.is_some(), list) {
            SpaceResolution::Keep => {}
            SpaceResolution::UpdateAgents(next) => {
                if let Err(error) = next.save_space() {
                    self.error.set(Some(error));
                }
                let agent_changed = current.endpoints.agent != next.agent;
                self.live.set(Some(Live { endpoints: next, ..current }));
                if agent_changed {
                    self.refresh_agent_model();
                }
                self.refresh.call(());
            }
            SpaceResolution::Switch(first) => {
                let close = !*self.spaces_modal.peek();
                self.switch_space_inner(first, close);
            }
            SpaceResolution::Clear => self.clear_active_space(),
        }
    }

    /// Clear the active space when the server has no enabled spaces, stopping
    /// background sync and dropping stale local space state.
    fn clear_active_space(self) {
        let Some(current) = self.live() else { return };
        let next_endpoints = current.endpoints.without_space();
        let Ok(next_live) = Live::new(next_endpoints.clone()) else {
            return;
        };
        let _ = next_endpoints.save_space();
        self.apply_live(next_live, false);
        self.open_spaces();
    }

    /// Switch the active isolated space, clearing all space-scoped UI state so
    /// nothing bleeds across space boundaries.
    fn switch_space(self, target: hub::SpaceInfo) {
        self.switch_space_inner(target, true);
    }

    /// Open the waiting link: switch to its space when another is shown,
    /// then, once the space is read, go where the link points.
    fn follow_link(mut self) {
        let Some(link) = self.link.peek().clone() else { return };
        let Some(live) = self.live() else { return };
        if live.endpoints.space != link.space() {
            let target = self.spaces.peek().iter().find(|s| s.enabled && s.id == link.space()).cloned();
            match target {
                Some(target) => {
                    self.switch_space(target);
                    if self.live.peek().as_ref().is_none_or(|l| l.endpoints.space != link.space()) {
                        self.link.set(None);
                    }
                }
                // The list of spaces is not read yet.
                None if self.spaces.peek().is_empty() => {}
                None => {
                    self.link.set(None);
                    self.link_error.set(Some(format!(
                        "This link is to the space “{}”, which this gateway does not have.",
                        link.space()
                    )));
                }
            }
            return;
        }
        let Some((place, tab, pane)) = self.ws.peek().as_ref().map(|ws| link.destination(ws)) else {
            return;
        };
        self.link.set(None);
        self.link_error.set(None);
        // The page the link opens shows, whatever was open over the window.
        self.close_spaces();
        self.close_connection();
        self.status_menu_open.set(false);
        self.new_topic_modal.set(false);
        self.go(place);
        self.tab.set(tab);
        if pane != Pane::Tab {
            self.open(pane);
        }
    }

    /// Bind the window to space `target`, at its Today: the topic or page
    /// shown before belongs to the space before. `close` closes the Spaces
    /// dialog; without it the dialog stays over the window (the new-space
    /// wizard's next step, the list after archiving the space shown).
    fn switch_space_inner(mut self, target: hub::SpaceInfo, close: bool) {
        let Some(current) = self.live() else { return };
        let next_endpoints = current.endpoints.with_space(&target);
        match Live::new(next_endpoints.clone()) {
            Ok(next_live) => {
                let _ = next_endpoints.save_space();
                if close {
                    self.close_spaces();
                }
                self.apply_live(next_live, true);
            }
            Err(e) => self.error.set(Some(e)),
        }
    }
}

/// What to do with the currently selected space after the server answers
/// `GET /api/spaces?include_archived=true`.
#[derive(Clone, Debug, PartialEq)]
enum SpaceResolution {
    Keep,
    UpdateAgents(Endpoints),
    Switch(hub::SpaceInfo),
    Clear,
}

fn resolve_active_space(current: &Endpoints, has_space: bool, list: &[hub::SpaceInfo]) -> SpaceResolution {
    let mut active = list.iter().filter(|s| s.enabled);
    if let Some(space) = active.clone().find(|s| !current.space.is_empty() && s.id == current.space) {
        let next = current.with_space(space);
        return if next == *current { SpaceResolution::Keep } else { SpaceResolution::UpdateAgents(next) };
    }
    if let Some(first) = active.next() {
        SpaceResolution::Switch(first.clone())
    } else if !current.space.is_empty() || has_space {
        SpaceResolution::Clear
    } else {
        SpaceResolution::Keep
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

/// In a browser opened by a link: open it in the Osom app instead, once or
/// from now on (`link::open_in_app`).
#[component]
fn OpenInApp() -> Element {
    let mut ui = use_context::<Ui>();
    let Some(url) = ui.app_link.read().clone() else { return rsx! {} };
    let always = url.clone();
    rsx! {
        Banner { id: "osom-open-in-app", text: "This link also opens in the Osom app.", tone: Tone::Info,
            actions: rsx! {
                Button { id: "osom-open-in-app-once", label: "Open this link in the Osom app", text: "Open in Osom", variant: Variant::Primary,
                    onclick: move |_| { ui.app_link.set(None); link::open_in_app(&url, false) } }
                Button { id: "osom-open-in-app-always", label: "Open links in the Osom app on this device from now on", text: "Always on this device",
                    onclick: move |_| { ui.app_link.set(None); link::open_in_app(&always, true) } }
                Button { id: "osom-open-in-app-dismiss", label: "Stay in the browser", text: "Not now", variant: Variant::Ghost,
                    onclick: move |_| ui.app_link.set(None) }
            } }
    }
}

#[component]
pub fn Shell(start: Start) -> Element {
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
    let saved = use_hook(SavedPaths::default);
    let changed = request.clone();
    let mut syncing = use_signal(|| None::<hub::SyncHandle>);
    let start_sync = use_callback({
        let saved = saved.clone();
        move |space: Option<hub::Space>| {
            syncing.set(space.map(|space| {
                let (status_tx, changed, saved) = (status_tx.clone(), changed.clone(), saved.clone());
                space.start_sync(move |status, files| {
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
                })
            }));
        }
    });
    let mut ui = Ui {
        ws: use_signal(|| None),
        error: use_signal(|| boot_error),
        link_error: use_signal(|| None),
        live: use_signal(|| None),
        start_sync,
        place: use_signal(|| start.place.clone()),
        tab: use_signal(|| start.tab),
        pane: use_signal(|| start.doc.clone().map_or(Pane::Tab, Pane::Doc)),
        column: use_signal(|| Column::Workspace),
        filter: use_signal(|| None),
        filed: use_signal(HashMap::new),
        refresh: use_callback(move |()| request.send_modify(|r| r.full += 1)),
        chat: use_signal(ChatState::default),
        pending: use_signal(|| None),
        turns: use_signal(HashMap::new),
        sync: use_signal(hub::Status::default),
        spaces: use_signal(Vec::new),
        left_open: use_signal(|| initial_layout.left_open),
        chat_open: use_signal(|| initial_layout.chat_open),
        left_width: use_signal(|| initial_layout.left_width),
        chat_width: use_signal(|| initial_layout.chat_width),
        dragging: use_signal(|| None),
        status_menu_open: use_signal(|| false),
        chat_scope: use_signal(|| ChatScope::Context),
        spaces_modal: use_signal(|| start.spaces_open),
        connection_modal: use_signal(|| false),
        agent_model: use_signal(|| None),
        new_topic_modal: use_signal(|| false),
        queued_ask: use_signal(|| None),
        link: use_signal(|| start.link.clone()),
        app_link: use_signal(|| start.link.as_ref().filter(|_| cfg!(target_arch = "wasm32")).map(Link::app_url)),
    };
    use_context_provider(|| ui);
    use_hook(move || {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(live) = initial {
            ui.bind_live(live);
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
                        ui.refresh.call(());
                    }
                    Err(error) => ui.error.set(Some(error)),
                }
            });
        }
    });
    use_future(move || ui.load_workspaces(refreshes.clone(), saved.clone()));
    use_future(move || ui.follow_sync(statuses.clone()));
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
            // Stop any in-flight turn from the previous session so streamed chunks
            // never bleed into the newly selected conversation.
            chat::stop(ui);
            let mut pending = ui.pending;
            pending.set(None);
            let key = model::session_key(&session);
            let known = ui.turns.read().get(&key).cloned();
            let fetch = known.is_none() && !asked;
            chat.set(ChatState {
                session: session.clone(),
                lines: known.unwrap_or_default(),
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
                        Ok(messages) => c.lines = model::transcript(&messages),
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
    let shown = (ui.column)().name();
    let left_closed = !(ui.left_open)();
    let chat_closed = !(ui.chat_open)();
    let is_dragging = (ui.dragging)().is_some();
    rsx! {
        style { "{ui::CSS}" }
        style { "{SHELL_CSS}" }
        div {
            id: "osom-shell",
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
            Titlebar {}
            div { id: "osom-panes", class: "flex flex-row flex-auto min-h-0 overflow-hidden",
                inert: (ui.spaces_modal)().then_some(""),
                Sidebar {}
                main { class: "flex-auto min-w-0 h-full pt-4 px-[26px] pb-8 overflow-y-auto [&>.ui-banner]:mb-3",
                    if let Some(e) = ui.error.read().clone()
                        && (ui.live().is_some() || ui.ws.read().is_some())
                    {
                        Banner { text: e, tone: Tone::Alert }
                    }
                    if let Some(e) = ui.link_error.read().clone() {
                        Banner { id: "osom-link-error", text: e, tone: Tone::Alert }
                    }
                    if let Some(w) = ui.live().and_then(|l| l.space.as_ref().and_then(|s| sync_warning(&ui.sync.read(), s.rejected_dir().as_deref()))) { Banner { text: w, tone: Tone::Warn } }
                    OpenInApp {}
                    Center {}
                }
                ChatPanel {}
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

// ── Titlebar ────────────────────────────────────────────────────────────────

#[component]
fn Titlebar() -> Element {
    let ui = use_context::<Ui>();
    let mut column = ui.column;
    let left_open = (ui.left_open)();
    let chat_open = (ui.chat_open)();
    let integrated = margin_runtime::integrated_titlebar();
    let space_title = ui.active_space_title();
    let place_title = match (ui.place)() {
        Place::Today => "Today".to_string(),
        Place::Inbox => ui
            .ws
            .read()
            .as_ref()
            .map(|w| w.inbox_title.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Inbox".into()),
        Place::Topic(id) => ui
            .ws
            .read()
            .as_ref()
            .and_then(|w| w.find(&id))
            .map(|t| t.title.clone())
            .unwrap_or(id),
    };
    let doc_crumb = match (ui.pane)() {
        Pane::Doc(path) => Some(model::basename(path.split('#').next().unwrap_or_default()).to_string()),
        Pane::Thread(_, title) => Some(title),
        Pane::NewNote(..) => Some("New note".into()),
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

/// `https://box.tail0b.ts.net:8443` → `box :8443`.
fn host(url: &str) -> String {
    let hostport = url.split("://").nth(1).unwrap_or(url);
    let (host, port) = hostport.split_once(':').unwrap_or((hostport, ""));
    let name = host.split('.').next().unwrap_or(host);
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
    let width_px = (ui.left_width)().round() as i32;
    let hint_chars = (((width_px - 80).max(80)) / 6) as usize;
    let inbox_left = ws.as_ref().map_or(0, |w| {
        let filed = ui.filed.read();
        w.inbox.iter().filter(|i| !filed.contains_key(&i.key)).count()
    });
    let row = |t: &TopicView, child: bool| {
        let id = t.id.clone();
        let on = place == Place::Topic(id.clone());
        let room = hint_chars
            .saturating_sub(if child { 2 } else { 0 })
            .saturating_sub(if t.unread { 3 } else { 0 })
            .max(10);
        let hint = fit(if child { &t.subtitle } else { &t.next }, room);
        let (icon, hue) = (t.icon, t.hue);
        rsx! {
            NavItem { key: "{t.id}", label: t.title.clone(), hint, dot: t.unread, selected: on, indent: child,
                leading: rsx! { Tile { icon, hue } },
                onclick: move |_| ui.go(Place::Topic(id.clone())) }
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
                TextField { value: query, placeholder: "Search topics" }
            }
            NavItem { label: "Today", selected: place == Place::Today, count: (today_count(), Tone::Accent),
                leading: ui::icon(Icon::Calendar), onclick: move |_| ui.go(Place::Today) }
            NavItem { label: ws.as_ref().map(|w| w.inbox_title.clone()).unwrap_or_default(), selected: place == Place::Inbox,
                count: (inbox_left, Tone::Alert), leading: ui::icon(Icon::Inbox), onclick: move |_| ui.go(Place::Inbox) }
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
                        for t in w.topics.iter() {
                            {row(t, false)}
                            for c in t.children.iter() { {row(c, true)} }
                        }
                    } else {
                        for t in w.all().filter(|t| [&t.title, &t.subtitle, &t.id].iter().any(|s| s.to_lowercase().contains(&q))) {
                            {row(t, false)}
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
        return rsx! { div { class: EMPTY, if ui.error.read().is_some() { "Nothing to show yet." } else { "Loading the space…" } } };
    }
    match ((ui.pane)(), (ui.place)()) {
        // Under a topic, they open below its header (see `TopicPage`).
        (Pane::Doc(path), Place::Today | Place::Inbox) => rsx! { DocPane { key: "{path}", path } },
        (Pane::Thread(key, title), Place::Today | Place::Inbox) => rsx! { TranscriptPane { key: "{key}", session_key: key, title } },
        (_, Place::Today) => rsx! { Today {} },
        (_, Place::Inbox) => rsx! { Inbox {} },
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
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("crates/<name> sits two levels below the workspace").join("target/topics-shots");
        let views: &[(&str, &str, &str, &str)] = &[
            ("live-today", "today", "", ""),
            ("live-car", "car", "", ""),
            ("live-wedding-questions", "wedding", "questions", ""),
            ("live-unfiled", "inbox", "", ""),
            ("live-doc", "car", "", "car/maintenance.md"),
        ];
        for (name, open, tab, doc) in views {
            let mut doc = test_support::window(Start::new(Some(open), Some(tab), Some(doc)), (1320, 860));
            let settle = Duration::from_millis(4000);
            let started = std::time::Instant::now();
            while started.elapsed() < settle {
                doc.poll(None);
                doc.inner.borrow_mut().resolve(0.0);
                std::thread::sleep(Duration::from_millis(40));
            }
            margin_ui::testing::write_png(&doc, dir.join(format!("{name}.png")));
        }
    }

    #[test]
    fn start_options_choose_where_the_window_opens() {
        let s = Start::new(None, None, None);
        assert_eq!((s.place, s.tab, s.doc, s.spaces_open), (Place::Today, Tab::Overview, None, false));
        let s = Start::new(Some("inbox"), Some("questions"), Some("car/log.md"));
        assert_eq!((s.place, s.tab, s.doc.as_deref(), s.spaces_open), (Place::Inbox, Tab::Questions, Some("car/log.md"), false));
        let s = Start::new(Some("spaces"), None, None);
        assert_eq!((s.place, s.spaces_open), (Place::Today, true));
    }

    #[test]
    fn new_space_opens_the_wizard_in_the_spaces_dialog_and_cancel_returns_to_the_list() {
        use blitz_traits::shell::Viewport;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use margin_editor::testing::{has, press, render, tap, text};

        let start = Start::new(Some("spaces"), None, None);
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
        let mut doc = DioxusDocument::new(dom, DocumentConfig {
            font_ctx: Some(margin_ui::typefaces::fonts()),
            viewport: Some(Viewport { window_size: (1320, 960), ..Default::default() }),
            ..Default::default()
        });
        doc.initial_build();
        offline(&mut doc);
        render(&mut doc);
        assert!(!has(&doc, "space-connections"), "the list no longer holds a creation form");
        tap(&mut doc, "space-new");
        assert!(has(&doc, "new-space-wizard"));
        let wizard = text(&doc, "new-space-wizard");
        assert!(wizard.contains("Step 1 of 6") && wizard.contains("What a space has"), "{wizard}");
        assert!(wizard.contains("Pair this device"), "creating needs pairing, and the wizard says so first");
        tap(&mut doc, "new-space-cancel");
        assert!(has(&doc, "space-new") && !has(&doc, "new-space-wizard"));

        // Escape leaves the wizard for the list, and then closes the dialog.
        tap(&mut doc, "space-new");
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(has(&doc, "spaces-dialog") && !has(&doc, "new-space-wizard"));
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(!has(&doc, "spaces-dialog"));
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
    fn archived_spaces_separate_title_and_id() {
        use blitz_traits::shell::Viewport;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use margin_editor::testing::render;

        let start = Start::new(Some("spaces"), None, None);
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
        let mut doc = DioxusDocument::new(dom, DocumentConfig {
            font_ctx: Some(margin_ui::typefaces::fonts()),
            viewport: Some(Viewport { window_size: (1320, 860), ..Default::default() }),
            ..Default::default()
        });
        doc.initial_build();
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.live.set(None);
            ui.spaces.set(vec![
                hub::SpaceInfo {
                    id: "work".into(),
                    title: "Work".into(),
                    agent: "work".into(),
                    enabled: true,
                    ..Default::default()
                },
                hub::SpaceInfo {
                    id: "family".into(),
                    title: "Family".into(),
                    agent: "family".into(),
                    enabled: false,
                    ..Default::default()
                },
                hub::SpaceInfo {
                    id: "personal".into(),
                    title: "Personal".into(),
                    agent: "personal".into(),
                    enabled: false,
                    ..Default::default()
                },
            ]);
        });
        render(&mut doc);

        let dom = doc.inner.borrow();
        let backdrop = dom
            .query_selector("#spaces-dialog-backdrop")
            .unwrap()
            .and_then(|id| dom.get_client_bounding_rect(id))
            .expect("spaces dialog backdrop");
        assert_eq!((backdrop.width, backdrop.height), (1320.0, 860.0), "dialog backdrop covers the full window");
        let dialog = dom
            .query_selector("#spaces-dialog")
            .unwrap()
            .and_then(|id| dom.get_client_bounding_rect(id))
            .expect("spaces dialog panel");
        assert!(dialog.x > 0.0 && dialog.width <= 740.0, "dialog sits centered inside the window: {dialog:?}");

        let spans = dom.query_selector_all("#spaces-dialog span").unwrap();
        let find_rect = |needle: &str| {
            spans
                .iter()
                .copied()
                .find(|&id| dom.get_node(id).map(|n| n.text_content()).as_deref() == Some(needle))
                .and_then(|id| dom.get_client_bounding_rect(id))
                .unwrap_or_else(|| {
                    let seen: Vec<_> = spans
                        .iter()
                        .filter_map(|&id| dom.get_node(id).map(|n| (n.text_content(), dom.get_client_bounding_rect(id))))
                        .collect();
                    panic!("missing span for {needle:?}; seen={seen:?}")
                })
        };
        let title = find_rect("Family");
        let slug = find_rect("family");
        let gap = slug.x - (title.x + title.width);
        assert!(
            gap >= 6.0,
            "archived space title and slug should have visible horizontal separation, got gap={gap:.2} (title={title:?}, slug={slug:?})"
        );
        drop(dom);

        // Importing from Git in the new-space wizard adds its repository step.
        margin_editor::testing::tap(&mut doc, "space-new");
        margin_editor::testing::tap(&mut doc, "new-space-git");
        margin_editor::testing::tap(&mut doc, "new-space-next");
        let dialog_text = margin_editor::testing::text(&doc, "spaces-dialog");
        assert!(dialog_text.contains("Choose the repository") && dialog_text.contains("Step 2 of 7"), "{dialog_text}");
    }

    #[test]
    fn resolve_active_space_clears_or_switches_away_from_missing_or_archived_spaces() {
        let archived = |id: &str| hub::SpaceInfo {
            id: id.into(),
            title: id.into(),
            agent: id.into(),
            enabled: false,
            ..Default::default()
        };
        let active = |id: &str| hub::SpaceInfo {
            id: id.into(),
            title: id.into(),
            agent: id.into(),
            enabled: true,
            ..Default::default()
        };
        let selected = |id: &str| Endpoints::new(id, "https://gateway.example", id);

        // No active spaces on server -> drop stale "personal" instead of syncing a 404.
        assert_eq!(
            resolve_active_space(&selected("personal"), true, &[archived("family"), archived("personal")]),
            SpaceResolution::Clear
        );
        assert_eq!(resolve_active_space(&selected("personal"), true, &[]), SpaceResolution::Clear);
        // Already cleared and no active spaces -> steady state (no loop).
        assert_eq!(resolve_active_space(&selected(""), false, &[archived("personal")]), SpaceResolution::Keep);
        // Active space exists while saved space is archived/missing -> switch to first active.
        let work = active("work");
        assert_eq!(
            resolve_active_space(&selected("personal"), true, &[archived("personal"), work.clone()]),
            SpaceResolution::Switch(work.clone())
        );
        assert_eq!(resolve_active_space(&selected(""), false, std::slice::from_ref(&work)), SpaceResolution::Switch(work.clone()));
        // Saved space is active -> keep it.
        assert_eq!(resolve_active_space(&selected("work"), true, &[archived("personal"), work]), SpaceResolution::Keep);
    }

    #[test]
    fn changing_a_review_agent_keeps_the_current_space_connection() {
        let current = Endpoints::new("work", "https://gateway.example", "assistant");
        let updated = hub::SpaceInfo {
            id: "work".into(), enabled: true, agent: "assistant".into(),
            review_agent: Some("new-reviewer".into()), ..Default::default()
        };
        assert_eq!(
            resolve_active_space(&current, true, std::slice::from_ref(&updated)),
            SpaceResolution::UpdateAgents(current.with_space(&updated)),
        );
    }

    #[test]
    fn no_configured_space_hides_stale_space_and_sync_banner() {
        use blitz_traits::shell::Viewport;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use margin_editor::testing::render;

        let start = Start::new(Some("today"), None, None);
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
        let mut doc = DioxusDocument::new(dom, DocumentConfig {
            font_ctx: Some(margin_ui::typefaces::fonts()),
            viewport: Some(Viewport { window_size: (1320, 860), ..Default::default() }),
            ..Default::default()
        });
        doc.initial_build();
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            let live = Live::new(Endpoints::new("", "https://example.ts.net", "")).unwrap();
            assert!(live.space.is_none());
            ui.live.set(Some(live));
            ui.ws.set(None);
            ui.sync.set(hub::Status {
                offline: Some(r#"HTTP 404: {"error":"no space 'personal'"}"#.into()),
                ..Default::default()
            });
            ui.spaces.set(vec![hub::SpaceInfo {
                id: "personal".into(),
                title: "Personal".into(),
                agent: "personal".into(),
                enabled: false,
                ..Default::default()
            }]);
        });
        render(&mut doc);

        let dom = doc.inner.borrow();
        let body_text = dom
            .query_selector("#osom-shell")
            .unwrap()
            .and_then(|id| dom.get_node(id))
            .map(|n| n.text_content())
            .unwrap_or_default();
        assert!(body_text.contains("No space"), "switcher should show 'No space': {body_text}");
        assert!(body_text.contains("No space configured yet."), "center should prompt to configure a space: {body_text}");
        assert!(!body_text.contains("no space 'personal'"), "must not show stale 404 sync warning: {body_text}");
    }

    /// Detach a test window from this machine's Osom setup, which `Shell`
    /// boots from: a load or sync of the real space would change the page
    /// under the test. The refresh drops a load already under way.
    fn offline(doc: &mut dioxus_native::DioxusDocument) {
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.live.set(None);
            ui.error.set(None);
            ui.refresh.call(());
        });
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
        offline(&mut doc);
        render(&mut doc);
        let width = |doc: &DioxusDocument, selector: &str| {
            let dom = doc.inner.borrow();
            let id = dom.query_selector(selector).unwrap().unwrap();
            dom.get_client_bounding_rect(id).map_or(0.0, |rect| rect.width)
        };
        assert_eq!(width(&doc, "#osom-panes > main"), 375.0, "Today fills the mini at launch");
        tap(&mut doc, "osom-show-chat");
        assert_eq!(width(&doc, "#osom-panes > section"), 375.0);
        tap(&mut doc, "osom-show-topics");
        assert_eq!(width(&doc, "aside"), 375.0);
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().go(Place::Today));
        render(&mut doc);
        assert_eq!(width(&doc, "#osom-panes > main"), 375.0, "reselecting Today opens the page");

        doc.inner.borrow_mut().set_viewport(viewport(1320));
        render(&mut doc);
        assert_eq!(width(&doc, "aside"), 220.0);
        assert_eq!(width(&doc, "#osom-panes > section"), 300.0);
        assert_eq!(width(&doc, "#osom-panes > main"), 800.0);
    }

    #[test]
    fn titlebar_toggles_and_resizing_adjust_left_and_chat_panes() {
        use blitz_traits::shell::Viewport;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use margin_editor::testing::{render, tap};

        let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) });
        let mut doc = DioxusDocument::new(dom, DocumentConfig {
            viewport: Some(viewport),
            ..Default::default()
        });
        doc.initial_build();
        offline(&mut doc);
        render(&mut doc);
        let width = |doc: &DioxusDocument, selector: &str| {
            let dom = doc.inner.borrow();
            let id = dom.query_selector(selector).unwrap().unwrap();
            dom.get_client_bounding_rect(id).map_or(0.0, |rect| rect.width)
        };

        // Default three-pane widths.
        assert_eq!(width(&doc, "#osom-sidebar"), 220.0);
        assert_eq!(width(&doc, "#osom-chat"), 300.0);
        assert_eq!(width(&doc, "#osom-panes > main"), 800.0);

        // Toggle left sidebar closed from the titlebar.
        tap(&mut doc, "osom-toggle-sidebar");
        assert_eq!(width(&doc, "#osom-sidebar"), 0.0);
        assert_eq!(width(&doc, "#osom-panes > main"), 1020.0);

        // Toggle chat panel closed from the titlebar.
        tap(&mut doc, "osom-toggle-chat");
        assert_eq!(width(&doc, "#osom-chat"), 0.0);
        assert_eq!(width(&doc, "#osom-panes > main"), 1320.0);

        // Reopen both and adjust their widths.
        tap(&mut doc, "osom-toggle-sidebar");
        tap(&mut doc, "osom-toggle-chat");
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.left_width.set(280.0);
            ui.chat_width.set(380.0);
        });
        render(&mut doc);
        assert_eq!(width(&doc, "#osom-sidebar"), 280.0);
        assert_eq!(width(&doc, "#osom-chat"), 380.0);
        assert_eq!(width(&doc, "#osom-panes > main"), 660.0);

        // Open the titlebar status & settings menu and open the Connection dialog.
        tap(&mut doc, "osom-status-trigger");
        assert!(doc.inner.borrow().query_selector("#osom-status-menu").unwrap().is_some());
        assert!(doc.inner.borrow().query_selector("#osom-menu-refresh").unwrap().is_some());
        tap(&mut doc, "osom-menu-settings");
        assert!(doc.inner.borrow().query_selector("#osom-status-menu").unwrap().is_none());
        assert!(doc.inner.borrow().query_selector("#osom-connection-dialog").unwrap().is_some());
        assert!(doc.inner.borrow().query_selector("#osom-settings-save").unwrap().is_some());
        {
            let dom = doc.inner.borrow();
            let inputs = dom.query_selector_all("#osom-connection-dialog input").unwrap();
            assert_eq!(inputs.len(), 1, "unconfigured connection settings only edit the gateway");
            assert!(dom.query_selector("#osom-gateway-url").unwrap().is_some());
            assert!(dom.query_selector("#osom-find-gateways").unwrap().is_some());
        }
        // Close button dismisses the connection dialog.
        tap(&mut doc, "osom-connection-close");
        assert!(doc.inner.borrow().query_selector("#osom-connection-dialog").unwrap().is_none());
    }

    #[cfg(all(debug_assertions, not(target_os = "ios")))]
    #[test]
    fn saving_a_gateway_loads_its_cached_spaces_and_shows_inline_pairing() {
        use margin_editor::testing::{commit_text, open, select, tap};
        use std::process::Command;

        // Isolate the device settings and pairing store from other tests and the user's profile.
        if std::env::var_os("OSOM_TEST_SETTINGS_SAVE").is_none() {
            let dir = tempfile::tempdir().unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::saving_a_gateway_loads_its_cached_spaces_and_shows_inline_pairing"])
                .env("OSOM_TEST_SETTINGS_SAVE", "1")
                .env("OSOM_CONFIG", dir.path().join("config.json"))
                .env("HOME", dir.path())
                .env_remove("ZEROCLAW_TOKEN")
                .env_remove("OSOM_ZEROCLAW_URL")
                .env_remove("MARGIN_ZEROCLAW_URL")
                .env_remove("OSOM_SPACE")
                .env_remove("MARGIN_SPACE")
                .output().unwrap();
            assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            return;
        }

        let previous = Endpoints::new("", "https://previous.invalid", "");
        let next = Endpoints::new("", "https://next.invalid", "");
        previous.save().unwrap();
        let cached = hub::SpaceInfo { id: "family".into(), enabled: true, ..Default::default() };
        hub::SpaceRegistry::for_endpoints(&next).unwrap().save_cache(std::slice::from_ref(&cached)).unwrap();

        let mut doc = open(VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) }));
        tap(&mut doc, "osom-status-trigger");
        tap(&mut doc, "osom-menu-settings");
        tap(&mut doc, "osom-gateway-url");
        select(&doc, "osom-gateway-url", [0, previous.zeroclaw.len()]);
        commit_text(&mut doc, &next.zeroclaw);
        tap(&mut doc, "osom-settings-save");

        assert!(doc.inner.borrow().query_selector("#osom-status-menu").unwrap().is_none());
        assert!(doc.inner.borrow().query_selector("#osom-connection-dialog").unwrap().is_some());
        assert!(doc.inner.borrow().query_selector("#osom-inline-pairing").unwrap().is_some());
        assert!(doc.inner.borrow().query_selector("#osom-pair-code").unwrap().is_some());
        doc.vdom.in_scope(ScopeId::APP, || {
            let ui = consume_context::<Ui>();
            assert_eq!(ui.live().unwrap().endpoints.zeroclaw, next.zeroclaw);
            assert_eq!(&*ui.spaces.read(), &[cached]);
        });

        // Pairing a gateway and then signing out clears the token and restores inline pairing.
        hub::token::store(&next.account().unwrap(), "test-token").unwrap();
        doc.vdom.in_scope(ScopeId::APP, || {
            let ui = consume_context::<Ui>();
            ui.apply_live(Live::new(next.clone()).unwrap(), false);
        });
        margin_editor::testing::render(&mut doc);
        assert!(doc.inner.borrow().query_selector("#osom-connection-signout").unwrap().is_some());
        assert!(doc.inner.borrow().query_selector("#osom-inline-pairing").unwrap().is_none());
        tap(&mut doc, "osom-connection-signout");
        assert!(Endpoints::has_token_for(&next.zeroclaw), "unpairing waits for its confirmation");
        tap(&mut doc, "osom-connection-signout-confirm");
        assert!(doc.inner.borrow().query_selector("#osom-inline-pairing").unwrap().is_some());
        assert!(!Endpoints::has_token_for(&next.zeroclaw));

        // From a paired gateway, a new one is paired before the switch: the
        // current one stays until then, and Cancel keeps it.
        hub::token::store(&previous.account().unwrap(), "previous-token").unwrap();
        doc.vdom.in_scope(ScopeId::APP, || {
            let ui = consume_context::<Ui>();
            ui.apply_live(Live::new(previous.clone()).unwrap(), false);
        });
        margin_editor::testing::render(&mut doc);
        tap(&mut doc, "osom-settings-save");
        assert!(doc.inner.borrow().query_selector("#osom-pair-cancel").unwrap().is_some());
        assert_eq!(margin_editor::testing::attribute(&doc, "osom-pair-submit", "aria-label").as_deref(), Some("Pair and switch"));
        doc.vdom.in_scope(ScopeId::APP, || {
            assert_eq!(consume_context::<Ui>().live().unwrap().endpoints.zeroclaw, previous.zeroclaw);
        });
        tap(&mut doc, "osom-pair-cancel");
        assert!(doc.inner.borrow().query_selector("#osom-inline-pairing").unwrap().is_none());
        doc.vdom.in_scope(ScopeId::APP, || {
            assert_eq!(consume_context::<Ui>().live().unwrap().endpoints.zeroclaw, previous.zeroclaw);
        });
    }

    #[test]
    fn a_link_switches_to_its_space_and_opens_its_page() {
        use margin_editor::testing::{open, render, settle};
        use std::process::Command;

        // Isolate the device settings and pairing store from other tests and the user's profile.
        if std::env::var_os("OSOM_TEST_LINK").is_none() {
            let dir = tempfile::tempdir().unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::a_link_switches_to_its_space_and_opens_its_page"])
                .env("OSOM_TEST_LINK", "1")
                .env("OSOM_CONFIG", dir.path().join("config.json"))
                .env("HOME", dir.path())
                .env_remove("ZEROCLAW_TOKEN")
                .env_remove("OSOM_ZEROCLAW_URL")
                .env_remove("MARGIN_ZEROCLAW_URL")
                .env_remove("OSOM_SPACE")
                .env_remove("MARGIN_SPACE")
                .output().unwrap();
            assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            return;
        }

        let endpoints = Endpoints::new("personal", "https://links.invalid", "");
        endpoints.save().unwrap();
        let space = |id: &str| hub::SpaceInfo { id: id.into(), enabled: true, ..Default::default() };
        hub::SpaceRegistry::for_endpoints(&endpoints).unwrap().save_cache(&[space("personal"), space("family")]).unwrap();

        let link = Link::parse("https://links.invalid/go/family/reminders.md#june");
        let start = Start::new(None, None, None).with_link(link);
        let mut doc = open(VirtualDom::new_with_props(Shell, ShellProps { start }));
        let space_of = |doc: &dioxus_native::DioxusDocument| {
            doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().live().map(|l| l.endpoints.space))
        };
        settle(&mut doc, Duration::from_secs(10), |doc| space_of(doc).as_deref() == Some("family"));

        // The page opens once the space is read.
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            if ui.ws.peek().is_none() {
                ui.ws.set(Some(Workspace::default()));
            }
        });
        render(&mut doc);
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            assert_eq!(*ui.link.peek(), None);
            assert_eq!(*ui.place.peek(), Place::Today);
            assert_eq!(*ui.pane.peek(), Pane::Doc("reminders.md#june".into()));
            // A link to the space shown opens at once, over any dialog.
            ui.connection_modal.set(true);
            ui.link.set(Link::parse("osom://go/family"));
        });
        render(&mut doc);
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            assert_eq!(*ui.pane.peek(), Pane::Tab, "back to Today");
            assert!(!*ui.connection_modal.peek(), "the page shows, not the Connection dialog");
            ui.link.set(Link::parse("osom://go/elsewhere/car"));
        });
        render(&mut doc);
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            assert_eq!(*ui.link.peek(), None);
            assert_eq!(ui.live().map(|l| l.endpoints.space).as_deref(), Some("family"));
            // The space's load finishing (as it may now) leaves the link's message.
            ui.error.set(None);
        });
        render(&mut doc);
        doc.vdom.in_scope(ScopeId::APP, || {
            let error = consume_context::<Ui>().link_error.peek().clone().unwrap_or_default();
            assert!(error.contains("“elsewhere”"), "{error}");
        });
    }

    #[test]
    fn a_space_switched_to_behind_the_spaces_dialog_opens_at_its_today() {
        use margin_editor::testing::{open, render};
        use std::process::Command;

        // Isolate the device settings from other tests and the user's profile.
        if std::env::var_os("OSOM_TEST_SWITCH").is_none() {
            let dir = tempfile::tempdir().unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::a_space_switched_to_behind_the_spaces_dialog_opens_at_its_today"])
                .env("OSOM_TEST_SWITCH", "1")
                .env("OSOM_CONFIG", dir.path().join("config.json"))
                .env("HOME", dir.path())
                .env_remove("ZEROCLAW_TOKEN")
                .env_remove("OSOM_ZEROCLAW_URL")
                .env_remove("MARGIN_ZEROCLAW_URL")
                .env_remove("OSOM_SPACE")
                .env_remove("MARGIN_SPACE")
                .output().unwrap();
            assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            return;
        }

        Endpoints::new("personal", "https://spaces.invalid", "").save().unwrap();
        let start = Start::new(None, None, None);
        let mut doc = open(VirtualDom::new_with_props(Shell, ShellProps { start }));
        // A topic of `personal` is open when the new-space wizard creates
        // `family`, which the window shows while the wizard goes on.
        doc.vdom.in_scope(ScopeId::APP, || {
            let ui = consume_context::<Ui>();
            ui.go(Place::Topic("car".into()));
            ui.open_spaces();
            ui.switch_space_inner(hub::SpaceInfo { id: "family".into(), enabled: true, ..Default::default() }, false);
        });
        render(&mut doc);
        doc.vdom.in_scope(ScopeId::APP, || {
            let ui = consume_context::<Ui>();
            assert_eq!(ui.live().map(|l| l.endpoints.space).as_deref(), Some("family"));
            assert_eq!(*ui.place.peek(), Place::Today, "`car` is a topic of the space before");
            assert!(*ui.spaces_modal.peek(), "the wizard stays open on its next step");
        });
    }

    #[test]
    fn a_browser_opened_by_a_link_offers_the_app_until_set_aside() {
        use margin_editor::testing::{has, open, render, tap, text};

        let mut doc = open(VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) }));
        assert!(!has(&doc, "osom-open-in-app"), "a window the system opened has no app to offer");
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.live.set(None);
            ui.error.set(None);
            ui.ws.set(Some(Workspace::default()));
            ui.app_link.set(Some("osom://go/personal/car".into()));
        });
        render(&mut doc);
        let bar = text(&doc, "osom-open-in-app");
        assert!(bar.contains("Open in Osom") && bar.contains("Always on this device"), "{bar}");
        tap(&mut doc, "osom-open-in-app-dismiss");
        assert!(!has(&doc, "osom-open-in-app"));
    }

    #[test]
    fn new_topic_dialog_names_the_folder_and_explains_the_telegram_group() {
        use blitz_traits::shell::Viewport;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use margin_editor::testing::{commit_text, has, press, render, tap, text};

        let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) });
        let mut doc = DioxusDocument::new(dom, DocumentConfig { viewport: Some(viewport), ..Default::default() });
        doc.initial_build();
        render(&mut doc);
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.live.set(None);
            ui.error.set(None);
            ui.ws.set(Some(Workspace {
                topics: vec![TopicView { id: "car".into(), title: "Car".into(), vault_path: "car/".into(), ..Default::default() }],
                telegram: Some(model::TelegramDm { channel: "telegram.home".into(), user: "1000000001".into() }),
                ..Default::default()
            }));
        });
        render(&mut doc);

        // The dialog takes the focus, so Escape closes it before any field is touched.
        tap(&mut doc, "new-topic");
        assert!(has(&doc, "new-topic-dialog"));
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(!has(&doc, "new-topic-dialog"));

        tap(&mut doc, "new-topic");
        let dialog = text(&doc, "new-topic-dialog");
        assert!(dialog.contains("Create a Telegram group for it"), "{dialog}");
        tap(&mut doc, "new-topic-title");
        commit_text(&mut doc, "Mariage à Lyon");
        assert!(text(&doc, "new-topic-dialog").contains("mariage-a-lyon/README.md"));

        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(!has(&doc, "new-topic-dialog"));
    }

    #[test]
    fn a_topic_lists_its_telegram_chats_and_links_a_group_the_bot_is_in() {
        use margin_editor::testing::{attribute, bounds, click_at, has, press, tap, text};

        let workspace = || Workspace {
            topics: vec![TopicView {
                id: "car".into(),
                title: "Car".into(),
                vault_path: "car/".into(),
                telegram: vec![
                    TelegramLink { chat_id: "-1009000000001".into(), label: "Telegram · Car".into() },
                    TelegramLink { chat_id: "-1001".into(), label: "Old car group".into() },
                ],
                ..Default::default()
            }],
            telegram_groups: vec![
                TelegramGroupRow { chat_id: "-1009000000001".into(), label: "Telegram · Car".into(), topics: vec!["car".into()], ..Default::default() },
                TelegramGroupRow { chat_id: "-1002".into(), label: "Telegram group".into(), snippet: "Tyres on Friday?".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let show = |width| test_support::window_showing(Start::new(Some("car"), None, None), (width, 860), workspace());
        let mut doc = show(1320);

        // The header has a button with the count, not a row of its own.
        let button = text(&doc, "topic-telegram");
        assert!(button.contains("Telegram") && button.contains('2'), "{button}");
        assert!(!has(&doc, "topic-telegram-menu"));
        let [_, header_y, _, _] = bounds(&doc, "topic-telegram");
        let [_, tabs_y, _, _] = bounds(&doc, "topic-tabs");
        assert!(header_y < tabs_y, "the button sits in the header, above the tabs");

        tap(&mut doc, "topic-telegram");
        let menu = text(&doc, "topic-telegram-menu");
        assert!(menu.contains("Telegram · Car") && menu.contains("-1009000000001") && menu.contains("Unlink"), "{menu}");
        assert_eq!(attribute(&doc, "topic-telegram-open--1009000000001", "title").as_deref(), Some("https://t.me/c/9000000001/1"), "at its General topic");
        assert!(!has(&doc, "topic-telegram-open--1001"), "a basic group has no link");
        assert!(menu.contains("basic group: no link to open"), "{menu}");

        // A test says why it couldn't go.
        tap(&mut doc, "topic-telegram-test--1009000000001");
        let tested = text(&doc, "topic-telegram-tested--1009000000001");
        assert!(tested.contains("Connect Osom to the gateway"), "{tested}");
        assert!(has(&doc, "topic-telegram-menu"), "the menu stays open for the answer");
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(!has(&doc, "topic-telegram-menu"), "Escape closes the menu");

        // Link Telegram… opens the dialog in place of the menu.
        tap(&mut doc, "topic-telegram");
        tap(&mut doc, "topic-telegram-link");
        assert!(!has(&doc, "topic-telegram-menu"));
        assert!(has(&doc, "link-telegram-dialog"));
        tap(&mut doc, "link-telegram-close");
        assert!(!has(&doc, "link-telegram-dialog"));

        // A press outside closes the menu, and so does its button.
        tap(&mut doc, "topic-telegram");
        assert!(has(&doc, "topic-telegram-menu"));
        // The tabs' start: the menu hangs over their middle.
        click_at(&mut doc, "topic-tabs", Some((20.0, 17.0)));
        assert!(!has(&doc, "topic-telegram-menu"));
        tap(&mut doc, "topic-telegram");
        tap(&mut doc, "topic-telegram");
        assert!(!has(&doc, "topic-telegram-menu"));

        // On a phone, the menu fits the screen and takes taps.
        let mut doc = show(390);
        tap(&mut doc, "topic-telegram");
        let [x, _, w, _] = bounds(&doc, "topic-telegram-menu");
        assert!(x >= 0.0 && x + w <= 390.0, "menu at {x} wide {w}");
        tap(&mut doc, "topic-telegram-test--1009000000001");
        assert!(has(&doc, "topic-telegram-tested--1009000000001"), "a tap reaches the menu's buttons");
    }

    #[test]
    fn the_status_menu_hangs_on_screen_and_closes_itself() {
        use blitz_traits::shell::Viewport;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use margin_editor::testing::{bounds, has, press, render, tap};

        let viewport = Viewport { window_size: (390, 844), ..Default::default() };
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) });
        let mut doc = DioxusDocument::new(dom, DocumentConfig { viewport: Some(viewport), ..Default::default() });
        doc.initial_build();
        offline(&mut doc);
        render(&mut doc);

        tap(&mut doc, "osom-status-trigger");
        let [x, y, w, _] = bounds(&doc, "osom-status-menu");
        let [_, trigger_y, _, trigger_h] = bounds(&doc, "osom-status-trigger");
        assert!(x >= 0.0 && x + w <= 390.0 && y >= trigger_y + trigger_h, "menu at {x},{y} wide {w}");
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(!has(&doc, "osom-status-menu"), "Escape closes it");

        tap(&mut doc, "osom-status-trigger");
        tap(&mut doc, "osom-show-chat");
        assert!(!has(&doc, "osom-status-menu"), "a press outside closes it");
        tap(&mut doc, "osom-status-trigger");
        tap(&mut doc, "osom-status-trigger");
        assert!(!has(&doc, "osom-status-menu"), "and so does its button");
    }

    #[test]
    fn a_telegram_transcript_offers_to_open_it_in_telegram() {
        use blitz_traits::shell::Viewport;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use margin_editor::testing::{attribute, has, render, text};

        let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) });
        let mut doc = DioxusDocument::new(dom, DocumentConfig { viewport: Some(viewport), ..Default::default() });
        doc.initial_build();
        let show = |doc: &mut DioxusDocument, key: &str, ws: Workspace| {
            doc.vdom.in_scope(ScopeId::APP, || {
                let mut ui = consume_context::<Ui>();
                ui.live.set(None);
                ui.error.set(None);
                ui.ws.set(Some(ws));
                ui.turns.write().insert(key.into(), vec![ChatLine { from_user: true, text: "Tyres on Friday?".into(), ..Default::default() }]);
                ui.open(Pane::Thread(key.into(), "Telegram · Car".into()));
            });
            render(doc);
        };

        show(&mut doc, "telegram_osom_bot_8123456789_-1009000000001_14_14_cgestes", Workspace::default());
        assert!(text(&doc, "transcript-open-telegram").contains("Open in Telegram"));
        assert_eq!(attribute(&doc, "transcript-open-telegram", "title").as_deref(), Some("https://t.me/c/9000000001/14"), "at its forum topic");
        show(&mut doc, "gw_topic-car", Workspace::default());
        assert!(!has(&doc, "transcript-open-telegram"), "a Margin chat is not in Telegram");

        // A bot whose alias has a number in it: the chat comes after the
        // alias of the channel ZeroClaw names.
        let key = "telegram_team_2_-1009000000001_14_14_cgestes";
        let item = InboxItem {
            key: key.into(),
            source: Source::Telegram,
            place: "Team".into(),
            text: String::new(),
            when: String::new(),
            suggestions: Vec::new(),
            channel: Some("telegram.team_2".into()),
        };
        show(&mut doc, key, Workspace { inbox: vec![item], ..Default::default() });
        assert_eq!(attribute(&doc, "transcript-open-telegram", "title").as_deref(), Some("https://t.me/c/9000000001/14"));
    }

    #[test]
    fn spaces_dialog_closes_on_escape_and_a_new_topic_shows_before_the_reload() {
        use dioxus_native::DioxusDocument;
        use margin_editor::testing::{has, press, render};

        let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(Some("spaces"), None, None) });
        let mut doc = DioxusDocument::new(dom, Default::default());
        doc.initial_build();
        offline(&mut doc);
        render(&mut doc);
        assert!(has(&doc, "spaces-dialog"));
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(!has(&doc, "spaces-dialog"), "the dialog took the focus when it opened");

        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.ws.set(Some(Workspace {
                topics: vec![TopicView { id: "boat".into(), title: "Boat".into(), ..Default::default() }],
                ..Default::default()
            }));
            ui.show_topic(new_topic_view("boat/crew", "Crew"));
            ui.show_topic(new_topic_view("ant", "Ant"));
            ui.show_topic(new_topic_view("ant", "Ant"));
            let ws = ui.ws.peek();
            let w = ws.as_ref().unwrap();
            let ids: Vec<&str> = w.topics.iter().map(|t| t.id.as_str()).collect();
            assert_eq!(ids, ["ant", "boat"]);
            assert_eq!(w.find("boat/crew").map(|t| t.chat_context.as_str()), Some("Crew · space path boat/crew/ · 0 reminders · 0 open questions"));
        });
    }

    #[test]
    fn chat_scope_switcher_tool_pills_and_copy_work_on_topics() {
        use blitz_traits::shell::{ClipboardError, ShellProvider, Viewport};
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use margin_editor::testing::{render, tap};
        use std::sync::Mutex;

        #[derive(Default)]
        struct TestClipboard(Mutex<String>);
        impl ShellProvider for TestClipboard {
            fn set_clipboard_text(&self, text: String) -> Result<(), ClipboardError> {
                *self.0.lock().unwrap() = text;
                Ok(())
            }
        }

        let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(Some("car"), None, None) });
        let mut doc = DioxusDocument::new(dom, DocumentConfig {
            viewport: Some(viewport),
            ..Default::default()
        });
        let clipboard = Arc::new(TestClipboard::default());
        doc.inner.borrow_mut().shell_provider = clipboard.clone();
        doc.initial_build();
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.live.set(None);
            ui.error.set(None);
            ui.ws.set(Some(Workspace {
                today: "2026-11-29".into(),
                agent: "luc".into(),
                topics: vec![TopicView {
                    id: "car".into(),
                    title: "Mazda".into(),
                    chat_context: "Mazda · space path car/".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }));
            ui.chat.set(ChatState {
                session: model::chat_session("car"),
                lines: vec![ChatLine {
                    from_user: false,
                    text: "Updated the maintenance log.".into(),
                    at: "2026-11-29 03:11".into(),
                    tools: vec!["file_edit".into()],
                    tool_calls: vec![model::ToolUse {
                        name: "file_edit".into(),
                        path: Some("car/maintenance.md".into()),
                        summary: Some("car/maintenance.md".into()),
                    }],
                    ..Default::default()
                }],
                error: Some("The agent closed the connection".into()),
                failed_prompt: Some("Check WOF date".into()),
                ..Default::default()
            });
        });
        render(&mut doc);
        // As if ZeroClaw answered `GET /api/status?agent=luc`.
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().agent_model.set(Some(("luc".into(), "claude-opus-5-5".into()))));
        render(&mut doc);

        // The header names the model the agent answers with, not its provider.
        let chat_text = {
            let dom = doc.inner.borrow();
            dom.query_selector("#osom-chat").unwrap().and_then(|id| dom.get_node(id)).map(|n| n.text_content()).unwrap_or_default()
        };
        assert!(chat_text.contains("@luc · claude-opus-5-5 · "), "{chat_text}");

        // Retry button is present on a failed turn.
        assert!(doc.inner.borrow().query_selector("#osom-chat-retry").unwrap().is_some());

        // Tool strip toggles open and reveals the detailed call list.
        assert!(doc.inner.borrow().query_selector("#osom-chat-tools-detail-0").unwrap().is_none());
        tap(&mut doc, "osom-chat-tools-0");
        assert!(doc.inner.borrow().query_selector("#osom-chat-tools-detail-0").unwrap().is_some());

        // Copy button writes the reply text to the native clipboard.
        tap(&mut doc, "osom-chat-copy-0");
        assert_eq!(clipboard.0.lock().unwrap().as_str(), "Updated the maintenance log.");

        // Scope switcher flips between Topic and General without leaving `Place::Topic("car")`,
        // and cancels any in-flight stream from the previous session.
        let (cancel_tx, cancel_rx) = watch::channel(false);
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.chat.write().cancel = Some(cancel_tx);
            ui.pending.set(Some(ChatLine { text: "partial".into(), ..Default::default() }));
        });
        render(&mut doc);
        tap(&mut doc, "osom-chat-scope-general");
        assert!(*cancel_rx.borrow(), "switching sessions cancels the active stream");
        doc.vdom.in_scope(ScopeId::APP, || {
            let ui = consume_context::<Ui>();
            assert_eq!((ui.place)(), Place::Topic("car".into()));
            assert_eq!(ui.session(), model::GENERAL_CHAT);
            assert!(ui.pending.read().is_none(), "pending reply from previous session is cleared");
        });
        tap(&mut doc, "osom-chat-scope-topic");
        doc.vdom.in_scope(ScopeId::APP, || {
            let ui = consume_context::<Ui>();
            assert_eq!(ui.session(), model::chat_session("car"));
        });
    }

    /// Render deterministic fixture screenshots of the reworked shell & status menu into `target/ux-preview/`.
    /// `cargo test -p osom ux_rework_preview_shots -- --ignored --nocapture`
    #[test]
    #[ignore = "writes screenshots"]
    fn ux_rework_preview_shots() {
        use dioxus_native::DioxusDocument;
        use margin_editor::testing::{render, tap};

        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .expect("workspace root")
            .join("target/ux-preview");

        let mut doc = test_support::window(Start::new(Some("today"), None, None), (1320, 860));
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.live.set(None);
            ui.error.set(None);
            ui.spaces.set(vec![
                hub::SpaceInfo { id: "personal".into(), title: "Personal".into(), agent: "personal".into(), enabled: true, ..Default::default() },
                hub::SpaceInfo { id: "family".into(), title: "Family".into(), agent: "family".into(), enabled: true, ..Default::default() },
            ]);
            ui.ws.set(Some(Workspace {
                today: "2026-11-29".into(),
                agent: "personal".into(),
                inbox_title: "Inbox".into(),
                inbox_note: "Unfiled conversations".into(),
                topics: vec![
                    TopicView {
                        id: "car".into(),
                        title: "Mazda".into(),
                        icon: Icon::Car,
                        hue: Hue::Slate,
                        next: "WOF · 14 Dec".into(),
                        unread: true,
                        agenda: vec![Agenda { title: "Book contrôle technique".into(), sort: "2026-12-03".into(), primary: true, deliver_to: "Telegram · Car".into(), ..Default::default() }],
                        ..Default::default()
                    },
                    TopicView {
                        id: "house".into(),
                        title: "House".into(),
                        icon: Icon::Home,
                        hue: Hue::Clay,
                        next: "Plumber · Thu".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }));
            let transcript = model::transcript(&[
                model::Message {
                    role: "user".into(),
                    content: "[2026-11-28 19:40:10 +01:00] Remind me about the WOF next week".into(),
                    created_at: None,
                },
                model::Message {
                    role: "assistant".into(),
                    content: r#"{"content":null,"tool_calls":[{"id":"1","name":"file_edit","arguments":"{\"path\":\"car/maintenance.md\"}"},{"id":"2","name":"memory_recall","arguments":"{\"query\":\"wof schedule\"}"}]}"#.into(),
                    created_at: None,
                },
                model::Message {
                    role: "assistant".into(),
                    content: "Added a reminder for **14 Dec** under `car/maintenance.md`.".into(),
                    created_at: Some("2026-11-28T18:40:25+00:00".into()),
                },
                model::Message {
                    role: "user".into(),
                    content: "[CURRENT DATE & TIME: 2026-11-29 03:11:14 +01:00] what spaces and topics do we have?".into(),
                    created_at: None,
                },
                model::Message {
                    role: "assistant".into(),
                    content: "You have **2 spaces** (`Personal`, `Family`) and **2 active topics** here: **Mazda** and **House**.".into(),
                    created_at: Some("2026-11-29T02:11:22+00:00".into()),
                },
            ]);
            ui.place.set(Place::Topic("car".into()));
            ui.chat.set(ChatState {
                session: model::chat_session("car"),
                lines: transcript,
                ..Default::default()
            });
        });

        let snap = |doc: &mut DioxusDocument, name: &str| {
            render(doc);
            margin_ui::testing::write_png(doc, dir.join(format!("{name}.png")));
        };

        snap(&mut doc, "01-default-shell");
        tap(&mut doc, "osom-chat-tools-1");
        snap(&mut doc, "04-topic-chat-tools");
        tap(&mut doc, "osom-status-trigger");
        snap(&mut doc, "02-status-menu");
        tap(&mut doc, "osom-menu-settings");
        snap(&mut doc, "03-settings-menu");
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
