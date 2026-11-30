//! The server puts itself on the tailnet when it starts: `tailscale serve`
//! sends `[tailscale] https_port` on this machine's MagicDNS name to the
//! address the server listens on, which is what the apps' Find on Tailscale
//! looks for. Tailscale keeps the mapping after the server stops; each start
//! sets it again.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::process::Stdio;
use std::time::Duration;

use osom_discovery::tailscale;

/// Have `tailscale serve` send HTTPS port `port` to `listen`. The address
/// the server is reachable at, or why it is not.
pub async fn expose(port: u16, listen: SocketAddr) -> Result<String, String> {
    let https = format!("--https={port}");
    // Earlier setups sent `/_zeroclaw` straight to ZeroClaw. The server
    // answers it now; a mapping left there would go around it.
    let _ = run(&["serve", &https, "--set-path=/_zeroclaw", "off"]).await;
    run(&["serve", "--bg", &https, "--set-path=/", &target(listen)]).await?;
    let host = run(&["status", "--json"])
        .await
        .ok()
        .and_then(|status| tailscale::parse_status(&status).ok())
        .and_then(|(_, peers)| peers.into_iter().find(|p| p.is_self))
        .map(|me| me.dns_name.trim_end_matches('.').to_owned())
        .filter(|name| !name.is_empty());
    Ok(match (host, port) {
        (Some(host), 443) => format!("https://{host}"),
        (Some(host), _) => format!("https://{host}:{port}"),
        (None, _) => format!("HTTPS port {port} of this machine"),
    })
}

/// Where Tailscale reaches the server: its address, on loopback when it
/// listens on every interface.
fn target(listen: SocketAddr) -> String {
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    format!("http://{}", SocketAddr::new(ip, listen.port()))
}

async fn run(args: &[&str]) -> Result<Vec<u8>, String> {
    let command = format!("tailscale {}", args.join(" "));
    // `tailscale serve` waits, printing a link, while Serve is off for the
    // tailnet.
    let output = tokio::time::timeout(
        Duration::from_secs(20),
        tailscale::cli()
            .args(args)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| format!("`{command}` did not finish; run it yourself to see why"))?
    .map_err(|e| format!("cannot run `{command}`: {e}"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let said = [output.stderr, output.stdout]
        .iter()
        .map(|b| String::from_utf8_lossy(b).split_whitespace().collect::<Vec<_>>().join(" "))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| format!("exit status {}", output.status));
    Err(format!("`{command}` failed: {said}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailscale_reaches_the_server_on_loopback_when_it_listens_everywhere() {
        let target = |listen: &str| target(listen.parse().expect("address"));
        assert_eq!(target("127.0.0.1:8445"), "http://127.0.0.1:8445");
        assert_eq!(target("0.0.0.0:8445"), "http://127.0.0.1:8445");
        assert_eq!(target("[::]:8445"), "http://[::1]:8445");
        assert_eq!(target("100.85.89.121:8445"), "http://100.85.89.121:8445");
    }
}
