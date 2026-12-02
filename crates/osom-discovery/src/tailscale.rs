//! Tailscale CLI queries (`status`, `service list`, `serve status`) and
//! deterministic candidate planning shared by `osom-hub` and `osom-server`.

use crate::{Candidate, GatewayKind, TailscaleState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

pub struct Plan {
    pub tailnet: Option<String>,
    pub state: TailscaleState,
    pub message: Option<String>,
    pub candidates: Vec<Candidate>,
}

#[derive(Clone, Default)]
pub struct PeerHint {
    pub dns_name: String,
    pub host_name: String,
    pub os: Option<String>,
    pub is_self: bool,
    /// Only online peers are checked. An iPhone is also given the offline
    /// ones at install time, since they may be on when it looks.
    pub online: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct ServiceHint {
    pub hostname: String,
    #[serde(default)]
    pub ports: Vec<String>,
}

#[derive(Default)]
pub struct TailnetHints {
    pub tailnet: Option<String>,
    pub peers: Vec<PeerHint>,
    pub services: Vec<ServiceHint>,
    pub serve_urls: Vec<(String, String)>,
    pub extra_urls: Vec<(String, String, GatewayKind, Option<String>)>,
}

/// The tailnet as the installing Mac sees it, bundled into the iPhone app
/// as `tailnet-hosts.json` (`scripts/install-osom-ios.sh`): iOS cannot run
/// the Tailscale CLI, so the phone checks these names itself.
#[derive(Default, Deserialize, Serialize)]
pub struct BundledHints {
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub services: Vec<ServiceHint>,
    #[serde(default)]
    pub serve_urls: Vec<(String, String)>,
}

impl From<TailnetHints> for BundledHints {
    fn from(hints: TailnetHints) -> Self {
        let mut hosts: Vec<String> =
            hints.peers.iter().filter_map(|p| magic_name(&p.dns_name)).map(str::to_owned).collect();
        hosts.sort();
        hosts.dedup();
        Self {
            hosts,
            services: hints.services.into_iter().filter(|s| magic_name(&s.hostname).is_some()).collect(),
            serve_urls: hints.serve_urls,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ServeStatus {
    #[serde(default)]
    web: BTreeMap<String, serde_json::Value>,
}

pub fn magic_name(host: &str) -> Option<&str> {
    let host = host.trim_end_matches('.');
    (host.ends_with(".ts.net")
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        }))
    .then_some(host)
}

pub fn short_label(dns: &str, host_name: &str) -> String {
    let trimmed = host_name.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    crate::short_host(dns)
}

pub fn parse_serve_urls(bytes: &[u8]) -> Vec<(String, String)> {
    let Ok(serve) = serde_json::from_slice::<ServeStatus>(bytes) else {
        return Vec::new();
    };
    serve
        .web
        .keys()
        .filter_map(|key| {
            let (raw_host, raw_port) = key.rsplit_once(':')?;
            let host = magic_name(raw_host)?;
            let port = raw_port.parse::<u16>().ok().filter(|&p| p > 0)?;
            let url = if port == 443 {
                format!("https://{host}")
            } else {
                format!("https://{host}:{port}")
            };
            Some((url, host.to_owned()))
        })
        .collect()
}

pub fn parse_status(
    bytes: &[u8],
) -> Result<(Option<String>, Vec<PeerHint>), (TailscaleState, String)> {
    #[derive(Deserialize)]
    struct Peer {
        #[serde(rename = "DNSName", default)]
        dns_name: String,
        #[serde(rename = "HostName", default)]
        host_name: String,
        #[serde(rename = "OS", default)]
        os: String,
        #[serde(rename = "Online", default)]
        online: bool,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Status {
        backend_state: String,
        current_tailnet: Option<Tailnet>,
        #[serde(rename = "Self")]
        this_device: Option<Peer>,
        peer: Option<BTreeMap<String, Peer>>,
    }
    #[derive(Deserialize)]
    struct Tailnet {
        #[serde(rename = "MagicDNSSuffix", default)]
        suffix: String,
    }

    let status: Status = serde_json::from_slice(bytes).map_err(|_| {
        (
            TailscaleState::Unavailable,
            "Could not read the device list from Tailscale.".into(),
        )
    })?;
    if status.backend_state != "Running" {
        return Err((
            TailscaleState::Stopped,
            "Connect Tailscale on this device, then try again.".into(),
        ));
    }
    let to_hint = |p: Peer, is_self: bool| PeerHint {
        online: p.online || is_self,
        dns_name: p.dns_name,
        host_name: p.host_name,
        os: (!p.os.trim().is_empty()).then(|| p.os.trim().to_owned()),
        is_self,
    };
    let tailnet = status
        .current_tailnet
        .map(|net| net.suffix)
        .filter(|s| !s.is_empty());
    let peers = status
        .this_device
        .into_iter()
        .map(|p| to_hint(p, true))
        .chain(
            status
                .peer
                .unwrap_or_default()
                .into_values()
                .map(|p| to_hint(p, false)),
        )
        .collect();
    Ok((tailnet, peers))
}

/// What Tailscale says of a device: whether it is on the tailnet now, and
/// when it was last seen there (RFC 3339), once it has gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerSeen {
    pub online: bool,
    pub last_seen: Option<String>,
}

/// The device at `host` (its MagicDNS name or one of its tailnet addresses)
/// in `tailscale status --json`: `Ok(None)` when no device of the tailnet
/// is at `host`, `Err` when Tailscale is not running on this device.
pub fn peer_seen(bytes: &[u8], host: &str) -> Result<Option<PeerSeen>, (TailscaleState, String)> {
    #[derive(Deserialize)]
    struct Peer {
        #[serde(rename = "DNSName", default)]
        dns_name: String,
        #[serde(rename = "TailscaleIPs", default)]
        ips: Option<Vec<String>>,
        #[serde(rename = "Online", default)]
        online: bool,
        #[serde(rename = "LastSeen", default)]
        last_seen: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Status {
        backend_state: String,
        #[serde(rename = "Self")]
        this_device: Option<Peer>,
        peer: Option<BTreeMap<String, Peer>>,
    }
    let status: Status = serde_json::from_slice(bytes)
        .map_err(|_| (TailscaleState::Unavailable, "Could not read the device list from Tailscale.".to_string()))?;
    if status.backend_state != "Running" {
        return Err((TailscaleState::Stopped, "Tailscale is not connected on this device.".into()));
    }
    let host = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.');
    let is = |p: &Peer| p.dns_name.trim_end_matches('.').eq_ignore_ascii_case(host) || p.ips.iter().flatten().any(|ip| ip == host);
    if status.this_device.as_ref().is_some_and(is) {
        return Ok(Some(PeerSeen { online: true, last_seen: None }));
    }
    Ok(status.peer.unwrap_or_default().into_values().find(is).map(|p| PeerSeen {
        online: p.online,
        // The zero time: Tailscale has not seen it go.
        last_seen: p.last_seen.filter(|t| !t.starts_with("0001-")),
    }))
}

/// [`peer_seen`], asking this device's Tailscale.
#[cfg(not(target_os = "ios"))]
pub async fn seen(host: &str) -> Result<Option<PeerSeen>, (TailscaleState, String)> {
    peer_seen(&tailscale_cli(&["status", "--json"]).await?, host)
}

fn insert_candidate(map: &mut HashMap<String, Candidate>, candidate: Candidate) {
    if map
        .get(&candidate.url)
        .is_some_and(|existing| existing.priority <= candidate.priority)
    {
        return;
    }
    map.insert(candidate.url.clone(), candidate);
}

fn insert_default_ports(
    map: &mut HashMap<String, Candidate>,
    host: &str,
    fallback_name: &str,
    kind: GatewayKind,
    os: Option<String>,
    is_self: bool,
    priority: u8,
) {
    for url in [format!("https://{host}"), format!("https://{host}:8444")] {
        insert_candidate(
            map,
            Candidate {
                url,
                fallback_name: fallback_name.to_owned(),
                kind,
                os: os.clone(),
                is_self,
                priority,
            },
        );
    }
}

fn add_serve_urls(
    map: &mut HashMap<String, Candidate>,
    serve_urls: Vec<(String, String)>,
    self_peer: Option<&PeerHint>,
) {
    let self_dns = self_peer
        .and_then(|p| magic_name(&p.dns_name))
        .map(str::to_ascii_lowercase);
    for (url, host) in serve_urls {
        let is_self = self_dns
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(&host));
        let fallback_name = self_peer
            .filter(|_| is_self)
            .map(|p| short_label(&p.dns_name, &p.host_name))
            .unwrap_or_else(|| short_label(&host, ""));
        insert_candidate(
            map,
            Candidate {
                url,
                fallback_name,
                kind: GatewayKind::Host,
                os: self_peer.filter(|_| is_self).and_then(|p| p.os.clone()),
                is_self,
                priority: 0,
            },
        );
    }
}

fn add_services(map: &mut HashMap<String, Candidate>, services: Vec<ServiceHint>) {
    for service in services {
        let Some(host) = magic_name(&service.hostname) else {
            continue;
        };
        let osom = host.starts_with("osom.") || host.starts_with("osom-");
        for entry in service.ports {
            let Ok(port) = entry.strip_prefix("tcp:").unwrap_or(&entry).parse::<u16>() else {
                continue;
            };
            let url = if port == 443 {
                format!("https://{host}")
            } else if port == 8444 || (osom && port > 0) {
                format!("https://{host}:{port}")
            } else {
                continue;
            };
            insert_candidate(
                map,
                Candidate {
                    url,
                    fallback_name: short_label(host, ""),
                    kind: GatewayKind::Service,
                    os: None,
                    is_self: false,
                    priority: if osom { 1 } else { 2 },
                },
            );
        }
    }
}

fn add_configured(map: &mut HashMap<String, Candidate>, url: reqwest::Url) {
    if let Some(host) = url.host_str().and_then(magic_name) {
        let name = short_label(host, "");
        insert_default_ports(map, host, &name, GatewayKind::Host, None, false, 2);
    }
    let base = url.as_str().trim_end_matches('/');
    if let Some(origin) = base.strip_suffix("/_zeroclaw") {
        map.remove(origin);
    }
    let fallback_name = url
        .host_str()
        .map(|h| short_label(h, ""))
        .unwrap_or_else(|| base.to_owned());
    insert_candidate(
        map,
        Candidate {
            url: base.to_owned(),
            fallback_name,
            kind: GatewayKind::Saved,
            os: None,
            is_self: false,
            priority: 0,
        },
    );
}

pub fn build_plan(
    hints_res: Result<TailnetHints, (TailscaleState, String)>,
    configured: Option<reqwest::Url>,
) -> Result<Plan, (TailscaleState, String)> {
    let configured = configured.filter(|url| {
        url.scheme() == "https" && url.host_str().and_then(magic_name).is_some()
    });
    let (hints, state, message) = match hints_res {
        Ok(h) => (h, TailscaleState::Running, None),
        Err((st, msg)) if configured.is_some() => (TailnetHints::default(), st, Some(msg)),
        Err(err) => return Err(err),
    };

    let mut map = HashMap::new();
    let self_peer = hints.peers.iter().find(|p| p.is_self).cloned();
    add_serve_urls(&mut map, hints.serve_urls, self_peer.as_ref());

    for (url, name, kind, os) in hints.extra_urls {
        insert_candidate(
            &mut map,
            Candidate { url, fallback_name: name, kind, os, is_self: false, priority: 1 },
        );
    }

    add_services(&mut map, hints.services);

    if let Some(ref suffix) = hints.tailnet
        && !suffix.is_empty()
    {
        let host = format!("osom.{}", suffix.trim_matches('.'));
        if let Some(valid) = magic_name(&host) {
            insert_default_ports(&mut map, valid, "osom", GatewayKind::Service, None, false, 1);
        }
    }

    for peer in hints.peers.into_iter().filter(|p| p.online) {
        if let Some(host) = magic_name(&peer.dns_name) {
            let name = short_label(host, &peer.host_name);
            let priority = if peer.is_self { 1 } else { 3 };
            insert_default_ports(&mut map, host, &name, GatewayKind::Host, peer.os, peer.is_self, priority);
        }
    }

    if let Some(url) = configured {
        add_configured(&mut map, url);
    }

    #[cfg(target_os = "ios")]
    if map.is_empty() {
        return Err((
            TailscaleState::Stopped,
            "No Osom host found. Connect Tailscale or enter a gateway URL.".into(),
        ));
    }

    let mut candidates: Vec<_> = map.into_values().collect();
    candidates.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.url.cmp(&b.url)));

    Ok(Plan {
        tailnet: hints.tailnet,
        state,
        message,
        candidates,
    })
}

/// The Tailscale CLI, also where an app launched from the Finder has no
/// shell `PATH`.
#[cfg(not(target_os = "ios"))]
pub fn cli() -> tokio::process::Command {
    #[cfg(target_os = "macos")]
    {
        let app_cli = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
        if std::path::Path::new(app_cli).is_file() {
            let mut cli = tokio::process::Command::new(app_cli);
            cli.env("TAILSCALE_BE_CLI", "1");
            return cli;
        }
    }
    tokio::process::Command::new("tailscale")
}

#[cfg(not(target_os = "ios"))]
async fn tailscale_cli(args: &'static [&'static str]) -> Result<Vec<u8>, (TailscaleState, String)> {
    use std::time::Duration;

    let mut cli = cli();
    let output = tokio::time::timeout(
        Duration::from_secs(5),
        cli.args(args).kill_on_drop(true).output(),
    )
    .await
    .map_err(|_| {
        (
            TailscaleState::Unavailable,
            "Tailscale took too long to respond. Try again.".into(),
        )
    })?
    .map_err(|_| {
        (
            TailscaleState::Unavailable,
            "Could not open the Tailscale CLI. Open Tailscale or enter a gateway URL.".into(),
        )
    })?;
    if !output.status.success() {
        return Err((
            TailscaleState::Stopped,
            "Could not read Tailscale status. Connect Tailscale and try again.".into(),
        ));
    }
    Ok(output.stdout)
}

