//! ZeroClaw's gateway, on this machine: device tokens, agent turns, new
//! agents, pairing and health. ZeroClaw stays the authority on who may do
//! what: a client's own token is checked by it, and agents are created with
//! the client's token.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use bytes::{Bytes, BytesMut};
use http_body_util::BodyExt;
use hyper::header::{self, HeaderName, HeaderValue};
use hyper::{Method, Request, StatusCode};
use hyper_util::client::legacy::{Client, connect::HttpConnector};
use hyper_util::rt::TokioExecutor;
use serde_json::Value;
use tokio::sync::mpsc;

pub type HttpClient = Client<HttpConnector, Body>;

/// A client for plain HTTP on this machine.
pub fn http_client() -> HttpClient {
    let mut connector = HttpConnector::new();
    connector.set_connect_timeout(Some(Duration::from_secs(5)));
    connector.set_nodelay(true);
    Client::builder(TokioExecutor::new()).build(connector)
}

/// A token ZeroClaw accepted is not asked about again for this long.
const TOKEN_FRESH: Duration = Duration::from_secs(60);
/// A token ZeroClaw accepted keeps working this long while ZeroClaw is down,
/// so the spaces stay usable without it.
const TOKEN_OFFLINE: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, PartialEq, Eq)]
pub enum TokenCheck {
    Accepted,
    Refused,
    /// ZeroClaw could not be asked, and the token was not accepted recently.
    Unavailable(String),
}

#[derive(Clone)]
pub struct ZeroClaw {
    base: String,
    client: HttpClient,
    /// Set while the supervisor owns a daemon started with this server's environment.
    supervised_pid: Arc<AtomicU32>,
    /// Tokens ZeroClaw accepted, with when. `""` stands for "no token" when
    /// ZeroClaw doesn't require pairing.
    accepted: Arc<Mutex<HashMap<String, Instant>>>,
}

impl ZeroClaw {
    pub fn new(url: &str) -> Self {
        Self {
            base: url.trim_end_matches('/').to_string(),
            client: http_client(),
            supervised_pid: Default::default(),
            accepted: Arc::default(),
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub(crate) fn supervise_pid(&self, pid: Option<u32>) {
        self.supervised_pid
            .store(pid.unwrap_or(0), Ordering::Relaxed);
    }

    pub(crate) fn supervised_pid(&self) -> Option<u32> {
        std::num::NonZeroU32::new(self.supervised_pid.load(Ordering::Relaxed)).map(|p| p.get())
    }

    pub fn client(&self) -> &HttpClient {
        &self.client
    }

    /// One request with a whole body each way, bounded by `timeout`.
    pub async fn send(
        &self,
        method: Method,
        path: &str,
        headers: &[(HeaderName, String)],
        body: Option<Vec<u8>>,
        timeout: Duration,
    ) -> Result<(StatusCode, Bytes), String> {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base));
        for (name, value) in headers {
            req = req.header(name, value);
        }
        let req = req
            .body(body.map(Body::from).unwrap_or_else(Body::empty))
            .map_err(|e| e.to_string())?;
        let call = async {
            let res = self.client.request(req).await.map_err(|e| e.to_string())?;
            let status = res.status();
            let bytes = res
                .into_body()
                .collect()
                .await
                .map_err(|e| e.to_string())?
                .to_bytes();
            Ok((status, bytes))
        };
        tokio::time::timeout(timeout, call)
            .await
            .map_err(|_| format!("{path}: no answer within {}s", timeout.as_secs()))?
    }

    /// Whether the gateway answers `/health`.
    pub async fn healthy(&self) -> bool {
        matches!(
            self.send(Method::GET, "/health", &[], None, Duration::from_secs(3)).await,
            Ok((s, _)) if s.is_success()
        )
    }

