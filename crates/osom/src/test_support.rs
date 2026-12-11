//! What the app's tests share: its window, and a stand-in HTTP server for a
//! gateway or a space.
use crate::*;
use blitz_traits::shell::Viewport;
use dioxus_native::{DioxusDocument, DocumentConfig};
use margin_editor::testing::render;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

/// Keep this test run's device settings in a folder of its own: a test's
/// window must neither read the gateway, token and spaces this Mac uses
/// (it would sync them, over the network) nor write over them. `Shell`
/// calls it first thing; the folder outlives the run, in the temp dir.
pub(crate) fn isolate() {
    static HOME: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    hub::use_home(HOME.get_or_init(|| tempfile::tempdir().unwrap().keep()).clone());
}

/// The app's window, `size` big in its own fonts, opening at `start`.
pub(crate) fn window(start: Start, size: (u32, u32)) -> DioxusDocument {
    window_scaled(start, size, 1.0)
}

/// The window on a screen of `scale` pixels to the point (an iPhone's 2).
pub(crate) fn window_scaled(start: Start, size: (u32, u32), scale: f32) -> DioxusDocument {
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
    let config = DocumentConfig {
        font_ctx: Some(margin_ui::typefaces::fonts()),
        viewport: Some(Viewport { window_size: size, hidpi_scale: scale, ..Default::default() }),
        ..Default::default()
    };
    let mut doc = DioxusDocument::new(dom, config);
    doc.initial_build();
    doc
}

/// The window at `start` showing `ws`, with no gateway behind it.
pub(crate) fn window_showing(start: Start, size: (u32, u32), ws: Workspace) -> DioxusDocument {
    let mut doc = window(start, size);
    show(&mut doc, ws);
    doc
}

/// The window shows `ws`, with no gateway behind it.
pub(crate) fn show(doc: &mut DioxusDocument, ws: Workspace) {
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(None);
        ui.error.set(None);
        ui.ws.set(Some(ws));
    });
    render(doc);
}

/// `f` with the window's `Ui`, in its scope.
pub(crate) fn in_app<T>(doc: &DioxusDocument, f: impl FnOnce(Ui) -> T) -> T {
    doc.vdom.in_scope(ScopeId::APP, || f(consume_context::<Ui>()))
}

/// Open Spaces listing `space`, then its settings: Edit beside it, or its
/// row on a phone.
pub(crate) fn open_space_settings(doc: &mut DioxusDocument, space: hub::SpaceInfo) {
    use margin_editor::testing::{settle, tap};
    let spaces = vec![space.clone()];
    in_app(doc, |mut ui| {
        ui.spaces.set(spaces.clone());
        ui.spaces_modal.set(true);
    });
    render(doc);
    // The dialog reads the list of spaces as it opens, from this device's
    // cache, which has none for the gateway: give it the space again.
    settle(doc, std::time::Duration::from_secs(10), |doc| in_app(doc, |ui| ui.spaces.peek().is_empty()));
    in_app(doc, |mut ui| ui.spaces.set(spaces));
    render(doc);
    let phone = in_app(doc, |ui| *ui.phone.peek());
    tap(doc, &if phone { format!("space-row-{}", space.id) } else { format!("space-edit-{}", space.id) });
}

/// Space `id`, called `title`, whose agent is `id`.
pub(crate) fn space_info(id: &str, title: &str) -> hub::SpaceInfo {
    hub::SpaceInfo { id: id.into(), title: title.into(), agent: id.into(), enabled: true, ..Default::default() }
}

/// What ZeroClaw keeps of the general conversation once `Held` is done.
pub(crate) const KEPT: &str = r#"{"messages":[{"role":"user","content":"When is the MOT?"},{"role":"assistant","content":"Let me look. In June."}]}"#;

/// An agent that starts to answer ("Let me look. "), asks to run a tool when
/// `asks`, and finishes ("Let me look. In June.") once `go` is sent; until
/// then it holds the answer open. `decided` is what the window answered,
/// `stopped` the sessions it was asked to stop.
pub(crate) struct Held {
    asks: bool,
    go: std::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    decided: std::sync::Mutex<Option<bool>>,
    stopped: std::sync::Mutex<Vec<String>>,
}

impl Held {
    /// The agent, and what lets it finish. A `Live` answers through it with
    /// `answered_by`.
    pub(crate) fn answering(asks: bool) -> (Arc<Self>, tokio::sync::oneshot::Sender<()>) {
        let (go, held) = tokio::sync::oneshot::channel();
        (Arc::new(Self { asks, go: std::sync::Mutex::new(Some(held)), decided: Default::default(), stopped: Default::default() }), go)
    }

    pub(crate) fn decided(&self) -> Option<bool> {
        *self.decided.lock().unwrap()
    }

    pub(crate) fn stopped(&self) -> Vec<String> {
        self.stopped.lock().unwrap().clone()
    }
}

