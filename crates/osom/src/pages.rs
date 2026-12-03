//! A document or a stored conversation, opened in its own pane.
use super::*;
use margin_editor::{Note, NoteStore, PageFiles, PageSource, Store};

/// Where a pane's back button returns to.
pub(super) fn back_label(ui: &Ui) -> &'static str {
    match ((ui.place)(), (ui.tab)()) {
        (Place::Today, _) => "Today",
        (Place::Inbox, _) => "Inbox",
        (Place::Topics, _) => "Topics",
        (Place::Chats, _) => "Chats",
        (Place::Dashboard, _) => "Dashboard",
        (Place::Topic(_), Tab::Overview) => "Overview",
        (Place::Topic(_), Tab::Discussions) => "Discussions",
        (Place::Topic(_), Tab::Lists) => "Lists",
        (Place::Topic(_), Tab::Notes) => "Notes",
        (Place::Topic(_), Tab::Procedures) => "Procedures",
        (Place::Topic(_), _) => "Docs",
    }
}

/// A page of the space, as the editor's store: it saves when asked (the
/// editor's Save bar), through the space.
struct SpacePage(PageSource);

impl NoteStore for SpacePage {
    /// The Save bar says where the page stands; the status bar says nothing.
    fn use_persistence(&self, _note: Signal<Note>) -> Signal<String> {
        use_signal(String::new)
    }

    fn page(&self) -> Option<PageSource> {
        Some(self.0.clone())
    }
}

/// The notebook on a page of the space. A component, so it keeps its state
/// while the pane around it re-renders; the pane gives it a new key for each
/// version of the page.
#[component]
pub(super) fn PageEditor(text: String, source: Option<PageSource>, options: NotebookOptions) -> Element {
    let store = use_hook(move || source.map(|page| Store::new(SpacePage(page))));
    margin_editor::notebook_view(&text, NotebookOptions { store, ..options })
}

/// A page of the space as the pane opens: read from this Mac's copy (in a
/// browser, from the server). `None` until it has been read.
fn use_page(path: String) -> Signal<Option<Result<Page, String>>> {
    let ui = use_context::<Ui>();
    let mut opened = use_signal(|| None);
    use_hook(move || {
        let Some(space) = ui.live().and_then(|l| l.space) else { return };
        spawn(async move {
            // After any save of it on its way, as when the window just
            // changed layout and the page's editor before saved as it closed.
            margin_editor::page_settled(&path).await;
            opened.set(Some(space.read(&path).await));
        });
    });
    opened
}

/// Opens a linked page in a pane of its own.
pub(super) fn use_open_page(ui: Ui) -> Callback<String> {
    use_callback(move |path: String| ui.open(Pane::Doc(path)))
}

/// The editor on an opened page (`source_editor`), in Rich view: it saves
/// through `files` (the space when `None`) unless `options` make it
/// read-only, the comment agent answers its comments, and its links open
/// pages in the app. The space tells the window of each save
/// (`hub::Changed::Saved`), and the window reads the saved page again, so
/// the topic around the pane shows it: a note's title in the Notes list, a
/// list's ticked items.
pub(super) fn page_editor(ui: &Ui, page: Page, files: Option<Arc<dyn PageFiles>>, bar: HostBar, open_page: Callback<String>, options: NotebookOptions) -> Element {
    let files = files.or_else(|| ui.live().and_then(|live| live.space).map(|space| Arc::new(space) as Arc<dyn PageFiles>));
    let source = files.map(|files| PageSource { path: page.path.clone(), files, etag: page.etag.clone(), naming: None, named: None });
    let key = format!("{}@{}", page.path, page.etag.unwrap_or_default());
    source_editor(ui, &key, page.text, source, bar, open_page, options)
}

