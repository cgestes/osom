use super::*;
use crate::test_support::serve;
use osom_hub::{SpaceApi, spaces::Replica};

/// Sync a fresh copy from a fake gateway (one file failing with `status`),
/// then load the workspace from the copy.
fn serve_space_with_failure(failed: Option<&str>, status: &'static str) -> (tempfile::TempDir, Loaded, Option<String>) {
    let tmp = tempfile::tempdir().unwrap();
    let failing = failed.map(str::to_owned);
    let server = serve(move |_, target, _| {
        if target.starts_with("/api/spaces/home/changes") {
            (
                "200 OK",
                r#"{"head":"c1","full":true,"changes":[{"path":"house/README.md","blob":"b1"},{"path":"_planning/README.md","blob":"b2"},{"path":"reminders.md","blob":"b3"},{"path":"house/reminders.md","blob":"b4"}]}"#,
            )
        } else if let Some(rest) = target.strip_prefix("/api/spaces/home/file?path=") {
            let encoded_path = rest.split('&').next().unwrap_or("");
            let path = encoded_path.replace("%2F", "/");
            if failing.as_deref() == Some(path.as_str()) {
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
        }
    });
    let url = &server.url;
    let replica = Replica::open(tmp.path(), "Osom (test)").unwrap();
    let api = SpaceApi::new(url, "home", Some("test-token".into()));
    let live = Live::of(Endpoints::new("home", url, "test"), Some(Space::with(replica, api)), Arc::new(ZeroClaw::new(url, None)));
    let synced = osom_hub::block_on(live.space.as_ref().unwrap().sync()).unwrap();
    // The gateway is gone once the copy is synced.
    drop(server);
    assert_eq!(synced.offline.is_some(), failed.is_some());
    let loaded = osom_hub::block_on(load(&live, None, &Snapshot::default(), None)).unwrap();
    let space = live.space.as_ref().unwrap();
    let warning = sync_warning(&space.status(), space.rejected_dir().as_deref(), false);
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
    let offline_live = Live::of(Endpoints::new("home", "http://127.0.0.1:1", "test"), Some(Space::with(offline_replica, SpaceApi::new("http://127.0.0.1:1", "home", None))), Arc::new(ZeroClaw::new("http://127.0.0.1:1", None)));
    let offline = osom_hub::block_on(load(&offline_live, None, &Snapshot::default(), None)).expect("offline boot from replica");
    assert_eq!(offline.ws.find("house").unwrap().agenda.len(), 2);
    // An edit of the space reloads only the space, with the conversations it had.
    let again = osom_hub::block_on(load(&offline_live, Some(offline.chats.clone()), &offline.read, None)).unwrap();
    assert!(again.turns.is_none() && Arc::ptr_eq(&again.chats, &offline.chats));
    assert_eq!(again.ws.find("house").unwrap().agenda.len(), 2);
    assert_eq!(offline.ws.key_dates.len(), 1);
    assert!(!offline.ws.reminders_unavailable);
}

#[test]
fn a_sync_failure_the_connection_explains_is_no_news() {
    let device = crate::connection_settings::device_noun();
    let failed = Status { offline: Some("error sending request".into()), ..Default::default() };
    assert_eq!(sync_warning(&failed, None, true), None);
    let warning = sync_warning(&failed, None, false).unwrap();
    assert_eq!(warning, format!("Showing {device}'s copy of the space; it could not sync: error sending request"));
    // A space that never reached the device still says so, without the raw error.
    let fresh = Status { never_synced: true, ..failed.clone() };
    assert_eq!(sync_warning(&fresh, None, true).unwrap(), format!("The space is not on {device} yet: it comes once the gateway answers."));
    // What the gateway refused is news whatever the connection.
    let refused = Status { rejected: 2, ..failed };
    assert_eq!(sync_warning(&refused, None, true).unwrap(), "The server refused 2 edits.");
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

        let mut data = load_space(&space, &Snapshot::default()).await.unwrap();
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

/// A space on this Mac, counting what a load reads through it.
struct Counted {
    space: Space,
    reads: std::sync::Mutex<Vec<String>>,
    lists: std::sync::atomic::AtomicUsize,
}

impl Counted {
    /// A copy with a topic, its log, its reminders and a note.
    fn new(dir: &Path) -> Self {
        let space = Space::with(Replica::open(dir, "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
        osom_hub::block_on(async {
            for (path, text) in [
                ("README.md", "# Home\n"),
                ("car/README.md", "# Car\n"),
                ("car/log.md", "# Log\n"),
                ("car/reminders.md", "| ID | What | Deadline |\n|---|---|---|\n| tyres | Tyres | 2031-05-01 |"),
                ("car/notes/2020-01-02-0900-tyres.md", "# Tyres\n"),
            ] {
                space.write(path, text, None).await.unwrap();
            }
        });
        Self { space, reads: Default::default(), lists: Default::default() }
    }

    /// The pages read, sorted, and the listings made since the last call.
    fn take(&self) -> (Vec<String>, usize) {
        let mut reads = std::mem::take(&mut *self.reads.lock().unwrap());
        reads.sort();
        (reads, self.lists.swap(0, std::sync::atomic::Ordering::Relaxed))
    }

    fn write(&self, path: &str, text: &str) {
        osom_hub::block_on(self.space.write(path, text, None)).unwrap();
    }
}

impl ReadSpace for Counted {
    async fn list(&self) -> Result<Vec<SpaceFile>, String> {
        self.lists.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.space.list().await
    }

    async fn read_optional(&self, path: &str) -> Result<Option<Page>, String> {
        self.reads.lock().unwrap().push(path.into());
        self.space.read_optional(path).await
    }

    fn never_synced(&self) -> bool {
        ReadSpace::never_synced(&self.space)
    }
}

fn notes(data: &SpaceData, topic: &str) -> Vec<String> {
    data.topics.iter().find(|t| t.id == topic).unwrap().notes.clone()
}

#[test]
fn a_second_load_reads_only_the_pages_that_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let space = Counted::new(tmp.path());
    let first = osom_hub::block_on(load_space(&space, &Snapshot::default())).unwrap();
    let (reads, lists) = space.take();
    assert_eq!((reads.len(), lists), (5, 1), "every page, once: {reads:?}");

    let same = osom_hub::block_on(load_space(&space, &first.read)).unwrap();
    assert_eq!(space.take(), (vec![], 1), "nothing changed: only the listing");
    assert_eq!(same.page("car/log.md").unwrap().text, "# Log\n");
    assert_eq!(same.reminders.len(), 1);

    space.write("car/log.md", "# Log\n\n- Oil changed\n");
    let changed = osom_hub::block_on(load_space(&space, &same.read)).unwrap();
    assert_eq!(space.take(), (vec!["car/log.md".into()], 1));
    assert_eq!(changed.page("car/log.md").unwrap().text, "# Log\n\n- Oil changed\n");
    assert_eq!(changed.sizes["car/log.md"], 21);

    // A new note shows and a deleted one goes; only the new one is read.
    let brakes = "car/notes/2020-01-03-0900-brakes.md";
    space.write(brakes, "# Brakes\n");
    osom_hub::block_on(space.space.delete("car/notes/2020-01-02-0900-tyres.md")).unwrap();
    let moved = osom_hub::block_on(load_space(&space, &changed.read)).unwrap();
    assert_eq!(space.take(), (vec![brakes.into()], 1));
    assert_eq!(notes(&moved, "car"), [brakes]);
    assert!(moved.page("car/notes/2020-01-02-0900-tyres.md").is_none());
}

#[test]
fn a_save_rereads_the_saved_page_and_lists_only_for_a_new_or_gone_one() {
    let tmp = tempfile::tempdir().unwrap();
    let space = Counted::new(tmp.path());
    let first = osom_hub::block_on(load_space(&space, &Snapshot::default())).unwrap();
    space.take();

    // A new note: the listing first, then the note.
    let brakes = "car/notes/2020-01-03-0900-brakes.md";
    space.write(brakes, "# Brakes\n");
    let added = osom_hub::block_on(refresh_space(&space, &first.read, &[brakes.into()])).unwrap();
    assert_eq!(space.take(), (vec![brakes.into()], 1));
    assert_eq!(notes(&added, "car").len(), 2);

    // A page already listed: read again, and nothing else.
    space.write("car/log.md", "# Log\n\n- Oil changed\n");
    let saved = osom_hub::block_on(refresh_space(&space, &added.read, &["car/log.md".into()])).unwrap();
    assert_eq!(space.take(), (vec!["car/log.md".into()], 0));
    assert_eq!(saved.page("car/log.md").unwrap().text, "# Log\n\n- Oil changed\n");
    assert_eq!(saved.sizes["car/log.md"], 21);
    space.write(brakes, "# Brakes\n\nPads at 3 mm.\n");
    let again = osom_hub::block_on(refresh_space(&space, &saved.read, &[brakes.into()])).unwrap();
    assert_eq!(space.take(), (vec![brakes.into()], 0), "the page saved before is kept");
    assert_eq!(again.page("car/log.md").unwrap().text, "# Log\n\n- Oil changed\n");

    // No listing gave the saved pages' versions: the next one reads them once more.
    let listed = osom_hub::block_on(load_space(&space, &again.read)).unwrap();
    assert_eq!(space.take(), (vec!["car/log.md".into(), brakes.into()], 1));
    osom_hub::block_on(load_space(&space, &listed.read)).unwrap();
    assert_eq!(space.take(), (vec![], 1));

    // A page gone: the listing says so.
    osom_hub::block_on(space.space.delete(brakes)).unwrap();
    let gone = osom_hub::block_on(refresh_space(&space, &listed.read, &[brakes.into()])).unwrap();
    assert_eq!(space.take(), (vec![brakes.into()], 1));
    assert_eq!(notes(&gone, "car").len(), 1);
}

#[test]
fn the_calendar_says_which_chat_each_reminder_goes_to() {
    let tmp = tempfile::tempdir().unwrap();
    let space = Space::with(Replica::open(tmp.path(), "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
    let readme = "# Home\n\n| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram · Car | -1001 | `car/` |\n\n## Reminders → chat\n\n| Folder | Send reminders to | Chat ID |\n|---|---|---|\n| `/` | Telegram DM · Sam | 42 |\n";
    let rows = "| ID | What | Deadline | Deliver to |\n|---|---|---|---|\n";
    let data = osom_hub::block_on(async {
        for (path, text) in [
            ("README.md", readme.to_string()),
            ("car/README.md", "# Car\n".into()),
            ("car/reminders.md", format!("{rows}| car-tyres | Tyres | 2031-05-01 | |\n| car-gift | Gift | 2031-05-02 | Telegram DM |\n| car-moon | Moon | 2031-05-03 | Moon group |\n")),
            ("house/README.md", "# House\n".into()),
            ("house/reminders.md", format!("{rows}| house-roof | Roof | 2031-05-01 | — |\n")),
        ] {
            space.write(path, &text, None).await.unwrap();
        }
        load_space(&space, &Snapshot::default()).await.unwrap()
    });
    let chats = Chats::default();
    let cx = Cx::new(&data, &chats, 0);
    let sent_to = |id: &str| {
        let topic = data.topics.iter().find(|t| t.id == id).unwrap();
        live_topic(topic, &cx).agenda.into_iter().map(|a| a.deliver_to).collect::<Vec<_>>()
    };
    assert_eq!(
        sent_to("car"),
        ["Telegram · Car", "Telegram DM", "Telegram DM · Sam · “Moon group” is not a known chat"],
        "a blank row goes to the topic's chat, `Telegram DM` to whoever connected the bot, an unknown chat to the default"
    );
    assert_eq!(sent_to("house"), ["Telegram DM · Sam"], "a topic with no chat gets the space's default");

    // The Telegram menu's picker: Automatic is what the topic gets without a row of its own.
    let picker = |id: &str| live_topic(data.topics.iter().find(|t| t.id == id).unwrap(), &cx).reminders_to.unwrap();
    let car = picker("car");
    assert_eq!((car.automatic.as_str(), car.chosen), ("Telegram · Car", None));
    let labels: Vec<String> = cx.destinations.choices().into_iter().map(|c| c.label).collect();
    assert_eq!(labels, ["Telegram DM", "Telegram DM · Sam", "Telegram · Car"]);
    assert_eq!(picker("house").automatic, "Telegram DM · Sam");
}

#[test]
fn every_open_reminder_is_listed_with_its_page_even_one_no_topic_owns() {
    let tmp = tempfile::tempdir().unwrap();
    let space = Space::with(Replica::open(tmp.path(), "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
    let rows = "| ID | What | Deadline | Status |\n|---|---|---|---|\n";
    let data = osom_hub::block_on(async {
        for (path, text) in [
            ("car/README.md", "# Car\n".to_string()),
            ("car/reminders.md", format!("{rows}| car-tyres | Tyres | 2031-05-01 | pending |\n| car-old | Old | 2020-01-01 | done |\n")),
            ("reminders.md", format!("{rows}| tax | Tax return | 2031-05-31 | pending |\n")),
        ] {
            space.write(path, &text, None).await.unwrap();
        }
        load_space(&space, &Snapshot::default()).await.unwrap()
    });
    let chats = Chats::default();
    let listed: Vec<(String, String, Option<String>)> = open_reminders(&Cx::new(&data, &chats, 0)).into_iter().map(|r| (r.page, r.id, r.topic)).collect();
    assert_eq!(
        listed,
        [("car/reminders.md".into(), "car-tyres".into(), Some("Car".into())), ("reminders.md".into(), "tax".into(), None)],
        "a closed one is left out; one in the space-wide page belongs to no topic"
    );
}

/// One gateway answers every space: a space's window reads its own agents'
/// conversations (its agent's, its review agent's, and those ZeroClaw names
/// no agent for), never another space's, which it does not even fetch.
#[test]
fn a_space_reads_only_its_own_agents_conversations() {
    use std::sync::{Arc, Mutex};
    let read = Arc::new(Mutex::new(Vec::new()));
    let server = serve({
        let read = read.clone();
        move |_, target, _| {
            if target == "/api/sessions" {
                return (
                    "200 OK",
                    r#"{"sessions":[
                        {"session_id":"osom.family.general","session_key":"gw_osom.family.general","message_count":2,"agent_alias":"family"},
                        {"session_id":"osom.personal.general","session_key":"gw_osom.personal.general","message_count":2,"agent_alias":"personal"},
                        {"session_id":"margin-comment-1","session_key":"gw_margin-comment-1","message_count":2,"agent_alias":"scribe_family"},
                        {"session_id":"x","session_key":"telegram_telegram_1000000001_sam","message_count":2}
                    ]}"#,
                );
            }
            read.lock().unwrap().push(target.to_string());
            ("200 OK", r#"{"messages":[]}"#)
        }
    });
    let zc = ZeroClaw::new(&server.url, Some("tok".into()));
    let chats = osom_hub::block_on(load_chats(&zc, &["family", "scribe_family"], None)).unwrap();
    let keys: Vec<&str> = chats.sessions.iter().map(|s| s.key()).collect();
    assert_eq!(keys, ["gw_osom.family.general", "gw_margin-comment-1", "telegram_telegram_1000000001_sam"]);
    assert!(!read.lock().unwrap().iter().any(|t| t.contains("personal")), "{:?}", read.lock().unwrap());
}

/// A space read again reads only the conversations that moved: one with as
/// many messages and the same last activity keeps what was read of it.
#[test]
fn a_reload_reads_only_the_conversations_that_moved() {
    use std::sync::{Arc, Mutex};
    let car = Arc::new(Mutex::new(2));
    let read = Arc::new(Mutex::new(Vec::new()));
    let server = serve({
        let (car, read) = (car.clone(), read.clone());
        move |_, target, _| {
            if target == "/api/sessions" {
                let car = *car.lock().unwrap();
                return (
                    "200 OK",
                    format!(r#"{{"sessions":[
                        {{"session_id":"osom.family.general","session_key":"gw_osom.family.general","message_count":2,"last_activity":"2026-12-01T09:00:00Z","agent_alias":"family"}},
                        {{"session_id":"osom.family.topic-car","session_key":"gw_osom.family.topic-car","message_count":{car},"last_activity":"2026-12-0{car}T09:00:00Z","agent_alias":"family"}}
                    ]}}"#),
                );
            }
            read.lock().unwrap().push(target.to_string());
            ("200 OK", r#"{"messages":[{"role":"user","content":"Hello"}]}"#.to_string())
        }
    });
    let zc = ZeroClaw::new(&server.url, Some("tok".into()));
    let first = osom_hub::block_on(load_chats(&zc, &["family"], None)).unwrap();
    assert_eq!(read.lock().unwrap().len(), 2);
    read.lock().unwrap().clear();
    *car.lock().unwrap() = 3;
    let again = osom_hub::block_on(load_chats(&zc, &["family"], Some(&first))).unwrap();
    assert_eq!(*read.lock().unwrap(), ["/api/sessions/gw_osom.family.topic-car/messages"], "the general chat hasn't moved");
    assert_eq!(again.turns.len(), 2, "and keeps what was read of it");
}
