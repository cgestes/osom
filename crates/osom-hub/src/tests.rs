use super::*;
use margin_core::comments as comment_file;
use margin_core::files::PageFiles;
use std::time::Duration;

#[test]
fn paths_keep_separators_and_encode_segments() {
    assert_eq!(encode_path("people/alex-sample.md"), "people/alex-sample.md");
    assert_eq!(encode_path("a b/é.md"), "a%20b/%C3%A9.md");
    assert_eq!(encode("telegram_-53/x"), "telegram_-53%2Fx");
}

#[test]
fn an_old_silverbullet_url_means_the_home_space() {
    let e = Endpoints::new("https://h.ts.net:8443/", "https://h.ts.net/", "luc");
    assert_eq!(e.space, "home");
    assert_eq!(Endpoints::new("personal", "https://h.ts.net/", "luc").space, "personal");
    assert_eq!(Endpoints::new("", "https://h.ts.net/", "").space, "");
    let cleared = Endpoints::new("personal", "https://h.ts.net/", "luc").without_space();
    assert_eq!((cleared.space.as_str(), cleared.agent.as_str(), cleared.zeroclaw.as_str()), ("", "", "https://h.ts.net"));
}

#[test]
fn storage_accounts_include_transport_port_and_base_path() {
    let account = |url| Endpoints::new("personal", url, "luc").account().unwrap();
    assert_eq!(account("HTTPS://H.ts.net:443/"), "https://h.ts.net");
    assert_ne!(account("http://h.ts.net"), account("https://h.ts.net"));
    assert_ne!(account("https://h.ts.net:8444"), account("https://h.ts.net"));
    assert_ne!(account("https://h.ts.net/site"), account("https://h.ts.net/Site"));
    assert_eq!(account("https://h.ts.net/a://b"), "https://h.ts.net/a://b");
}

#[test]
fn editing_the_gateway_keeps_only_its_own_space_and_agents() {
    let mut saved = Endpoints::new("family", "https://one.ts.net", "family_agent");
    saved.comment_agent = "family_reviewer".into();
    assert_eq!(saved.with_gateway(" https://one.ts.net/ ").unwrap(), saved);
    assert_eq!(saved.with_gateway("https://ONE.ts.net:443").unwrap(), saved);
    let changed = saved.with_gateway("https://two.ts.net:8444").unwrap();
    assert_eq!(changed, Endpoints::new("", "https://two.ts.net:8444", ""));
    for bad in ["", "https://", "https:///path", "//other.test", "/_zeroclaw",
        "https://user:pass@host", "https://host?q=1", "https://host/#part"] {
        assert!(saved.with_gateway(bad).is_err(), "{bad}");
    }
    assert_eq!(gateway_url("/_zeroclaw/", true).unwrap(), "/_zeroclaw");
    assert!(gateway_url("//other.test", true).is_err());
    assert!(gateway_url(r"/\other.test", true).is_err());
}

#[test]
fn a_space_folder_stays_inside_the_spaces_folder() {
    for bad in ["..", ".", "", "   "] {
        let mut e = Endpoints::new("personal", "https://h.ts.net/", "luc");
        e.space = bad.into();
        assert!(Space::open(&e).is_err(), "{bad:?}");
    }
    let bad_host = Endpoints::new("personal", "https://..", "luc");
    assert!(Space::open(&bad_host).is_err());
}

#[test]
fn a_write_shows_in_the_status_at_once_and_wakes_the_sync() {
    let tmp = tempfile::tempdir().unwrap();
    // Nothing listens there: every sync stops early.
    let space = Space::with(
        spaces::Replica::open(tmp.path(), "Osom (test)").unwrap(),
        SpaceApi::new("http://127.0.0.1:1", "home", Some("tok".into())),
    );
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = space.start_sync(move |s, _| {
        let _ = tx.send(s.clone());
    });
    let next = |want: &dyn Fn(&Status) -> bool| loop {
        let s = rx.recv_timeout(Duration::from_secs(10)).expect("a status");
        if want(&s) {
            return s;
        }
    };
    let first = next(&|s| !s.syncing && s.offline.is_some());
    assert!(first.never_synced && first.pending == 0);
    block_on(space.write("a.md", "x", None)).unwrap();
    assert_eq!(next(&|_| true).pending, 1, "the write itself reports the new count");
    next(&|s| s.syncing);
    let after = next(&|s| !s.syncing);
    assert_eq!((after.pending, after.offline.is_some()), (1, true), "the edit waits in the outbox");
    drop(handle);
}

