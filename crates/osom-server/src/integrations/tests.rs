mod calendar;
mod group_privacy;
mod microsoft;
mod people_names;
mod reconnect;
mod reminder_jobs;
mod telegram_chats;
mod telegram_invite;
mod telegram_test;

use super::*;
use crate::config::{ConfigStore, ServerConfig, SpaceConfig, Workspaces};
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::response::IntoResponse;
use axum::routing::any;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use osom_integrations::{Access, ClientSetup, GoogleAccess, GoogleService, GoogleSignIn, ProviderAccess, TelegramClaim};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const ACCESS: GoogleAccess = GoogleAccess {
    drive: Access::Write,
    gmail: true,
    docs: Access::Read,
    sheets: Access::Write,
    calendar: Access::Off,
};
const TOKEN: &str = "12345:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const CONFIRM: &str = "/api/spaces/family/connections/google/confirm";

struct Fixture {
    _tmp: tempfile::TempDir,
    app: Router,
    state: AppState,
    provider: Mock,
    /// The access token the agents' Google tools keep between requests, as
    /// the one process ZeroClaw starts for an agent does.
    tokens: tokio::sync::Mutex<Option<tools::CachedToken>>,
}

type RecordedCall = (String, String, Vec<u8>);

#[derive(Clone)]
struct Mock {
    config_file: std::path::PathBuf,
    cfg: Arc<Mutex<Value>>,
    telegram_rows: Arc<Mutex<Vec<Value>>>,
    calls: Arc<Mutex<Vec<RecordedCall>>>,
    next_error: Arc<Mutex<Option<(String, StatusCode)>>>,
    /// What the bot's `getUpdates` returns, from its `offset`.
    updates: Arc<Mutex<Vec<Value>>>,
    /// How long Google's token endpoint takes to answer.
    token_delay: Arc<Mutex<Duration>>,
    /// The bots Telegram knows, by token: what `getMe` says of each.
    bots: Arc<Mutex<HashMap<String, Value>>>,
    /// What `getChat` answers a bot (by token) about a chat (by id): the
    /// chat, or a refusal. Any other chat is "chat not found".
    chats: Arc<Mutex<HashMap<(String, i64), Result<Value, StatusCode>>>>,
    /// ZeroClaw's cron jobs, as `GET /api/cron` lists them.
    cron: Arc<Mutex<Vec<Value>>>,
    /// ZeroClaw's conversations, as `GET /api/sessions` lists them.
    sessions: Arc<Mutex<Vec<Value>>>,
    /// ZeroClaw's invites by id, as `GET /api/channels/invites/{id}` gives
    /// each.
    invites: Arc<Mutex<HashMap<String, Value>>>,
    /// ZeroClaw's process id, as `/health` gives it.
    pid: Arc<Mutex<u64>>,
    /// The refresh tokens Microsoft was asked to renew access with, in order.
    microsoft_renewals: Arc<Mutex<Vec<String>>>,
    /// The scopes Microsoft grants Osom's app, once an administrator took
    /// some back: it refuses a renewal that names another.
    microsoft_consent: Arc<Mutex<Option<String>>>,
}

impl Mock {
    /// Telegram knows a bot by `token`.
    fn bot(&self, token: &str, id: u64, username: &str) {
        let me = json!({"id": id, "is_bot": true, "username": username});
        self.bots.lock().unwrap().insert(token.into(), me);
    }

    /// `token`'s bot sees `chat`, as `getChat` gives it: a person who
    /// started the bot, or a group it is in.
    fn sees(&self, token: &str, chat: Value) {
        let id = chat["id"].as_i64().expect("a chat id");
        self.chats.lock().unwrap().insert((token.into(), id), Ok(chat));
    }

    /// Telegram answers `getChat` about `chat` to `token`'s bot with
    /// `status`.
    fn refuses(&self, token: &str, chat: i64, status: StatusCode) {
        self.chats.lock().unwrap().insert((token.into(), chat), Err(status));
    }

    /// The chats `token`'s bot asked `getChat` about, in order.
    fn asked(&self, token: &str) -> Vec<i64> {
        let path = format!("/bot{token}/getChat");
        let calls = self.calls.lock().unwrap();
        let asked = calls.iter().filter(|(_, p, _)| *p == path);
        asked.map(|(_, _, body)| serde_json::from_slice::<Value>(body).unwrap()["chat_id"].as_i64().unwrap()).collect()
    }
}