    /// End ZeroClaw's channels and start them again from its live config
    /// (`POST /admin/channels/restart`, a commit of our fork, allowed from
    /// this machine without a token). Why, and when it can go:
    /// `integrations/channel_restart.rs`.
    pub async fn restart_channels(&self) -> Result<(), String> {
        let path = "/admin/channels/restart";
        match self.send(Method::POST, path, &[], None, Duration::from_secs(10)).await? {
            (s, _) if s.is_success() => Ok(()),
            (StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED, _) => Err(
                "this ZeroClaw can't restart its channels. Rebuild it with scripts/osom-server-zeroclaw.sh, or restart it.".into(),
            ),
            (s, body) => {
                let error: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let why = error["error"].as_str().unwrap_or("no reason given");
                Err(format!("ZeroClaw refused to restart its channels ({s}): {why}"))
            }
        }
    }

    /// Ask ZeroClaw whether `token` (empty: none) may use its API, remembering
    /// a yes for a while.
    pub async fn check_token(&self, token: &str) -> TokenCheck {
        let seen = self
            .accepted
            .lock()
            .expect("token cache")
            .get(token)
            .copied();
        if seen.is_some_and(|at| at.elapsed() < TOKEN_FRESH) {
            return TokenCheck::Accepted;
        }
        let auth = bearer_header(token);
        let answer = self
            .send(
                Method::GET,
                "/api/status",
                &auth,
                None,
                Duration::from_secs(10),
            )
            .await;
        let why = match answer {
            Ok((s, _)) if s.is_success() => {
                let mut accepted = self.accepted.lock().expect("token cache");
                // Tokens unused for a day would not be let in offline anyway.
                accepted.retain(|_, at| at.elapsed() < TOKEN_OFFLINE);
                accepted.insert(token.to_string(), Instant::now());
                return TokenCheck::Accepted;
            }
            Ok((StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN, _)) => {
                self.accepted.lock().expect("token cache").remove(token);
                return TokenCheck::Refused;
            }
            Ok((s, _)) => format!("ZeroClaw answered {s}"),
            Err(e) => e,
        };
        if seen.is_some_and(|at| at.elapsed() < TOKEN_OFFLINE) {
            TokenCheck::Accepted
        } else {
            TokenCheck::Unavailable(why)
        }
    }

    /// Apply a JSON Patch to ZeroClaw's config with `token`, so ZeroClaw
    /// decides whether that client may.
    pub async fn patch_config(&self, token: &str, ops: &Value) -> Result<(), (StatusCode, String)> {
        let mut headers = bearer_header(token);
        headers.push((header::CONTENT_TYPE, "application/json".into()));
        match self
            .send(
                Method::PATCH,
                "/api/config",
                &headers,
                Some(ops.to_string().into_bytes()),
                Duration::from_secs(30),
            )
            .await
        {
            Ok((s, _)) if s.is_success() => Ok(()),
            Ok((s, body)) => Err((s, String::from_utf8_lossy(&body).into_owned())),
            Err(e) => Err((StatusCode::BAD_GATEWAY, e)),
        }
    }

    /// Exchange a pairing code for a device token.
    pub async fn pair(&self, code: &str) -> Result<String, String> {
        let headers = [(
            HeaderName::from_static("x-pairing-code"),
            code.trim().to_string(),
        )];
        let (status, body) = self
            .send(
                Method::POST,
                "/pair",
                &headers,
                None,
                Duration::from_secs(15),
            )
            .await?;
        let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        match v["token"].as_str() {
            Some(token) if status.is_success() => Ok(token.to_string()),
            _ => Err(format!(
                "pairing refused ({status}): {}",
                String::from_utf8_lossy(&body)
            )),
        }
    }

