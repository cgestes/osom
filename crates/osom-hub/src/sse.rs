//! A space's change stream, `GET /api/spaces/{id}/events`: Server-Sent
//! Events whose data carries the space's `head`, first when the stream
//! opens, then after each commit. The Mac follows it on a thread of its own.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Reads the stream line by line; yields the `head` each event carries.
#[derive(Default)]
struct Parser {
    data: Vec<String>,
    /// Bytes of a line not finished yet.
    partial: Vec<u8>,
}

impl Parser {
    fn feed_line(&mut self, raw: &str) -> Option<String> {
        let line = raw.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            let data = std::mem::take(&mut self.data).join("\n");
            let event: serde_json::Value = serde_json::from_str(&data).ok()?;
            return event.get("head")?.as_str().map(str::to_string);
        }
        if let Some(value) = line.strip_prefix("data:") {
            self.data.push(value.strip_prefix(' ').unwrap_or(value).to_string());
        }
        None
    }

    /// Feed bytes as they arrive; `on_head` gets each head.
    fn feed(&mut self, bytes: &[u8], on_head: &mut impl FnMut(String)) {
        self.partial.extend_from_slice(bytes);
        while let Some(end) = self.partial.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=end).collect();
            if let Some(head) = self.feed_line(&String::from_utf8_lossy(&line)) {
                on_head(head);
            }
        }
    }
}

/// A background subscription; it stops when dropped.
pub struct Subscription {
    stop: Arc<AtomicBool>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Sleep for up to `duration`, waking promptly if `stop` becomes true.
fn sleep_cancelable(duration: Duration, stop: &AtomicBool) {
    let mut slept = Duration::ZERO;
    while slept < duration && !stop.load(Ordering::Relaxed) {
        let step = Duration::from_millis(200).min(duration - slept);
        std::thread::sleep(step);
        slept += step;
    }
}

/// Follow the stream at `url` on a thread of its own, reconnecting with
/// backoff (1 s → 30 s), and call `on_head` with each head announced.
/// Without a token there is nothing to follow.
pub fn subscribe(url: String, token: Option<String>, on_head: impl FnMut(String) + Send + 'static) -> Subscription {
    // Keep-alives arrive every 15 s; a 30 s silence means a half-open
    // connection, and lets a stopped subscription exit.
    subscribe_with_read_timeout(url, token, Duration::from_secs(30), on_head)
}

fn subscribe_with_read_timeout(
    url: String,
    token: Option<String>,
    read_timeout: Duration,
    mut on_head: impl FnMut(String) + Send + 'static,
) -> Subscription {
    let stop = Arc::new(AtomicBool::new(false));
    let Some(bearer) = token else {
        return Subscription { stop };
    };
    let flag = Arc::clone(&stop);
    std::thread::spawn(move || {
        let client = reqwest::Client::builder()
            .user_agent("osom")
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(read_timeout)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let mut backoff = Duration::from_secs(1);
        // The stream was lost, and is not back yet: its return is a sign
        // the gateway answers again (`reach`).
        let mut lost = false;
        while !flag.load(Ordering::Relaxed) {
            let connected = crate::ws::block_on(async {
                let Ok(mut resp) = client
                    .get(&url)
                    .header("Authorization", format!("Bearer {bearer}"))
                    .header("Accept", "text/event-stream")
                    .send()
                    .await
                else {
                    return false;
                };
                if !resp.status().is_success() {
                    return false;
                }
                if std::mem::take(&mut lost) {
                    crate::reach::sign(crate::reach::Sign::Answered, &url);
                }
                let mut parser = Parser::default();
                // Ends when the stream ends, fails, or stays silent too long.
                while !flag.load(Ordering::Relaxed) {
                    match resp.chunk().await {
                        Ok(Some(bytes)) => parser.feed(&bytes, &mut on_head),
                        _ => break,
                    }
                }
                true
            });
            if connected {
                backoff = Duration::from_secs(1);
            }
            if !lost && !flag.load(Ordering::Relaxed) {
                lost = true;
                crate::reach::sign(crate::reach::Sign::NoAnswer, &url);
            }
            sleep_cancelable(backoff, &flag);
            backoff = (backoff * 2).min(Duration::from_secs(30));
        }
    });
    Subscription { stop }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yields_the_head_of_each_event_and_skips_the_rest() {
        let wire = concat!(
            ": keep-alive\n",
            "\n",
            "event: head\n",
            "data: {\"head\":\"abc123\"}\n",
            "\n",
            "event: commit\n",
            "data: {\"head\":\"def456\",\n",
            "data:  \"paths\":[\"car/log.md\"],\"author\":\"luc\"}\n",
            "\n",
            "event: commit\n",
            "data: {not json\n",
            "\n",
            "event: commit\n",
            "data: {\"paths\":[]}\n",
            "\n",
        );
        let mut heads = Vec::new();
        let mut parser = Parser::default();
        // Bytes arrive in pieces that split lines anywhere.
        for piece in wire.as_bytes().chunks(7) {
            parser.feed(piece, &mut |h| heads.push(h));
        }
        assert_eq!(heads, ["abc123", "def456"]);
    }

    #[test]
    fn subscribe_receives_heads_over_http_and_stops_cleanly() {
        use std::io::Write;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = std::io::Read::read(&mut stream, &mut buf);
            let body = "event: head\ndata: {\"head\":\"c1\"}\n\nevent: commit\ndata: {\"head\":\"c2\",\"paths\":[\"a.md\"],\"author\":\"luc\"}\n\n";
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let sub = subscribe(format!("http://{addr}/api/spaces/home/events"), Some("tok".into()), move |h| {
            let _ = tx.send(h);
        });
        let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let second = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(sub);
        server.join().unwrap();
        assert_eq!((first.as_str(), second.as_str()), ("c1", "c2"));
    }

    #[test]
    fn subscribe_exits_promptly_on_silent_stream_when_dropped() {
        use std::io::Write;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = std::io::Read::read(&mut stream, &mut buf);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n"
            );
            let _ = stream.flush();
            // Hold the connection open silently until the client drops it.
            let _ = done_rx.recv_timeout(Duration::from_secs(5));
        });
        let sub = subscribe_with_read_timeout(
            format!("http://{addr}/api/spaces/home/events"),
            Some("tok".into()),
            Duration::from_millis(120),
            |_| {},
        );
        std::thread::sleep(Duration::from_millis(40));
        drop(sub);
        // Past the per-read timeout, the stream exits without hanging.
        std::thread::sleep(Duration::from_millis(200));
        let _ = done_tx.send(());
        server.join().unwrap();
    }
}