/// The editor on `source`, a page of the space or a new one (`NewNotePane`),
/// keyed by `key`: in Rich view, the comment agent answers its comments, and
/// its links open pages in the app.
pub(super) fn source_editor(ui: &Ui, key: &str, text: String, source: Option<PageSource>, bar: HostBar, open_page: Callback<String>, options: NotebookOptions) -> Element {
    let pair_hint = if cfg!(target_arch = "wasm32") {
        "Osom is not paired with ZeroClaw: enter a pairing code in the chat panel."
    } else {
        "Osom is not paired with ZeroClaw: run `osom pair <code>`."
    };
    let comments = match ui.live() {
        Some(live) if live.zc.paired() => Comments::Agent(CommentAgent { alias: live.endpoints.comment_agent.clone(), chat: live.agent() }),
        Some(live) => Comments::Agent(CommentAgent::unavailable(&live.endpoints.comment_agent, pair_hint)),
        None => Comments::Empty,
    };
    let host = Host { bar: Some(bar), open_page: Some(open_page), phone: (ui.phone)(), ..Default::default() };
    let options = NotebookOptions { view: View::Rich, comments, host, ..options };
    rsx! { PageEditor { key: "{key}", text, source, options } }
}

/// The way back from a page's pane: on a phone, to the step before
/// (`phone::leave_page`); on a Mac, closing the pane.
pub(super) fn use_leave_pane(ui: Ui) -> Callback<()> {
    use_callback(move |_| if (ui.phone)() { phone::leave_page(ui) } else { ui.close_pane() })
}

/// The app's part of a page's bar. On a phone, the editor draws a phone's
/// bar: the way back named after the step before, and `title` (read only
/// there). On a Mac: back to the place the pane is over, then `crumb`.
pub(super) fn page_host(ui: &Ui, onback: Callback<()>, title: impl FnOnce() -> String, crumb: String) -> HostBar {
    if (ui.phone)() {
        phone::page_bar(*ui, title(), onback)
    } else {
        HostBar { back: Some(HostAction { label: back_label(ui).into(), icon: Icon::Back, onclick: onback }), crumb, actions: Vec::new() }
    }
}

/// Where a page's editor fills a phone's screen, between its bars.
pub(super) const PHONE_DOC: &str = "flex flex-col flex-auto min-h-0 [&_.notebook]:flex-auto";

/// Where a page's editor sits below the topic's header.
pub(super) const DOC_PANE: &str = "min-h-[400px] bg-page [&_.notebook]:min-h-0 [&_#comments-pane]:top-0 [&_#comments-pane]:max-h-[calc(100vh-120px)]";

/// A page in the editor, below the topic's header. It saves to the space.
#[component]
pub(super) fn DocPane(path: String) -> Element {
    let ui = use_context::<Ui>();
    // A link may name a heading: `car/maintenance.md#schedule`.
    let (path, anchor) = match path.split_once('#') {
        Some((page, heading)) => (page.to_string(), Some(heading.to_string())),
        None => (path, None),
    };
    let opened = use_page(path.clone());
    let open_page = use_open_page(ui);
    let back_to = back_label(&ui);
    let phone = (ui.phone)();
    let onback = use_leave_pane(ui);
    // The bar reads the space and the steps for its names; the pane follows
    // the bar, not each reload of the space.
    let host = use_memo({
        let path = path.clone();
        move || page_host(&ui, onback, || phone::page_title(&ui, &path), model::basename(&path).into())
    })();
    match opened() {
        None if phone => rsx! { phone::PaneBar { title: host.crumb } div { class: "py-6 text-center text-faint text-heading", "Opening the page…" } },
        Some(Err(e)) if phone => rsx! { phone::PaneBar { title: host.crumb } div { class: "m-4", Banner { text: e, tone: Tone::Alert } } },
        None => rsx! { PaneBar { back: back_to, onback: move |_| ui.close_pane(), title: host.crumb } },
        Some(Err(e)) => rsx! { Banner { text: e, tone: Tone::Alert } },
        Some(Ok(page)) => rsx! {
            div { class: if phone { PHONE_DOC } else { DOC_PANE }, onkeydown: router::keep_history_keys,
                {page_editor(&ui, page, None, host, open_page, NotebookOptions { anchor: anchor.clone(), ..Default::default() })}
            }
        },
    }
}

