//! User-initiated gateway lookup. A peer is a candidate until Osom's public
//! health endpoint answers from that address. Pairing happens separately.
use crate::{Result, resolve_url, ws};
use futures_util::{StreamExt, stream};
use reqwest::{Client, StatusCode};
use std::time::Duration;

/// Return selectable gateway URLs. The browser can check the server that
/// hosts it. Native apps can also reach MagicDNS hosts directly.
pub async fn find_gateways(current: &str) -> Result<Vec<String>> {
    #[cfg(target_arch = "wasm32")]
    let candidates = {
        let _ = current;
        vec!["/_zeroclaw".to_string()]
    };
    #[cfg(not(target_arch = "wasm32"))]
    let candidates = native::candidates(current).await?;

    #[cfg(not(target_arch = "wasm32"))]
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    #[cfg(target_arch = "wasm32")]
    let client = Client::new();

    let mut found: Vec<_> = stream::iter(candidates)
        .map(|gateway| {
            let client = client.clone();
            let base = gateway.strip_suffix("/_zeroclaw").unwrap_or(&gateway);
            let health = resolve_url(&format!("{base}/_osom/health"));
            ws::io(async move { answers(&client, &health).await.then_some(gateway) })
        })
        .buffer_unordered(8)
        .filter_map(|gateway| async { gateway })
        .collect()
        .await;
    found.sort();
    Ok(found)
}

