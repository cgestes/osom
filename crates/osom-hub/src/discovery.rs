//! Client-side gateway discovery on top of `osom-discovery`:
//! wraps probes in `ws::io` (for Dioxus's executor), attaches local `paired`
//! status from the device's token store, and supplies platform hints (web site
//! origin, macOS/Linux Tailscale CLI, iOS MagicDNS + bundled/cached hints).
pub use osom_discovery::{
    Checked, DiscoverInfo, DiscoveredGateway, GatewayKind, Miss, TailnetDiscovery, TailscaleState, add_gateway,
    merge_gateways, sort_checked, sort_gateways,
};

use crate::{Endpoints, Result, gateway_url, resolve_url, ws};
use futures_util::{StreamExt, stream};
use osom_discovery::{Candidate, discovery_client, probe};

fn short_name_from_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.starts_with('/') {
        #[cfg(target_arch = "wasm32")]
        if let Some(host) = crate::browser_origin_host() {
            return host.split('.').next().unwrap_or(&host).to_owned();
        }
        return "This server".into();
    }
    reqwest::Url::parse(trimmed)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .map(|h| h.split('.').next().unwrap_or(&h).to_owned())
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

/// Discover reachable Osom gateways, invoking `on_found` as soon as each host
/// replies so fast gateways appear immediately without waiting for slow peers.
pub async fn discover_stream<F>(current: &str, mut on_found: F) -> TailnetDiscovery
where
    F: FnMut(DiscoveredGateway),
{
    #[cfg(target_arch = "wasm32")]
    let (tailnet, state, message, candidates) = {
        let _ = current;
        let site = Candidate {
            url: "/_zeroclaw".into(),
            fallback_name: short_name_from_url("/_zeroclaw"),
            kind: GatewayKind::Site,
            os: None,
            is_self: true,
        };
        (None, TailscaleState::Running, None, vec![site])
    };
    #[cfg(not(target_arch = "wasm32"))]
    let (tailnet, state, message, candidates) = match native::candidates(current).await {
        Ok(plan) => (plan.tailnet, plan.state, plan.message, plan.candidates),
        Err((state, msg)) => {
            return TailnetDiscovery {
                tailnet: None,
                state,
                message: Some(msg),
                ..Default::default()
            };
        }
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

    TailnetDiscovery {
        tailnet,
        state,
        message,
        gateways: found,
        checked,
    }
}

/// Return selectable gateway URLs. The browser can check the server that
/// hosts it. Native apps can also reach MagicDNS hosts directly.
pub async fn find_gateways(current: &str) -> Result<Vec<String>> {
    let result = discover_stream(current, |_| {}).await;
    if result.gateways.is_empty()
        && let Some(msg) = result.message
        && result.state != TailscaleState::Running
    {
        return Err(msg);
    }
    let mut urls: Vec<String> = result.gateways.into_iter().map(|g| g.url).collect();
    urls.sort();
    Ok(urls)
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
    use osom_discovery::tailscale::{self, Plan};

    fn configured_gateway(raw: &str) -> Option<reqwest::Url> {
        let base = crate::gateway_url(raw, false).ok()?;
        reqwest::Url::parse(base).ok()
    }

    pub(super) async fn candidates(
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
        use serde::Deserialize;
        use std::time::Duration;

        #[derive(Default, Deserialize)]
        struct BundledHints {
            #[serde(default)]
            hosts: Vec<String>,
            #[serde(default)]
            services: Vec<tailscale::ServiceHint>,
            #[serde(default)]
            serve_urls: Vec<(String, String)>,
        }

        let path = std::env::current_exe()
            .map_err(|e| (TailscaleState::Unavailable, e.to_string()))?
            .with_file_name("tailnet-hosts.json");
        let bundled: BundledHints = std::fs::read(path)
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
            })
            .collect();

        let mut extra_urls = Vec::new();
        let mut tailnet = None;
        if let Some(cached) = load_cached_tailnet() {
            tailnet = cached.tailnet;
            for gw in cached.gateways {
                if let Some(url) = configured_gateway(&gw.url)
                    && url.scheme() == "https"
                    && url.host_str().and_then(tailscale::magic_name).is_some()
                {
                    if let Some(host) = url.host_str() {
                        peers.push(tailscale::PeerHint {
                            dns_name: host.to_owned(),
                            host_name: gw.name.clone(),
                            os: gw.os.clone(),
                            is_self: false,
                        });
                    }
                    extra_urls.push((gw.url, gw.name, gw.kind, gw.os));
                }
            }
        }

        Ok(tailscale::TailnetHints {
            tailnet,
            peers,
            services: bundled.services,
            serve_urls: bundled.serve_urls,
            extra_urls,
        })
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
