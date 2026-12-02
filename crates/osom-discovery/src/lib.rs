//! Shared Osom gateway discovery types, bounded `/_osom/discover` + `/_osom/health`
//! probing, and (on native targets) Tailscale candidate planning.

use futures_util::StreamExt;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
pub mod tailscale;

pub const PROBE_TIMEOUT: Duration = Duration::from_millis(2500);

/// A host's short name: a DNS name's first label (`box` for
/// `box.tail0b.ts.net.`), an IP address whole (`127.0.0.1`, `fd7a::1`).
pub fn short_host(host: &str) -> String {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if bare.parse::<std::net::IpAddr>().is_ok() {
        return bare.to_owned();
    }
    let dns = host.trim_end_matches('.');
    dns.split('.').next().unwrap_or(dns).to_owned()
}
/// Whether `host` is reached through Tailscale: a MagicDNS name (`*.ts.net`)
/// or a tailnet address (100.64.0.0/10, fd7a:115c:a1e0::/48).
pub fn on_tailnet(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.');
    match bare.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => tailnet_v4(ip),
        Ok(std::net::IpAddr::V6(ip)) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
        Err(_) => bare.to_ascii_lowercase().ends_with(".ts.net"),
    }
}

/// Whether `ip` is a tailnet address (100.64.0.0/10).
pub fn tailnet_v4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

pub const MAX_DISCOVER_BYTES: usize = 8192;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoverInfo {
    pub osom: bool,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub gateway: String,
    /// A random id the server keeps for its lifetime, so one server reached
    /// at two addresses is listed once. Empty from servers older than it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GatewayKind {
    Site,
    Host,
    Service,
    Saved,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TailscaleState {
    #[default]
    Unknown,
    Running,
    Stopped,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredGateway {
    pub url: String,
    pub name: String,
    pub kind: GatewayKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    #[serde(default)]
    pub paired: bool,
    #[serde(default)]
    pub is_self: bool,
    /// The server's id from `/_osom/discover`, when it sends one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    /// Other addresses that reached the same server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// The gateway this device uses now, at one of its addresses. The
    /// device marks it; a list never carries it.
    #[serde(default, skip_serializing)]
    pub in_use: bool,
}

impl DiscoveredGateway {
    /// Every address this gateway answered at: `url`, then `also`.
    pub fn urls(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.url.as_str()).chain(self.also.iter().map(String::as_str))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailnetDiscovery {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tailnet: Option<String>,
    pub state: TailscaleState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub gateways: Vec<DiscoveredGateway>,
    /// In a browser: the gateway of the site that serves the page, when the
    /// browser uses another one, so it can come back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<DiscoveredGateway>,
    /// Every address the scan tried, and what it said, gateways included.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked: Vec<Checked>,
}

/// Why an address that was checked is not an Osom gateway.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Miss {
    /// Nothing answered in time: the host is off, not listening, or unreachable.
    NoAnswer,
    /// It asked for a login (HTTP 401 or 403).
    Login,
    /// It sent the request somewhere else.
    Redirect,
    /// It served a web page.
    WebPage,
    /// It answered with this HTTP status.
    Status(u16),
    /// It answered, but not with Osom's reply.
    NotOsom,
}

impl Miss {
    /// What the address did, as a short phrase ("asks for a login").
    pub fn describe(self) -> String {
        match self {
            Self::NoAnswer => "no answer".into(),
            Self::Login => "asks for a login".into(),
            Self::Redirect => "redirects elsewhere".into(),
            Self::WebPage => "a web page, not Osom".into(),
            Self::Status(code) => format!("HTTP {code}"),
            Self::NotOsom => "answers, but not as Osom".into(),
        }
    }
}

/// One address a scan tried: `miss` is `None` when an Osom gateway answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub miss: Option<Miss>,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub url: String,
    pub fallback_name: String,
    pub kind: GatewayKind,
    pub os: Option<String>,
    pub is_self: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub priority: u8,
}

fn now_ms() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::OnceLock;
        use std::time::Instant;
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        ORIGIN.get_or_init(Instant::now).elapsed().as_millis() as u64
    }
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now().max(0.0) as u64
    }
}

pub fn discovery_client() -> Result<Client, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())
    }
    #[cfg(target_arch = "wasm32")]
    {
        Ok(Client::new())
    }
}

