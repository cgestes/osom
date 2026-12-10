//! Restart ZeroClaw's channels after a change to an agent's tools.
//!
//! ZeroClaw's Telegram and Slack channels build each agent's tools when they
//! start, while its app chats and cron jobs build them from the live config
//! for each conversation or run. So when a change gives an agent other Google
//! or Microsoft tools (connecting an account, changing its access, archiving
//! a space…) the server asks ZeroClaw to restart its channels (`POST
//! /admin/channels/restart`, a commit of our fork). The restart cancels every
//! agent's channel turns in flight: a workaround, to drop once ZeroClaw
//! rebuilds a channel agent's tools when they change
//! (`docs/zeroclaw-integration.md`, Upstream candidates).
//!
//! A restart that fails is kept in the private folder, across restarts of
//! this server, until one works or ZeroClaw itself restarts: the space
//! settings say so, with a way to try again, and the next change tries again
//! too.

use super::tools::Listing;
use super::*;
use serde::{Deserialize, Serialize};

/// ZeroClaw's route that restarts its channels.
pub(super) const RESTART: &str = "/admin/channels/restart";

/// The private file of a failed restart: never a grant's (`<space>.json`),
/// since a space id has no dot.
const NOTICE_FILE: &str = "channels.outdated.json";

#[derive(Serialize, Deserialize)]
struct Notice {
    /// Why ZeroClaw's channels weren't restarted.
    why: String,
    /// ZeroClaw's process then: one started since has built its channels from
    /// its config.
    zeroclaw_pid: Option<u64>,
}

/// Make `change` to the server's spaces (archive or restore one, give it
/// another review agent), then restart ZeroClaw's channels when it gave an
/// agent other Google or Microsoft tools.
pub(crate) async fn change_spaces<T>(
    state: &AppState,
    token: &Token,
    change: impl Future<Output = T>,
) -> T {
    let _guard = state.integrations.changes.lock().await;
    let before = Listing::now(&state.config);
    let done = change.await;
    after_change(state, token, &before).await;
    done
}

/// After a change made since `before` (both under `changes`), restart
/// ZeroClaw's channels when an agent that answers on one has other Google or
/// Microsoft tools now, or when an earlier restart failed.
pub(super) async fn after_change(state: &AppState, token: &Token, before: &Listing) {
    if state.zeroclaw.is_none() {
        return;
    }
    let now = Listing::now(&state.config);
    let changed: Vec<&str> = before.changed(&now).collect();
    let failed_before = outdated(state).await.is_some();
    if changed.is_empty() && !failed_before {
        return;
    }
    let restarted = async {
        if !failed_before {
            let cfg = gateway(state, token, Method::GET, "/api/config", None).await?;
            if !changed.iter().any(|agent| answers_on_channels(&cfg, agent)) {
                return Ok(());
            }
        }
        gateway(state, token, Method::POST, RESTART, None).await.map(drop)
    }
    .await;
    if let Err((_, why)) = keep(state, restarted).await {
        eprintln!("osom-server: Telegram and Slack keep the agents' earlier tools: {why}");
    }
}

/// Why ZeroClaw's channels may still have an agent's earlier tools: the last
/// restart failed, and ZeroClaw hasn't restarted since.
pub(super) async fn outdated(state: &AppState) -> Option<String> {
    let path = private_store::path(&state.config, NOTICE_FILE)?;
    let notice: Notice = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    if let Some(then) = notice.zeroclaw_pid
        && let Some(zc) = &state.zeroclaw
        && zc.pid().await.is_some_and(|now| now != then)
    {
        let _ = std::fs::remove_file(&path);
        return None;
    }
    Some(notice.why)
}

/// `POST …/connections/channels/restart`: try again to restart ZeroClaw's
/// channels.
pub(super) async fn retry(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Extension(device): Extension<Token>,
    Json(_): Json<serde_json::Map<String, Value>>,
) -> ApiResult<Json<Value>> {
    // ZeroClaw checks that this device may manage the space's connections.
    config_for(&state, &id, &device).await?;
    let restarted = gateway(&state, &device, Method::POST, RESTART, None).await;
    keep(&state, restarted.map(drop))
        .await
        .map_err(|(status, why)| fail(status, format!("Telegram and Slack weren't restarted. {why}")))?;
    Ok(Json(json!({})))
}

/// Keep the outcome of a restart: forget an earlier failure once one worked,
/// or keep why it failed, and say it.
async fn keep(state: &AppState, restarted: ApiResult<()>) -> Result<(), (StatusCode, String)> {
    let path = private_store::path(&state.config, NOTICE_FILE);
    let e = match restarted {
        Ok(()) => {
            match path.map(std::fs::remove_file) {
                Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => {
                    eprintln!("osom-server: {NOTICE_FILE}: {e}");
                }
                _ => {}
            }
            return Ok(());
        }
        Err(e) => e,
    };
    let status = e.status();
    let why = telegram::error_text(e, "ZeroClaw could not restart its channels.").await;
    if let Some(path) = path {
        let zeroclaw_pid = match &state.zeroclaw {
            Some(zc) => zc.pid().await,
            None => None,
        };
        let notice = Notice { why: why.clone(), zeroclaw_pid };
        if let Err(e) = private_store::write(&path, &notice) {
            eprintln!("osom-server: {}: {e}", path.display());
        }
    }
    Err((status, why))
}

/// Whether ZeroClaw routes a channel to `agent`: one it lists, or every
/// channel when no agent lists any and it is the one that gets them.
fn answers_on_channels(cfg: &Value, agent: &str) -> bool {
    let row = &cfg["agents"][agent];
    row["enabled"] != false
        && (!strings(&row["channels"]).is_empty() || telegram::implicit_owner(cfg) == Some(agent))
}
