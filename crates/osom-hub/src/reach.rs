//! Why this device can't use its gateway. [`check`] asks the gateway first:
//! does osom-server answer, does ZeroClaw behind it, does it still accept
//! this device. When nothing answers, it looks from the device out: has it
//! a network, is Tailscale on here, is the gateway's machine on the tailnet.
//!
//! The hub's calls tell who [`listen`]s of the signs they see, with the
//! gateway they saw them on: a call that got no answer, the space's event
//! stream lost or back. The app checks on its own gateway's rather than
//! wait for its own next call to fail.
use crate::{Reply, http_client, send_within};
use reqwest::Method;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// A sign of the gateway's connection, as the hub's calls see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// A call got no answer, or only from what stands in front of the
    /// gateway (`tailscale serve`, osom-server for ZeroClaw), or the
    /// space's event stream was lost.
    NoAnswer,
    /// The space's event stream is back.
    Answered,
}

/// A listener, told of a sign and the origin it was seen at
/// (`scheme://host:port`, `None` when the address can't be read).
type Listener = Box<dyn Fn(Sign, Option<&str>) + Send>;

/// Who hears of the signs, by number.
static LISTENERS: Mutex<Vec<(u64, Listener)>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(0);

/// Hear of each sign, and where it was seen, until the returned
/// [`Listening`] drops.
pub fn listen(listener: impl Fn(Sign, Option<&str>) + Send + 'static) -> Listening {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).push((id, Box::new(listener)));
    Listening(id)
}

/// A listener of the signs; dropping it stops it.
pub struct Listening(u64);

impl Drop for Listening {
    fn drop(&mut self) {
        LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(id, _)| *id != self.0);
    }
}

/// Tell the listeners of `sign`, seen on a call to `url`.
pub(crate) fn sign(sign: Sign, url: &str) {
    let at = origin(url);
    for (_, listener) in LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        listener(sign, at.as_deref());
    }
}

/// The gateway `url` is on, as signs name it: `scheme://host:port`, the
/// scheme's own port left out. `None` when `url` can't be read.
pub fn origin(url: &str) -> Option<String> {
    reqwest::Url::parse(url).ok().map(|u| u.origin().ascii_serialization()).filter(|o| o != "null")
}

/// What stands between this device and its gateway, nearest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// This device has no network.
    NoNetwork,
    /// Tailscale is off (or signed out) on this device, and the gateway is
    /// on the tailnet.
    TailscaleOff,
    /// The gateway's machine is off the tailnet: asleep, off, or without a
    /// network. When Tailscale last saw it, in Unix seconds.
    Away { last_seen: Option<i64> },
    /// The machine is there, but osom-server does not answer on it.
    ServerDown,
    /// Nothing answers, and this device can't tell why (a phone, a browser).
    NoAnswer,
    /// osom-server answers, ZeroClaw behind it does not: the agent can't
    /// chat, and a device whose pairing osom-server has not seen today
    /// can't sync either.
    AgentDown,
    /// The gateway no longer accepts this device's pairing.
    Unpaired,
    /// The gateway answered with an error, in its own words.
    Failed(String),
}

/// How long each question waits for its answer.
const WAIT: Duration = Duration::from_secs(4);

/// Why the gateway at `base` (an `Endpoints::zeroclaw`) can't be used with
/// `token`, or `None` when it answers and accepts it.
pub async fn check(base: &str, token: Option<&str>) -> Option<Trouble> {
    let http = http_client();
    let base = base.trim_end_matches('/');
    // Its own calls give no sign: a check that fails would ask for another.
    let ask = |url: String, token: Option<&str>| {
        let auth = token.map(|t| ("Authorization".to_string(), format!("Bearer {t}"))).into_iter().collect();
        send_within(&http, Method::GET, url, auth, None, Some(WAIT))
    };
    // osom-server's own answer is at the site's root, also for a browser
    // that reaches the gateway at `/_zeroclaw`.
    let origin = base.strip_suffix("/_zeroclaw").unwrap_or(base);
    match ask(format!("{origin}/_osom/health"), None).await {
        Err(_) => return Some(unanswered(base).await),
        Ok(r) if r.status == 200 && r.body == "ok" => {}
        // `tailscale serve` answers for a server that has stopped.
        Ok(r) if matches!(r.status, 502..=504) => return Some(Trouble::ServerDown),
        Ok(r) => return Some(Trouble::Failed(format!("It answers, but not as an Osom gateway (HTTP {}).", r.status))),
    }
    let agent = ask(format!("{base}/health"), None).await.is_ok_and(|r| success(&r));
    if let Some(token) = token {
        match ask(format!("{base}/api/spaces"), Some(token)).await {
            Ok(r) if matches!(r.status, 401 | 403) => return Some(Trouble::Unpaired),
            Ok(r) if success(&r) => {}
            // osom-server can't ask ZeroClaw whether it takes the token.
            _ if !agent => return Some(Trouble::AgentDown),
            Ok(r) => return Some(Trouble::Failed(crate::ok(r).err().unwrap_or_default())),
            Err(e) => return Some(Trouble::Failed(e)),
        }
    }
    (!agent).then_some(Trouble::AgentDown)
}