enum DiscoverOutcome {
    Found(DiscoverInfo),
    /// Peer answered HTTP (e.g. 404 on older `osom-server`), so `/_osom/health` may still answer.
    FallbackHealth,
    /// Network/TLS failure or timeout — do not spend another timeout probing `/_osom/health`.
    Unreachable,
}

/// Probe one candidate gateway (`probe`), keeping only a gateway.
pub async fn probe_candidate(
    client: &Client,
    candidate: Candidate,
    resolve_url: impl Fn(&str) -> String,
) -> Option<DiscoveredGateway> {
    probe(client, candidate, resolve_url).await.ok()
}

/// Probe one candidate gateway: prefers `/_osom/discover` (bounded 8 KiB JSON),
/// falling back to `/_osom/health` (exact 2-byte `text/plain` `"ok"`) only when
/// the host answered HTTP (e.g. an older `osom-server` without `/_osom/discover`).
/// Never sends credentials or follows redirects. Otherwise says why the
/// address is not a gateway, from what `/_osom/health` answered.
pub async fn probe(
    client: &Client,
    candidate: Candidate,
    resolve_url: impl Fn(&str) -> String,
) -> Result<DiscoveredGateway, Miss> {
    let base = candidate
        .url
        .strip_suffix("/_zeroclaw")
        .unwrap_or(&candidate.url)
        .trim_end_matches('/');

    let discover_url = resolve_url(&format!("{base}/_osom/discover"));
    let started = now_ms();
    let (found_name, latency_ms, server_id) = match fetch_discover(client, &discover_url).await {
        DiscoverOutcome::Found(info) => {
            let name = if info.name.trim().is_empty() {
                candidate.fallback_name
            } else {
                info.name.trim().to_owned()
            };
            let id = Some(info.id.trim().to_owned()).filter(|id| !id.is_empty());
            (name, now_ms().saturating_sub(started), id)
        }
        DiscoverOutcome::FallbackHealth => {
            let health_url = resolve_url(&format!("{base}/_osom/health"));
            let health_started = now_ms();
            answers_health(client, &health_url).await?;
            (candidate.fallback_name, now_ms().saturating_sub(health_started), None)
        }
        DiscoverOutcome::Unreachable => return Err(Miss::NoAnswer),
    };

    Ok(DiscoveredGateway {
        url: candidate.url,
        name: found_name,
        kind: candidate.kind,
        os: candidate.os,
        latency_ms: Some(latency_ms),
        paired: false,
        is_self: candidate.is_self,
        server_id,
        also: Vec::new(),
        in_use: false,
    })
}

/// Add `gateway` to `list`.
///
/// An address already listed (as a row's `url` or in its `also`) updates
/// that row, which keeps its own address and measurements and learns what
/// the newcomer knows. Addresses of one server (same `server_id`) become one
/// row only when this device is paired with one of them, and a paired
/// address stays the row's: anyone on the tailnet can answer with a
/// server's public id, so an unpaired address must not hide another.
pub fn add_gateway(list: &mut Vec<DiscoveredGateway>, gateway: DiscoveredGateway) {
    let id = gateway.server_id.clone();
    match list.iter_mut().find(|g| g.urls().any(|u| u == gateway.url)) {
        Some(row) => absorb(row, gateway),
        None => list.push(gateway),
    }
    if let Some(id) = id {
        join_server(list, &id);
    }
}

/// `row` learns what `other`, an address of the same gateway, knows. It
/// keeps its own address and measurements.
fn absorb(row: &mut DiscoveredGateway, other: DiscoveredGateway) {
    row.paired |= other.paired;
    row.is_self |= other.is_self;
    row.in_use |= other.in_use;
    row.os = row.os.take().or(other.os);
    row.latency_ms = row.latency_ms.or(other.latency_ms);
    row.server_id = row.server_id.take().or(other.server_id);
    for url in other.also.into_iter().chain([other.url]) {
        if url != row.url && !row.also.contains(&url) {
            row.also.push(url);
        }
    }
}

/// Make the rows of server `id` one, kept at the address this device is
/// paired with (by kind, when it is paired with several): a Tailscale
/// Service, then a host, then a saved address. Unpaired, they stay apart.
fn join_server(list: &mut Vec<DiscoveredGateway>, id: &str) {
    let (mut rows, rest): (Vec<_>, Vec<_>) =
        std::mem::take(list).into_iter().partition(|g| g.server_id.as_deref() == Some(id));
    *list = rest;
    let rank = |kind: GatewayKind| match kind {
        GatewayKind::Service => 0,
        GatewayKind::Host => 1,
        GatewayKind::Saved | GatewayKind::Site => 2,
    };
    match (0..rows.len()).filter(|&i| rows[i].paired).min_by_key(|&i| rank(rows[i].kind)) {
        Some(keep) => {
            let mut row = rows.swap_remove(keep);
            for other in rows {
                absorb(&mut row, other);
            }
            list.push(row);
        }
        None => list.extend(rows),
    }
}

