//! The whole router against a fake ZeroClaw: the spaces API (at the root and
//! under `/_zeroclaw`), token checks, agent creation, forwarding (HTTP, SSE,
//! WebSocket), turn events, and osom-web.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, patch};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use osom_server::config::{ConfigStore, ServerConfig, SpaceConfig, Workspaces};
use osom_server::web::WebSource;
use osom_server::zeroclaw::ZeroClaw;
use osom_server::{AppState, committer, router};
use serde_json::{Value, json};
use tower::ServiceExt;

const GOOD: &str = "zc_good_token";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=T", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// What the fake ZeroClaw saw.
#[derive(Default)]
struct Seen {
    patches: Vec<(String, Value)>,
    forwarded: Vec<(String, HeaderMap)>,
}

type Fake = Arc<Mutex<Seen>>;

fn authorized(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        == Some(&format!("Bearer {GOOD}"))
}

async fn fake_status(headers: HeaderMap) -> StatusCode {
    if authorized(&headers) {
        StatusCode::OK
    } else {
        StatusCode::UNAUTHORIZED
    }
}

async fn fake_patch(
    State(seen): State<Fake>,
    headers: HeaderMap,
    Json(ops): Json<Value>,
) -> StatusCode {
    if !authorized(&headers) {
        return StatusCode::FORBIDDEN;
    }
    let bearer = headers[header::AUTHORIZATION]
        .to_str()
        .unwrap_or_default()
        .to_string();
    seen.lock().expect("seen").patches.push((bearer, ops));
    StatusCode::OK
}

async fn fake_echo(State(seen): State<Fake>, req: Request) -> Response {
    let path = req.uri().to_string();
    seen.lock()
        .expect("seen")
        .forwarded
        .push((path.clone(), req.headers().clone()));
    Json(json!({ "path": path })).into_response()
}

async fn fake_events() -> Response {
    let body = "data: {\"type\":\"agent_start\",\"agent_alias\":\"luc\"}\n\n\
                data: {\"type\":\"agent_end\",\"source\":\"observability\",\"agent_alias\":\"luc\"}\n\n";
    let stream = futures_util::stream::once(async move { Ok::<_, std::io::Error>(body) })
        .chain(futures_util::stream::pending());
    (
        [(header::CONTENT_TYPE, "text/event-stream")],
        Body::from_stream(stream),
    )
        .into_response()
}

/// A WebSocket echo that picks the client's first subprotocol, done by hand
/// (axum is built without its `ws` feature).
async fn fake_ws(mut req: Request) -> Response {
    let key = req.headers()["sec-websocket-key"].as_bytes().to_vec();
    let protocol = req
        .headers()
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|p| p.trim().to_string());
    let upgrade = hyper::upgrade::on(&mut req);
    tokio::spawn(async move {
        let io = hyper_util::rt::TokioIo::new(upgrade.await.expect("upgraded"));
        let mut ws = tokio_tungstenite::WebSocketStream::from_raw_socket(
            io,
            tokio_tungstenite::tungstenite::protocol::Role::Server,
            None,
        )
        .await;
        while let Some(Ok(msg)) = ws.next().await {
            if msg.is_text() && ws.send(msg).await.is_err() {
                break;
            }
        }
    });
    let mut res = Response::new(Body::empty());
    *res.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let h = res.headers_mut();
    h.insert(header::CONNECTION, "upgrade".parse().expect("value"));
    h.insert(header::UPGRADE, "websocket".parse().expect("value"));
    h.insert(
        "sec-websocket-accept",
        tokio_tungstenite::tungstenite::handshake::derive_accept_key(&key)
            .parse()
            .expect("value"),
    );
    if let Some(p) = protocol {
        h.insert("sec-websocket-protocol", p.parse().expect("value"));
    }
    res
}

async fn start(app: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .expect("serve");
    });
    addr
}

async fn fake_zeroclaw() -> (String, Fake) {
    let seen = Fake::default();
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/api/status", get(fake_status))
        .route("/api/config", patch(fake_patch))
        .route("/api/events", get(fake_events))
        .route("/ws/chat", any(fake_ws))
        .fallback(fake_echo)
        .with_state(seen.clone());
    (format!("http://{}", start(app).await), seen)
}