fn success(r: &Reply) -> bool {
    (200..300).contains(&r.status)
}

/// The host part of `base`.
#[cfg(not(target_arch = "wasm32"))]
fn host_of(base: &str) -> String {
    reqwest::Url::parse(base)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Why nothing answers at `base`, as far as this device can tell.
#[cfg(target_arch = "wasm32")]
async fn unanswered(_base: &str) -> Trouble {
    let online = web_sys::window().is_none_or(|w| w.navigator().on_line());
    if online { Trouble::NoAnswer } else { Trouble::NoNetwork }
}

/// Why nothing answers at `base`, as far as this device can tell.
#[cfg(not(target_arch = "wasm32"))]
async fn unanswered(base: &str) -> Trouble {
    let host = host_of(base);
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") || bare.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()) {
        return Trouble::ServerDown;
    }
    let here = here().await;
    if !here.network() {
        return Trouble::NoNetwork;
    }
    if !osom_discovery::on_tailnet(&host) {
        return Trouble::NoAnswer;
    }
    #[cfg(not(target_os = "ios"))]
    {
        use osom_discovery::TailscaleState;
        let looked = host.clone();
        match crate::ws::io(async move { osom_discovery::tailscale::seen(&looked).await }).await {
            Err((TailscaleState::Stopped, _)) => return Trouble::TailscaleOff,
            Ok(Some(peer)) if !peer.online => {
                let last_seen = peer.last_seen.as_deref().and_then(margin_core::dates::parse_time);
                return Trouble::Away { last_seen };
            }
            Ok(Some(_)) => return Trouble::ServerDown,
            // Its Tailscale can't be asked, or doesn't know the name.
            _ => {}
        }
    }
    if here.tailscale() { Trouble::NoAnswer } else { Trouble::TailscaleOff }
}

/// Where this device would send a packet: the addresses it would leave
/// from. It changes when the device joins or leaves a network, or Tailscale
/// starts or stops on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Here {
    /// Out to the internet; `None` without a network.
    out: Option<std::net::IpAddr>,
    /// To Tailscale's own address (100.100.100.100).
    tailnet: Option<std::net::IpAddr>,
}

impl Here {
    /// There is a way out: a network.
    pub fn network(&self) -> bool {
        self.out.is_some()
    }

    /// Tailscale's own address is reached from a tailnet address: Tailscale
    /// is on here.
    pub fn tailscale(&self) -> bool {
        matches!(self.tailnet, Some(std::net::IpAddr::V4(v4)) if osom_discovery::tailnet_v4(v4))
    }
}