/// `add_gateway` for each of `found`, then sorted.
pub fn merge_gateways(list: &mut Vec<DiscoveredGateway>, found: impl IntoIterator<Item = DiscoveredGateway>) {
    for gateway in found {
        add_gateway(list, gateway);
    }
    sort_gateways(list);
}

pub fn sort_gateways(gateways: &mut [DiscoveredGateway]) {
    gateways.sort_by(|a, b| {
        b.paired
            .cmp(&a.paired)
            .then_with(|| b.is_self.cmp(&a.is_self))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.url.cmp(&b.url))
    });
}

/// Gateways first, then the other addresses, each by URL.
pub fn sort_checked(checked: &mut [Checked]) {
    checked.sort_by(|a, b| a.miss.is_some().cmp(&b.miss.is_some()).then_with(|| a.url.cmp(&b.url)));
}

fn content_type_is(reply: &reqwest::Response, expected: &str) -> bool {
    reply
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case(expected))
}

async fn fetch_discover(client: &Client, url: &str) -> DiscoverOutcome {
    let request = client.get(url).timeout(PROBE_TIMEOUT);
    #[cfg(target_arch = "wasm32")]
    let request = request.fetch_credentials_omit().fetch_cache_no_store();
    let Ok(reply) = request.send().await else {
        return DiscoverOutcome::Unreachable;
    };
    if reply.status() != StatusCode::OK
        || reply.url().as_str() != url
        || reply
            .content_length()
            .is_some_and(|n| n as usize > MAX_DISCOVER_BYTES)
        || !content_type_is(&reply, "application/json")
    {
        return DiscoverOutcome::FallbackHealth;
    }
    let mut buf = Vec::new();
    let mut chunks = std::pin::pin!(reply.bytes_stream());
    while let Some(chunk) = chunks.next().await {
        let Ok(bytes) = chunk else {
            return DiscoverOutcome::Unreachable;
        };
        if buf.len().saturating_add(bytes.len()) > MAX_DISCOVER_BYTES {
            return DiscoverOutcome::FallbackHealth;
        }
        buf.extend_from_slice(&bytes);
    }
    match serde_json::from_slice::<DiscoverInfo>(&buf) {
        Ok(info) if info.osom => DiscoverOutcome::Found(info),
        _ => DiscoverOutcome::FallbackHealth,
    }
}