#[cfg(not(target_os = "ios"))]
pub async fn cli_hints() -> Result<TailnetHints, (TailscaleState, String)> {
    let (status, services, serve) = futures_util::future::join3(
        tailscale_cli(&["status", "--json"]),
        tailscale_cli(&["service", "list", "--json"]),
        tailscale_cli(&["serve", "status", "--json"]),
    )
    .await;
    let (tailnet, peers) = parse_status(&status?)?;
    Ok(TailnetHints {
        tailnet,
        peers,
        services: services
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default(),
        serve_urls: serve
            .ok()
            .map(|bytes| parse_serve_urls(&bytes))
            .unwrap_or_default(),
        extra_urls: Vec::new(),
    })
}

/// Discover all reachable Osom gateways on this machine's tailnet (used by `osom-server`).
#[cfg(not(target_os = "ios"))]
pub async fn discover_tailnet() -> crate::TailnetDiscovery {
    use crate::{Checked, TailnetDiscovery, add_gateway, discovery_client, probe, sort_checked, sort_gateways};
    use futures_util::{StreamExt, stream};

    let plan = match build_plan(cli_hints().await, None) {
        Ok(p) => p,
        Err((state, message)) => {
            return TailnetDiscovery {
                tailnet: None,
                state,
                message: Some(message),
                ..Default::default()
            };
        }
    };
    let Ok(client) = discovery_client() else {
        return TailnetDiscovery {
            tailnet: plan.tailnet,
            state: plan.state,
            message: Some("Could not initialize HTTP client for discovery.".into()),
            ..Default::default()
        };
    };
    let results: Vec<_> = stream::iter(plan.candidates)
        .map(|c| {
            let client = client.clone();
            async move {
                let url = c.url.clone();
                (url, probe(&client, c, str::to_owned).await)
            }
        })
        .buffer_unordered(12)
        .collect()
        .await;
    let (mut gateways, mut checked) = (Vec::new(), Vec::new());
    for (url, result) in results {
        checked.push(Checked { url, miss: result.as_ref().err().copied() });
        if let Ok(gateway) = result {
            add_gateway(&mut gateways, gateway);
        }
    }
    sort_gateways(&mut gateways);
    sort_checked(&mut checked);
    TailnetDiscovery {
        tailnet: plan.tailnet,
        state: plan.state,
        message: plan.message,
        gateways,
        checked,
        site: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gateway_is_found_on_the_tailnet_by_its_name_or_address() {
        let status = br#"{"BackendState":"Running","Self":{"DNSName":"mac.net.ts.net.","TailscaleIPs":["100.64.0.2"]},"Peer":{
          "1":{"DNSName":"home.net.ts.net.","TailscaleIPs":["100.64.0.9","fd7a:115c:a1e0::9"],"Online":false,"LastSeen":"2026-12-02T08:00:00Z"},
          "2":{"DNSName":"nas.net.ts.net.","Online":true,"LastSeen":"0001-01-01T00:00:00Z"}}}"#;
        let away = Some(PeerSeen { online: false, last_seen: Some("2026-12-02T08:00:00Z".into()) });
        assert_eq!(peer_seen(status, "HOME.net.ts.net").unwrap(), away);
        assert_eq!(peer_seen(status, "100.64.0.9").unwrap(), away);
        assert_eq!(peer_seen(status, "[fd7a:115c:a1e0::9]").unwrap(), away);
        assert_eq!(peer_seen(status, "nas.net.ts.net.").unwrap(), Some(PeerSeen { online: true, last_seen: None }));
        assert_eq!(peer_seen(status, "mac.net.ts.net").unwrap(), Some(PeerSeen { online: true, last_seen: None }));
        assert_eq!(peer_seen(status, "gone.net.ts.net").unwrap(), None);
        let stopped = peer_seen(br#"{"BackendState":"Stopped"}"#, "home.net.ts.net").unwrap_err();
        assert_eq!(stopped.0, TailscaleState::Stopped);
    }

    #[test]
    fn a_known_gateway_can_still_be_checked_when_tailscale_cannot_list_peers() {
        let unavailable = || Err((TailscaleState::Unavailable, "Tailscale unavailable".to_string()));
        let url = reqwest::Url::parse("https://mac.net.ts.net:9443").unwrap();
        let plan = build_plan(unavailable(), Some(url)).unwrap();
        assert!(plan.candidates.iter().any(|c| c.url == "https://mac.net.ts.net:9443"));
        assert_eq!(plan.state, TailscaleState::Unavailable);
        assert!(build_plan(unavailable(), None).is_err());
    }

    #[test]
    fn only_online_magicdns_hosts_serve_urls_and_configured_gateway_are_candidates() {
        let status = br#"{"BackendState":"Running","CurrentTailnet":{"MagicDNSSuffix":"net.ts.net"},"Self":{"DNSName":"mac.net.ts.net.","HostName":"mac","OS":"macOS"},"Peer":{
          "1":{"DNSName":"home.net.ts.net.","HostName":"home","OS":"linux","Online":true},
          "2":{"DNSName":"down.net.ts.net.","HostName":"down","Online":false},
          "3":{"DNSName":"home.net.ts.net.","HostName":"home","Online":true},
          "4":{"DNSName":"bad/path.ts.net","Online":true}}}"#;
        let (tailnet, peers) = parse_status(status).unwrap();
        let serve_urls = parse_serve_urls(br#"{"Web":{"mac.net.ts.net:9444":{},"bad.example:443":{}}}"#);
        let plan = build_plan(
            Ok(TailnetHints {
                tailnet,
                peers,
                serve_urls,
                ..Default::default()
            }),
            Some(reqwest::Url::parse("https://home.net.ts.net:9443/_zeroclaw").unwrap()),
        )
        .unwrap();
        assert_eq!(plan.candidates[0].url, "https://home.net.ts.net:9443/_zeroclaw");
        let mut urls: Vec<_> = plan.candidates.into_iter().map(|c| c.url).collect();
        urls.sort();
        assert_eq!(
            urls,
            [
                "https://home.net.ts.net",
                "https://home.net.ts.net:8444",
                "https://home.net.ts.net:9443/_zeroclaw",
                "https://mac.net.ts.net",
                "https://mac.net.ts.net:8444",
                "https://mac.net.ts.net:9444",
                "https://osom.net.ts.net",
                "https://osom.net.ts.net:8444",
            ]
        );
        assert!(parse_status(br#"{"BackendState":"Stopped","Peer":null}"#).is_err());
        assert!(parse_status(br#"{"BackendState":"Running","Peer":null}"#).unwrap().1.is_empty());
        assert!(
            build_plan(
                Ok(TailnetHints::default()),
                Some(reqwest::Url::parse("https://other.example/").unwrap())
            )
            .unwrap()
            .candidates
            .is_empty()
        );
        let services: Vec<ServiceHint> = serde_json::from_slice(
            br#"[
                {"Hostname":"osom-work.net.ts.net","Ports":["tcp:9443","udp:9000","tcp:8000-8999"]},
                {"Hostname":"db.net.ts.net","Ports":["tcp:5432"]}]"#,
        )
        .unwrap();
        let plan = build_plan(Ok(TailnetHints { services, ..Default::default() }), None).unwrap();
        assert_eq!(
            plan.candidates.into_iter().map(|c| c.url).collect::<Vec<_>>(),
            ["https://osom-work.net.ts.net:9443"]
        );
    }

    #[test]
    fn an_iphone_is_given_every_magicdns_host_offline_ones_too() {
        let status = br#"{"BackendState":"Running","Self":{"DNSName":"mac.net.ts.net.","HostName":"mac"},"Peer":{
          "1":{"DNSName":"home.net.ts.net.","Online":true},
          "2":{"DNSName":"down.net.ts.net.","Online":false},
          "3":{"DNSName":"home.net.ts.net.","Online":true},
          "4":{"DNSName":"bad/path.ts.net","Online":true}}}"#;
        let (tailnet, peers) = parse_status(status).unwrap();
        let services = serde_json::from_slice(
            br#"[{"Hostname":"osom.net.ts.net","Ports":["tcp:443"]},{"Hostname":"db.example","Ports":["tcp:5432"]}]"#,
        )
        .unwrap();
        let serve_urls = vec![("https://mac.net.ts.net:9444".into(), "mac.net.ts.net".into())];
        let bundled = BundledHints::from(TailnetHints { tailnet, peers, services, serve_urls, ..Default::default() });
        assert_eq!(bundled.hosts, ["down.net.ts.net", "home.net.ts.net", "mac.net.ts.net"]);
        assert_eq!(bundled.services.iter().map(|s| s.hostname.as_str()).collect::<Vec<_>>(), ["osom.net.ts.net"]);

        // The JSON the iPhone app reads back.
        let json = serde_json::to_value(&bundled).unwrap();
        assert_eq!(json["services"][0]["Hostname"], "osom.net.ts.net");
        assert_eq!(json["serve_urls"][0][0], "https://mac.net.ts.net:9444");
        let read: BundledHints = serde_json::from_value(json).unwrap();
        assert_eq!(read.hosts, bundled.hosts);
    }
}
