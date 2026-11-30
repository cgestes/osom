//! Read-only discovery of the Gmail account used by ZeroClaw's built-in gws tool.
use super::*;
use osom_integrations::GatewayGmail;
use std::{path::Path as FsPath, process::Stdio};

const TOOL: &str = "google_workspace";

/// A loopback gateway can belong to a different OS user. Probe the local gws
/// profile only if the responding daemon is the one Osom started.
async fn shares_service_account(state: &AppState, device: &Token) -> bool {
    let Some(zc) = &state.zeroclaw else {
        return false;
    };
    let Some(pid) = zc.supervised_pid() else {
        return false;
    };
    let Ok(url) = reqwest::Url::parse(zc.base()) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    if host != "localhost"
        && !host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
    {
        return false;
    }
    gateway(state, device, Method::GET, "/api/status", None)
        .await
        .is_ok_and(|status| status["health"]["pid"].as_u64() == Some(u64::from(pid)))
        && zc.supervised_pid() == Some(pid)
}

fn email(value: &Value) -> Option<&str> {
    let s = value.as_str()?.trim();
    let (local, domain) = s.split_once('@')?;
    (!local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && !s.starts_with('-')
        && s.len() <= 254
        && !s.chars().any(|c| c.is_control() || c.is_whitespace()))
    .then_some(s)
}

pub(super) async fn discover(
    state: &AppState,
    device: &Token,
    cfg: &Value,
    agent: &str,
) -> Option<GatewayGmail> {
    let gws = &cfg[TOOL];
    if gws["enabled"] != true {
        return None;
    }
    // /api/tools can fall back to the default registry for an agent without a resolved profile.
    let profile = &cfg["risk_profiles"][cfg["agents"][agent]["risk_profile"].as_str()?];
    let allowed = strings(&profile["allowed_tools"]);
    if !profile.is_object()
        || profile["deny_all_tools"] == true
        || strings(&profile["excluded_tools"])
            .iter()
            .any(|t| t == TOOL)
        || (!allowed.is_empty() && !allowed.iter().any(|t| t == TOOL))
    {
        return None;
    }
    let services = strings(&gws["allowed_services"]);
    let operations = gws["allowed_operations"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if (!services.is_empty() && !services.iter().any(|s| s.trim() == "gmail"))
        || (!operations.is_empty() && !operations.iter().any(|op| op["service"] == "gmail"))
    {
        return None;
    }
    let tools = gateway(
        state,
        device,
        Method::GET,
        &format!("/api/tools?agent={agent}"),
        None,
    )
    .await;
    let Some(registry) = tools.as_ref().ok().and_then(|v| v["tools"].as_array()) else {
        return Some(GatewayGmail::Unknown);
    };
    if !registry.iter().any(|t| t["name"] == TOOL) {
        return None;
    }

    let configured = email(&gws["default_account"]);
    let profile_allowed = operations.is_empty()
        || operations.iter().any(|op| {
            op["service"] == "gmail"
                && op["resource"] == "users"
                && op["sub_resource"].is_null()
                && strings(&op["methods"])
                    .iter()
                    .any(|m| m.trim() == "getProfile")
        });
    if profile_allowed
        && (gws["default_account"].is_null() || configured.is_some())
        && shares_service_account(state, device).await
        && let Some(address) = gmail_profile(
            &state.integrations.gws,
            configured,
            gws["credentials_path"].as_str(),
        )
        .await
        && configured.is_none_or(|name| name.eq_ignore_ascii_case(&address))
    {
        return Some(GatewayGmail::Connected { email: address });
    }
    Some(GatewayGmail::Configured {
        email: configured.map(str::to_owned),
    })
}

/// Match the tool's credential selection. Only request the signed-in mailbox's address.
async fn gmail_profile(
    bin: &FsPath,
    account: Option<&str>,
    credentials: Option<&str>,
) -> Option<String> {
    let mut command = tokio::process::Command::new(bin);
    command
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for key in ["PATH", "HOME", "APPDATA", "USERPROFILE", "LANG", "TERM"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    if let Some(path) = credentials {
        command.env("GOOGLE_APPLICATION_CREDENTIALS", path);
    }
    command.args([
        "gmail",
        "users",
        "getProfile",
        "--params",
        r#"{"userId":"me","fields":"emailAddress"}"#,
    ]);
    if let Some(account) = account {
        command.args(["--account", account]);
    }
    let out = tokio::time::timeout(Duration::from_secs(4), command.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let profile: Value = serde_json::from_slice(&out.stdout).ok()?;
    email(&profile["emailAddress"]).map(str::to_owned)
}