#[test]
fn a_comment_file_reads_with_its_conflict_copies_merged_in() {
    use comment_file::Sidecar;
    let tmp = tempfile::tempdir().unwrap();
    let space = Space::with(
        spaces::Replica::open(tmp.path(), "Osom (test)").unwrap(),
        SpaceApi::new("http://127.0.0.1:1", "home", None),
    );
    let path = comment_file::sidecar_path("car/log.md");
    let with_thread = |id: &str| {
        let mut s = Sidecar::new("car/log.md");
        s.threads.push(comment_file::Thread { id: id.into(), ..Default::default() });
        s.to_json()
    };
    block_on(async {
        let main = space.write(&path, &with_thread("t1"), None).await.unwrap();
        space.write(&path.replace(".json", ".conflict-phone-2026.json"), &with_thread("t2"), None).await.unwrap();
        space.write(&path.replace(".json", ".conflict-ipad-2026.json"), "{not json", None).await.unwrap();
        let read = PageFiles::read(&space, path.clone()).await.unwrap().unwrap();
        let ids: Vec<String> = Sidecar::parse(&read.text).unwrap().threads.into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["t1", "t2"], "the unreadable copy is left out");
        assert_eq!(read.etag.as_deref(), Some(main.as_str()), "a save over the merge replaces the main file");
        assert!(PageFiles::write(&space, path.clone(), read.text, read.etag).await.is_ok());
    });
}

#[test]
fn the_space_api_reads_a_file_with_its_commit_and_sends_a_commit() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut bodies = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            bodies.push((request.clone(), String::from_utf8(body).unwrap()));
            let (headers, reply) = if request.starts_with("GET /api/spaces/home/file?path=car%2Flog.md") {
                ("X-Commit: c7\r\n", "# Log\n".to_string())
            } else {
                ("", r#"{"commit":"c8","head":"c9","merged":true,"conflicts":[]}"#.to_string())
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
        bodies
    });
    let api = SpaceApi::new(&format!("http://{addr}"), "home", Some("tok".into()));
    let read = block_on(api.get_file("car/log.md", None)).unwrap();
    assert_eq!((read.bytes.as_deref(), read.commit.as_deref()), (Some(&b"# Log\n"[..]), Some("c7")));
    let done = block_on(api.post_commit(serde_json::json!({ "change_id": "m0000000001", "base": "c7" }))).unwrap();
    assert_eq!(done.commit, "c8");
    let bodies = server.join().unwrap();
    assert!(bodies[1].0.starts_with("POST /api/spaces/home/commits"));
    assert!(bodies[1].1.contains("\"base\":\"c7\""));
}

#[test]
fn slugify_space_id_produces_valid_slugs() {
    assert_eq!(slugify_space_id("Family & Home"), "family-home");
    assert_eq!(slugify_space_id("  Project_Alpha 2026! "), "project-alpha-2026");
    assert_eq!(slugify_space_id("---"), "");
    assert_eq!(slugify_space_id("Personal"), "personal");
    assert_eq!(slugify_space_id("Café des Arts"), "cafe-des-arts", "the same names as topics");
    assert_eq!(repo_name_from_git_url("git@github.com:cgestes/climbing-notes.git"), "climbing-notes");
    assert_eq!(repo_name_from_git_url("https://github.com/cgestes/FamilyNotes.git/"), "FamilyNotes");
    assert_eq!(repo_name_from_git_url("ssh://git@host/team/sub/notes"), "notes");
    assert_eq!(repo_name_from_git_url("https://github.com"), "");
}