/// The topic's own page on its Overview: read-only, but you can select a
/// passage and comment on it there; Edit opens it in the editor. Its bar is
/// the card's header. The card is too narrow to hold the comments beside
/// the page, so they open over the window's right side.
#[component]
pub(super) fn OverviewPage(path: String) -> Element {
    let ui = use_context::<Ui>();
    let opened = use_page(path.clone());
    let open_page = use_open_page(ui);
    let edit = use_callback({
        let path = path.clone();
        move |_| ui.open(Pane::Doc(path.clone()))
    });
    let bar = HostBar { back: None, crumb: path, actions: vec![HostAction { label: "Edit".into(), icon: Icon::Pencil, onclick: edit }] };
    match opened() {
        None => rsx! { div { class: "py-6 text-faint", "Opening the page…" } },
        Some(Err(e)) => rsx! { Banner { text: e, tone: Tone::Alert } },
        Some(Ok(page)) => rsx! {
            div { class: "[&_.notebook]:min-h-0 [&_#mode-bar]:bg-surface [&_#mode-bar]:-mt-1 [&_.paper]:mt-3 [&_.paper]:pb-2 [&_footer]:hidden [&_#comments-pane]:fixed [&_#comments-pane]:top-0 [&_#comments-pane]:right-0 [&_#comments-pane]:h-screen [&_#comments-pane]:z-[16] [&_#comments-pane]:max-h-none [&_#comments-pane]:shadow-side",
                {page_editor(&ui, page, None, bar, open_page, NotebookOptions { read_only: true, ..Default::default() })}
            }
        },
    }
}

/// The @username of each space's bots, by channel (`None` for a bot the
/// space's connections don't name), kept for the window so that a private
/// chat's transcript asks for them only when they are missing or old.
static BOT_USERNAMES: GlobalSignal<crate::remembered::Remembered<Option<String>>> =
    Signal::global(Default::default);

/// Where Telegram opens the conversation of session `key`, if it is one of
/// Telegram's, read past the alias of the channel ZeroClaw names. A group's
/// link is in the key; a private chat's needs its bot's username, which the
/// space's connections give (`BOT_USERNAMES`).
fn use_telegram_link(ui: Ui, key: &str) -> Option<String> {
    let channel = ui.ws.read().as_ref().and_then(|ws| ws.session_channel(key)).map(str::to_owned);
    let session = model::Session { session_key: key.into(), channel_id: channel, ..Default::default() };
    let open = model::telegram_open(&session);
    let bot = match &open {
        Some(model::TelegramOpen::Bot(channel)) => Some(channel.clone()),
        _ => None,
    };
    use_resource(move || {
        let (live, bot) = (ui.live(), bot.clone());
        async move {
            let (live, bot) = (live?, bot?);
            let space = crate::remembered::space_key(Some(&live));
            if BOT_USERNAMES.peek().stale(&space, [bot.clone()], dates::now_ms()).is_empty() {
                return Some(());
            }
            let connections = live.zc.space_connections(&live.endpoints.space).await.ok()?;
            let now = dates::now_ms();
            let mut usernames = BOT_USERNAMES.write();
            usernames.keep(&space, bot, None, now);
            for t in connections.telegram {
                usernames.keep(&space, t.channel.into(), t.username, now);
            }
            Some(())
        }
    });
    let space = crate::remembered::space_key(ui.live().as_ref());
    match open? {
        model::TelegramOpen::Group(url) => Some(url),
        model::TelegramOpen::Bot(bot) => BOT_USERNAMES.read().get(&space, &bot).cloned().flatten().map(|u| model::bot_link(&u)),
    }
}

/// The bar above a pane: back to where it was opened from, what it shows,
/// its id at the end, then its actions (`children`).
#[component]
pub(super) fn PaneBar(back: String, onback: EventHandler<()>, title: String, #[props(default)] detail: String, #[props(default)] children: Element) -> Element {
    rsx! {
        div { class: PANEBAR,
            Button { id: "pane-back", label: back.clone(), icon: Icon::Back, text: back, variant: Variant::Ghost, onclick: move |_| onback.call(()) }
            span { class: PANEBAR_CRUMB, "{title}" }
            span { class: "flex-auto" }
            span { class: "min-w-0 overflow-hidden text-faint type-mono-ui whitespace-nowrap text-ellipsis", "{detail}" }
            {children}
        }
    }
}