/// Where this device would send a packet now, sending none: a UDP socket's
/// `connect` only picks the route and the address it leaves from. In a
/// browser, whether it says it is online.
pub async fn here() -> Here {
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::ws::blocking(routes).await
    }
    #[cfg(target_arch = "wasm32")]
    {
        let online = web_sys::window().is_none_or(|w| w.navigator().on_line());
        Here { out: online.then_some(std::net::Ipv4Addr::LOCALHOST.into()), tailnet: None }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn routes() -> Here {
    use std::net::UdpSocket;
    let leaves_from = |to: &str| {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect(to).ok()?;
        socket.local_addr().ok().map(|a| a.ip())
    };
    Here {
        // TEST-NET-1 is nobody's address: only a default route leads there.
        out: leaves_from("192.0.2.1:9"),
        tailnet: leaves_from("100.100.100.100:53"),
    }
}

/// Open the Tailscale app, to turn it on.
#[cfg(target_os = "macos")]
pub fn open_tailscale() -> bool {
    std::process::Command::new("open").args(["-a", "Tailscale"]).spawn().is_ok()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// A gateway answering each path with `(status, body)` from `answer`,
    /// for `n` requests; it gives back the paths asked.
    fn gateway(n: usize, answer: fn(&str, bool) -> (u16, &'static str)) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for _ in 0..n {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or_default().to_string();
                let mut token = false;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    token |= header.to_ascii_lowercase().starts_with("authorization: bearer tok");
                }
                let (status, body) = answer(&path, token);
                write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                asked.push(path);
            }
            asked
        });
        (base, server)
    }

    fn check_now(base: &str, token: Option<&str>) -> Option<Trouble> {
        crate::block_on(check(base, token))
    }

    #[test]
    fn a_gateway_that_answers_and_accepts_the_device_has_no_trouble() {
        let (base, server) = gateway(3, |path, token| match path {
            "/_osom/health" => (200, "ok"),
            "/health" => (200, "{}"),
            "/api/spaces" if token => (200, "[]"),
            _ => (404, ""),
        });
        assert_eq!(check_now(&base, Some("tok")), None);
        assert_eq!(server.join().unwrap(), ["/_osom/health", "/health", "/api/spaces"]);
    }

    #[test]
    fn each_layer_that_fails_is_named() {
        // ZeroClaw down behind a server that still lets the device in.
        let (base, _) = gateway(3, |path, _| match path {
            "/_osom/health" => (200, "ok"),
            "/health" => (502, "ZeroClaw is not answering"),
            _ => (200, "[]"),
        });
        assert_eq!(check_now(&base, Some("tok")), Some(Trouble::AgentDown));

        // ZeroClaw down, and the server can't check the token without it.
        let (base, _) = gateway(3, |path, _| match path {
            "/_osom/health" => (200, "ok"),
            "/health" => (502, ""),
            _ => (503, r#"{"error":"cannot check the token with ZeroClaw"}"#),
        });
        assert_eq!(check_now(&base, Some("tok")), Some(Trouble::AgentDown));

        // The pairing was taken back.
        let (base, _) = gateway(3, |path, _| match path {
            "/_osom/health" => (200, "ok"),
            "/health" => (200, "{}"),
            _ => (401, r#"{"error":"pair this device again"}"#),
        });
        assert_eq!(check_now(&base, Some("tok")), Some(Trouble::Unpaired));

        // `tailscale serve` with nothing behind it.
        let (base, _) = gateway(1, |_, _| (502, "Bad Gateway"));
        assert_eq!(check_now(&base, Some("tok")), Some(Trouble::ServerDown));

        // Some other web server.
        let (base, _) = gateway(1, |_, _| (404, "Not Found"));
        assert!(matches!(check_now(&base, Some("tok")), Some(Trouble::Failed(_))));
    }

    #[test]
    fn nothing_listening_on_this_machine_is_a_server_down() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(check_now(&format!("http://127.0.0.1:{port}"), Some("tok")), Some(Trouble::ServerDown));
        assert_eq!(check_now(&format!("http://localhost:{port}/_zeroclaw"), None), Some(Trouble::ServerDown));
    }

    #[test]
    fn a_browser_asks_the_site_root_for_the_server() {
        let (base, server) = gateway(2, |path, _| match path {
            "/_osom/health" => (200, "ok"),
            "/_zeroclaw/health" => (200, "{}"),
            _ => (404, ""),
        });
        assert_eq!(check_now(&format!("{base}/_zeroclaw"), None), None);
        assert_eq!(server.join().unwrap(), ["/_osom/health", "/_zeroclaw/health"]);
    }

    #[test]
    fn a_call_that_gets_no_answer_is_a_sign_of_its_gateway() {
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let listening = listen({
            let seen = seen.clone();
            move |sign, at: Option<&str>| seen.lock().unwrap().push((sign, at.map(str::to_owned)))
        });
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let zc = crate::ZeroClaw::new(&format!("http://127.0.0.1:{port}"), Some("tok".into()));
        assert!(crate::block_on(zc.spaces()).is_err());
        assert!(seen.lock().unwrap().contains(&(Sign::NoAnswer, Some(format!("http://127.0.0.1:{port}")))));
        // Once it stops listening, it hears no more.
        drop(listening);
        let heard = seen.lock().unwrap().len();
        assert!(crate::block_on(zc.spaces()).is_err());
        assert_eq!(seen.lock().unwrap().len(), heard);
    }

    #[test]
    fn a_sign_names_its_gateway_by_origin() {
        assert_eq!(origin("https://home.net.ts.net:8444/api/spaces").as_deref(), Some("https://home.net.ts.net:8444"));
        assert_eq!(origin("https://home.net.ts.net/_zeroclaw/ws/chat").as_deref(), Some("https://home.net.ts.net"), "the scheme's own port left out");
        assert_eq!(origin("not a url"), None);
    }

    #[test]
    fn an_answer_from_in_front_of_the_gateway_is_a_sign_and_reads_cleanly() {
        let reply = |status, body: &str| crate::Reply { status, body: body.into() };
        // `tailscale serve` for a stopped osom-server; osom-server for a stopped ZeroClaw.
        assert!(crate::stood_in(&reply(502, "")));
        assert!(crate::stood_in(&reply(502, "ZeroClaw is not answering: connection refused")));
        assert!(crate::stood_in(&reply(504, "Gateway Timeout")));
        // The gateway's own 502, worded for people: Telegram or Google failed.
        assert!(!crate::stood_in(&reply(502, r#"{"error":"Telegram is unavailable. Try again."}"#)));
        assert!(!crate::stood_in(&reply(500, "")));
        // An empty answer leaves no dangling colon.
        assert_eq!(crate::ok(reply(502, "")).err().as_deref(), Some("HTTP 502"));
        assert_eq!(crate::ok(reply(500, "boom")).err().as_deref(), Some("HTTP 500: boom"));

        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let _listening = listen({
            let seen = seen.clone();
            move |sign, _: Option<&str>| seen.lock().unwrap().push(sign)
        });
        let (base, _) = gateway(1, |_, _| (502, ""));
        let zc = crate::ZeroClaw::new(&base, Some("tok".into()));
        assert!(crate::block_on(zc.messages("gw_x")).is_err());
        assert!(seen.lock().unwrap().contains(&Sign::NoAnswer));
    }

    #[test]
    fn a_host_is_read_from_its_url() {
        assert_eq!(host_of("https://home.net.ts.net:8444"), "home.net.ts.net");
        assert_eq!(host_of("http://[fd7a:115c:a1e0::9]:8444/_zeroclaw"), "[fd7a:115c:a1e0::9]");
    }
}
