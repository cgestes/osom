//! Client-side gateway discovery on top of `osom-discovery`:
//! wraps probes in `ws::io` (for Dioxus's executor), attaches local `paired`
//! status from the device's token store, and supplies platform hints (web site
//! origin, macOS/Linux Tailscale CLI, iOS MagicDNS + bundled/cached hints;
//! the bundled ones come from `osom-tailnet-hints` at install time).
pub use osom_discovery::{
    Checked, DiscoverInfo, DiscoveredGateway, GatewayKind, Miss, TailnetDiscovery, TailscaleState, merge_gateways,
    short_host, sort_checked, sort_gateways,
};

use crate::{Endpoints, Result, ZeroClaw, gateway_url, resolve_url, ws};
use osom_discovery::{Candidate, add_gateway, discovery_client, probe};

fn short_name_from_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.starts_with('/') {
        #[cfg(target_arch = "wasm32")]
        if let Some(host) = crate::browser_origin_host() {
            return short_host(host.rsplit_once(':').filter(|(_, port)| port.parse::<u16>().is_ok()).map_or(&host, |(h, _)| h));
        }
        return "This server".into();
    }
    reqwest::Url::parse(trimmed)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .map(|h| short_host(&h))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| trimmed.to_owned())
}

async fn probe_with_pairing(
    client: &reqwest::Client,
    candidate: Candidate,
) -> std::result::Result<DiscoveredGateway, Miss> {
    let client = client.clone();
    ws::io(async move {
        let mut gw = probe(&client, candidate, resolve_url).await?;
        gw.paired = Endpoints::has_token_for(&gw.url);
        Ok(gw)
    })
    .await
}

/// What to tell someone whose address did not answer as an Osom gateway.
pub fn miss_message(url: &str, miss: Miss) -> String {
    match miss {
        Miss::NoAnswer => format!("No answer from {url}. Check that its server is running and that this device can reach it (Tailscale on)."),
        Miss::Login => format!("{url} asks for a login, so it is not an Osom gateway. Check the address and port."),
        miss => format!(
            "{url} answered, but not as Osom ({}). Check the port, or add /_zeroclaw if the gateway sits behind a path.",
            miss.describe()
        ),
    }
}

/// Verify a single gateway URL (entered manually or already configured) by
/// probing `/_osom/discover`, falling back to `/_osom/health`.
pub async fn verify_gateway(raw: &str) -> Result<DiscoveredGateway> {
    let url = gateway_url(raw, cfg!(target_arch = "wasm32"))?.to_owned();
    let client = discovery_client()?;
    let candidate = Candidate {
        fallback_name: short_name_from_url(&url),
        kind: if url.starts_with('/') {
            GatewayKind::Site
        } else {
            GatewayKind::Saved
        },
        os: None,
        is_self: false,
        #[cfg(not(target_arch = "wasm32"))]
        priority: 0,
        url: url.clone(),
    };
    probe_with_pairing(&client, candidate)
        .await
        .map_err(|miss| miss_message(&url, miss))
}

/// Whether a scan here searches the tailnet: a browser sees it only
/// through a gateway it is paired with.
pub fn searches_tailnet(paired: bool) -> bool {
    paired || !cfg!(target_arch = "wasm32")
}

/// Discover reachable Osom gateways, calling `on_found` as each answers so
/// fast gateways show without waiting for slow ones. Each platform asks what
/// it can reach (`local`); the iPhone and the browser also ask the gateway
/// they are `paired` with what it sees on its tailnet (`refresh` skips its
/// short cache), at the same time. Rows at `current` are marked `in_use`.
pub async fn discover_stream<F>(
    current: &str,
    paired: Option<std::sync::Arc<ZeroClaw>>,
    refresh: bool,
    mut on_found: F,
) -> TailnetDiscovery
where
    F: FnMut(DiscoveredGateway),
{
    let using = Endpoints::new("", current, "");
    let in_use = |gw: &DiscoveredGateway| gw.urls().any(|address| using.uses_gateway(address));
    let mut found = |mut gw: DiscoveredGateway| {
        gw.in_use |= in_use(&gw);
        on_found(gw);
    };
    // The Mac sees the tailnet itself.
    let asked = paired.filter(|_| cfg!(any(target_os = "ios", target_arch = "wasm32")));
    let listing = async move {
        match asked {
            Some(zc) => Some(zc.tailnet_gateways(refresh).await),
            None => None,
        }
    };
    let (mut result, listed) = futures_util::future::join(local(current, &mut found), listing).await;
    match listed {
        Some(Ok(listed)) => {
            result.tailnet = result.tailnet.or(listed.tailnet);
            for c in listed.checked {
                if !result.checked.iter().any(|mine| mine.url == c.url) {
                    result.checked.push(c);
                }
            }
            for mut gw in listed.gateways {
                // The listing gateway marks itself: it is the one in use.
                gw.in_use = std::mem::take(&mut gw.is_self);
                found(gw.clone());
                add_gateway(&mut result.gateways, gw);
            }
        }
        // A browser has no other way to see the tailnet.
        Some(Err(why)) if cfg!(target_arch = "wasm32") => {
            result.state = TailscaleState::Unavailable;
            result.message = Some(why);
        }
        _ => {}
    }
    for gw in &mut result.gateways {
        gw.in_use |= in_use(gw);
    }
    sort_gateways(&mut result.gateways);
    sort_checked(&mut result.checked);
    result
}

