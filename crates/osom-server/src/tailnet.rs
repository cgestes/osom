//! Discovery metadata (`/_osom/discover`) and authenticated Tailscale gateway
//! discovery (`GET /api/tailnet/gateways`) for browser and mobile clients.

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

/// This server's id: random, kept in `<ZeroClaw dir>/osom/server-id` so it
/// survives restarts, and the same whichever address a client reaches it
/// at. It says nothing about the server but that two addresses are one.
fn server_id(state: &AppState) -> String {
    state
        .tailnet
        .id
        .get_or_init(|| {
            let path = state.config.get().zeroclaw.dir().join("osom").join("server-id");
            if let Ok(kept) = std::fs::read_to_string(&path)
                && !kept.trim().is_empty()
            {
                return kept.trim().to_owned();
            }
            let id: String = rand::random::<[u8; 12]>().iter().map(|b| format!("{b:02x}")).collect();
            let saved = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, &id));
            if let Err(why) = saved {
                eprintln!("osom-server: could not keep the server id in {}: {why}", path.display());
            }
            id
        })
        .clone()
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