    /// Follow ZeroClaw's event stream and send the agent alias of every
    /// finished turn (`agent_end`) to `turns`, reconnecting forever.
    pub async fn follow_turns(self, token: String, turns: mpsc::Sender<String>) {
        let mut wait = Duration::from_secs(2);
        let mut said = None::<String>;
        loop {
            let outcome = match self.open_events(&token).await {
                Ok(body) => {
                    eprintln!("osom-server: following agent turns at {}", self.base);
                    wait = Duration::from_secs(2);
                    said = None;
                    read_turns(body, &turns).await
                }
                Err(e) => Err(e),
            };
            if turns.is_closed() {
                return;
            }
            let msg = outcome.err().unwrap_or_else(|| "the stream ended".into());
            // Say it once, not on every retry.
            if said.as_deref() != Some(msg.as_str()) {
                eprintln!("osom-server: following agent turns: {msg}; retrying");
                said = Some(msg);
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(Duration::from_secs(60));
        }
    }

    /// Connect to ZeroClaw's event stream.
    async fn open_events(&self, token: &str) -> Result<hyper::body::Incoming, String> {
        let mut req = Request::get(format!("{}/api/events", self.base))
            .header(header::ACCEPT, "text/event-stream");
        for (name, value) in bearer_header(token) {
            req = req.header(name, value);
        }
        let req = req.body(Body::empty()).map_err(|e| e.to_string())?;
        let res = tokio::time::timeout(Duration::from_secs(10), self.client.request(req))
            .await
            .map_err(|_| "no answer".to_string())?
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("/api/events answered {}", res.status()));
        }
        Ok(res.into_body())
    }
}

/// Send the agent alias of every `agent_end` on the stream to `turns`, until
/// the stream ends or `turns` closes.
async fn read_turns(
    mut body: hyper::body::Incoming,
    turns: &mpsc::Sender<String>,
) -> Result<(), String> {
    let mut buf = BytesMut::new();
    loop {
        // The gateway sends keep-alives; silence this long is a dead link.
        let frame = tokio::time::timeout(Duration::from_secs(120), body.frame())
            .await
            .map_err(|_| "no event or keep-alive for 2 minutes".to_string())?;
        let Some(frame) = frame else {
            return Ok(());
        };
        let Ok(data) = frame.map_err(|e| e.to_string())?.into_data() else {
            continue;
        };
        buf.extend_from_slice(&data);
        while let Some(block) = next_sse_block(&mut buf) {
            if let Some(alias) = agent_end_alias(&block)
                && turns.send(alias).await.is_err()
            {
                return Ok(());
            }
        }
    }
}

/// `Authorization: Bearer <token>`, or nothing for an empty token.
fn bearer_header(token: &str) -> Vec<(HeaderName, String)> {
    if token.is_empty() {
        Vec::new()
    } else {
        vec![(header::AUTHORIZATION, format!("Bearer {token}"))]
    }
}

/// The next complete SSE event (up to a blank line), removed from `buf`. It
/// looks at bytes, so a chunk that ends inside a character doesn't hold up
/// the events before it.
fn next_sse_block(buf: &mut BytesMut) -> Option<String> {
    let find = |sep: &[u8]| buf.windows(sep.len()).position(|w| w == sep);
    let (at, sep) = [
        find(b"\n\n").map(|i| (i, 2)),
        find(b"\r\n\r\n").map(|i| (i, 4)),
    ]
    .into_iter()
    .flatten()
    .min_by_key(|(i, _)| *i)?;
    let block = buf.split_to(at + sep);
    Some(String::from_utf8_lossy(&block[..at]).into_owned())
}

