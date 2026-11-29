use super::*;
use osom_hub::{SpaceApi, spaces::Replica};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::TcpListener;
use std::time::Duration;

/// Sync a fresh copy from a fake gateway (one file failing with `status`),
/// then load the workspace from the copy.
fn serve_space_with_failure(failed: Option<&str>, status: &str) -> (tempfile::TempDir, Loaded, Option<String>) {
    let tmp = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let replica = Replica::open(tmp.path(), "Osom (test)").unwrap();
    let api = SpaceApi::new(&url, "home", Some("test-token".into()));
    let live = Live {
        endpoints: Endpoints::new("home", &url, "test"),
        space: Some(Space::with(replica, api)),
        zc: Arc::new(ZeroClaw::new(&url, None)),
    };
    let synced = std::thread::scope(|scope| {
        let loading = scope.spawn(|| osom_hub::block_on(live.space.as_ref().unwrap().sync()));
        while !loading.is_finished() {
            let mut stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Err(e) => panic!("{e}"),
            };
            stream.set_nonblocking(false).unwrap();
            let mut headers = BufReader::new(&stream).lines().map(Result::unwrap);
            let request = headers.next().unwrap();
            for line in headers {
                if line.is_empty() {
                    break;
                }
            }
            let target = request.split_whitespace().nth(1).unwrap();
            let (resp_status, body) = if target.starts_with("/api/spaces/home/changes") {
                (
                    "200 OK",
                    r#"{"head":"c1","full":true,"changes":[{"path":"house/README.md","blob":"b1"},{"path":"_planning/README.md","blob":"b2"},{"path":"reminders.md","blob":"b3"},{"path":"house/reminders.md","blob":"b4"}]}"#,
                )
            } else if let Some(rest) = target.strip_prefix("/api/spaces/home/file?path=") {
                let encoded_path = rest.split('&').next().unwrap_or("");
                let path = encoded_path.replace("%2F", "/");
                if failed == Some(path.as_str()) {
                    (status, "unavailable")
                } else {
                    match path.as_str() {
                        "house/README.md" => ("200 OK", "# House"),
                        "_planning/README.md" => ("200 OK", "## Key dates\n- 2031-04-08 Visit"),
                        "reminders.md" => (
                            "200 OK",
                            "| ID | What | Deadline |\n|---|---|---|\n| house-1 | Visit | 2031-04-08 |",
                        ),
                        "house/reminders.md" => (
                            "200 OK",
                            "| ID | What | Deadline |\n|---|---|---|\n| roof-check | Check the roof | 2031-05-01 |",
                        ),
                        _ => ("404 Not Found", ""),
                    }
                }
            } else {
                ("404 Not Found", "")
            };
            write!(
                stream,
                "HTTP/1.1 {resp_status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        loading.join().unwrap().unwrap()
    });
    assert_eq!(synced.offline.is_some(), failed.is_some());
    let loaded = osom_hub::block_on(load(&live, None)).unwrap();
    let space = live.space.as_ref().unwrap();
    let warning = sync_warning(&space.status(), space.rejected_dir().as_deref());
    (tmp, loaded, warning)
}

#[test]
fn syncs_space_over_api_spaces_and_boots_offline_from_local_replica() {
    let (tmp, loaded, warning) = serve_space_with_failure(None, "200 OK");
    assert!(loaded.warning.is_none() && warning.is_none());
    assert_eq!(
        loaded.ws.find("house").unwrap().agenda.len(),
        2,
        "the space-wide reminders page and the topic's own"
    );
    assert_eq!(loaded.ws.key_dates.len(), 1);

    // Now completely offline: reloading from the same replica directory succeeds with zero network.
    let offline_replica = Replica::open(tmp.path(), "Osom (test)").unwrap();
    let offline_live = Live {
        endpoints: Endpoints::new("home", "http://127.0.0.1:1", "test"),
        space: Some(Space::with(offline_replica, SpaceApi::new("http://127.0.0.1:1", "home", None))),
        zc: Arc::new(ZeroClaw::new("http://127.0.0.1:1", None)),
    };
    let offline = osom_hub::block_on(load(&offline_live, None)).expect("offline boot from replica");
    assert_eq!(offline.ws.find("house").unwrap().agenda.len(), 2);
    // An edit of the space reloads only the space, with the conversations it had.
    let again = osom_hub::block_on(load(&offline_live, Some(offline.chats.clone()))).unwrap();
    assert!(again.turns.is_none() && Arc::ptr_eq(&again.chats, &offline.chats));
    assert_eq!(again.ws.find("house").unwrap().agenda.len(), 2);
    assert_eq!(offline.ws.key_dates.len(), 1);
    assert!(!offline.ws.reminders_unavailable);
}

#[test]
fn partial_pull_failure_keeps_already_fetched_topics_usable_and_says_so() {
    let (_tmp, loaded, warning) = serve_space_with_failure(Some(model::REMINDERS_PAGE), "503 Service Unavailable");
    assert!(loaded.ws.find("house").is_some());
    assert_eq!(loaded.ws.key_dates.len(), 1);
    assert!(loaded.ws.reminders_unavailable, "reminders that never arrived are unavailable, not empty");
    let warning = warning.expect("the window says the copy is incomplete");
    assert!(warning.contains("not on this Mac yet") && warning.contains("503"), "{warning}");
}

#[test]
fn a_new_topic_asks_for_a_telegram_group_and_links_the_one_shared() {
    let tmp = tempfile::tempdir().unwrap();
    let replica = Replica::open(tmp.path(), "Osom (test)").unwrap();
    let space = Space::with(replica, SpaceApi::new("http://127.0.0.1:1", "home", None));
    osom_hub::block_on(async {
        space.write("README.md", "# Home\n", None).await.unwrap();
        let id = crate::new_topic::create_topic(&space, None, "Boat", "Sailing.").await.unwrap();
        assert_eq!(id, "boat");
        assert_eq!(space.read("boat/README.md").await.unwrap().text, "# Boat\n\nSailing.\n");
        let again = crate::new_topic::create_topic(&space, None, "boat", "").await;
        assert_eq!(again, Err("The space already has boat.".into()));
        space.write("Library/README.md", "# Library\n", None).await.unwrap();
        let shadowed = crate::new_topic::create_topic(&space, None, "Library", "").await;
        assert_eq!(shadowed, Err("The space already has library.".into()), "a Mac's disk ignores case");
        let crew = crate::new_topic::create_topic(&space, Some("boat"), "Crew", "").await.unwrap();
        assert_eq!(crew, "boat/crew");
        let readme = space.read("README.md").await.unwrap();
        let asked = model::request_group(&readme.text, "boat", dates::now(), "telegram.home", 1);
        space.write("README.md", &asked, readme.etag.as_deref()).await.unwrap();

        let mut data = load_space(&space).await.unwrap();
        assert_eq!(model::group_requests(&data.readme.as_ref().unwrap().text)[0].topic, "boat");
        let dm = "telegram_home_1000000001_cgestes";
        let shared = ChatLine {
            from_user: true,
            text: "[Shared chat · chat_id -1003 · request 1 · title \"Boat\"]".into(),
            timestamp: Some(dates::now() + 5),
            ..Default::default()
        };
        let chats = Chats {
            sessions: vec![Session {
                session_id: dm.into(),
                session_key: dm.into(),
                message_count: 2,
                ..Default::default()
            }],
            turns: HashMap::from([(dm.to_string(), vec![shared])]),
        };
        link_groups(&space, "luc", &mut data, &chats).await.unwrap();
        let readme = space.read("README.md").await.unwrap().text;
        assert!(readme.contains("| Telegram · Boat | -1003 | `boat/` |"), "{readme}");
        assert!(model::group_requests(&readme).is_empty());
        assert!(data.routes.iter().any(|r| r.target == "boat" && r.channel == "-1003"));
        // Nothing left to link: no second write.
        let version = space.read("README.md").await.unwrap().etag;
        link_groups(&space, "luc", &mut data, &chats).await.unwrap();
        assert_eq!(space.read("README.md").await.unwrap().etag, version);
    });
}
