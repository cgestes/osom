//! Discovery metadata (`/_osom/discover`) and authenticated Tailscale gateway
//! discovery (`GET /api/tailnet/gateways`) for browser and mobile clients.

use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use osom_discovery::{DiscoverInfo, TailnetDiscovery, tailscale};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::AppState;
use crate::config::ServerConfig;

const CACHE_TTL: Duration = Duration::from_secs(15);

#[derive(Clone, Default)]
pub struct TailnetCache {
    inner: Arc<Mutex<Option<(Instant, TailnetDiscovery)>>>,
    id: Arc<OnceLock<String>>,
}

#[derive(Debug, Deserialize, Default)]
pub struct GatewaysQuery {
    #[serde(default)]
    pub refresh: bool,
}

fn no_store_json<T: Serialize>(value: T) -> Response {
    let mut r = (StatusCode::OK, Json(value)).into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// Human-readable server display name: `ServerConfig::name` when set, else the
/// host's short hostname.
pub fn server_name(config: &ServerConfig) -> String {
    if let Some(name) = config.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return name.to_owned();
    }
    host_short_name().to_owned()
}

fn host_short_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        std::process::Command::new("hostname")
            .arg("-s")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().trim_end_matches(".local").to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "osom".into())
    })
}

/// This server's id, the same whichever address a client reaches it at:
/// it says nothing about the server but that two addresses are one. Read
/// once (`main` asks before serving) from `<ZeroClaw dir>/osom/server-id`.
pub fn server_id(state: &AppState) -> String {
    state
        .tailnet
        .id
        .get_or_init(|| kept_id(&state.config.get().zeroclaw.dir().join("osom"), &machine()))
        .clone()
}

/// The id kept in `dir/server-id`, or a new random one. The file names the
/// machine it was made on: a copy of the folder on another one (rsync, a
/// restored backup, a cloned VM) makes its own id there. Git ignores it, so
/// a server cloned from a pushed folder does too.
fn kept_id(dir: &Path, machine: &str) -> String {
    let path = dir.join("server-id");
    let kept = std::fs::read_to_string(&path).unwrap_or_default();
    if let Some((id, on)) = kept.trim().split_once(' ')
        && on == machine
        && !id.is_empty()
    {
        // Servers before this one wrote the file without ignoring it.
        if let Err(why) = crate::zeroclaw::ignore_in_git(dir, "server-id") {
            eprintln!("osom-server: could not keep the server id out of git: {why}");
        }
        return id.to_owned();
    }
    let id: String = rand::random::<[u8; 12]>().iter().map(|b| format!("{b:02x}")).collect();
    if let Err(why) = crate::zeroclaw::write_private(&path, &format!("{id} {machine}\n")) {
        eprintln!("osom-server: could not keep the server id: {why}");
    }
    id
}

/// A digest of what identifies this machine: its platform UUID on macOS,
/// its machine id on Linux, else its host name.
fn machine() -> String {
    let platform = if cfg!(target_os = "macos") {
        std::process::Command::new("ioreg")
            .args(["-rd1", "-c", "IOPlatformExpertDevice"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|out| {
                let line = out.lines().find(|l| l.contains("\"IOPlatformUUID\""))?;
                Some(line.rsplit('"').nth(1)?.to_owned())
            })
    } else {
        ["/etc/machine-id", "/var/lib/dbus/machine-id"]
            .iter()
            .find_map(|p| std::fs::read_to_string(p).ok())
            .map(|id| id.trim().to_owned())
    };
    let seen = platform.filter(|id| !id.is_empty()).unwrap_or_else(|| host_short_name().to_owned());
    let digest = Sha256::digest(seen.as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Unauthenticated public discovery endpoint. Reveals no space names, agents,
/// or user data — only that this origin is an Osom gateway plus its display name.
pub async fn handle_discover(State(state): State<AppState>) -> Response {
    no_store_json(DiscoverInfo {
        osom: true,
        name: server_name(&state.config.get()),
        version: env!("CARGO_PKG_VERSION").into(),
        gateway: "/_zeroclaw".into(),
        id: server_id(&state),
    })
}

/// Authenticated endpoint listing reachable Osom gateways on this server's
/// tailnet, enabling browser (`osom-web`) and mobile (`iOS`) discovery.
pub async fn handle_gateways(
    State(state): State<AppState>,
    Query(q): Query<GatewaysQuery>,
) -> Response {
    if !q.refresh {
        let guard = state.tailnet.inner.lock().await;
        if let Some((at, cached)) = guard.as_ref()
            && at.elapsed() < CACHE_TTL
        {
            return no_store_json(cached.clone());
        }
    }
    let result = tailscale::discover_tailnet().await;
    *state.tailnet.inner.lock().await = Some((Instant::now(), result.clone()));
    no_store_json(result)
}

#[cfg(test)]
mod tests {
    use super::kept_id;

    #[test]
    fn the_server_id_stays_on_its_machine_and_out_of_git() {
        let dir = tempfile::tempdir().unwrap();
        let first = kept_id(dir.path(), "m1");
        assert_eq!(first.len(), 24);
        assert_eq!(kept_id(dir.path(), "m1"), first, "kept across restarts");
        assert_ne!(kept_id(dir.path(), "m2"), first, "a copy on another machine makes its own");

        // A file from before: an id alone, and no .gitignore beside it.
        let old = tempfile::tempdir().unwrap();
        std::fs::write(old.path().join("server-id"), "0123456789abcdef01234567").unwrap();
        assert_ne!(kept_id(old.path(), "m1"), "0123456789abcdef01234567");
        let again = kept_id(old.path(), "m1");
        std::fs::remove_file(old.path().join(".gitignore")).unwrap();
        assert_eq!(kept_id(old.path(), "m1"), again);
        let ignored = std::fs::read_to_string(old.path().join(".gitignore")).unwrap();
        assert!(ignored.lines().any(|l| l == "/server-id"), "an existing id is ignored too");
    }
}
