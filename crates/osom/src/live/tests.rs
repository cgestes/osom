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
    let loaded = osom_hub::block_on(load(&live)).unwrap();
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
    let offline = osom_hub::block_on(load(&offline_live)).expect("offline boot from replica");
    assert_eq!(offline.ws.find("house").unwrap().agenda.len(), 2);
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