#[test]
fn a_refusal_is_the_servers_error_as_written() {
    let refused = |status, body: &str| ok(Reply { status, body: body.into() }).err().unwrap();
    assert_eq!(
        refused(400, r#"{"error":"Google didn't answer: try again in a minute"}"#),
        "Google didn't answer: try again in a minute",
        "osom-server words its errors for people"
    );
    assert_eq!(refused(409, r#"{"error":" space 'family' already exists "}"#), "space 'family' already exists");
    assert_eq!(refused(502, "Bad gateway"), "HTTP 502: Bad gateway", "a body that is not the server's keeps its status");
    assert_eq!(refused(500, r#"{"error":""}"#), r#"HTTP 500: {"error":""}"#);
    assert!(ok(Reply { status: 204, body: String::new() }).is_ok());
}

#[test]
fn endpoints_with_space_rebinds_space_agent_and_review_agent() {
    let base = Endpoints::new("personal", "https://h.ts.net/", "personal");
    let target = SpaceInfo {
        id: "family".into(),
        title: "Family".into(),
        agent: "family".into(),
        review_agent: Some("scribe-family".into()),
        enabled: true,
        ..Default::default()
    };
    let next = base.with_space(&target);
    assert_eq!(next.space, "family");
    assert_eq!(next.agent, "family");
    assert_eq!(next.comment_agent, "scribe-family");
    assert_eq!(next.zeroclaw, "https://h.ts.net");
}

#[test]
fn space_registry_caches_spaces_for_offline_startup() {
    let tmp = tempfile::tempdir().unwrap();
    let reg = SpaceRegistry::with(tmp.path().to_path_buf(), ZeroClaw::new("http://127.0.0.1:1", Some("tok".into())));
    let sample = vec![SpaceInfo {
        id: "personal".into(),
        title: "Personal".into(),
        agent: "personal".into(),
        enabled: true,
        ..Default::default()
    }];
    reg.save_cache(&sample).unwrap();
    let (list, offline_err) = block_on(reg.discover());
    assert!(offline_err.is_some());
    assert_eq!(list, sample);
}

#[test]
fn zeroclaw_space_management_crud_round_trips() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..4 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_line = String::new();
            reader.read_line(&mut req_line).unwrap();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            seen.push((req_line.clone(), String::from_utf8(body).unwrap()));
            let (status, reply) = if req_line.starts_with("POST /api/spaces ") {
                (
                    "201 Created",
                    r#"{"id":"climbing","title":"Climbing","agent":"climbing","review_agent":"scribe-climbing","enabled":true,"head":"abc"}"#,
                )
            } else if req_line.starts_with("PATCH /api/spaces/climbing ") {
                (
                    "200 OK",
                    r#"{"id":"climbing","title":"Bouldering","agent":"climbing","review_agent":"scribe-climbing","enabled":true,"head":"abc"}"#,
                )
            } else if req_line.starts_with("DELETE /api/spaces/climbing ") {
                ("200 OK", r#"{"id":"climbing","archived":true}"#)
            } else {
                (
                    "200 OK",
                    r#"[{"id":"climbing","title":"Bouldering","agent":"climbing","enabled":false}]"#,
                )
            };
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
        seen
    });

    let zc = ZeroClaw::new(&format!("http://{addr}"), Some("tok".into()));
    block_on(async {
        let created = zc
            .create_space(&CreateSpaceRequest {
                id: "climbing".into(),
                title: Some("Climbing".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(created.id, "climbing");
        assert_eq!(created.review_agent.as_deref(), Some("scribe-climbing"));

        let updated = zc
            .update_space(
                "climbing",
                &UpdateSpaceRequest {
                    title: Some("Bouldering".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.title, "Bouldering");

        zc.archive_space("climbing").await.unwrap();

        let all = zc.spaces_all(true).await.unwrap();
        assert_eq!(all.len(), 1);
        assert!(!all[0].enabled);
    });

    let seen = server.join().unwrap();
    assert!(seen[0].0.starts_with("POST /api/spaces "));
    assert!(seen[1].0.starts_with("PATCH /api/spaces/climbing "));
    assert!(seen[2].0.starts_with("DELETE /api/spaces/climbing "));
    assert!(seen[3].0.starts_with("GET /api/spaces?include_archived=true "));
}

#[test]
fn only_a_missing_answer_naming_its_commit_means_no_such_file() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut asked = Vec::new();
        // This server's answer (204), an older one's (404), then a 404 and a
        // 204 that name no commit.
        for (status, headers) in [("204 No Content", "X-Commit: c8\r\n"), ("404 Not Found", "X-Commit: c7\r\n"), ("404 Not Found", ""), ("204 No Content", "")] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            asked.push(String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_string());
            let body = if status.starts_with("204") { "" } else { "{\"error\":\"not found\"}" };
            write!(stream, "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
        asked
    });
    let api = SpaceApi::new(&format!("http://{addr}"), "home", Some("tok".into()));
    let absent = block_on(api.get_file("new.md", None)).unwrap();
    assert_eq!((absent.bytes, absent.commit.as_deref()), (None, Some("c8")));
    let absent = block_on(api.get_file("new.md", None)).unwrap();
    assert_eq!((absent.bytes, absent.commit.as_deref()), (None, Some("c7")), "an older server's 404");
    assert!(block_on(api.get_file("new.md", None)).is_err(), "a bare 404 is not an empty file");
    assert!(block_on(api.get_file("new.md", None)).is_err(), "nor is a bare 204");
    let asked = server.join().unwrap();
    assert!(asked[0].contains("missing=ok"), "it asks for a quiet answer: {}", asked[0]);
}

#[test]
fn agent_model_asks_zeroclaw_for_that_agents_resolved_model() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for body in [
            r#"{"model_provider":"anthropic.default","model":"claude-opus-5-5","agent_alias":"family"}"#,
            r#"{"model_provider":null,"model":"","agent_alias":"bare"}"#,
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap();
            seen.push(String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_string());
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        seen
    });
    let zc = ZeroClaw::new(&format!("http://{addr}"), Some("tok".into()));
    assert_eq!(block_on(zc.agent_model("family")).unwrap().as_deref(), Some("claude-opus-5-5"));
    assert_eq!(block_on(zc.agent_model("bare")).unwrap(), None);
    let seen = server.join().unwrap();
    assert!(seen[0].starts_with("GET /api/status?agent=family "), "{seen:?}");
}

#[test]
fn safe_external_gateway_url_rejects_non_http_and_credentialed_urls() {
    assert_eq!(
        safe_external_gateway_url("https://mac.tail9a2f.ts.net/"),
        Some("https://mac.tail9a2f.ts.net".into())
    );
    assert_eq!(
        safe_external_gateway_url("https://mac.tail9a2f.ts.net:8444"),
        Some("https://mac.tail9a2f.ts.net:8444".into())
    );
    for bad in [
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "https://user:pass@mac.tail9a2f.ts.net",
        "/_zeroclaw",
        "https://mac.tail9a2f.ts.net?next=evil",
        "",
    ] {
        assert_eq!(safe_external_gateway_url(bad), None, "must reject {bad}");
    }
}

#[test]
fn a_write_or_a_delete_tells_the_listener_which_file_but_a_comment_file_does_not() {
    let tmp = tempfile::tempdir().unwrap();
    let space = Space::with(
        spaces::Replica::open(tmp.path(), "Osom (test)").unwrap(),
        SpaceApi::new("http://127.0.0.1:1", "home", None),
    );
    let (tx, rx) = std::sync::mpsc::channel();
    let _sync = space.start_sync(move |_, files| {
        if *files != Changed::Nothing {
            let _ = tx.send(files.clone());
        }
    });
    let saved = |path: &str| Changed::Saved(vec![path.into()]);
    block_on(async {
        space.write("car/log.md", "# Log\n", None).await.unwrap();
        // Told before the write returns.
        assert_eq!(rx.try_recv(), Ok(saved("car/log.md")));
        space.write(&comment_file::sidecar_path("car/log.md"), "{}", None).await.unwrap();
        space.delete("car/log.md").await.unwrap();
        assert_eq!(rx.try_recv(), Ok(saved("car/log.md")), "a comment file shows in no list");
    });
    // The sync can't reach the server: it pulls nothing.
    assert_eq!(rx.recv_timeout(Duration::from_millis(500)), Err(std::sync::mpsc::RecvTimeoutError::Timeout));
}

/// Stopping ZeroClaw's turn asks the gateway to abort it: hanging up the
/// chat's socket would leave the turn running.
#[test]
fn stopping_a_turn_aborts_it_on_the_gateway() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let (mut request, mut auth) = (String::new(), String::new());
        reader.read_line(&mut request).unwrap();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if line.to_ascii_lowercase().starts_with("authorization:") {
                auth = line.trim().to_string();
            }
        }
        let reply = r#"{"status":"aborted"}"#;
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        (request, auth)
    });
    let zc: Arc<dyn AgentChat> = Arc::new(ZeroClaw::new(&format!("http://{addr}"), Some("tok".into())));
    assert_eq!(block_on(zc.stop("osom.family.general")), Ok(()));
    let (request, auth) = server.join().unwrap();
    assert!(request.starts_with("POST /api/sessions/osom.family.general/abort "), "{request}");
    assert_eq!(auth.to_ascii_lowercase(), "authorization: bearer tok");
}