struct Fixture {
    _tmp: tempfile::TempDir,
    app: Router,
    head: String,
    zeroclaw_dir: std::path::PathBuf,
}

/// luc's workspace is a git repository, with `topics/` served as space
/// `home`. `zeroclaw` checks tokens when given; `web` is a bundle folder.
fn fixture(zeroclaw: Option<&str>, web: bool) -> Fixture {
    let tmp = tempfile::tempdir().expect("tempdir");
    let zc_dir = tmp.path().join("zeroclaw");
    let ws = zc_dir.join("agents/luc/workspace");
    std::fs::create_dir_all(ws.join("topics/car")).expect("mkdir");
    std::fs::write(ws.join("topics/car/README.md"), "# Car\n").expect("write");
    git(&ws, &["init", "-q"]);
    git(&ws, &["add", "-A"]);
    git(&ws, &["commit", "-qm", "init"]);
    let head = git(&ws, &["rev-parse", "HEAD"]);
    std::fs::write(
        zc_dir.join("config.toml"),
        "[agents.luc]\nmodel_provider = \"anthropic.main\"\n",
    )
    .expect("write");

    let mut config = ServerConfig::default();
    config.zeroclaw.dir = zc_dir.clone();
    config.spaces.insert(
        "home".into(),
        SpaceConfig {
            agent: "luc".into(),
            path: "topics".into(),
            title: "Home".into(),
            ..SpaceConfig::default()
        },
    );
    let web_source = if web {
        let dir = tmp.path().join("web");
        std::fs::create_dir_all(dir.join("assets")).expect("mkdir");
        std::fs::write(dir.join("index.html"), "<html>osom</html>").expect("write");
        std::fs::write(dir.join("assets/app.wasm"), b"\0asm").expect("write");
        WebSource::Dir(dir)
    } else {
        WebSource::None
    };
    let zc = zeroclaw.map(ZeroClaw::new);
    let state = AppState {
        tailnet: osom_server::tailnet::TailnetCache::new(&zc_dir),
        integrations: Default::default(),
        config: ConfigStore::in_memory(config),
        workspaces: Arc::new(Workspaces::new(zc_dir.clone())),
        bus: committer::bus(),
        zeroclaw: zc,
        web: Arc::new(web_source),
    };
    Fixture {
        _tmp: tmp,
        app: router(state),
        head,
        zeroclaw_dir: zc_dir,
    }
}

async fn call(app: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
    // `ConnectInfo` comes from the listener; give it one for `oneshot`.
    let mut req = req;
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(SocketAddr::from((
            [100, 64, 0, 7],
            50000,
        ))));
    let res = app.clone().oneshot(req).await.expect("response");
    let status = res.status();
    let headers = res.headers().clone();
    let body = to_bytes(res.into_body(), usize::MAX).await.expect("body");
    (status, headers, body.to_vec())
}

fn get_req(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).expect("request")
}

fn with_token(uri: &str, method: &str, body: Option<Value>) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {GOOD}"));
    if body.is_some() {
        b = b.header(header::CONTENT_TYPE, "application/json");
    }
    b.body(
        body.map(|v| Body::from(v.to_string()))
            .unwrap_or_else(Body::empty),
    )
    .expect("request")
}

fn json_of(body: &[u8]) -> Value {
    serde_json::from_slice(body).expect("json")
}

