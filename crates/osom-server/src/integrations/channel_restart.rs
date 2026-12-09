//! Restart ZeroClaw's channels after a change to an agent's tools.
//!
//! ZeroClaw's Telegram and Slack channels build each agent's tools when they
//! start, while its app chats and cron jobs build them from the live config
//! for each conversation or run. So after a Google change the server asks
//! ZeroClaw to restart its channels ([`crate::zeroclaw::ZeroClaw::restart_channels`]).
//! The restart cancels every agent's channel turns in flight: a workaround,
//! to drop once ZeroClaw rebuilds a channel agent's tools when they change
//! (`docs/zeroclaw-integration.md`, Upstream candidates). A restart that fails
//! is kept: the space settings say so, with a way to try again, and the next
//! change tries again too.

use super::*;

/// After a change to the tools of `agent` (`cfg` is ZeroClaw's config),
/// restart ZeroClaw's channels when `changed` and the agent answers on one,
/// or when an earlier restart failed. The change is saved either way.
pub(super) async fn after_change(state: &AppState, cfg: &Value, agent: &str, changed: bool) {
    let failed_before = state.integrations.outdated_channels.lock().expect("channel restart").is_some();
    if !(changed && answers_on_channels(cfg, agent)) && !failed_before {
        return;
    }
    if let Err(e) = restart(state).await {
        eprintln!("osom-server: agent {agent}: Telegram and Slack keep its earlier tools: {e}");
    }
}

/// Why ZeroClaw's channels may still have an agent's earlier tools: the last
/// restart failed.
pub(super) fn outdated(state: &AppState) -> Option<String> {
    state.integrations.outdated_channels.lock().expect("channel restart").clone()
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
    restart(&state)
        .await
        .map_err(|e| fail(StatusCode::BAD_GATEWAY, format!("Telegram and Slack weren't restarted: {e}")))?;
    Ok(Json(json!({})))
}

async fn restart(state: &AppState) -> Result<(), String> {
    let Some(zc) = state.zeroclaw.as_ref() else {
        return Ok(());
    };
    let outcome = zc.restart_channels().await;
    *state.integrations.outdated_channels.lock().expect("channel restart") = outcome.clone().err();
    outcome
}

/// Whether ZeroClaw routes a channel to `agent`: one it lists, or every
/// channel when no agent lists any and it is the one that gets them.
fn answers_on_channels(cfg: &Value, agent: &str) -> bool {
    !strings(&cfg["agents"][agent]["channels"]).is_empty()
        || telegram::implicit_owner(cfg) == Some(agent)
}