/// One saved message of a conversation on its card, the `index`-th, with
/// `under` below its text.
pub(super) fn transcript_message(index: usize, t: &ChatLine, under: Option<Element>) -> Element {
    let at = display_at(t);
    rsx! {
        Message { key: "{index}", author: if t.from_user { "you" } else { "agent" }, body: t.text.clone(), ai: !t.from_user,
            tools: t.tools.clone(), at: (!at.is_empty()).then_some(at), style: MessageStyle::Card,
            rich: rsx! { MarkdownView { text: t.text.clone() } },
            {under}
        }
    }
}

/// A stored conversation: the transcript read with the workspace, or read
/// now when it was not. Keyed by session. A Telegram one opens in Telegram.
/// With `steps` (on the Dashboard), each answer shows the steps that wrote it
/// (`ConversationSteps`).
#[component]
pub(super) fn TranscriptPane(session_key: String, title: String, #[props(default)] steps: bool) -> Element {
    let ui = use_context::<Ui>();
    let telegram = use_telegram_link(ui, &session_key);
    let known = ui.turns.read().get(&session_key).cloned();
    let mut fetched = use_signal(|| None::<Result<Vec<ChatLine>, String>>);
    // Read when it opens; while the agent can't be reached it waits, and is
    // read once it answers. A read that fails has the window find out why.
    let down = use_memo(move || ui.agent_down());
    {
        let key = session_key.clone();
        let missing = known.is_none() && !steps;
        use_effect(move || {
            if down() || !missing || fetched.peek().as_ref().is_some_and(Result::is_ok) {
                return;
            }
            let Some(live) = ui.live.peek().clone().filter(|l| l.zc.paired()) else {
                return;
            };
            let key = key.clone();
            spawn(async move {
                let result = live.zc.messages(&key).await.map(|m| model::transcript(&m));
                if result.is_err() {
                    ui.suspect();
                }
                fetched.set(Some(result));
            });
        });
    }
    let turns = match known {
        Some(t) => Some(Ok(t)),
        None if ui.live().is_none() => Some(Ok(Vec::new())),
        None => fetched(),
    };
    let checking = *ui.reach.read() == Reach::Checking;
    // The conversation, a phone's or a Mac's: the same states, in each's look.
    let phone = (ui.phone)();
    let (list, quiet) = if phone {
        ("flex flex-col gap-4", "py-6 text-heading text-faint")
    } else {
        ("flex flex-col gap-3.5 max-w-[760px] pt-3.5", "py-6 text-faint")
    };
    let body = match turns {
        None | Some(Err(_)) if down() => rsx! { NeedsGateway { id: "transcript-needs-gateway", what: "This conversation shows", agent: true } },
        None => rsx! { div { class: quiet, "Loading the conversation…" } },
        Some(Err(_)) if checking => rsx! { div { class: quiet, "Loading the conversation…" } },
        Some(Err(e)) => rsx! { Banner { text: e, tone: Tone::Alert } },
        Some(Ok(turns)) => rsx! {
            div { class: list,
                if turns.is_empty() { div { class: if phone { quiet } else { EMPTY }, "No messages." } }
                for (i, t) in turns.iter().enumerate() {
                    if phone {
                        Message { key: "{i}", author: if t.from_user { "you" } else { "agent" }, body: t.text.clone(), ai: !t.from_user,
                            tools: t.tools.clone(), at: clock_of(&display_at(t)), style: MessageStyle::Phone,
                            rich: rsx! { MarkdownView { text: t.text.clone() } } }
                    } else {
                        {transcript_message(i, t, None)}
                    }
                }
            }
        },
    };
    if phone {
        let open = telegram.map(|url| rsx! {
            margin_ui::BarButton { id: "transcript-open-telegram", label: "Open in Telegram", icon: Icon::Open, onclick: move |_| margin_runtime::open_url(&url) }
        });
        // Room at the bottom for the tab bar floating over it.
        return rsx! {
            crate::phone::PaneBar { title, actions: open }
            div { id: "phone-transcript", class: "flex-auto min-h-0 overflow-y-auto px-4 pt-3 pb-28 border-0 border-t border-solid border-line", {body} }
        };
    }
    rsx! {
        PaneBar { back: back_label(&ui), onback: move |_| ui.close_pane(), title, detail: session_key.clone(),
            if let Some(url) = telegram {
                Button { id: "transcript-open-telegram", label: "Open in Telegram", text: "Open in Telegram", icon: Icon::Open,
                    variant: Variant::Ghost, tip: url.clone(), onclick: move |_| margin_runtime::open_url(&url) }
            }
        }
        if steps {
            ConversationSteps { session_key }
        } else {
            {body}
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use margin_core::comments as file;
    use margin_core::files::{Versioned, WriteError};
    use margin_editor::testing::{comment_on, settle};
    use margin_editor::{CommentAgent, PageFiles};
    use osom_hub::{Endpoints, Space};
    use std::sync::Mutex;

    /// The space, keeping what the notebook reads and writes through it: the
    /// app's view of the notebook.
    #[derive(Clone)]
    struct Watched {
        space: Space,
        /// Each comment file read (`Ok` when it worked) and written, in order.
        reads: Arc<Mutex<Vec<Result<(), String>>>>,
        writes: Arc<Mutex<Vec<String>>>,
    }

    impl PageFiles for Watched {
        fn read(&self, path: String) -> margin_core::files::FileFuture<Result<Option<Versioned>, String>> {
            let space = self.space.clone();
            let reads = self.reads.clone();
            Box::pin(async move {
                let read = PageFiles::read(&space, path.clone()).await;
                if path.ends_with(".json") {
                    reads.lock().unwrap().push(read.as_ref().map(|_| ()).map_err(Clone::clone));
                }
                read
            })
        }

        fn write(&self, path: String, text: String, etag: Option<String>) -> margin_core::files::FileFuture<Result<Option<String>, WriteError>> {
            let space = self.space.clone();
            let writes = self.writes.clone();
            Box::pin(async move {
                let written = PageFiles::write(&space, path.clone(), text.clone(), etag).await;
                if written.is_ok() && path.ends_with(".json") {
                    writes.lock().unwrap().push(text);
                }
                written
            })
        }
    }

    impl Watched {
        /// The last comment file written.
        fn saved(&self) -> Option<file::Sidecar> {
            self.writes.lock().unwrap().last().and_then(|text| file::Sidecar::parse(text).ok())
        }
    }

    /// The notebook asks the real comment agent on a real page of the space,
    /// streams the reply into the thread and saves the comment file next to
    /// the page; both are removed afterwards. It drives the page as a reader
    /// does, and watches only what the app sees: the files written. The test
    /// binary is not the app the Keychain trusts, so pass the token to avoid
    /// a Keychain prompt:
    /// `ZEROCLAW_TOKEN=… cargo test -p osom live_comment -- --ignored --nocapture`
    #[test]
    #[ignore = "talks to the live space and agent over the tailnet"]
    fn live_comment_streams_a_reply_and_saves_the_thread() {
        use dioxus_native::DioxusDocument;
        let e = Endpoints::load().unwrap();
        let page = "car/maintenance.md";
        let space = Space::open(&e).unwrap();
        hub::block_on(space.sync()).unwrap();
        let read = hub::block_on(space.read(page)).unwrap();
        let watched = Watched { space: space.clone(), reads: Default::default(), writes: Default::default() };
        let source = PageSource { path: page.into(), files: Arc::new(watched.clone()), etag: read.etag, naming: None, named: None };
        let options = NotebookOptions {
            comments: Comments::Agent(CommentAgent { alias: e.comment_agent.clone(), chat: Arc::new(e.zeroclaw()) }),
            ..Default::default()
        };
        let mut doc = DioxusDocument::new(
            VirtualDom::new_with_props(PageEditor, PageEditorProps { text: read.text, source: Some(source), options }),
            dioxus_native::DocumentConfig { font_ctx: Some(margin_ui::typefaces::fonts()), ..Default::default() },
        );
        doc.initial_build();
        // The page has no comment file yet: loading finds it absent.
        settle(&mut doc, Duration::from_secs(20), |_| !watched.reads.lock().unwrap().is_empty());
        assert_eq!(watched.reads.lock().unwrap().first(), Some(&Ok(())), "the comment file was read");
        let quote = "Front-left proximity sensor failing";
        comment_on(&mut doc, quote, "Shorten this to a few words.");
        let answered = |s: &file::Sidecar| s.threads.first().is_some_and(|t| t.messages.len() == 2);
        settle(&mut doc, Duration::from_secs(240), |_| watched.saved().is_some_and(|s| answered(&s)));
        let saved = watched.saved().expect("comment file written");
        let on_server = hub::block_on(space.read(&file::sidecar_path(page)));
        // Clean up before asserting.
        let _ = hub::block_on(space.delete(&file::sidecar_path(page)));
        if let Some(thread) = saved.threads.first() {
            let _ = hub::block_on(e.zeroclaw().delete_session(&file::request::session_id(&thread.id)));
        }
        assert_eq!(saved.threads.len(), 1);
        assert_eq!(saved.threads[0].anchor.exact, quote);
        let reply = saved.threads[0].messages.last().unwrap();
        println!("reply: {}\nproposal: {:?}", reply.body, reply.proposal.as_ref().map(|p| &p.new));
        assert!(reply.ai && !reply.body.is_empty(), "the agent answered: {}", reply.body);
        assert!(!reply.body.contains(file::request::FENCE), "the edit block never shows");
        let on_server = file::Sidecar::parse(&on_server.expect("comment file on the server").text).unwrap();
        assert_eq!(on_server.threads[0].messages.len(), 2, "your comment and the answer");
    }

    /// A page saved in its pane shows in the topic's Docs and Lists: the
    /// space tells the window of the save, and the window reads the page.
    #[test]
    fn a_saved_page_shows_in_docs_and_lists() {
        use blitz_traits::shell::Viewport;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use margin_editor::testing::{click, commit_text, has, select, tap, text, value};
        use osom_hub::{SpaceApi, spaces::Replica};

        let dir = tempfile::tempdir().unwrap();
        let space = Space::with(Replica::open(dir.path(), "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
        hub::block_on(async {
            space.write("car/README.md", "# Car\n", None).await.unwrap();
            space.write("car/todo.md", "# Todo\n\n- [ ] Tyres\n", None).await.unwrap();
        });
        let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::for_web(Some("car"), Some("lists"), None) });
        let config = DocumentConfig { viewport: Some(viewport), font_ctx: Some(margin_ui::typefaces::fonts()), ..Default::default() };
        let mut doc = DioxusDocument::new(dom, config);
        doc.initial_build();
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.error.set(None);
            ui.live.set(Some(Live {
                endpoints: Endpoints::new("home", "http://127.0.0.1:1", "test"),
                space: Some(space.clone()),
                zc: Arc::new(hub::ZeroClaw::new("http://127.0.0.1:1", None)),
            }));
            ui.start_sync.call(Some(space.clone()));
            ui.refresh.call(());
        });
        // (Docs row, Lists title) of the page, as the window shows them.
        let shown = |doc: &DioxusDocument| {
            doc.vdom.in_scope(ScopeId::APP, || {
                let ws = consume_context::<Ui>().ws.peek().clone()?;
                let car = ws.find("car")?;
                Some((car.docs.iter().find(|d| d.name == "todo.md")?.meta.clone(), car.lists.first()?.title.clone()))
            })
        };
        settle(&mut doc, Duration::from_secs(10), |doc| shown(doc).is_some());
        assert_eq!(shown(&doc), Some(("Todo · 1 KB".into(), "Todo".into())));

        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().open(Pane::Doc("car/todo.md".into())));
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "note-title"));
        click(&mut doc, "note-title");
        let end = value(&doc, "note-title").len();
        select(&doc, "note-title", [end; 2]);
        commit_text(&mut doc, " list");
        tap(&mut doc, "save-page");
        // The window hears of the save before the editor marks it saved.
        settle(&mut doc, Duration::from_secs(10), |doc| {
            shown(doc).is_some_and(|(_, title)| title == "Todo list") && text(doc, "mode-bar").contains("Saved")
        });
        assert!(text(&doc, "mode-bar").contains("Saved"), "{}", text(&doc, "mode-bar"));
        assert_eq!(hub::block_on(space.read("car/todo.md")).unwrap().text, "# Todo list\n\n- [ ] Tyres\n");
        assert_eq!(shown(&doc), Some(("Todo list · 1 KB".into(), "Todo list".into())));
    }
}