async fn answers(client: &Client, health: &str) -> bool {
    let request = client.get(health).timeout(Duration::from_secs(3));
    #[cfg(target_arch = "wasm32")]
    let request = request.fetch_credentials_omit().fetch_cache_no_store();
    let Ok(reply) = request.send().await else {
        return false;
    };
    // Osom serves exactly two bytes, as text/plain. A login page, redirect
    // or a site's default index.html must never be offered as a gateway.
    if reply.status() != StatusCode::OK
        || reply.url().as_str() != health
        || reply.content_length().is_some_and(|n| n != 2)
        || !reply
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(';').next() == Some("text/plain"))
    {
        return false;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut reply = reply;
        let mut count = 0;
        loop {
            match reply.chunk().await {
                Ok(Some(bytes)) if b"ok"[count..].starts_with(&bytes) => count += bytes.len(),
                Ok(None) => return count == 2,
                _ => return false,
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    reply.bytes().await.is_ok_and(|body| body.as_ref() == b"ok")
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn only_the_public_osom_health_response_identifies_a_gateway() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let health = format!("http://{}/_osom/health", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for (status, mime, body) in [
            ("200 OK", "text/plain; charset=utf-8", "ok"),
            ("200 OK", "text/html", "ok"),
            ("200 OK", "text/plain", "no"),
            ("401 Unauthorized", "text/plain", "ok"),
        ] {
            let (mut socket, _) = listener.accept().unwrap();
            let mut lines = BufReader::new(&socket).lines().map(|l| l.unwrap());
            assert_eq!(lines.next().unwrap(), "GET /_osom/health HTTP/1.1");
            for header in lines.take_while(|l| !l.is_empty()) {
                let name = header.split(':').next().unwrap().to_ascii_lowercase();
                assert!(!matches!(
                    &*name,
                    "authorization" | "cookie" | "x-pairing-code"
                ));
            }
            write!(socket, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{body}").unwrap();
        }
    });
    crate::block_on(async {
        let client = Client::new();
        for expected in [true, false, false, false] {
            assert_eq!(answers(&client, &health).await, expected);
        }
    });
    server.join().unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use serde::Deserialize;
    use std::collections::BTreeSet;

    #[derive(Default, Deserialize)]
    struct Hints {
        hosts: Vec<String>,
        services: Vec<Service>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Service {
        hostname: String,
        #[serde(default)]
        ports: Vec<String>,
    }

    fn magic_name(host: &str) -> Option<&str> {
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

    fn candidate_urls(hints: Hints, current: &str) -> BTreeSet<String> {
        let mut urls = BTreeSet::new();
        for service in hints.services {
            let Some(host) = magic_name(&service.hostname) else {
                continue;
            };
            let osom = host.starts_with("osom.") || host.starts_with("osom-");
            for entry in service.ports {
                let Ok(port) = entry.strip_prefix("tcp:").unwrap_or(&entry).parse::<u16>() else {
                    continue;
                };
                if port == 443 {
                    urls.insert(format!("https://{host}"));
                } else if port == 8444 || (osom && port > 0) {
                    urls.insert(format!("https://{host}:{port}"));
                }
            }
        }
        for host in hints.hosts.iter().filter_map(|h| magic_name(h)) {
            urls.insert(format!("https://{host}"));
            urls.insert(format!("https://{host}:8444"));
        }
        // A saved MagicDNS gateway can use a custom HTTPS port or path.
        if let Ok(raw) = crate::gateway_url(current, false)
            && let Ok(url) = reqwest::Url::parse(raw)
            && url.scheme() == "https"
            && let Some(host) = url.host_str().and_then(magic_name)
        {
            urls.insert(format!("https://{host}"));
            urls.insert(format!("https://{host}:8444"));
            let base = url.as_str().trim_end_matches('/');
            if let Some(origin) = base.strip_suffix("/_zeroclaw") {
                urls.remove(origin);
            }
            urls.insert(base.to_owned());
        }
        urls
    }

    pub(super) async fn candidates(current: &str) -> Result<BTreeSet<String>> {
        candidates_from(hints().await, current)
    }

    fn candidates_from(hints: Result<Hints>, current: &str) -> Result<BTreeSet<String>> {
        let urls = match hints {
            Ok(hints) => candidate_urls(hints, current),
            Err(error) => {
                let configured = candidate_urls(Hints::default(), current);
                if configured.is_empty() {
                    return Err(error);
                }
                configured
            }
        };
        #[cfg(target_os = "ios")]
        if urls.is_empty() {
            return Err("No Osom host found. Connect Tailscale or enter a gateway URL.".into());
        }
        Ok(urls)
    }

    #[test]
    fn a_known_gateway_can_still_be_checked_when_tailscale_cannot_list_peers() {
        let unavailable = || Err("Tailscale unavailable".to_string());
        let urls = candidates_from(unavailable(), "https://mac.net.ts.net:9443").unwrap();
        assert!(urls.contains("https://mac.net.ts.net:9443"));
        assert_eq!(
            candidates_from(unavailable(), ""),
            Err("Tailscale unavailable".into())
        );
    }

    #[cfg(target_os = "ios")]
    async fn hints() -> Result<Hints> {
        let path = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("tailnet-hosts.json");
        let mut hints: Hints = std::fs::read(path)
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
        hints.hosts.extend(published);
        Ok(hints)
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

    #[cfg(not(target_os = "ios"))]
    async fn hints() -> Result<Hints> {
        let (status, services) = futures_util::future::join(
            tailscale(&["status", "--json"]),
            tailscale(&["service", "list", "--json"]),
        )
        .await;
        // Older clients still publish per-device Serve URLs, but have no
        // "service list" command for separately named Tailscale Services.
        Ok(Hints {
            hosts: online_hosts(&status?)?,
            services: services
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default(),
        })
    }

    #[cfg(not(target_os = "ios"))]
    async fn tailscale(args: &'static [&'static str]) -> Result<Vec<u8>> {
        ws::io(async move {
            use tokio::process::Command;
            let mut cli = Command::new("tailscale");
            #[cfg(target_os = "macos")]
            {
                // Finder-launched apps do not inherit a shell's PATH.
                let app_cli = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
                if std::path::Path::new(app_cli).is_file() {
                    cli = Command::new(app_cli);
                    cli.env("TAILSCALE_BE_CLI", "1");
                }
            }
            let output = tokio::time::timeout(
                Duration::from_secs(5),
                cli.args(args).kill_on_drop(true).output(),
            )
            .await
            .map_err(|_| "Tailscale took too long to respond. Try again.")?
            .map_err(
                |_| "Could not open the Tailscale CLI. Open Tailscale or enter a gateway URL.",
            )?;
            if !output.status.success() {
                return Err(
                    "Could not read Tailscale status. Connect Tailscale and try again.".into(),
                );
            }
            Ok(output.stdout)
        })
        .await
    }

    #[cfg(not(target_os = "ios"))]
    fn online_hosts(bytes: &[u8]) -> Result<Vec<String>> {
        use std::collections::BTreeMap;

        #[derive(Deserialize)]
        struct Peer {
            #[serde(rename = "DNSName", default)]
            dns_name: String,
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
            #[serde(rename = "MagicDNSSuffix")]
            suffix: String,
        }
        let status: Status = serde_json::from_slice(bytes)
            .map_err(|_| "Could not read the device list from Tailscale.")?;
        if status.backend_state != "Running" {
            return Err("Connect Tailscale on this device, then try again.".into());
        }
        Ok(status
            .this_device
            .into_iter()
            .chain(
                status
                    .peer
                    .unwrap_or_default()
                    .into_values()
                    .filter(|p| p.online),
            )
            .map(|p| p.dns_name)
            .chain(
                status
                    .current_tailnet
                    .map(|net| format!("osom.{}", net.suffix)),
            )
            .collect())
    }

    #[cfg(all(test, not(target_os = "ios")))]
    #[test]
    fn only_online_magicdns_hosts_and_the_configured_gateway_are_candidates() {
        let status = br#"{"BackendState":"Running","Self":{"DNSName":"mac.net.ts.net."},"Peer":{
          "1":{"DNSName":"home.net.ts.net.","Online":true},"2":{"DNSName":"down.net.ts.net.","Online":false},
          "3":{"DNSName":"home.net.ts.net.","Online":true},"4":{"DNSName":"bad/path.ts.net","Online":true}}}"#;
        let urls = candidate_urls(
            Hints {
                hosts: online_hosts(status).unwrap(),
                ..Default::default()
            },
            "https://home.net.ts.net:9443/_zeroclaw",
        );
        assert_eq!(
            urls.into_iter().collect::<Vec<_>>(),
            [
                "https://home.net.ts.net",
                "https://home.net.ts.net:8444",
                "https://home.net.ts.net:9443/_zeroclaw",
                "https://mac.net.ts.net",
                "https://mac.net.ts.net:8444",
            ]
        );
        assert!(online_hosts(br#"{"BackendState":"Stopped","Peer":null}"#).is_err());
        assert!(
            online_hosts(br#"{"BackendState":"Running","Peer":null}"#)
                .unwrap()
                .is_empty()
        );
        assert!(candidate_urls(Hints::default(), "https://other.example/").is_empty());
        let advertised = br#"{"hosts": [], "services": [
            {"Hostname":"osom-work.net.ts.net","Ports":["tcp:9443","udp:9000","tcp:8000-8999"]},
            {"Hostname":"db.net.ts.net","Ports":["tcp:5432"]}]}"#;
        assert_eq!(
            candidate_urls(serde_json::from_slice(advertised).unwrap(), "")
                .into_iter()
                .collect::<Vec<_>>(),
            ["https://osom-work.net.ts.net:9443"]
        );
    }
}