async fn answers_health(client: &Client, health: &str) -> Result<(), Miss> {
    let request = client.get(health).timeout(PROBE_TIMEOUT);
    #[cfg(target_arch = "wasm32")]
    let request = request.fetch_credentials_omit().fetch_cache_no_store();
    let Ok(reply) = request.send().await else {
        return Err(Miss::NoAnswer);
    };
    // Osom serves exactly two bytes, as text/plain. A login page, redirect
    // or a site's default index.html must never be offered as a gateway.
    let status = reply.status();
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return Err(Miss::Login);
    }
    if status.is_redirection() || reply.url().as_str() != health {
        return Err(Miss::Redirect);
    }
    if status != StatusCode::OK {
        return Err(Miss::Status(status.as_u16()));
    }
    if content_type_is(&reply, "text/html") {
        return Err(Miss::WebPage);
    }
    if reply.content_length().is_some_and(|n| n != 2) || !content_type_is(&reply, "text/plain") {
        return Err(Miss::NotOsom);
    }
    let mut expected = b"ok".as_slice();
    let mut chunks = std::pin::pin!(reply.bytes_stream());
    while let Some(chunk) = chunks.next().await {
        let Ok(bytes) = chunk else { return Err(Miss::NoAnswer) };
        let Some(rest) = expected.strip_prefix(bytes.as_ref()) else {
            return Err(Miss::NotOsom);
        };
        expected = rest;
    }
    if expected.is_empty() { Ok(()) } else { Err(Miss::NotOsom) }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn a_tailnet_host_is_a_magicdns_name_or_a_tailnet_address() {
        for host in ["home.tail0b.ts.net", "HOME.tail0b.TS.NET.", "100.64.0.1", "100.101.2.3", "[fd7a:115c:a1e0::1]"] {
            assert!(on_tailnet(host), "{host}");
        }
        for host in ["localhost", "127.0.0.1", "192.168.1.4", "100.128.0.1", "100.63.0.1", "example.com", "fd00::1"] {
            assert!(!on_tailnet(host), "{host}");
        }
    }

    #[test]
    fn a_host_is_named_by_its_machine_or_its_whole_address() {
        assert_eq!(short_host("box.tail0b.ts.net."), "box");
        assert_eq!(short_host("localhost"), "localhost");
        assert_eq!(short_host("127.0.0.1"), "127.0.0.1");
        assert_eq!(short_host("[fd7a:115c::1]"), "fd7a:115c::1");
    }

    fn found(url: &str, kind: GatewayKind, id: Option<&str>) -> DiscoveredGateway {
        DiscoveredGateway {
            url: url.into(),
            name: "studio".into(),
            kind,
            os: None,
            latency_ms: Some(5),
            paired: false,
            is_self: false,
            server_id: id.map(str::to_owned),
            also: Vec::new(),
            in_use: false,
        }
    }

    #[test]
    fn a_server_is_one_row_once_this_device_is_paired_with_it() {
        let host = found("http://studio.net.ts.net:8444", GatewayKind::Host, Some("a1"));
        let service = found("https://osom.net.ts.net", GatewayKind::Service, Some("a1"));
        let other = found("http://nas.net.ts.net:8444", GatewayKind::Host, Some("b2"));
        let paired = |g: &DiscoveredGateway| DiscoveredGateway { paired: true, ..g.clone() };

        // Unpaired, each address keeps its row: an id is public, and an
        // impostor claiming it must not take the real server's place.
        let mut list = Vec::new();
        merge_gateways(&mut list, [host.clone(), other.clone(), service.clone()]);
        assert_eq!(list.len(), 3);

        // The paired address is the row's, whichever answers first.
        for order in [[service.clone(), paired(&host)], [paired(&host), service.clone()]] {
            let mut list = Vec::new();
            merge_gateways(&mut list, order);
            assert_eq!(list.len(), 1);
            assert_eq!((list[0].url.as_str(), list[0].also.as_slice()), (host.url.as_str(), [service.url.clone()].as_slice()));
        }

        // An address answering again keeps its row's measurements and
        // learns the other addresses it brings.
        let mut list = vec![paired(&service)];
        add_gateway(&mut list, DiscoveredGateway { latency_ms: Some(90), also: vec![host.url.clone()], ..service.clone() });
        assert_eq!((list.len(), list[0].latency_ms), (1, Some(5)));
        assert_eq!(list[0].also, [host.url.clone()]);
        assert!(list[0].paired);

        // Servers older than the id each keep their row.
        let mut list = Vec::new();
        merge_gateways(&mut list, [paired(&found("http://a:8444", GatewayKind::Host, None)), found("https://b", GatewayKind::Service, None)]);
        assert_eq!(list.len(), 2);
    }

    #[tokio::test]
    async fn only_the_public_osom_health_response_identifies_a_gateway() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let health = format!("http://{}/_osom/health", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for (status, mime, framing, body) in [
                ("200 OK", "text/plain; charset=utf-8", "Content-Length: 2", "ok"),
                ("200 OK", "text/html", "Content-Length: 2", "ok"),
                ("200 OK", "text/plain", "Content-Length: 2", "no"),
                ("401 Unauthorized", "text/plain", "Content-Length: 2", "ok"),
                ("200 OK", "text/plain", "Transfer-Encoding: chunked", "1\r\no\r\n1\r\nk\r\n0\r\n\r\n"),
                ("200 OK", "text/plain", "Transfer-Encoding: chunked", "2\r\nok\r\n1\r\n!\r\n0\r\n\r\n"),
                ("302 Found", "text/plain", "Location: http://login.example/\r\nContent-Length: 0", ""),
                ("404 Not Found", "text/plain", "Content-Length: 9", "not found"),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(&socket).lines().map(|l| l.unwrap());
                assert_eq!(lines.next().unwrap(), "GET /_osom/health HTTP/1.1");
                for header in lines.take_while(|l| !l.is_empty()) {
                    let name = header.split(':').next().unwrap().to_ascii_lowercase();
                    assert!(!matches!(&*name, "authorization" | "cookie" | "x-pairing-code"));
                }
                write!(socket, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\n{framing}\r\nConnection: close\r\n\r\n{body}").unwrap();
            }
        });
        let client = discovery_client().unwrap();
        let expected = [
            Ok(()),
            Err(Miss::WebPage),
            Err(Miss::NotOsom),
            Err(Miss::Login),
            Ok(()),
            Err(Miss::NotOsom),
            Err(Miss::Redirect),
            Err(Miss::Status(404)),
        ];
        for want in expected {
            assert_eq!(answers_health(&client, &health).await, want);
        }
        server.join().unwrap();

        // A port nobody listens on.
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let nobody = format!("http://{closed}/_osom/health");
        assert_eq!(answers_health(&client, &nobody).await, Err(Miss::NoAnswer));
    }

    #[tokio::test]
    async fn fetch_discover_rejects_oversized_and_non_json_replies() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/_osom/discover", listener.local_addr().unwrap());
        let huge = format!("{{\"osom\":true,\"name\":\"{}\"}}", "a".repeat(MAX_DISCOVER_BYTES + 64));
        let server = std::thread::spawn(move || {
            for (mime, body) in [
                ("application/json; charset=utf-8", r#"{"osom":true,"name":"mac"}"#.to_string()),
                ("text/html", r#"{"osom":true,"name":"mac"}"#.to_string()),
                ("application/json", r#"{"osom":false,"name":"mac"}"#.to_string()),
                ("application/json", huge),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(&socket).lines().map(|l| l.unwrap());
                assert_eq!(lines.next().unwrap(), "GET /_osom/discover HTTP/1.1");
                for _ in lines.take_while(|l| !l.is_empty()) {}
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let client = Client::new();
        assert!(matches!(
            fetch_discover(&client, &url).await,
            DiscoverOutcome::Found(info) if info.name == "mac"
        ));
        assert!(matches!(fetch_discover(&client, &url).await, DiscoverOutcome::FallbackHealth));
        assert!(matches!(fetch_discover(&client, &url).await, DiscoverOutcome::FallbackHealth));
        assert!(matches!(fetch_discover(&client, &url).await, DiscoverOutcome::FallbackHealth));
        server.join().unwrap();
    }

    #[tokio::test]
    async fn probe_candidate_reads_discover_metadata_and_falls_back_to_health() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut lines = BufReader::new(&sock).lines().map(|l| l.unwrap());
            assert_eq!(lines.next().unwrap(), "GET /_osom/discover HTTP/1.1");
            for _ in lines.take_while(|l| !l.is_empty()) {}
            let body = r#"{"osom":true,"name":"studio-box","version":"0.4.0","gateway":"/_zeroclaw","id":"a1"}"#;
            write!(sock, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();

            let (mut sock, _) = listener.accept().unwrap();
            let mut lines = BufReader::new(&sock).lines().map(|l| l.unwrap());
            assert_eq!(lines.next().unwrap(), "GET /_osom/discover HTTP/1.1");
            for _ in lines.take_while(|l| !l.is_empty()) {}
            write!(sock, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();

            let (mut sock, _) = listener.accept().unwrap();
            let mut lines = BufReader::new(&sock).lines().map(|l| l.unwrap());
            assert_eq!(lines.next().unwrap(), "GET /_osom/health HTTP/1.1");
            for _ in lines.take_while(|l| !l.is_empty()) {}
            write!(sock, "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
        });

        let client = Client::new();
        let cand = Candidate {
            url: base.clone(),
            fallback_name: "fallback".into(),
            kind: GatewayKind::Host,
            os: Some("macOS".into()),
            is_self: false,
            priority: 1,
        };
        let first = probe_candidate(&client, cand.clone(), str::to_owned).await.unwrap();
        assert_eq!(first.name, "studio-box");
        assert_eq!(first.server_id.as_deref(), Some("a1"));
        assert!(first.latency_ms.is_some());

        let second = probe_candidate(&client, cand, str::to_owned).await.unwrap();
        assert_eq!(second.name, "fallback");
        assert_eq!(second.server_id, None);
        server.join().unwrap();
    }

    #[tokio::test]
    async fn fetch_discover_marks_connection_failure_unreachable_without_fallback() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let dead_addr = listener.local_addr().unwrap();
        drop(listener);
        let client = Client::new();
        let url = format!("http://{dead_addr}/_osom/discover");
        assert!(matches!(
            fetch_discover(&client, &url).await,
            DiscoverOutcome::Unreachable
        ));
    }
}