/// `live`, its chats answered by `agent`.
pub(crate) fn answered_by(live: Live, agent: &Arc<Held>) -> Live {
    Live { agent: agent.clone(), ..live }
}

impl hub::AgentChat for Held {
    fn chat(
        self: Arc<Self>,
        _ask: Ask,
        mut on: Box<dyn FnMut(ChatEvent) -> bool + Send>,
        mut decide: Box<dyn FnMut() -> hub::ChatFuture<bool> + Send>,
    ) -> hub::ChatFuture<()> {
        let go = self.go.lock().unwrap().take();
        Box::pin(async move {
            on(ChatEvent::Sent);
            on(ChatEvent::Chunk("Let me look. ".into()));
            if self.asks {
                on(ChatEvent::Approval { tool: "shell".into(), summary: "ls car".into() });
                let yes = decide().await;
                *self.decided.lock().unwrap() = Some(yes);
            }
            if let Some(go) = go {
                let _ = go.await;
            }
            on(ChatEvent::Done("Let me look. In June.".into()));
        })
    }

    fn stop(self: Arc<Self>, session: &str) -> hub::ChatFuture<Result<(), String>> {
        self.stopped.lock().unwrap().push(session.to_string());
        Box::pin(async { Ok(()) })
    }
}

/// What a working gateway answers when the window asks whether it can be
/// reached (`hub::reach::check`), which another test's failed call can
/// set off at any time; any other request is not found.
pub(crate) fn healthy(target: &str) -> (&'static str, &'static str) {
    match target {
        "/_osom/health" => ("200 OK", "ok"),
        "/health" => ("200 OK", "{}"),
        "/api/spaces" => ("200 OK", "[]"),
        _ => ("404 Not Found", ""),
    }
}

/// Space `id` of the gateway at `url`, paired, with its own copy in `dir`.
pub(crate) fn live_space(dir: &std::path::Path, url: &str, id: &str) -> Live {
    use osom_hub::{SpaceApi, spaces::Replica};
    let copy = dir.join(id);
    std::fs::create_dir_all(&copy).unwrap();
    let space = hub::Space::with(Replica::open(&copy, "Osom (test)").unwrap(), SpaceApi::new(url, id, None));
    Live::of(Endpoints::new(id, url, id), Some(space), Arc::new(hub::ZeroClaw::new(url, Some("tok".into()))))
}

/// A key pressed with `modifiers`, `code` being where it is on the keyboard,
/// sent to what has the focus.
pub(crate) fn key_down(doc: &mut DioxusDocument, key: &str, code: Code, modifiers: Modifiers) {
    use blitz_dom::Document;
    use blitz_traits::events::{BlitzKeyEvent, KeyState, UiEvent, UiEventData};
    doc.handle_ui_event(UiEvent::untimed(UiEventData::KeyDown(BlitzKeyEvent {
        key: Key::Character(key.into()),
        modifiers,
        code,
        location: Location::Standard,
        is_auto_repeating: false,
        is_composing: false,
        state: KeyState::Pressed,
        text: None,
    })));
    render(doc);
}

/// ⌘ and `key`, as the Mac's keyboard sends them, to what has the focus.
pub(crate) fn command(doc: &mut DioxusDocument, key: &str) {
    key_down(doc, key, Code::Unidentified, Modifiers::META);
}

/// The focus on the window itself. A press in Blitz focuses only form
/// controls and a text field keeps its keys, so a test of the window's
/// shortcuts puts the focus there.
pub(crate) fn focus_window(doc: &mut DioxusDocument) {
    let mut dom = doc.inner.borrow_mut();
    let shell = dom.get_element_by_id("osom-shell").unwrap();
    dom.set_focus_to(shell);
}

/// An HTTP server on a free local port, answering each request with
/// `answer(method, target, body)`: a status such as `"200 OK"` and a body.
/// It stops when dropped.
pub(crate) fn serve<B: AsRef<str>>(answer: impl Fn(&str, &str, &str) -> (&'static str, B) + Send + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let thread = std::thread::spawn(move || {
        while !stopped.load(Ordering::Relaxed) {
            let stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Err(e) => panic!("{e}"),
            };
            stream.set_nonblocking(false).unwrap();
            let mut reader = BufReader::new(&stream);
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let mut words = request.split_whitespace();
            let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
            let (status, reply) = answer(method, target, &String::from_utf8_lossy(&body));
            let reply = reply.as_ref();
            let _ = write!(&stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
        }
    });
    Server { url, stop, thread: Some(thread) }
}

/// A server from `serve`, at `url`.
pub(crate) struct Server {
    pub(crate) url: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // A panic in `answer` fails the test that served it.
        if let Some(thread) = self.thread.take()
            && let Err(panic) = thread.join()
            && !std::thread::panicking()
        {
            std::panic::resume_unwind(panic);
        }
    }
}