/// What this device reaches by itself: its Tailscale peers and services.
#[cfg(not(target_arch = "wasm32"))]
async fn local(current: &str, on_found: &mut impl FnMut(DiscoveredGateway)) -> TailnetDiscovery {
    native::scan(current, on_found).await
}

/// A browser reaches only the site that serves the page by itself.
#[cfg(target_arch = "wasm32")]
async fn local(current: &str, _: &mut impl FnMut(DiscoveredGateway)) -> TailnetDiscovery {
    TailnetDiscovery { state: TailscaleState::Running, site: this_site(current).await, ..Default::default() }
}

/// The gateway of the site that serves this page, as its `config.json`
/// publishes it (what **Use this site** switches to; read once per page),
/// when the browser uses another one. Offered even when it does not answer
/// if the browser saved another gateway: it is the way back.
#[cfg(target_arch = "wasm32")]
async fn this_site(current: &str) -> Option<DiscoveredGateway> {
    thread_local! {
        static SITE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    }
    let site = match SITE.with_borrow(Clone::clone) {
        Some(site) => site,
        None => {
            let site = Endpoints::site_defaults().await.zeroclaw;
            SITE.set(Some(site.clone()));
            site
        }
    };
    if Endpoints::new("", &site, "").uses_gateway(current) {
        return None;
    }
    match verify_gateway(&site).await {
        Ok(row) => Some(DiscoveredGateway { kind: GatewayKind::Site, ..row }),
        Err(_) if Endpoints::load_saved().is_some() => Some(DiscoveredGateway {
            name: short_name_from_url(&site),
            kind: GatewayKind::Site,
            os: None,
            latency_ms: None,
            paired: Endpoints::has_token_for(&site),
            is_self: false,
            server_id: None,
            also: Vec::new(),
            in_use: false,
            url: site,
        }),
        Err(_) => None,
    }
}

