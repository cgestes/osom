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

/// The app's window, `size` big in its own fonts, opening at `start`.
pub(crate) fn window(start: Start, size: (u32, u32)) -> DioxusDocument {
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
    let config = DocumentConfig {
        font_ctx: Some(margin_ui::typefaces::fonts()),
        viewport: Some(Viewport { window_size: size, ..Default::default() }),
        ..Default::default()
    };
    let mut doc = DioxusDocument::new(dom, config);
    doc.initial_build();
    doc
}

/// The window at `start` showing `ws`, with no gateway behind it.
pub(crate) fn window_showing(start: Start, size: (u32, u32), ws: Workspace) -> DioxusDocument {
    let mut doc = window(start, size);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(None);
        ui.error.set(None);
        ui.ws.set(Some(ws));
    });
    render(&mut doc);
    doc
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