/// Telegram's Bot API (`/bot<token>/<method>`) for the bots `m` knows.
fn telegram(m: &Mock, path: &str, bytes: &[u8]) -> axum::response::Response {
    let refused = |status: StatusCode| {
        let description = match status {
            StatusCode::UNAUTHORIZED => "Unauthorized",
            StatusCode::FORBIDDEN => "Forbidden: bot was kicked from the supergroup chat",
            StatusCode::TOO_MANY_REQUESTS => "Too Many Requests: retry after 5",
            _ => "Bad Request: chat not found",
        };
        (status, Json(json!({"ok": false, "error_code": status.as_u16(), "description": description}))).into_response()
    };
    let Some((token, method)) = path.strip_prefix("/bot").and_then(|p| p.split_once('/')) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(me) = m.bots.lock().unwrap().get(token).cloned() else {
        return refused(StatusCode::UNAUTHORIZED);
    };
    let body: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let result = match method {
        "getMe" => me,
        "getUpdates" => {
            let offset = body["offset"].as_i64().unwrap_or(0);
            let updates = m.updates.lock().unwrap();
            Value::from_iter(updates.iter().filter(|u| u["update_id"].as_i64().unwrap() >= offset).cloned())
        }
        "sendMessage" => return telegram_test::telegram_reply(bytes),
        "setMySettings" => {
            let mut bots = m.bots.lock().unwrap();
            let me = bots.get_mut(token).unwrap();
            for (setting, value) in body.as_object().into_iter().flatten() {
                me[setting] = value.clone();
            }
            json!(true)
        }
        "getChat" => {
            let chat = body["chat_id"].as_i64().expect("the chat id goes as a number");
            match m.chats.lock().unwrap().get(&(token.to_owned(), chat)).cloned() {
                Some(Ok(chat)) => chat,
                Some(Err(status)) => return refused(status),
                None => return refused(StatusCode::BAD_REQUEST),
            }
        }
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    Json(json!({"ok": true, "result": result})).into_response()
}

async fn mock(State(m): State<Mock>, req: Request) -> axum::response::Response {
    let path = req.uri().path().to_string();
    let uri = req.uri().to_string();
    let method = req.method().clone();
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let prefer = req.headers().get("prefer").and_then(|h| h.to_str().ok()).unwrap_or("").to_owned();
    let bytes = to_bytes(req.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec();
    if path.starts_with("/api/") && !matches!(auth.as_str(), "Bearer device-a" | "Bearer device-b")
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    m.calls
        .lock()
        .unwrap()
        .push((method.to_string(), uri.clone(), bytes.clone()));
    let failure = m.next_error.lock().unwrap().take_if(|(p, _)| p == &path);
    if let Some((_, code)) = failure {
        return code.into_response();
    }
    if path.starts_with("/ms/") || path.starts_with("/graph/") {
        return microsoft::answer(&m, &method, &path, &uri, &auth, &prefer, &bytes);
    }
    let val = match path.as_str() {
        "/api/channels" => {
            let mut channels = vec![
                json!({"name":"slack.legacy","enabled":true}),
                json!({"name":"discord.old","enabled":false}),
            ];
            if m.cfg.lock().unwrap()["channels"]["telegram"]["osom_bot_12345"]["enabled"] == true {
                channels.push(
                    json!({"name":"telegram.osom_bot_12345","enabled":true,"status":"active","telegram_bot_id":12345}),
                );
            }
            channels.extend(m.telegram_rows.lock().unwrap().iter().cloned());
            json!({"channels":channels})
        }
        "/api/channels/bind" => {
            let bind: Value = serde_json::from_slice(&bytes).unwrap();
            let alias = bind["alias"].as_str().unwrap();
            let agent = bind["space_bot"]["agent"].as_str().unwrap();
            let channel = format!("telegram.{alias}");
            let mut cfg = m.cfg.lock().unwrap();
            assert_eq!(bind["space_bot"]["token"], TOKEN);
            assert!(strings(&cfg["agents"][agent]["channels"]).contains(&channel));
            let group = &mut cfg["peer_groups"][format!("telegram_{alias}")];
            let peers = group["external_peers"].as_array_mut().unwrap();
            if !peers.contains(&bind["identity"]) {
                peers.push(bind["identity"].clone());
            }
            json!({"channel":channel,"saved":true})
        }
        "/api/channels/invites" => telegram_invite::made(&m, &bytes),
        _ if path.starts_with("/api/channels/invites/") => {
            let id = &path["/api/channels/invites/".len()..];
            let mut invites = m.invites.lock().unwrap();
            match method {
                Method::DELETE => json!({"cancelled": invites.remove(id).is_some()}),
                _ => match invites.get(id) {
                    Some(status) => status.clone(),
                    None => return (StatusCode::NOT_FOUND, Json(json!({"code":"path_not_found"}))).into_response(),
                },
            }
        }
        "/gmail/abc" => {
            json!({"payload":{"headers":[{"name":"Subject","value":"Plans"}],"mimeType":"multipart/alternative","parts":[{"mimeType":"text/html","body":{"data":"PGI-aGk8L2I-"}},{"mimeType":"text/plain","body":{"data":"SGVsbG8"}}]}})
        }
        "/api/status" => json!({"health":{"pid":std::process::id()}}),
        "/admin/channels/restart" => json!({"success":true,"message":"Channels restarted from the live config."}),
        "/health" => json!({"status":"ok","runtime":{"pid":*m.pid.lock().unwrap()}}),
        "/api/tools" => json!({"tools":[{"name":"google_workspace"}]}),
        "/api/config" if method == Method::GET => m.cfg.lock().unwrap().clone(),
        "/api/config/map-key" => json!({"created":true}),
        "/api/config" => {
            let ops: Value = serde_json::from_slice(&bytes).unwrap();
            let mut cfg = m.cfg.lock().unwrap();
            let mut next = cfg.clone();
            for op in ops.as_array().unwrap() {
                let path = op["path"].as_str().unwrap();
                if op["op"] == "test" {
                    assert_eq!(next.pointer(path).unwrap(), &op["value"]);
                    continue;
                }
                let bits = path[1..].split('/').collect::<Vec<_>>();
                if bits.starts_with(&["mcp", "servers"]) {
                    let rows = next["mcp"]["servers"].as_array_mut().unwrap();
                    if rows.is_empty() {
                        rows.push(json!({"name":bits[2]}));
                    }
                    let mut v = &mut rows[0];
                    for k in &bits[3..] {
                        v = &mut v[*k];
                    }
                    *v = op["value"].clone();
                } else {
                    let mut v = &mut next;
                    for k in &bits {
                        v = &mut v[*k];
                    }
                    *v = op["value"].clone();
                }
            }
            // Mirror the owning agent and bundle rows that ZeroClaw persists before replying.
            let persisted = json!({"agents":next["agents"],"mcp_bundles":next["mcp_bundles"],"mcp":next["mcp"]});
            std::fs::write(&m.config_file, toml::to_string(&persisted).unwrap()).unwrap();
            *cfg = next;
            json!({"saved":true})
        }
        "/token" => {
            let delay = *m.token_delay.lock().unwrap();
            tokio::time::sleep(delay).await;
            let form = String::from_utf8(bytes).unwrap();
            let fields = reqwest::Url::parse(&format!("http://fixture/?{form}"))
                .unwrap()
                .query_pairs()
                .into_owned()
                .collect::<HashMap<_, _>>();
            if fields["grant_type"] == "refresh_token" {
                if fields["refresh_token"] == "removed-refresh" {
                    // Removed from the Google account, or ended after 7 days in Testing.
                    return (StatusCode::BAD_REQUEST, Json(json!({"error":"invalid_grant"}))).into_response();
                }
                assert_eq!(fields["refresh_token"], "fixture-refresh");
                json!({"access_token":"fixture-access","expires_in":3600,"scope":GoogleAccess::scopes(ACCESS).join(" ")})
            } else {
                assert_eq!(fields["client_id"], "fixture-client");
                assert_eq!(fields["client_secret"], "fixture-secret");
                let scope = match fields["code"].as_str() {
                    "partial" => "email".into(),
                    // Docs and Sheets unticked on Google's screen.
                    "subset" => GoogleAccess::scopes(GoogleAccess {
                        drive: Access::Write,
                        gmail: true,
                        ..Default::default()
                    })
                    .join(" "),
                    "editor" => GoogleAccess::scopes(GoogleAccess {
                        docs: Access::Write,
                        ..Default::default()
                    })
                    .join(" "),
                    "calendar" => GoogleAccess::scopes(GoogleAccess {
                        calendar: Access::Write,
                        ..Default::default()
                    })
                    .join(" "),
                    _ => GoogleAccess::scopes(ACCESS).join(" "),
                };
                json!({"access_token":"fixture-access","refresh_token":"fixture-refresh","scope":scope})
            }
        }
        "/user" => {
            assert_eq!(auth, "Bearer fixture-access");
            json!({"verified_email":true,"email":"family@example.test"})
        }
        "/api/cron" if method == Method::GET => json!({"jobs": m.cron.lock().unwrap().clone()}),
        "/api/sessions" => json!({"sessions": m.sessions.lock().unwrap().clone()}),
        // Google answers a deleted event with no body.
        _ if path.starts_with("/calendar/") && method == Method::DELETE => {
            assert_eq!(auth, "Bearer fixture-access");
            return StatusCode::NO_CONTENT.into_response();
        }
        "/api/cron" => reminder_jobs::added(&m, &bytes),
        _ if path.starts_with("/api/cron/") && method == Method::PATCH => reminder_jobs::patched(&m, &path["/api/cron/".len()..], &bytes),
        _ if path.starts_with("/api/cron/") && method == Method::DELETE => {
            let id = &path["/api/cron/".len()..];
            m.cron.lock().unwrap().retain(|j| j["id"] != id);
            json!({"status":"ok"})
        }
        _ if path.starts_with("/bot") => return telegram(&m, &path, &bytes),
        _ => {
            assert_eq!(auth, "Bearer fixture-access");
            json!({"ok":true})
        }
    };
    Json(val).into_response()
}

async fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let m = Mock {
        config_file: tmp.path().join("config.toml"),
        cfg: Arc::new(Mutex::new(
            json!({"agents":{"family":{"enabled":true,"channels":["slack.main"],"mcp_bundles":["local"]},"other":{"enabled":true,"channels":[],"mcp_bundles":[]}},
        "channels":{"telegram":{}},"peer_groups":{},"mcp":{"enabled":true,"servers":[]},"mcp_bundles":{"local":{"servers":["calendar"]}}}),
        )),
        calls: Default::default(),
        telegram_rows: Default::default(),
        next_error: Default::default(),
        updates: Default::default(),
        token_delay: Default::default(),
        bots: Default::default(),
        chats: Default::default(),
        cron: Default::default(),
        sessions: Default::default(),
        invites: Default::default(),
        pid: Arc::new(Mutex::new(4242)),
        microsoft_renewals: Default::default(),
        microsoft_consent: Default::default(),
    };
    m.bot(TOKEN, 12345, "fixture_bot");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let fake = Router::new().fallback(any(mock)).with_state(m.clone());
    tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    std::fs::write(tmp.path().join("client.json"),json!({"web":{"client_id":"fixture-client","client_secret":"fixture-secret","redirect_uris":["http://localhost/_osom/google/callback"]}}).to_string()).unwrap();
    let mut config = ServerConfig {
        google_client_file: Some("client.json".into()),
        ..Default::default()
    };
    config.zeroclaw.dir = tmp.path().into();
    for name in ["family", "other"] {
        config.spaces.insert(
            name.into(),
            SpaceConfig {
                agent: name.into(),
                ..Default::default()
            },
        );
    }
    let repo = tmp.path().join("agents/family/workspace");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.name", "Osom"],
        vec!["config", "user.email", "osom@example.test"],
    ] {
        assert!(
            std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::write(repo.join("note.txt"), "fixture upload").unwrap();
    for args in [vec!["add", "note.txt"], vec!["commit", "-qm", "Seed"]] {
        assert!(
            std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .status()
                .unwrap()
                .success()
        );
    }
    let path = tmp.path().join("server.toml");
    crate::config::save(&path, &config).unwrap();
    let state = AppState {
        tailnet: Default::default(),
        config: ConfigStore::load(&path).unwrap(),
        zeroclaw: Some(crate::zeroclaw::ZeroClaw::new(&base)),
        web: Arc::new(crate::web::WebSource::None),
        bus: crate::committer::bus(),
        workspaces: Arc::new(Workspaces::new(tmp.path().into())),
        integrations: Integrations {
            telegram_api: base.clone(),
            gws: tmp.path().join("gws"),
            google_token: format!("{base}/token"),
            google_userinfo: format!("{base}/user"),
            google_apis: tools::google::Endpoints {
                drive: format!("{base}/drive"),
                gmail: format!("{base}/gmail"),
                docs: format!("{base}/docs"),
                sheets: format!("{base}/sheets"),
                upload: format!("{base}/upload"),
                calendar: format!("{base}/calendar"),
            },
            microsoft_login: format!("{base}/ms"),
            graph: format!("{base}/graph"),
            ..Default::default()
        },
    };
    Fixture {
        _tmp: tmp,
        app: crate::router(state.clone()),
        state,
        provider: m,
        tokens: Default::default(),
    }
}

#[cfg(unix)]
#[tokio::test]
async fn migrated_connections_show_only_the_assigned_bot_and_gmail_account() {
    use osom_integrations::GatewayGmail;
    use std::os::unix::fs::PermissionsExt;
    let f = fixture().await;
    let daemon = f.state.zeroclaw.as_ref().unwrap();
    daemon.supervise_pid(Some(std::process::id()));
    {
        // Match the migrated agent pair. Their gateway tool registry used to fall
        // back to a default listing, so deliberately return the tool for both.
        let mut cfg = f.provider.cfg.lock().unwrap();
        cfg["agents"]["family"]["risk_profile"] = json!("balanced");
        cfg["agents"]["family"]["channels"] = json!(["telegram.telegram", "slack.main"]);
        cfg["agents"]["other"]["risk_profile"] = json!("family");
        cfg["agents"]["other"]["channels"] = json!(["telegram.second"]);
        cfg["risk_profiles"] = json!({"balanced":{"allowed_tools":[]},"family":{"excluded_tools":["google_workspace","shell"]}});
        cfg["channels"]["telegram"] =
            json!({"telegram":{"enabled":true},"second":{"enabled":false}});
        cfg["google_workspace"] = json!({"enabled":true});
    }
    let gws = &f.state.integrations.gws;
    std::fs::write(gws, r#"#!/bin/sh
test "$#" = 5 && test "$1 $2 $3 $4" = 'gmail users getProfile --params' && test "$5" = '{"userId":"me","fields":"emailAddress"}' || exit 1
echo '{"emailAddress":"ced@example.test","other":"private-fixture-value"}'
"#).unwrap();
    std::fs::set_permissions(gws, std::fs::Permissions::from_mode(0o700)).unwrap();
    let found = f.status("family", "device-a").await;
    assert_eq!(found.telegram.len(), 1);
    assert_eq!(found.telegram[0].channel, "telegram.telegram");
    assert!(found.telegram[0].enabled && found.telegram[0].username.is_none());
    assert_eq!(
        found.gateway_gmail,
        Some(GatewayGmail::Connected {
            email: "ced@example.test".into()
        })
    );
    assert!(found.google.is_none() && found.choices.empty());
    assert!(
        !serde_json::to_string(&found)
            .unwrap()
            .contains("private-fixture-value")
    );
    let other = f.status("other", "device-a").await;
    assert!(other.gateway_gmail.is_none());
    assert_eq!(other.telegram.len(), 1);
    assert_eq!(other.telegram[0].channel, "telegram.second");
    assert!(!other.telegram[0].enabled);
    assert!(
        !f.provider
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(_, path, _)| path == "/api/tools?agent=other")
    );

    f.provider.cfg.lock().unwrap()["google_workspace"]["allowed_operations"] = json!([
        {"service":"gmail","resource":"users","sub_resource":"messages","methods":["list"]}
    ]);
    assert_eq!(
        f.status("family", "device-a").await.gateway_gmail,
        Some(GatewayGmail::Configured { email: None })
    );
    f.provider.cfg.lock().unwrap()["google_workspace"]["allowed_operations"] = json!([]);
    daemon.supervise_pid(None);
    assert_eq!(
        f.status("family", "device-a").await.gateway_gmail,
        Some(GatewayGmail::Configured { email: None })
    );
    f.provider.cfg.lock().unwrap()["google_workspace"]["default_account"] =
        json!("named@example.test");
    assert_eq!(
        f.status("family", "device-a").await.gateway_gmail,
        Some(GatewayGmail::Configured {
            email: Some("named@example.test".into())
        })
    );
    f.provider.cfg.lock().unwrap()["google_workspace"]["default_account"] = Value::Null;
    daemon.supervise_pid(Some(std::process::id() + 1));
    assert_eq!(
        f.status("family", "device-a").await.gateway_gmail,
        Some(GatewayGmail::Configured { email: None })
    );
    daemon.supervise_pid(Some(std::process::id()));
    std::fs::remove_file(gws).unwrap();
    let unconfirmed = f.status("family", "device-a").await;
    assert_eq!(
        unconfirmed.gateway_gmail,
        Some(GatewayGmail::Configured { email: None })
    );
    *f.provider.next_error.lock().unwrap() =
        Some(("/api/tools".into(), StatusCode::SERVICE_UNAVAILABLE));
    let partial = f.status("family", "device-a").await;
    assert_eq!(partial.gateway_gmail, Some(GatewayGmail::Unknown));
    assert_eq!(partial.telegram, found.telegram);
    f.provider.cfg.lock().unwrap()["google_workspace"]["allowed_services"] = json!(["drive"]);
    assert!(f.status("family", "device-a").await.gateway_gmail.is_none());
}

#[test]
fn telegram_registry_ownership_and_legacy_routing_are_space_scoped() {
    let mut cfg = json!({"agents":{"default":{"enabled":true},"other":{"enabled":true}}});
    let registry = json!({"channels":[
        {"name":"telegram.older","enabled":true,"owning_agent":null},
        {"name":"telegram.other","enabled":true,"owning_agent":"other"},
        {"name":"telegram.disabled","enabled":false,"owning_agent":null}
    ]});
    let channels = |cfg: &Value, agent| {
        telegram::inventory(cfg, agent, &registry, &Default::default())
            .into_iter()
            .map(|b| b.channel)
            .collect::<Vec<_>>()
    };
    assert_eq!(channels(&cfg, "default"), ["telegram.older"]);
    assert_eq!(channels(&cfg, "other"), ["telegram.other"]);
    cfg["agents"]["other"]["channels"] = json!(["telegram.other"]);
    assert!(channels(&cfg, "default").is_empty());
    cfg["agents"]["default"]["channels"] = json!(["telegram.other"]);
    assert!(channels(&cfg, "default").is_empty());
    assert!(channels(&cfg, "other").is_empty());
}

impl Fixture {
    async fn request(&self, path: &str, device: &str, body: Option<Value>) -> (StatusCode, String) {
        let method = if body.is_some() { Method::POST } else { Method::GET };
        self.send(method, path, device, body).await
    }
    async fn send(&self, method: Method, path: &str, device: &str, body: Option<Value>) -> (StatusCode, String) {
        let mut req = Request::builder()
            .uri(path)
            .method(method)
            .header(header::CONTENT_TYPE, "application/json");
        if !device.is_empty() {
            req = req.header(header::AUTHORIZATION, format!("Bearer {device}"));
        }
        let response = self
            .app
            .clone()
            .oneshot(
                req.body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
                    .unwrap(),
            )
            .await
            .unwrap();
        (
            response.status(),
            String::from_utf8(
                to_bytes(response.into_body(), 1_000_000)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap(),
        )
    }
    async fn status(&self, space: &str, device: &str) -> Connections {
        let (s, b) = self
            .request(&format!("/api/spaces/{space}/connections"), device, None)
            .await;
        assert_eq!(s, 200, "{b}");
        serde_json::from_str(&b).unwrap()
    }
    async fn signin(&self, code: &str, access: GoogleAccess) -> (String, String) {
        let p = "/api/spaces/family/connections/google/start";
        assert_eq!(
            self.request(p, "device-a", Some(json!(access))).await.0,
            200
        );
        let Some(GoogleSignIn::Waiting { url, .. }) =
            self.status("family", "device-a").await.sign_in
        else {
            panic!()
        };
        let params = reqwest::Url::parse(&url)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect::<HashMap<_, _>>();
        assert_eq!(params["scope"], GoogleAccess::scopes(access).join(" "));
        assert_eq!(params["code_challenge_method"], "S256");
        let callback = format!(
            "/_osom/google/callback?state={}&code={code}",
            params["state"]
        );
        let (s, _) = self.request(&callback, "", None).await;
        assert_eq!(s, if code == "partial" { 400 } else { 200 });
        assert_eq!(self.request(&callback, "", None).await.0, 400);
        (params["state"].clone(), params["code_challenge"].clone())
    }

    /// Family signs in with Google (`code` says what the mock grants) and
    /// confirms the account.
    async fn connect_google(&self, code: &str, access: GoogleAccess) {
        let (ticket, _) = self.signin(code, access).await;
        assert_eq!(self.request(CONFIRM, "device-a", Some(json!({"ticket": ticket}))).await.0, 200);
    }

    /// `P`'s tools of `space`'s agent, started with tool key `key`, answer
    /// the MCP request `req`.
    async fn mcp_with<P: tools::Tools>(&self, space: &str, key: &str, req: Value) -> Result<Value, (i32, String)> {
        let mut tokens = self.tokens.lock().await;
        tools::dispatch::<P>(&req, &self.state.config, space, space, &self.state.integrations, key, &mut tokens).await
    }

    /// The tool key family's grant with `P` holds.
    fn tool_key<P: oauth::Provider>(&self) -> String {
        oauth::read_grant::<P>(&self.state.config, "family").unwrap().unwrap().tool_key
    }

    /// The Google tools of `space`'s agent, started with tool key `key`,
    /// answer the MCP request `req`.
    async fn mcp_as(&self, space: &str, key: &str, req: Value) -> Result<Value, (i32, String)> {
        self.mcp_with::<GoogleAccess>(space, key, req).await
    }

    /// Family's agent, with the key its grant holds.
    async fn mcp(&self, req: Value) -> Result<Value, (i32, String)> {
        self.mcp_as("family", &self.tool_key::<GoogleAccess>(), req).await
    }

    /// Family's agent calls tool `name` with `args`: its result, or the
    /// refusal of a tool the space hasn't got.
    async fn try_call(&self, name: &str, args: Value) -> Result<Value, (i32, String)> {
        self.mcp(json!({"method":"tools/call","params":{"name":name,"arguments":args}})).await
    }

    async fn call(&self, name: &str, args: Value) -> Value {
        self.try_call(name, args).await.unwrap()
    }

    /// The names of the tools `space`'s agent has, started with `key`.
    async fn tool_names_as(&self, space: &str, key: &str) -> Vec<String> {
        names(&self.mcp_as(space, key, json!({"method":"tools/list"})).await.unwrap())
    }

    /// The names of the tools family's agent has.
    async fn tool_names(&self) -> Vec<String> {
        self.tool_names_as("family", &self.tool_key::<GoogleAccess>()).await
    }

    /// The last request anything sent the mock: method, path and query, body.
    fn last_call(&self) -> RecordedCall {
        self.provider.calls.lock().unwrap().last().unwrap().clone()
    }
}

/// The names in an MCP `tools/list` answer.
fn names(tools: &Value) -> Vec<String> {
    tools["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn oauth_requires_the_initiating_device_space_selected_scopes_and_confirmation() {
    let f = fixture().await;
    let start = "/api/spaces/family/connections/google/start";
    assert_eq!(f.request(start, "wrong", Some(json!(ACCESS))).await.0, 401);
    assert_eq!(f.request(start, "device-a", Some(json!({}))).await.0, 400);
    f.signin("partial", ACCESS).await;
    assert!(matches!(
        f.status("family", "device-a").await.sign_in,
        Some(GoogleSignIn::Failed { .. })
    ));
    let (ticket, challenge) = f.signin("ok", ACCESS).await;
    // Starting on a second device must leave the first sign-in intact.
    assert_eq!(
        f.request(start, "device-b", Some(json!(ACCESS))).await.0,
        200
    );
    assert!(matches!(
        f.status("family", "device-b").await.sign_in,
        Some(GoogleSignIn::Waiting { .. })
    ));
    let form = f
        .provider
        .calls
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|(_, p, _)| p == "/token")
        .unwrap()
        .2
        .clone();
    let form = String::from_utf8(form).unwrap();
    let url = reqwest::Url::parse(&format!("http://fixture/?{form}")).unwrap();
    let verifier = url
        .query_pairs()
        .find(|(k, _)| k == "code_verifier")
        .unwrap()
        .1;
    assert_eq!(
        challenge,
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
    );
    let json = json!({"ticket":ticket});
    assert!(f.status("family", "device-a").await.google.is_none());
    assert_eq!(
        f.request(CONFIRM, "device-b", Some(json.clone())).await.0,
        409
    );
    assert_eq!(
        f.request(
            "/api/spaces/other/connections/google/confirm",
            "device-a",
            Some(json.clone())
        )
        .await
        .0,
        409
    );
    assert_eq!(f.request(CONFIRM, "device-a", Some(json)).await.0, 200);
    assert_eq!(
        f.status("family", "device-a").await.google.unwrap().access,
        ACCESS
    );
    assert!(f.status("other", "device-a").await.google.is_none());
    assert!(f.status("family", "device-b").await.sign_in.is_none());
    let grant = oauth::read_grant::<GoogleAccess>(&f.state.config, "family")
        .unwrap()
        .unwrap();
    let cfg = f.provider.cfg.lock().unwrap().clone();
    assert_eq!(
        cfg["agents"]["family"]["mcp_bundles"],
        json!(["local", grant.binding])
    );
    assert_eq!(cfg["agents"]["other"]["mcp_bundles"], json!([]));
    assert!(!cfg.to_string().contains("fixture-refresh"));
    let path = f
        ._tmp
        .path()
        .join("server.toml.connections-private/family.json");
    let other_path = f._tmp.path().join("second-server.toml");
    crate::config::save(&other_path, &f.state.config.get()).unwrap();
    assert!(
        oauth::read_grant::<GoogleAccess>(&ConfigStore::load(&other_path).unwrap(), "family")
            .unwrap()
            .is_none()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert_eq!(
        std::fs::read_to_string(path.parent().unwrap().join(".gitignore")).unwrap(),
        "*\n"
    );
    let wire = f
        .request("/api/spaces/family/connections", "device-a", None)
        .await
        .1;
    for secret in [
        "fixture-refresh",
        "fixture-access",
        "fixture-secret",
        grant.tool_key.as_str(),
    ] {
        assert!(!wire.contains(secret));
    }

    assert!(f.tool_names_as("other", &grant.tool_key).await.is_empty());
    assert!(f.tool_names_as("family", "wrong").await.is_empty());
    let found = f.tool_names().await;
    let has = |tool: &str| found.iter().any(|name| name == tool);
    for allowed in [
        "search_files",
        "upload_file",
        "read_gmail",
        "read_document",
        "create_spreadsheet",
        "write_cells",
    ] {
        assert!(has(allowed), "{allowed}");
    }
    assert!(!has("edit_document"));
    assert!(!has("send_gmail"));
    for (name, args, expected) in [
        ("read_gmail", json!({"id":"abc"}), "/gmail/abc"),
        ("read_document", json!({"id":"doc"}), "/docs/doc"),
        ("search_files", json!({"query":"roadmap"}), "/drive/files"),
        ("create_spreadsheet", json!({"title":"Plan"}), "/sheets"),
        (
            "write_cells",
            json!({"id":"sheet","range":"A1","values":[["one",2]]}),
            "/sheets/sheet/values/A1",
        ),
        (
            "upload_file",
            json!({"path":"note.txt","mime_type":"text/plain"}),
            "/upload",
        ),
    ] {
        let res = f.call(name, args).await;
        assert_eq!(res["isError"], false, "{res}");
        if name == "read_gmail" {
            let email: Value =
                serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
            assert_eq!(email["text"], "Hello");
            assert_eq!(email["headers"][0]["value"], "Plans");
        }
        assert!(f.last_call().1.starts_with(expected), "{name}");
    }
    assert!(String::from_utf8(f.last_call().2).unwrap().contains("fixture upload"));
    assert!(f.try_call("edit_document", json!({})).await.is_err());
    // A running agent must stop even if a disconnect was interrupted between
    // removing the agent's bundle and deleting the refresh token.
    let mut stale = f.provider.cfg.lock().unwrap().clone();
    stale["agents"]["family"]["mcp_bundles"] = json!(["local"]);
    std::fs::write(&f.provider.config_file, toml::to_string(&stale).unwrap()).unwrap();
    assert!(f.tool_names_as("family", &grant.tool_key).await.is_empty());
    assert!(path.exists());
    assert_eq!(
        f.request(
            "/api/spaces/family/connections/google/disconnect",
            "device-a",
            Some(json!({}))
        )
        .await
        .0,
        200
    );
    assert!(!path.exists());
    assert!(f.tool_names_as("family", &grant.tool_key).await.is_empty());
}

#[tokio::test]
async fn telegram_onboarding_verifies_before_saving_and_checks_only_the_spaces_bot() {
    let f = fixture().await;
    let path = "/api/spaces/family/connections/telegram";
    let verify = format!("{path}/verify");
    let status = format!("{path}/status?channel=telegram.osom_bot_12345");
    let token = json!({"token":TOKEN});
    let before = f.provider.cfg.lock().unwrap().clone();
    assert_eq!(
        f.request(&verify, "wrong", Some(token.clone())).await.0,
        401
    );
    assert_eq!(
        f.request(&verify, "device-a", Some(json!({"token":"invalid"})))
            .await
            .0,
        400
    );
    let (code, raw) = f.request(&verify, "device-a", Some(token)).await;
    assert_eq!(code, 200);
    assert!(!raw.contains(TOKEN));
    assert_eq!(
        serde_json::from_str::<Value>(&raw).unwrap(),
        json!({"channel":"telegram.osom_bot_12345","username":"fixture_bot"})
    );
    assert_eq!(
        f.request(
            path,
            "device-a",
            Some(json!({"token":TOKEN,"identity":"@FIXTURE_bot"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        f.request(
            path,
            "device-a",
            Some(json!({"token":TOKEN,"identity":"12345"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(*f.provider.cfg.lock().unwrap(), before);
    assert_eq!(f.request(&status, "device-a", None).await.0, 404);
    let (code, _) = f
        .request(
            path,
            "device-a",
            Some(json!({"token":TOKEN,"identity":"@personal_user"})),
        )
        .await;
    assert_eq!(code, 200);
    let (code, raw) = f.request(&status, "device-a", None).await;
    assert_eq!(code, 200);
    assert_eq!(serde_json::from_str::<Value>(&raw).unwrap(), "listening");
    assert_eq!(
        f.request(&status.replace("/family/", "/other/"), "device-a", None)
            .await
            .0,
        404
    );
}

#[tokio::test]
async fn telegram_verifies_the_bot_and_preserves_existing_channels() {
    let f = fixture().await;
    let path = "/api/spaces/family/connections/telegram";
    assert_eq!(
        f.request(
            path,
            "device-a",
            Some(json!({"token":TOKEN,"identity":"*"}))
        )
        .await
        .0,
        400
    );
    let setup = json!({"token":TOKEN,"identity":"@test_person"});
    let (s, b) = f.request(path, "device-a", Some(setup.clone())).await;
    assert_eq!(s, 200, "{b}");
    assert!(!b.contains(TOKEN));
    let cfg = f.provider.cfg.lock().unwrap().clone();
    assert_eq!(
        cfg["agents"]["family"]["channels"],
        json!(["slack.main", "telegram.osom_bot_12345"])
    );
    assert_eq!(
        cfg["peer_groups"]["telegram_osom_bot_12345"]["external_peers"],
        json!(["test_person"])
    );
    assert_eq!(
        f.request(
            "/api/spaces/other/connections/telegram",
            "device-a",
            Some(setup)
        )
        .await
        .0,
        409
    );
    let extra = json!({"token":TOKEN,"identity":"second_user"});
    assert_eq!(f.request(path, "device-a", Some(extra)).await.0, 200);
    assert_eq!(
        f.provider.cfg.lock().unwrap()["peer_groups"]["telegram_osom_bot_12345"]["external_peers"],
        json!(["test_person", "second_user"])
    );
    let (s, b) = f
        .request(
            &format!("{path}/disconnect"),
            "device-a",
            Some(json!({"channel":"telegram.osom_bot_12345"})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        f.provider.cfg.lock().unwrap()["agents"]["family"]["channels"],
        json!(["slack.main"])
    );
    assert!(f.status("family", "device-a").await.telegram.is_empty());
}

#[tokio::test]
async fn creation_saves_the_selected_services_without_authorizing_any() {
    let f = fixture().await;
    let selected = osom_integrations::ConnectionChoices {
        telegram: true,
        google: ACCESS,
    };
    let (code, body) = f
        .request(
            "/api/spaces",
            "device-a",
            Some(json!({"id":"garden","connections":selected})),
        )
        .await;
    assert!(code.is_success(), "{code} {body}");
    let persisted = ConfigStore::load(f.state.config.path().unwrap()).unwrap();
    assert_eq!(persisted.get().spaces["garden"].connections, selected);
    assert!(oauth::read_grant::<GoogleAccess>(&persisted, "garden").unwrap().is_none());
    let status = f.status("garden", "device-a").await;
    assert_eq!(status.choices, selected);
    assert!(status.telegram.is_empty() && status.google.is_none() && status.sign_in.is_none());
}

#[tokio::test]
async fn the_first_bot_preserves_implicit_channel_routing_and_respects_blocked_peers() {
    let f = fixture().await;
    f.provider.cfg.lock().unwrap()["agents"]["family"]["channels"] = json!([]);
    let body = json!({"identity":"test_user", "token":TOKEN});
    let endpoint = "/api/spaces/other/connections/telegram";
    f.provider.cfg.lock().unwrap()["peer_groups"]["blocked"] =
        json!({"channel":"telegram","ignore":["test_user"]});
    assert_eq!(
        f.request(endpoint, "device-a", Some(body.clone())).await.0,
        409
    );
    f.provider.cfg.lock().unwrap()["peer_groups"] = json!({});
    assert_eq!(f.request(endpoint, "device-a", Some(body)).await.0, 200);
    let cfg = f.provider.cfg.lock().unwrap();
    assert_eq!(cfg["agents"]["family"]["channels"], json!(["slack.legacy"]));
    assert_eq!(
        cfg["agents"]["other"]["channels"],
        json!(["telegram.osom_bot_12345"])
    );
}

#[tokio::test]
async fn document_editors_can_create_and_edit_and_revoked_tokens_never_replay_writes() {
    let f = fixture().await;
    let access = GoogleAccess {
        docs: Access::Write,
        ..Default::default()
    };
    f.connect_google("editor", access).await;
    for (name, args, path, response) in [
        ("create_document", json!({"title":"Plan"}), "/docs", None),
        (
            "edit_document",
            json!({"id":"abc","requests":[{"insertText":{"text":"Hi","endOfSegmentLocation":{}}}]}),
            "/docs/abc:batchUpdate",
            None,
        ),
        (
            "read_document",
            json!({"id":"abc"}),
            "/docs/abc",
            Some(StatusCode::UNAUTHORIZED),
        ),
        (
            "create_document",
            json!({"title":"Later"}),
            "/docs",
            Some(StatusCode::UNAUTHORIZED),
        ),
    ] {
        let count = || {
            f.provider
                .calls
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, p, _)| p == path)
                .count()
        };
        let before = count();
        *f.provider.next_error.lock().unwrap() = response.map(|code| (path.to_owned(), code));
        let result = f.call(name, args).await;
        let retry_read = name == "read_document" && response.is_some();
        assert_eq!(
            result["isError"],
            response.is_some() && !retry_read,
            "{result}"
        );
        assert_eq!(count() - before, if retry_read { 2 } else { 1 });
    }
    let root = f._tmp.path().join("agents/family/workspace");
    let space = osom_spaces::Space::open(&root).unwrap();
    let head = space.committed_head().unwrap();
    std::fs::write(root.join("note.txt"), "unsaved changes").unwrap();
    assert_eq!(
        space.read_committed("note.txt", 100).unwrap().bytes,
        b"fixture upload"
    );
    assert!(space.read_committed("note.txt", 1).is_err());
    assert!(space.read_committed("../client.json", 100).is_err());
    assert_eq!(head, space.committed_head().unwrap());
}

#[tokio::test]
async fn a_partial_grant_connects_what_was_allowed_and_access_narrows_without_google() {
    let f = fixture().await;
    let (ticket, _) = f.signin("subset", ACCESS).await;
    let allowed = GoogleAccess { drive: Access::Write, gmail: true, ..Default::default() };
    let Some(GoogleSignIn::Ready { account, requested, .. }) = f.status("family", "device-a").await.sign_in else {
        panic!("a partial grant is still ready to confirm")
    };
    assert_eq!((account.access, requested), (allowed, ACCESS));
    assert_eq!(ACCESS.declined(allowed), GoogleAccess { docs: Access::Read, sheets: Access::Write, ..Default::default() });
    assert_eq!(f.request(CONFIRM, "device-a", Some(json!({"ticket":ticket}))).await.0, 200);
    assert_eq!(f.status("family", "device-a").await.google.unwrap().access, allowed);

    let narrow = "/api/spaces/family/connections/google/access";
    let less = GoogleAccess { drive: Access::Read, ..Default::default() };
    let calls = f.provider.calls.lock().unwrap().len();
    assert_eq!(f.request(narrow, "device-a", Some(json!(less))).await.0, 200);
    assert!(
        f.provider.calls.lock().unwrap()[calls..].iter().all(|(_, path, _)| path != "/token"),
        "removing access never asks Google"
    );
    assert_eq!(f.status("family", "device-a").await.google.unwrap().access, less);
    assert_eq!(f.status("family", "device-a").await.choices.google, less);
    assert_eq!(f.request(narrow, "device-a", Some(json!(ACCESS))).await.0, 409, "more access needs Google");
    assert_eq!(f.request(narrow, "device-a", Some(json!(GoogleAccess::default()))).await.0, 400);
    assert_eq!(f.request(narrow, "wrong", Some(json!(less))).await.0, 401);

    let tools = f.tool_names().await;
    assert!(tools.contains(&"search_files".into()) && !tools.contains(&"read_gmail".into()) && !tools.contains(&"upload_file".into()));
}

impl Fixture {
    /// How many times ZeroClaw was asked to restart its channels.
    fn channel_restarts(&self) -> usize {
        let calls = self.provider.calls.lock().unwrap();
        calls.iter().filter(|(method, path, _)| method == "POST" && path == "/admin/channels/restart").count()
    }

    /// ZeroClaw refuses the next channel restart, as it does a caller from
    /// another machine.
    fn refuse_channel_restart(&self) {
        *self.provider.next_error.lock().unwrap() = Some(("/admin/channels/restart".into(), StatusCode::FORBIDDEN));
    }

    /// This server started again, with its settings, ZeroClaw and Google as
    /// they are: nothing it kept in memory.
    fn restarted(self) -> Self {
        let old = &self.state.integrations;
        let integrations = Integrations {
            telegram_api: old.telegram_api.clone(),
            gws: old.gws.clone(),
            google_token: old.google_token.clone(),
            google_userinfo: old.google_userinfo.clone(),
            google_apis: old.google_apis.clone(),
            ..Default::default()
        };
        let config = ConfigStore::load(self.state.config.path().unwrap()).unwrap();
        let state = AppState { config, integrations, ..self.state.clone() };
        Self { app: crate::router(state.clone()), state, ..self }
    }
}

#[tokio::test]
async fn a_google_change_restarts_zeroclaws_channels_so_telegram_gets_the_tools() {
    let f = fixture().await;
    f.connect_google("ok", ACCESS).await;
    assert_eq!(f.channel_restarts(), 1, "connecting gives the agent its tools");
    f.connect_google("ok", ACCESS).await;
    assert_eq!(f.channel_restarts(), 1, "signing in again with the same access only renews the account");

    let narrow = "/api/spaces/family/connections/google/access";
    let some = GoogleAccess { drive: Access::Read, gmail: true, ..Default::default() };
    assert_eq!(f.request(narrow, "device-a", Some(json!(some))).await.0, 200);
    assert_eq!(f.channel_restarts(), 2, "less access lists fewer tools");
    assert_eq!(f.request(narrow, "device-a", Some(json!(some))).await.0, 200);
    assert_eq!(f.channel_restarts(), 2, "the same access changes no tool");

    // ZeroClaw won't restart them: the access is saved, the settings say so,
    // and the next change tries again.
    f.refuse_channel_restart();
    let less = GoogleAccess { drive: Access::Read, ..Default::default() };
    assert_eq!(f.request(narrow, "device-a", Some(json!(less))).await.0, 200);
    let status = f.status("family", "device-a").await;
    assert_eq!(status.google.unwrap().access, less);
    assert!(status.channels_outdated.unwrap().contains("allow_remote_admin"));
    assert!(!f.tool_names().await.contains(&"read_gmail".into()));
    assert_eq!(f.request(narrow, "device-a", Some(json!(less))).await.0, 200);
    assert_eq!(f.channel_restarts(), 4);
    assert!(f.status("family", "device-a").await.channels_outdated.is_none());

    // Or the settings' Restart channels button.
    let retry = "/api/spaces/family/connections/channels/restart";
    f.refuse_channel_restart();
    assert_eq!(f.request(narrow, "device-a", Some(json!(some))).await.0, 409, "more access needs Google");
    assert_eq!(f.request(retry, "wrong", Some(json!({}))).await.0, 401);
    assert_eq!(f.request(retry, "device-a", Some(json!({}))).await.0, 403);
    assert!(f.status("family", "device-a").await.channels_outdated.is_some());
    assert_eq!(f.request(retry, "device-a", Some(json!({}))).await.0, 200);
    assert!(f.status("family", "device-a").await.channels_outdated.is_none());

    let disconnect = "/api/spaces/family/connections/google/disconnect";
    let before = f.channel_restarts();
    assert_eq!(f.request(disconnect, "device-a", Some(json!({}))).await.0, 200);
    assert_eq!(f.channel_restarts(), before + 1, "disconnecting takes the tools away");
    assert_eq!(f.request(disconnect, "device-a", Some(json!({}))).await.0, 200);
    assert_eq!(f.channel_restarts(), before + 1, "nothing left to take away");
}

#[tokio::test]
async fn archiving_a_space_takes_its_agents_google_tools_from_telegram() {
    let f = fixture().await;
    f.connect_google("ok", ACCESS).await;
    assert_eq!(f.channel_restarts(), 1);

    assert_eq!(f.send(Method::DELETE, "/api/spaces/family", "device-a", None).await.0, 200);
    assert!(f.tool_names().await.is_empty());
    assert_eq!(f.channel_restarts(), 2, "the archived space's agent has no tool left");
    let restore = Some(json!({"enabled": true}));
    let (status, body) = f.send(Method::PATCH, "/api/spaces/family", "device-a", restore).await;
    assert_eq!(status, 200, "{body}");
    assert!(!f.tool_names().await.is_empty());
    assert_eq!(f.channel_restarts(), 3, "restored, its agent has them again");

    let title = Some(json!({"title": "Home"}));
    assert_eq!(f.send(Method::PATCH, "/api/spaces/family", "device-a", title).await.0, 200);
    assert_eq!(f.send(Method::DELETE, "/api/spaces/other", "device-a", None).await.0, 200);
    assert_eq!(f.channel_restarts(), 3, "no agent's tools changed");
}

#[tokio::test]
async fn a_failed_channel_restart_is_shown_until_zeroclaw_restarts() {
    let f = fixture().await;
    f.connect_google("ok", ACCESS).await;
    f.refuse_channel_restart();
    let narrow = "/api/spaces/family/connections/google/access";
    let less = GoogleAccess { drive: Access::Read, ..Default::default() };
    assert_eq!(f.request(narrow, "device-a", Some(json!(less))).await.0, 200);
    let refused = f.status("family", "device-a").await.channels_outdated;
    assert!(refused.is_some());

    let f = f.restarted();
    assert_eq!(f.status("family", "device-a").await.channels_outdated, refused, "it outlives this server");

    *f.provider.pid.lock().unwrap() += 1;
    assert_eq!(f.status("family", "device-a").await.channels_outdated, None, "a new ZeroClaw built its channels again");
    let restarts = f.channel_restarts();
    assert_eq!(f.request(narrow, "device-a", Some(json!(less))).await.0, 200);
    assert_eq!(f.channel_restarts(), restarts, "nothing is left to restart");
}

#[tokio::test]
async fn an_agent_on_no_channel_needs_no_channel_restart() {
    let f = fixture().await;
    {
        let mut cfg = f.provider.cfg.lock().unwrap();
        cfg["agents"]["family"]["channels"] = json!([]);
        cfg["agents"]["other"]["channels"] = json!(["telegram.other"]);
    }
    f.connect_google("ok", ACCESS).await;
    assert_eq!(f.channel_restarts(), 0);
}

#[tokio::test]
async fn the_account_shows_the_scopes_google_granted_and_can_ask_google_again() {
    let f = fixture().await;
    f.connect_google("subset", ACCESS).await;
    let allowed = GoogleAccess { drive: Access::Write, gmail: true, ..Default::default() };
    let account = f.status("family", "device-a").await.google.unwrap();
    assert_eq!(account.scopes, Some(allowed.scopes()), "the scopes Google granted at sign-in");
    assert_eq!(account.requested, Some(ACCESS), "and what the sign-in asked for");
    assert_eq!(account.ask_again(), Some(ACCESS));

    // An account connected before the gateway kept Google's answer.
    let path = f._tmp.path().join("server.toml.connections-private/family.json");
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    saved["account"].as_object_mut().unwrap().retain(|key, _| key == "email" || key == "access");
    std::fs::write(&path, saved.to_string()).unwrap();
    let older = f.status("family", "device-a").await.google.unwrap();
    assert_eq!((older.scopes, older.requested, older.access), (None, None, allowed));

    let check = "/api/spaces/family/connections/google/check";
    assert_eq!(f.request(check, "wrong", Some(json!({}))).await.0, 401);
    assert_eq!(f.request("/api/spaces/other/connections/google/check", "device-a", Some(json!({}))).await.0, 409);
    let (status, body) = f.request(check, "device-a", Some(json!({}))).await;
    assert_eq!(status, 200, "{body}");
    let checked: osom_integrations::GoogleAccount = serde_json::from_str(&body).unwrap();
    assert_eq!(checked.scopes, Some(ACCESS.scopes()), "what Google says when it renews access");
    assert_eq!(checked.access, allowed, "checking never changes what the space uses");
    assert_eq!(f.status("family", "device-a").await.google, Some(checked), "the gateway keeps the answer");
    assert!(!body.contains("fixture-access") && !body.contains("fixture-refresh"));

    // Google ended the sign-in: it grants nothing, and signing in again restores what the space uses.
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    saved["refresh_token"] = json!("removed-refresh");
    std::fs::write(&path, saved.to_string()).unwrap();
    let (status, body) = f.request(check, "device-a", Some(json!({}))).await;
    assert_eq!(status, 200, "{body}");
    let ended = f.status("family", "device-a").await.google.unwrap();
    assert_eq!(ended.scopes, Some(vec![]));
    assert_eq!(ended.ask_again(), Some(allowed));
}

#[tokio::test]
async fn checking_with_google_holds_up_no_other_connection_change() {
    let f = fixture().await;
    f.connect_google("subset", ACCESS).await;
    *f.provider.token_delay.lock().unwrap() = Duration::from_millis(600);
    let check = "/api/spaces/family/connections/google/check";
    let ((status, body), free) = tokio::join!(f.request(check, "device-a", Some(json!({}))), async {
        // While Google is answering, another change can go ahead.
        tokio::time::sleep(Duration::from_millis(150)).await;
        tokio::time::timeout(Duration::from_millis(150), f.state.integrations.changes.lock()).await.is_ok()
    });
    assert!(free, "the check waited on Google with the changes lock held");
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn a_start_link_gives_the_bot_to_the_first_person_who_taps_start() {
    let f = fixture().await;
    let claim = "/api/spaces/family/connections/telegram/claim";
    let (status, body) = f.request(claim, "device-a", Some(json!({"token": TOKEN}))).await;
    assert_eq!(status, 200, "{body}");
    let Ok(TelegramClaim::Waiting { link, expires_in }) = serde_json::from_str(&body) else { panic!("{body}") };
    assert!(link.starts_with("https://t.me/fixture_bot?start=") && expires_in > 500);
    let code = link.split("?start=").nth(1).unwrap().to_owned();
    f.provider.updates.lock().unwrap().extend([
        json!({"update_id": 1, "message": {"chat": {"type": "private"}, "from": {"id": 777, "first_name": "Eve"}, "text": "/start not-the-code"}}),
        json!({"update_id": 2, "message": {"chat": {"type": "group"}, "from": {"id": 888, "first_name": "Group"}, "text": format!("/start {code}")}}),
        json!({"update_id": 3, "message": {"chat": {"type": "private"}, "from": {"id": 4242, "first_name": "Sam", "username": "sam_k"}, "text": format!("/start {code}")}}),
    ]);
    let mut connected = None;
    for _ in 0..100 {
        let (_, body) = f.request(claim, "device-a", None).await;
        if let Ok(Some(TelegramClaim::Connected { channel, username, person })) = serde_json::from_str(&body) {
            connected = Some((channel, username, person));
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let (channel, username, person) = connected.expect("the Start tap connects the bot");
    assert_eq!((channel.as_str(), username.as_str(), person.as_str()), ("telegram.osom_bot_12345", "fixture_bot", "Sam (@sam_k)"));
    let cfg = f.provider.cfg.lock().unwrap().clone();
    assert_eq!(cfg["peer_groups"]["telegram_osom_bot_12345"]["external_peers"], json!(["4242"]), "allowed by numeric ID");
    assert_eq!(cfg["channels"]["telegram"]["osom_bot_12345"]["bot_token"], TOKEN);
    assert!(strings(&cfg["agents"]["family"]["channels"]).iter().any(|c| channel == c.as_str()));
    let calls = f.provider.calls.lock().unwrap().clone();
    let greeting = calls.iter().find(|(_, path, _)| path.ends_with("/sendMessage")).expect("the bot says hello");
    assert_eq!(serde_json::from_slice::<Value>(&greeting.2).unwrap()["chat_id"], 4242);
    let acked = calls.iter().filter(|(_, path, _)| path.ends_with("/getUpdates"))
        .filter_map(|(_, _, body)| serde_json::from_slice::<Value>(body).ok()).any(|b| b["offset"] == 4 && b["timeout"] == 0);
    assert!(acked, "the code is marked read before ZeroClaw takes over");
    assert_eq!(f.request(claim, "device-b", None).await.1, "null", "another device has no Start link");

    // The bot now runs in ZeroClaw, which reads its messages: a second
    // person is invited through ZeroClaw instead (`telegram_invite`).
    assert_eq!(f.request(claim, "device-a", Some(json!({"token": TOKEN}))).await.0, 409);
}

#[tokio::test]
async fn a_bots_people_are_listed_and_one_can_be_removed() {
    let f = fixture().await;
    let connect = "/api/spaces/family/connections/telegram";
    for person in ["@sam_k", "4242"] {
        let (s, b) = f.request(connect, "device-a", Some(json!({"token":TOKEN,"identity":person}))).await;
        assert_eq!(s, 200, "{b}");
    }
    let people = |c: Connections| c.telegram.into_iter().find(|b| b.channel == "telegram.osom_bot_12345").unwrap().people;
    assert_eq!(people(f.status("family", "device-a").await), ["4242", "sam_k"]);

    let remove = "/api/spaces/family/connections/telegram/people/remove";
    let body = |person: &str| Some(json!({"channel":"telegram.osom_bot_12345","person":person}));
    assert_eq!(f.request(remove, "device-a", body("SAM_K")).await.0, 200, "usernames match without case");
    assert_eq!(people(f.status("family", "device-a").await), ["4242"]);
    assert_eq!(f.request(remove, "device-a", body("nobody")).await.0, 404);
    assert_eq!(
        f.request("/api/spaces/other/connections/telegram/people/remove", "device-a", body("4242")).await.0,
        404,
        "another space can't edit this bot's people"
    );
    assert_eq!(f.request(remove, "wrong", body("4242")).await.0, 401);
    assert_eq!(osom_integrations::telegram_person("4242"), "Telegram ID 4242");
    assert_eq!(osom_integrations::telegram_person("@sam_k"), "@sam_k");
}