/// The gateways a paired gateway listed, one row per address, each marked
/// paired as this device is, then joined again (`merge_gateways`): which
/// address of a server is its row depends on this device's pairings. An
/// address that is not a plain gateway URL is dropped.
pub(crate) fn regroup(listed: Vec<DiscoveredGateway>, paired: impl Fn(&str) -> bool) -> Vec<DiscoveredGateway> {
    let mut rows = Vec::new();
    for mut gw in listed {
        let also = std::mem::take(&mut gw.also);
        let addresses = std::iter::once((gw.url.clone(), gw.kind)).chain(also.into_iter().map(|url| (url, GatewayKind::Saved)));
        for (url, kind) in addresses {
            let Some(url) = crate::safe_external_gateway_url(&url) else { continue };
            rows.push(DiscoveredGateway { paired: paired(&url), url, kind, ..gw.clone() });
        }
    }
    let mut out = Vec::new();
    merge_gateways(&mut out, rows);
    out
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn save_cached_tailnet(discovery: &TailnetDiscovery) {
    let path = crate::config_dir().join("tailnet-cache.json");
    if let Ok(bytes) = serde_json::to_vec_pretty(discovery) {
        let _ = crate::spaces::write_atomic(&path, &bytes);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_cached_tailnet() -> Option<TailnetDiscovery> {
    let path = crate::config_dir().join("tailnet-cache.json");
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use futures_util::{StreamExt, stream};
    use osom_discovery::tailscale::{self, Plan};

    fn configured_gateway(raw: &str) -> Option<reqwest::Url> {
        let base = crate::gateway_url(raw, false).ok()?;
        reqwest::Url::parse(base).ok()
    }

    /// What this device reaches by itself: its Tailscale peers and services.
    pub(super) async fn scan(current: &str, on_found: &mut impl FnMut(DiscoveredGateway)) -> TailnetDiscovery {
        let (tailnet, state, message, candidates) = match candidates(current).await {
            Ok(plan) => (plan.tailnet, plan.state, plan.message, plan.candidates),
            Err((state, msg)) => return TailnetDiscovery { tailnet: None, state, message: Some(msg), ..Default::default() },
        };
        let Ok(client) = discovery_client() else {
            return TailnetDiscovery {
                tailnet,
                state,
                message: Some("Could not initialize HTTP client for discovery.".into()),
                ..Default::default()
            };
        };
        let (mut found, mut checked) = (Vec::new(), Vec::new());
        let mut probes = stream::iter(candidates)
            .map(|candidate| {
                let client = client.clone();
                async move {
                    let url = candidate.url.clone();
                    (url, probe_with_pairing(&client, candidate).await)
                }
            })
            .buffer_unordered(12);
        while let Some((url, result)) = probes.next().await {
            checked.push(Checked { url, miss: result.as_ref().err().copied() });
            if let Ok(gw) = result {
                on_found(gw.clone());
                add_gateway(&mut found, gw);
            }
        }
        sort_gateways(&mut found);
        sort_checked(&mut checked);
        TailnetDiscovery { tailnet, state, message, gateways: found, checked, site: None }
    }

    async fn candidates(
        current: &str,
    ) -> std::result::Result<Plan, (TailscaleState, String)> {
        let configured = configured_gateway(current);
        #[cfg(target_os = "ios")]
        let hints = ios_hints().await;
        #[cfg(not(target_os = "ios"))]
        let hints = ws::io(tailscale::cli_hints()).await;
        tailscale::build_plan(hints, configured)
    }

    #[cfg(target_os = "ios")]
    async fn ios_hints() -> std::result::Result<tailscale::TailnetHints, (TailscaleState, String)> {
        use std::time::Duration;

        let path = std::env::current_exe()
            .map_err(|e| (TailscaleState::Unavailable, e.to_string()))?
            .with_file_name("tailnet-hosts.json");
        let bundled: tailscale::BundledHints = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();

        let published = ws::io(async {
            tokio::time::timeout(Duration::from_secs(3), ws::blocking(osom_dns_name))
                .await
                .ok()
                .flatten()
        })
        .await;

        let mut peers: Vec<tailscale::PeerHint> = bundled
            .hosts
            .into_iter()
            .chain(published)
            .map(|dns_name| tailscale::PeerHint {
                host_name: tailscale::short_label(&dns_name, ""),
                dns_name,
                os: None,
                is_self: false,
                online: true,
            })
            .collect();

        let cached = load_cached_tailnet().map(cached_hints).unwrap_or_default();
        peers.extend(cached.peers);

        Ok(tailscale::TailnetHints {
            tailnet: cached.tailnet,
            peers,
            services: bundled.services,
            serve_urls: bundled.serve_urls,
            extra_urls: cached.extra_urls,
        })
    }

    /// What the last scan found, to check again: every HTTPS MagicDNS address
    /// of each gateway, its row's and its others (`also`).
    #[cfg(any(target_os = "ios", test))]
    pub(super) fn cached_hints(cached: TailnetDiscovery) -> tailscale::TailnetHints {
        let (mut peers, mut extra_urls) = (Vec::new(), Vec::new());
        for gw in cached.gateways {
            for (i, address) in gw.urls().enumerate() {
                let Some(url) = configured_gateway(address) else { continue };
                let Some(host) = url.host_str().filter(|h| url.scheme() == "https" && tailscale::magic_name(h).is_some()) else {
                    continue;
                };
                peers.push(tailscale::PeerHint {
                    dns_name: host.to_owned(),
                    host_name: gw.name.clone(),
                    os: gw.os.clone(),
                    is_self: false,
                    online: true,
                });
                // Only the row's own address is known to be of its kind.
                let kind = if i == 0 { gw.kind } else { GatewayKind::Saved };
                extra_urls.push((address.to_owned(), gw.name.clone(), kind, gw.os.clone()));
            }
        }
        tailscale::TailnetHints { tailnet: cached.tailnet, peers, extra_urls, ..Default::default() }
    }

    /// MagicDNS adds the active tailnet to the system search domains. Ask
    /// for the canonical name so HTTPS uses the name on the certificate.
    #[cfg(target_os = "ios")]
    fn osom_dns_name() -> Option<String> {
        use std::{ffi::CStr, ptr};
        // SAFETY: zero is a valid initial addrinfo hint. getaddrinfo owns the
        // returned list and its C strings until we free it after copying.
        unsafe {
            let mut hints: libc::addrinfo = std::mem::zeroed();
            hints.ai_flags = libc::AI_CANONNAME;
            hints.ai_socktype = libc::SOCK_STREAM;
            let mut first = ptr::null_mut();
            if libc::getaddrinfo(c"osom".as_ptr(), ptr::null(), &hints, &mut first) != 0
                || first.is_null()
            {
                return None;
            }
            let canonical = (*first).ai_canonname;
            let name = (!canonical.is_null())
                .then(|| CStr::from_ptr(canonical).to_string_lossy().into_owned());
            libc::freeaddrinfo(first);
            name
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn verify_gateway_reads_discover_metadata_and_falls_back_to_health() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(&socket).lines().map(|l| l.unwrap());
        assert_eq!(lines.next().unwrap(), "GET /_osom/discover HTTP/1.1");
        for _ in lines.take_while(|l| !l.is_empty()) {}
        let body = r#"{"osom":true,"name":"ctankerbook","version":"0.4.0","gateway":"/_zeroclaw"}"#;
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });

    crate::block_on(async {
        let verified = verify_gateway(&base).await.unwrap();
        assert_eq!(verified.name, "ctankerbook");
        assert!(verified.latency_ms.is_some());
    });
    server.join().unwrap();
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn a_gateway_checked_by_its_address_is_named_by_its_machine_or_its_whole_address() {
        assert_eq!(short_name_from_url("https://box.tail0b.ts.net:8444/"), "box");
        assert_eq!(short_name_from_url("http://127.0.0.1:18845"), "127.0.0.1");
    }

    fn row(url: &str, kind: GatewayKind, also: &[&str]) -> DiscoveredGateway {
        DiscoveredGateway {
            url: url.into(),
            name: "studio".into(),
            kind,
            os: Some("macOS".into()),
            latency_ms: Some(3),
            paired: false,
            is_self: false,
            server_id: Some("a1".into()),
            also: also.iter().map(|a| a.to_string()).collect(),
            in_use: false,
        }
    }

    #[test]
    fn a_listed_server_is_shown_at_the_address_this_device_paired_with() {
        let host = "https://studio.net.ts.net:8444";
        let service = "https://osom.net.ts.net";
        // The listing gateway put the Service first; this device paired the host.
        let listed = vec![row(service, GatewayKind::Service, &[host, "javascript:alert(1)"])];
        let shown = regroup(listed.clone(), |url| url == host);
        assert_eq!(shown.len(), 1);
        assert_eq!((shown[0].url.as_str(), shown[0].paired), (host, true));
        assert_eq!(shown[0].also, [service], "an address that is not a gateway URL is dropped");

        // Paired with neither: each address is its own row.
        assert_eq!(regroup(listed, |_| false).len(), 2);
    }

    #[test]
    fn an_iphone_checks_every_address_of_its_last_scan_again() {
        let cached = TailnetDiscovery {
            tailnet: Some("net.ts.net".into()),
            gateways: vec![row("https://osom.net.ts.net", GatewayKind::Service, &["https://box.net.ts.net:9444", "http://10.0.0.2:8444"])],
            ..Default::default()
        };
        let hints = native::cached_hints(cached);
        assert_eq!(hints.tailnet.as_deref(), Some("net.ts.net"));
        assert_eq!(hints.peers.iter().map(|p| p.dns_name.as_str()).collect::<Vec<_>>(), ["osom.net.ts.net", "box.net.ts.net"]);
        let kinds: Vec<_> = hints.extra_urls.iter().map(|(url, _, kind, _)| (url.as_str(), *kind)).collect();
        assert_eq!(kinds, [("https://osom.net.ts.net", GatewayKind::Service), ("https://box.net.ts.net:9444", GatewayKind::Saved)]);
    }
}
