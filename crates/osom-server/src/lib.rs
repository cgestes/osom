//! `osom-server`: everything Osom needs beside an unmodified ZeroClaw, in
//! one process on the agent's machine.
//!
//! - `/api/spaces`: the spaces, git-backed and offline-first ([`api`]).
//! - The committer that commits agents' edits and pushes ([`committer`]).
//! - osom-web at `/` ([`web`]).
//! - Itself on the tailnet, through `tailscale serve` ([`expose`]).
//! - The ZeroClaw client API on the same origin ([`proxy`]).
//! - ZeroClaw itself, started and kept up when nothing else does
//!   ([`supervisor`]).
//!
//! ZeroClaw stays the authority on devices: every request carries the
//! client's ZeroClaw token, which ZeroClaw checks ([`zeroclaw`]).

pub mod api;
pub mod committer;
pub mod config;
pub mod expose;
pub mod integrations;
pub mod proxy;
pub mod supervisor;
pub mod tailnet;
pub mod web;
pub mod zeroclaw;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};

use crate::committer::Bus;
use crate::config::{ConfigStore, Workspaces};
use crate::web::WebSource;
use crate::zeroclaw::ZeroClaw;

#[derive(Clone)]
pub struct AppState {
    pub config: ConfigStore,
    pub workspaces: Arc<Workspaces>,
    pub bus: Bus,
    /// The gateway: it checks each client's token, requests are forwarded to
    /// it and agents created on it. `None` lets every request in and
    /// forwards nothing (tests, or no ZeroClaw at all).
    pub zeroclaw: Option<ZeroClaw>,
    pub web: Arc<WebSource>,
    pub tailnet: tailnet::TailnetCache,
    pub integrations: integrations::Integrations,
}

/// The spaces API, each route behind [`api::require_token`].
fn spaces_routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/api/spaces",
            get(api::handle_list).post(api::handle_create),
        )
        .route(
            "/api/spaces/{id}",
            patch(api::handle_update).delete(api::handle_delete),
        )
        .route("/api/spaces/{id}/tree", get(api::handle_tree))
        .route("/api/spaces/{id}/file", get(api::handle_file))
        .route("/api/spaces/{id}/changes", get(api::handle_changes))
        .route("/api/spaces/{id}/history", get(api::handle_history))
        .route("/api/spaces/{id}/events", get(api::handle_events))
        .route(
            "/api/spaces/{id}/commits",
            post(api::handle_commit).layer(DefaultBodyLimit::max(api::COMMIT_BODY_CEILING_BYTES)),
        )
        .route("/api/tailnet/gateways", get(tailnet::handle_gateways))
        .merge(integrations::routes())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            api::require_token,
        ))
}

/// Every route: the spaces at the root and under `/_zeroclaw` (where the
/// browser expects the gateway); anything else is forwarded to ZeroClaw when
/// [`proxy::is_forwarded`] says so, or else is osom-web.
pub fn router(state: AppState) -> Router {
    Router::new()
        .merge(spaces_routes(&state))
        .nest("/_zeroclaw", spaces_routes(&state))
        .route("/_osom/health", get(|| async { "ok" }))
        .route("/_osom/discover", get(tailnet::handle_discover))
        .route("/_osom/google/callback", get(integrations::google_callback))
        .fallback(dispatch)
        .with_state(state)
}

async fn dispatch(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
) -> Response {
    let full = req.uri().path().to_string();
    let (path, prefixed) = proxy::zeroclaw_path(&full);
    if proxy::is_forwarded(req.method(), path) {
        return proxy::to_zeroclaw(&state, peer, req, path).await;
    }
    if prefixed {
        return (StatusCode::NOT_FOUND, "not forwarded to ZeroClaw").into_response();
    }
    web::serve(State(state), req.uri().clone()).await
}
