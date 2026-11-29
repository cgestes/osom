//! `osom-server`: everything Osom needs beside an unmodified ZeroClaw, in
//! one process on the agent's machine.
//!
//! - `/api/spaces`: the spaces, git-backed and offline-first ([`api`]).
//! - The committer that commits agents' edits and pushes ([`committer`]).
//! - osom-web at `/` ([`web`]).
//! - The ZeroClaw client API on the same origin ([`proxy`]).
//! - ZeroClaw itself, started and kept up when nothing else does
//!   ([`supervisor`]).
//!
//! ZeroClaw stays the authority on devices: every request carries the
//! client's ZeroClaw token, which ZeroClaw checks ([`zeroclaw`]).

pub mod api;
pub mod committer;
pub mod config;
pub mod proxy;
pub mod supervisor;
pub mod web;
pub mod zeroclaw;

use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{any, get, patch, post};

use crate::committer::Bus;
use crate::config::{ConfigStore, Workspaces};
use crate::web::WebSource;
use crate::zeroclaw::ZeroClaw;

#[derive(Clone)]
pub struct AppState {
    pub config: ConfigStore,
    pub workspaces: Arc<Workspaces>,
    pub bus: Bus,
    /// Checks each client's token. `None` lets every request in (tests, or
    /// a ZeroClaw-less setup on a trusted network).
    pub auth: Option<ZeroClaw>,
    /// The gateway that requests are forwarded to and agents created on.
    pub zeroclaw: Option<ZeroClaw>,
    pub web: Arc<WebSource>,
}

fn spaces_routes() -> Router<AppState> {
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
}

/// Every route: the spaces at the root and under `/_zeroclaw` (where the
/// browser expects the gateway), the forwarded ZeroClaw API, and osom-web.
pub fn router(state: AppState) -> Router {
    Router::new()
        .merge(spaces_routes())
        .nest("/_zeroclaw", spaces_routes())
        .route("/_zeroclaw", any(proxy::prefixed))
        .route("/_zeroclaw/{*rest}", any(proxy::prefixed))
        .route("/api/{*rest}", any(proxy::root))
        .route("/ws/{*rest}", any(proxy::root))
        .route("/pair", any(proxy::root))
        .route("/health", any(proxy::root))
        .route("/_osom/health", get(|| async { "ok" }))
        .fallback(web::serve)
        .with_state(state)
}