#[tokio::test]
async fn a_client_reads_commits_and_catches_up_at_both_addresses() {
    let f = fixture(None, false);
    for base in ["", "/_zeroclaw"] {
        let (s, _, b) = call(&f.app, get_req(&format!("{base}/api/spaces"))).await;
        assert_eq!(s, StatusCode::OK, "{base}");
        let list = json_of(&b);
        assert_eq!(list[0]["id"], "home");
        assert_eq!(list[0]["title"], "Home");
        let (s, _, b) = call(&f.app, get_req(&format!("{base}/api/spaces/home/tree"))).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(json_of(&b)["files"][0]["path"], "car/README.md");
    }

    let commit = json!({
        "change_id": "test-change-1",
        "base": f.head,
        "author": "Margin (MacBook)",
        "message": "Add the plate",
        "changes": [
            {"path": "car/README.md", "content": "# Car\n\nPlate: AB-123\n"},
            {"path": "car/photo.bin", "content_b64": "AAEC"}
        ]
    });
    let req = with_token("/_zeroclaw/api/spaces/home/commits", "POST", Some(commit));
    let (s, _, b) = call(&f.app, req).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let new_head = json_of(&b)["head"].as_str().expect("head").to_string();
    assert_ne!(new_head, f.head);

    let (s, h, b) = call(&f.app, get_req("/api/spaces/home/file?path=car/README.md")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b, b"# Car\n\nPlate: AB-123\n");
    assert_eq!(h[header::CONTENT_TYPE], "text/markdown; charset=utf-8");
    assert_eq!(h["x-commit"], new_head.as_str());

    let (s, h, _) = call(&f.app, get_req("/api/spaces/home/file?path=car/missing.md")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(
        h["x-commit"],
        new_head.as_str(),
        "a missing file names its commit"
    );
    // A client that expects a file may be missing asks for it without an
    // error (a browser logs every 404).
    let (s, h, b) = call(&f.app, get_req("/api/spaces/home/file?path=car/missing.md&missing=ok")).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(b.is_empty());
    assert_eq!(h["x-commit"], new_head.as_str(), "it names its commit too");
    let (s, _, _) = call(&f.app, get_req("/api/spaces/home/file?path=car")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let (s, _, b) = call(
        &f.app,
        get_req(&format!("/api/spaces/home/changes?since={}", f.head)),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&b)["changes"].as_array().map(Vec::len), Some(2));

    let (s, _, _) = call(
        &f.app,
        get_req("/api/spaces/home/file?path=../../etc/passwd"),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = call(&f.app, get_req("/api/spaces/nope/tree")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn zeroclaw_decides_who_may_use_the_spaces() {
    let (url, _) = fake_zeroclaw().await;
    let f = fixture(Some(&url), false);
    for uri in [
        "/api/spaces",
        "/api/spaces/home/tree",
        "/_zeroclaw/api/spaces/home/events",
    ] {
        let (s, _, _) = call(&f.app, get_req(uri)).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{uri} without a token");
        let bad = Request::get(uri)
            .header(header::AUTHORIZATION, "Bearer nope")
            .body(Body::empty())
            .expect("request");
        let (s, _, _) = call(&f.app, bad).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{uri} with a refused token");
    }
    let (s, _, _) = call(&f.app, with_token("/api/spaces/home/tree", "GET", None)).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn a_known_token_keeps_working_while_zeroclaw_is_down() {
    // A gateway that answers once, then is gone.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let app = Router::new().route("/api/status", get(fake_status));
        axum::serve(listener, app).await.expect("serve");
    });
    let zc = ZeroClaw::new(&format!("http://{addr}"));
    use osom_server::zeroclaw::TokenCheck;
    assert_eq!(zc.check_token(GOOD).await, TokenCheck::Accepted);
    server.abort();
    let _ = server.await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(zc.check_token(GOOD).await, TokenCheck::Accepted, "cached");
    assert!(
        matches!(
            zc.check_token("never-seen").await,
            TokenCheck::Unavailable(_)
        ),
        "an unknown token is not let in while ZeroClaw can't be asked"
    );
}

#[tokio::test]
async fn a_new_space_gets_its_agents_from_zeroclaw_with_the_clients_token() {
    let (url, seen) = fake_zeroclaw().await;
    let f = fixture(Some(&url), false);
    let (s, _, b) = call(
        &f.app,
        with_token(
            "/api/spaces",
            "POST",
            Some(json!({ "id": "climbing", "title": "Climbing" })),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{}", String::from_utf8_lossy(&b));
    let created = json_of(&b);
    assert_eq!(created["agent"], "climbing");
    assert_eq!(created["review_agent"], "scribe_climbing");
    assert!(created["head"].as_str().is_some_and(|h| !h.is_empty()));

    let patches = std::mem::take(&mut seen.lock().expect("seen").patches);
    assert_eq!(patches.len(), 1, "one patch creates both agents");
    let (bearer, ops) = &patches[0];
    assert_eq!(
        bearer,
        &format!("Bearer {GOOD}"),
        "ZeroClaw decides with the client's token"
    );
    let workspace = f.zeroclaw_dir.join("agents/climbing/workspace");
    assert_eq!(
        ops,
        &json!([
            {"op": "add", "path": "/agents/climbing/enabled", "value": true},
            {"op": "add", "path": "/agents/climbing/model_provider", "value": "anthropic.main"},
            {"op": "add", "path": "/agents/scribe_climbing/enabled", "value": true},
            {"op": "add", "path": "/agents/scribe_climbing/model_provider", "value": "anthropic.main"},
            {"op": "add", "path": "/agents/scribe_climbing/workspace/path",
             "value": workspace.display().to_string()}
        ])
    );
    // The repository is where ZeroClaw will put the new agent's workspace.
    assert!(workspace.join("README.md").is_file());
    let (s, _, b) = call(&f.app, with_token("/api/spaces/climbing/tree", "GET", None)).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));

    // A hyphenated id gives agents ZeroClaw accepts.
    let (s, _, b) = call(
        &f.app,
        with_token("/api/spaces", "POST", Some(json!({ "id": "family-home" }))),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{}", String::from_utf8_lossy(&b));
    assert_eq!(json_of(&b)["agent"], "family_home");
    assert_eq!(json_of(&b)["review_agent"], "scribe_family_home");
    seen.lock().expect("seen").patches.clear();

    // Another id that gives the same agent would share its folder.
    let (s, _, b) = call(
        &f.app,
        with_token("/api/spaces", "POST", Some(json!({ "id": "family_home" }))),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{}", String::from_utf8_lossy(&b));
    assert!(
        seen.lock().expect("seen").patches.is_empty(),
        "nothing was created"
    );

    // A review agent reads one space: not one another space has, as its
    // agent or its review agent.
    for review in ["luc", "scribe_climbing"] {
        let (s, _, b) = call(
            &f.app,
            with_token(
                "/api/spaces",
                "POST",
                Some(json!({ "id": "garden", "review_agent": review })),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::CONFLICT, "{}", String::from_utf8_lossy(&b));
        assert!(
            json_of(&b)["error"]
                .as_str()
                .is_some_and(|e| e.contains("give another review agent")),
            "{}",
            String::from_utf8_lossy(&b)
        );
    }

    // Invalid ids, the reserved alias, paths out of the workspace, new
    // agents ZeroClaw can't create; duplicates.
    for payload in [
        json!({ "id": "../escape" }),
        json!({ "id": "Bad Upper" }),
        json!({ "id": "default" }),
        json!({ "id": "ok", "path": "../escape" }),
        json!({ "id": "ok", "review_agent": "scribe-ok" }),
        json!({ "id": "ok", "agent": "my-agent" }),
        json!({ "id": "ok", "review_agent": "default" }),
    ] {
        let (s, _, _) = call(
            &f.app,
            with_token("/api/spaces", "POST", Some(payload.clone())),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{payload}");
    }
    let (s, _, _) = call(
        &f.app,
        with_token("/api/spaces", "POST", Some(json!({ "id": "home" }))),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(
        seen.lock().expect("seen").patches.is_empty(),
        "refused requests change nothing"
    );
}

#[tokio::test]
async fn spaces_are_renamed_archived_and_restored() {
    let f = fixture(None, false);
    let (s, _, b) = call(
        &f.app,
        with_token(
            "/api/spaces/home",
            "PATCH",
            Some(json!({ "title": "Home & Car" })),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    assert_eq!(json_of(&b)["title"], "Home & Car");
    let (s, _, b) = call(&f.app, with_token("/api/spaces/home", "DELETE", None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&b)["archived"], true);
    let (_, _, b) = call(&f.app, get_req("/api/spaces")).await;
    assert_eq!(json_of(&b), json!([]));
    let (_, _, b) = call(&f.app, get_req("/api/spaces?include_archived=true")).await;
    assert_eq!(json_of(&b)[0]["enabled"], false);
    let (s, _, _) = call(&f.app, get_req("/api/spaces/home/tree")).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "an archived space is not served");
    let (s, _, b) = call(
        &f.app,
        with_token(
            "/api/spaces/home",
            "PATCH",
            Some(json!({ "enabled": true })),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&b)["head"], f.head.as_str(), "history is intact");
}

#[tokio::test]
async fn a_new_space_can_be_imported_from_a_git_repository() {
    use axum::extract::Path as AxumPath;
    use axum::routing::get;

    let (zc_url, seen) = fake_zeroclaw().await;
    let f = fixture(Some(&zc_url), false);

    // Unsafe URLs and branch-without-url must be refused before any clone or
    // ZeroClaw agent creation.
    for payload in [
        json!({ "id": "bad1", "git_url": "file:///etc/passwd" }),
        json!({ "id": "bad2", "git_url": "/tmp/local-repo" }),
        json!({ "id": "bad3", "git_url": "--upload-pack=evil" }),
        json!({ "id": "bad4", "branch": "main" }),
        json!({ "id": "bad5", "git_url": "https://example.com/r.git", "branch": "--evil" }),
        json!({ "id": "bad6", "git_url": "fd::0" }),
    ] {
        let (s, _, _) = call(
            &f.app,
            with_token("/api/spaces", "POST", Some(payload.clone())),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{payload}");
    }
    assert!(seen.lock().expect("seen").patches.is_empty());

    // Build a bare git repo with a commit and serve it over dumb HTTP.
    let remote_tmp = tempfile::tempdir().expect("remote tmp");
    let bare = remote_tmp.path().join("notes.git");
    let work = remote_tmp.path().join("work");
    std::fs::create_dir_all(&bare).expect("bare");
    std::fs::create_dir_all(&work).expect("work");
    git(&bare, &["init", "-q", "--bare", "-b", "main"]);
    git(&work, &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(work.join("guide")).expect("guide");
    std::fs::write(work.join("guide/README.md"), "# Imported Guide\n").expect("write");
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-qm", "initial"]);
    let expected_head = String::from_utf8(
        std::process::Command::new("git")
            .args(["-C", work.to_str().unwrap(), "rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_string();
    git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(&work, &["push", "-q", "origin", "main"]);
    git(&bare, &["update-server-info"]);

    let root = bare.clone();
    let git_http = axum::Router::new().route(
        "/notes.git/{*rel}",
        get(move |AxumPath(rel): AxumPath<String>| {
            let file = root.join(rel);
            async move {
                match std::fs::read(&file) {
                    Ok(bytes) => (StatusCode::OK, bytes),
                    Err(_) => (StatusCode::NOT_FOUND, Vec::new()),
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _http_task = tokio::spawn(async move {
        let _ = axum::serve(listener, git_http).await;
    });

    // Unreachable repo fails before creating any ZeroClaw agents.
    let (s, _, _) = call(
        &f.app,
        with_token(
            "/api/spaces",
            "POST",
            Some(json!({
                "id": "broken",
                "git_url": format!("http://{addr}/missing.git"),
            })),
        ),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a bad repository is the client's error"
    );
    assert!(
        seen.lock().expect("seen").patches.is_empty(),
        "failed clone must not create orphan agents"
    );

    // Real import clones the repo, preserves its HEAD, creates agents, and
    // serves the imported files immediately.
    let (s, _, b) = call(
        &f.app,
        with_token(
            "/api/spaces",
            "POST",
            Some(json!({
                "id": "imported",
                "title": "Imported Notes",
                "git_url": format!("http://{addr}/notes.git"),
                "branch": "main",
            })),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{}", String::from_utf8_lossy(&b));
    let created = json_of(&b);
    assert_eq!(created["id"], "imported");
    assert_eq!(created["head"], expected_head);
    assert_eq!(created["imported"], true);
    assert_eq!(seen.lock().expect("seen").patches.len(), 1);

    let (s, _, b) = call(&f.app, with_token("/api/spaces/imported/tree", "GET", None)).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let files = json_of(&b)["files"].as_array().cloned().unwrap_or_default();
    assert!(
        files.iter().any(|f| f["path"] == "guide/README.md"),
        "expected guide/README.md in {files:?}"
    );
}

/// The next SSE frame of `body`, or `None` once the stream has ended.
async fn next_sse(body: &mut Body) -> Option<String> {
    use http_body_util::BodyExt;
    let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
        .await
        .expect("an SSE frame in time")?
        .expect("body frame");
    Some(String::from_utf8_lossy(&frame.into_data().expect("data")).into_owned())
}

#[tokio::test]
async fn the_event_stream_announces_commits() {
    let f = fixture(None, false);
    let res = f
        .app
        .clone()
        .oneshot(get_req("/_zeroclaw/api/spaces/home/events"))
        .await
        .expect("response");
    assert_eq!(res.status(), StatusCode::OK);
    let mut body = res.into_body();
    let hello = next_sse(&mut body).await.expect("hello");
    assert!(hello.starts_with("event: head"), "{hello}");
    assert!(hello.contains(&f.head), "{hello}");

    let commit = json!({
        "change_id": "test-change-events",
        "base": f.head,
        "changes": [{"path": "car/README.md", "content": "# Car\n\nPlate: AB-123\n"}]
    });
    let (s, _, b) = call(
        &f.app,
        with_token("/api/spaces/home/commits", "POST", Some(commit)),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let new_head = json_of(&b)["head"].as_str().expect("head").to_string();
    let announced = next_sse(&mut body).await.expect("commit event");
    assert!(announced.starts_with("event: commit"), "{announced}");
    assert!(announced.contains(&new_head), "{announced}");
    assert!(
        announced.contains("\"paths\":[\"car/README.md\"]"),
        "space-relative: {announced}"
    );
}

#[tokio::test]
async fn the_client_api_is_forwarded_and_the_rest_is_not() {
    let (url, seen) = fake_zeroclaw().await;
    let f = fixture(Some(&url), false);
    for uri in ["/_zeroclaw/api/sessions?limit=5", "/api/sessions?limit=5"] {
        let (s, _, b) = call(&f.app, with_token(uri, "GET", None)).await;
        assert_eq!(s, StatusCode::OK, "{uri}");
        assert_eq!(
            json_of(&b)["path"],
            "/api/sessions?limit=5",
            "{uri}: prefix stripped, query kept"
        );
    }
    let forwarded = std::mem::take(&mut seen.lock().expect("seen").forwarded);
    let (_, headers) = &forwarded[0];
    assert_eq!(
        headers[header::AUTHORIZATION],
        format!("Bearer {GOOD}").as_str()
    );
    assert_eq!(headers["x-forwarded-for"], "100.64.0.7");

    for uri in [
        "/_zeroclaw/admin/paircode/new",
        "/_zeroclaw/pair/code",
        "/_zeroclaw/",
    ] {
        let (s, _, _) = call(&f.app, with_token(uri, "GET", None)).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{uri} stays private");
    }
    assert!(seen.lock().expect("seen").forwarded.is_empty());
}

#[tokio::test]
async fn websockets_and_event_streams_pass_through() {
    let (url, _) = fake_zeroclaw().await;
    let f = fixture(Some(&url), false);
    let addr = start(f.app.clone()).await;

    // A WebSocket with the subprotocols osom-hub sends.
    let mut req = tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(
        format!("ws://{addr}/_zeroclaw/ws/chat"),
    )
    .expect("request");
    req.headers_mut().insert(
        "sec-websocket-protocol",
        format!("zeroclaw.v1, bearer.{GOOD}")
            .parse()
            .expect("value"),
    );
    let (mut ws, res) = tokio_tungstenite::connect_async(req)
        .await
        .expect("connects");
    assert_eq!(res.headers()["sec-websocket-protocol"], "zeroclaw.v1");
    ws.send(tokio_tungstenite::tungstenite::Message::text("ping"))
        .await
        .expect("send");
    let echo = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("in time")
        .expect("a message")
        .expect("ok");
    assert_eq!(echo.into_text().expect("text").as_str(), "ping");

    // ZeroClaw's event stream, read by this server to follow turns.
    let zc = ZeroClaw::new(&format!("http://{addr}/_zeroclaw"));
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    let follower = tokio::spawn(zc.follow_turns(GOOD.into(), tx));
    let alias = tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("a turn in time");
    assert_eq!(alias.as_deref(), Some("luc"));
    follower.abort();
}

#[tokio::test]
async fn osom_web_is_served_with_its_routes_and_defaults() {
    let f = fixture(None, true);
    let (s, h, b) = call(&f.app, get_req("/")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b, b"<html>osom</html>");
    assert_eq!(h[header::CONTENT_TYPE], "text/html; charset=utf-8");
    let (s, _, b) = call(&f.app, get_req("/topics/car")).await;
    assert_eq!(s, StatusCode::OK, "an app route gets index.html");
    assert_eq!(b, b"<html>osom</html>");
    let (s, h, _) = call(&f.app, get_req("/assets/app.wasm")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h[header::CONTENT_TYPE], "application/wasm");
    let (s, _, _) = call(&f.app, get_req("/assets/missing.js")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, b) = call(&f.app, get_req("/config.json")).await;
    assert_eq!(s, StatusCode::OK);
    let defaults = json_of(&b);
    assert_eq!(defaults["zeroclaw"], "/_zeroclaw");
    assert!(defaults["name"].as_str().is_some_and(|n| !n.is_empty()));
    assert!(defaults.get("space").is_none());
    assert!(defaults.get("agent").is_none());
    assert!(defaults.get("comment_agent").is_none());
    let (s, _, _) = call(&f.app, get_req("/%2E%2E/zeroclaw/config.toml")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, b) = call(&f.app, get_req("/_osom/health")).await;
    assert_eq!((s, b.as_slice()), (StatusCode::OK, b"ok".as_slice()));
    let (s, h, b) = call(&f.app, get_req("/_osom/discover")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h[header::CACHE_CONTROL], "no-store");
    let info = json_of(&b);
    assert_eq!(info["osom"], true);
    assert_eq!(info["gateway"], "/_zeroclaw");
    assert!(info["name"].as_str().is_some_and(|n| !n.is_empty()));
    assert!(info.get("spaces").is_none());
    // One id per server, kept on disk, so its two addresses list once.
    let id = info["id"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 24);
    let (_, _, b) = call(&f.app, get_req("/_osom/discover")).await;
    assert_eq!(json_of(&b)["id"], id);
    let kept = std::fs::read_to_string(f.zeroclaw_dir.join("osom/server-id")).unwrap();
    assert_eq!(kept.split(' ').next(), Some(id.as_str()), "kept with the machine it was made on");
    let ignored = std::fs::read_to_string(f.zeroclaw_dir.join("osom/.gitignore")).unwrap();
    assert!(ignored.lines().any(|l| l == "/server-id"), "a clone of a pushed folder gets its own id");
    let (s, h, b) = call(&f.app, get_req("/go/home/car/log.md?tab=docs")).await;
    assert_eq!(s, StatusCode::OK, "a link gets the page that opens it");
    assert_eq!(h[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(b, osom_server::web::LINK_PAGE.as_bytes());
}

#[tokio::test]
async fn tailnet_gateways_endpoint_requires_a_valid_device_token() {
    let (zc, _seen) = fake_zeroclaw().await;
    let f = fixture(Some(&zc), false);
    let (s, _, _) = call(&f.app, get_req("/api/tailnet/gateways")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _, _) = call(&f.app, get_req("/_zeroclaw/api/tailnet/gateways")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}