/// The agent alias of an SSE event whose data is an `agent_end` frame.
fn agent_end_alias(block: &str) -> Option<String> {
    let data: Vec<&str> = block
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .map(|l| l.strip_prefix(' ').unwrap_or(l))
        .collect();
    if data.is_empty() {
        return None;
    }
    let frame: Value = serde_json::from_str(&data.join("\n")).ok()?;
    if frame.get("type")?.as_str()? != "agent_end" {
        return None;
    }
    frame
        .get("agent_alias")?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Read this server's device token, if it has one.
pub fn read_token(path: &Path) -> Option<String> {
    if let Ok(token) = std::env::var("OSOM_ZEROCLAW_TOKEN")
        && !token.trim().is_empty()
    {
        return Some(token.trim().to_string());
    }
    let token = std::fs::read_to_string(path).ok()?;
    let token = token.trim();
    (!token.is_empty()).then(|| token.to_string())
}

/// Save a file of this server's own (its device token, its id), readable
/// only by its owner and listed in a `.gitignore` beside it: ZeroClaw's
/// folder is often a git repository that gets pushed.
pub fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        ignore_in_git(dir, name)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(text.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// List `name` in `dir/.gitignore`, unless it is there already.
fn ignore_in_git(dir: &Path, name: &str) -> Result<(), String> {
    let ignore = dir.join(".gitignore");
    let current = std::fs::read_to_string(&ignore).unwrap_or_default();
    let entry = format!("/{name}");
    if current.lines().any(|l| l.trim() == entry || l.trim() == name) {
        return Ok(());
    }
    let mut text = current;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&entry);
    text.push('\n');
    std::fs::write(&ignore, text).map_err(|e| format!("{}: {e}", ignore.display()))
}

/// Ask the `zeroclaw` CLI for a fresh pairing code (it reads the gateway's
/// admin token, which this server never sees).
pub async fn mint_pairing_code(binary: &Path, zeroclaw_dir: &Path) -> Result<String, String> {
    let out = tokio::process::Command::new(binary)
        .arg("--config-dir")
        .arg(zeroclaw_dir)
        .args(["gateway", "get-paircode", "--new", "--json"])
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| format!("{}: {e}", binary.display()))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .find_map(|v| v["pairing_code"].as_str().map(str::to_string))
        .ok_or_else(|| {
            format!(
                "`zeroclaw gateway get-paircode` gave no code: {}{}",
                stdout.trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            )
        })
}

/// A header value for `X-Forwarded-For`, appending `peer` to what came in.
pub fn forwarded_for(
    existing: Option<&HeaderValue>,
    peer: std::net::IpAddr,
) -> Option<HeaderValue> {
    let value = match existing.and_then(|v| v.to_str().ok()) {
        Some(prior) if !prior.trim().is_empty() => format!("{prior}, {peer}"),
        _ => peer.to_string(),
    };
    HeaderValue::from_str(&value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_end_frames_name_the_agent() {
        let mut buf = BytesMut::from(
            "event: message\ndata: {\"type\":\"agent_start\",\"agent_alias\":\"luc\"}\n\n\
             data: {\"type\":\"agent_end\",\"source\":\"observability\",\"agent_alias\":\"luc\",\"turn_id\":\"t1\"}\n\n\
             : keep-alive\n\ndata: {\"type\":\"agent_end\",\"agent_alias\":\"",
        );
        let blocks: Vec<String> = std::iter::from_fn(|| next_sse_block(&mut buf)).collect();
        assert_eq!(blocks.len(), 3);
        let aliases: Vec<String> = blocks.iter().filter_map(|b| agent_end_alias(b)).collect();
        assert_eq!(aliases, vec!["luc"]);
        assert!(!buf.is_empty(), "an unfinished event waits for the rest");
    }

    #[test]
    fn a_chunk_cut_inside_a_character_does_not_hold_up_earlier_events() {
        let mut buf = BytesMut::from(
            &b"data: {\"type\":\"agent_end\",\"agent_alias\":\"luc\"}\n\ndata: \xc3"[..],
        );
        let block = next_sse_block(&mut buf).expect("the complete event");
        assert_eq!(agent_end_alias(&block).as_deref(), Some("luc"));
        assert_eq!(
            &buf[..],
            b"data: \xc3",
            "the cut character waits for the rest"
        );
    }

    #[test]
    fn the_token_is_kept_out_of_git() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("osom/zeroclaw-token");
        write_private(&path, "zc_secret").expect("written");
        write_private(&path, "zc_again").expect("rewritten");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "zc_again");
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("osom/.gitignore")).expect("ignore"),
            "/zeroclaw-token\n",
            "listed once"
        );
    }

    #[test]
    fn crlf_separated_events_parse_too() {
        let mut buf =
            BytesMut::from("data: {\"type\":\"agent_end\",\"agent_alias\":\"fam\"}\r\n\r\n");
        let block = next_sse_block(&mut buf).expect("a block");
        assert_eq!(agent_end_alias(&block).as_deref(), Some("fam"));
    }
}
