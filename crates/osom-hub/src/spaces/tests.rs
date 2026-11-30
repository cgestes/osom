use super::*;
use std::sync::mpsc;
use std::time::Duration;

/// A server that keeps whole files per commit and records what it got.
#[derive(Default)]
struct Fake {
    commits: Mutex<Vec<BTreeMap<String, Vec<u8>>>>,
    seen: Mutex<BTreeMap<String, Committed>>,
    /// Every entry received, in order.
    received: Mutex<Vec<Outgoing>>,
    offline: Mutex<bool>,
    lose_answer: Mutex<bool>,
    refuse: Mutex<bool>,
    /// Refuse this many commits, then accept.
    refusals: Mutex<usize>,
    files_fail: Mutex<bool>,
}

impl Fake {
    fn with(files: &[(&str, &str)]) -> Self {
        let f = Fake::default();
        let first = files.iter().map(|(p, t)| (p.to_string(), t.as_bytes().to_vec())).collect();
        f.commits.lock().unwrap().push(first);
        f
    }
    fn head(&self) -> usize {
        self.commits.lock().unwrap().len() - 1
    }
    fn at(&self, i: usize) -> BTreeMap<String, Vec<u8>> {
        self.commits.lock().unwrap()[i].clone()
    }
    fn now(&self, path: &str) -> Option<String> {
        self.at(self.head()).get(path).map(|b| String::from_utf8(b.clone()).unwrap())
    }
    fn server_edit(&self, path: &str, text: Option<&str>) {
        let mut next = self.at(self.head());
        match text {
            Some(t) => next.insert(path.into(), t.as_bytes().to_vec()),
            None => next.remove(path),
        };
        self.commits.lock().unwrap().push(next);
    }
}

impl Remote for Fake {
    fn changes(&self, since: Option<&str>) -> Result<Changes> {
        if *self.offline.lock().unwrap() {
            return Err("offline".into());
        }
        let head = self.head();
        let now = self.at(head);
        let (before, full) = match since.and_then(|s| s.parse::<usize>().ok()) {
            Some(i) if i <= head => (self.at(i), false),
            _ => (BTreeMap::new(), true),
        };
        let mut changes = Vec::new();
        for (p, b) in &now {
            if before.get(p) != Some(b) {
                changes.push(Change { path: p.clone(), blob: Some(format!("{}", b.len()) + &String::from_utf8_lossy(b)) });
            }
        }
        for p in before.keys() {
            if !now.contains_key(p) {
                changes.push(Change { path: p.clone(), blob: None });
            }
        }
        Ok(Changes { head: head.to_string(), full, changes })
    }
    fn file(&self, path: &str, at: &str) -> Result<Vec<u8>> {
        if *self.files_fail.lock().unwrap() {
            return Err("timed out".into());
        }
        let i: usize = at.parse().map_err(|_| "bad commit".to_string())?;
        self.at(i).get(path).cloned().ok_or_else(|| "missing".into())
    }
    fn commit(&self, e: &Outgoing) -> std::result::Result<Committed, SendError> {
        if *self.offline.lock().unwrap() {
            return Err(SendError::Retry("offline".into()));
        }
        if *self.refuse.lock().unwrap() {
            return Err(SendError::Refused("bad path".into()));
        }
        let mut refusals = self.refusals.lock().unwrap();
        if *refusals > 0 {
            *refusals -= 1;
            return Err(SendError::Refused("too large".into()));
        }
        drop(refusals);
        self.received.lock().unwrap().push(e.clone());
        if let Some(done) = self.seen.lock().unwrap().get(&e.change_id) {
            return Ok(done.clone());
        }
        let mut next = self.at(self.head());
        for c in &e.changes {
            if c.delete {
                next.remove(&c.path);
            } else {
                let bytes = match (&c.content, &c.content_b64) {
                    (Some(t), _) => t.as_bytes().to_vec(),
                    (None, Some(b)) => base64::engine::general_purpose::STANDARD.decode(b).unwrap(),
                    _ => Vec::new(),
                };
                next.insert(c.path.clone(), bytes);
            }
        }
        self.commits.lock().unwrap().push(next);
        let done = Committed { commit: self.head().to_string(), conflicts: vec![] };
        self.seen.lock().unwrap().insert(e.change_id.clone(), done.clone());
        if std::mem::take(&mut *self.lose_answer.lock().unwrap()) {
            return Err(SendError::Retry("connection reset".into()));
        }
        Ok(done)
    }
}

fn replica() -> (tempfile::TempDir, Replica) {
    let tmp = tempfile::tempdir().unwrap();
    let r = Replica::open(tmp.path(), "Osom (test)").unwrap();
    (tmp, r)
}

fn text(r: &Replica, p: &str) -> Option<String> {
    r.read(p).unwrap().map(|b| String::from_utf8(b).unwrap())
}

fn write(r: &Replica, p: &str, t: &str) -> String {
    r.write(p, t.as_bytes(), None).unwrap()
}

fn version_of(r: &Replica, p: &str) -> String {
    version(&r.read(p).unwrap().unwrap())
}

/// The app starts again on the same copy.
fn restart(tmp: &tempfile::TempDir) -> Replica {
    fault::reset();
    Replica::open(tmp.path(), "Osom (test)").unwrap()
}

#[test]
fn a_first_sync_copies_the_space() {
    let server = Fake::with(&[("car/README.md", "# Car\n"), ("shopping.md", "- milk\n")]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    assert_eq!(r.head().as_deref(), Some("0"));
    assert_eq!(text(&r, "car/README.md").as_deref(), Some("# Car\n"));
    let paths: Vec<String> = r.list().unwrap().into_iter().map(|f| f.path).collect();
    assert_eq!(paths, ["car/README.md", "shopping.md"]);
}

#[test]
fn offline_edits_wait_in_the_outbox_and_survive_a_restart() {
    let server = Fake::with(&[("shopping.md", "- milk\n")]);
    let (tmp, r) = replica();
    r.sync(&server).unwrap();
    *server.offline.lock().unwrap() = true;
    write(&r, "shopping.md", "- milk\n- eggs\n");
    write(&r, "new.md", "# New\n");
    let rep = r.sync(&server).unwrap();
    assert!(rep.offline.is_some());
    assert_eq!(r.pending(), 2);
    assert_eq!(text(&r, "shopping.md").as_deref(), Some("- milk\n- eggs\n"), "the edit shows at once");

    // A new process opens the same copy and finishes the job online.
    let again = Replica::open(tmp.path(), "Osom (test)").unwrap();
    *server.offline.lock().unwrap() = false;
    let rep = again.sync(&server).unwrap();
    assert_eq!(rep.sent, 2);
    assert_eq!(again.pending(), 0);
    assert_eq!(server.now("shopping.md").as_deref(), Some("- milk\n- eggs\n"));
    assert_eq!(server.now("new.md").as_deref(), Some("# New\n"));
}

#[test]
fn a_burst_of_edits_to_one_file_is_one_entry() {
    let server = Fake::with(&[("a.md", "1\n")]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    for n in 2..6 {
        write(&r, "a.md", &format!("{n}\n"));
    }
    assert_eq!(r.pending(), 1);
    r.sync(&server).unwrap();
    let got = server.received.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].base.as_deref(), Some("0"));
    assert_eq!(got[0].changes[0].content.as_deref(), Some("5\n"));
}

#[test]
fn a_sent_entry_is_never_rewritten() {
    let server = Fake::with(&[("a.md", "1\n")]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    write(&r, "a.md", "2\n");
    // The server stores it but the answer is lost.
    *server.lose_answer.lock().unwrap() = true;
    assert!(r.sync(&server).unwrap().offline.is_some());
    // A later edit must not fold into the sent entry.
    write(&r, "a.md", "3\n");
    assert_eq!(r.pending(), 2);
    r.sync(&server).unwrap();
    assert_eq!(server.now("a.md").as_deref(), Some("3\n"));
    assert_eq!(r.pending(), 0);
    assert_eq!(text(&r, "a.md").as_deref(), Some("3\n"));
    // The retry reused the first entry as it was; the second was sent on
    // the commit the server made of the first.
    let got = server.received.lock().unwrap().clone();
    assert_eq!(got[0], got[1]);
    assert_eq!(got[2].base.as_deref(), Some("1"));
}

#[test]
fn this_devices_own_edit_coming_back_is_not_pulled() {
    let server = Fake::with(&[("a.md", "1\n"), ("b.md", "b\n")]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    write(&r, "a.md", "1\n2\n");
    let stamp = |r: &Replica| r.list().unwrap().into_iter().find(|f| f.path == "a.md").unwrap().stamp;
    let before = stamp(&r);
    let rep = r.sync(&server).unwrap();
    assert_eq!((rep.sent, rep.pulled.len()), (1, 0), "{rep:?}");
    assert_eq!(stamp(&r), before, "the copy's file is left as it was");
    // The pull noted the server's blob: another device's later edit still comes.
    server.server_edit("a.md", Some("1\n2\n3\n"));
    assert_eq!(r.sync(&server).unwrap().pulled, ["a.md"]);
    assert_eq!(text(&r, "a.md").as_deref(), Some("1\n2\n3\n"));
    assert_ne!(stamp(&r), before);
}

#[test]
fn a_pull_brings_others_edits_and_deletions() {
    let server = Fake::with(&[("a.md", "1\n"), ("b.md", "b\n")]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    server.server_edit("a.md", Some("agent\n"));
    server.server_edit("b.md", None);
    let rep = r.sync(&server).unwrap();
    assert_eq!(rep.pulled, ["a.md", "b.md"]);
    assert_eq!(text(&r, "a.md").as_deref(), Some("agent\n"));
    assert_eq!(text(&r, "b.md"), None);
}

#[test]
fn a_write_over_a_version_the_copy_no_longer_has_is_refused() {
    let server = Fake::with(&[("a.md", "mine\n")]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    let opened = version_of(&r, "a.md");
    // The agent edits the page; a sync pulls it while the editor has it open.
    server.server_edit("a.md", Some("agent\n"));
    r.sync(&server).unwrap();
    assert_eq!(r.write("a.md", b"mine, edited\n", Some(&opened)), Err(WriteError::Conflict));
    assert_eq!(text(&r, "a.md").as_deref(), Some("agent\n"), "the agent's edit stays");
    assert_eq!(r.pending(), 0);
    // Saving over the version just read goes through.
    let now = version_of(&r, "a.md");
    assert!(r.write("a.md", b"agent, edited\n", Some(&now)).is_ok());
}

#[test]
fn the_version_follows_the_copy_not_the_server() {
    let server = Fake::with(&[("a.md", "1\n")]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    let before = version_of(&r, "a.md");
    *server.offline.lock().unwrap() = true;
    let saved = r.write("a.md", b"2\n", Some(&before)).unwrap();
    assert_ne!(saved, before);
    assert_eq!(version_of(&r, "a.md"), saved, "a read after an offline save sees the save");
    assert_eq!(r.write("a.md", b"3\n", Some(&before)), Err(WriteError::Conflict));
    assert!(r.write("a.md", b"3\n", Some(&saved)).is_ok());
}

#[test]
fn an_edit_after_a_failed_pull_starts_from_the_accepted_commit() {
    let server = Fake::with(&[("list.md", "milk\n")]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    write(&r, "list.md", "milk 2L\n");
    // The push goes through; the pull that follows fails.
    *server.files_fail.lock().unwrap() = true;
    let rep = r.sync(&server).unwrap();
    assert_eq!(rep.sent, 1);
    assert!(rep.offline.is_some());
    assert_eq!(r.head().as_deref(), Some("0"), "the copy is still at the old commit");
    *server.files_fail.lock().unwrap() = false;
    write(&r, "list.md", "milk 3L\n");
    r.sync(&server).unwrap();
    let got = server.received.lock().unwrap().clone();
    assert_eq!(got[1].base.as_deref(), Some("1"), "based on the first edit's commit, not the stale head");
    assert_eq!(server.now("list.md").as_deref(), Some("milk 3L\n"));
}

#[test]
fn a_new_file_starts_from_the_commit_it_was_created_on() {
    let server = Fake::with(&[("a.md", "a\n")]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    *server.offline.lock().unwrap() = true;
    write(&r, "new.md", "mine\n");
    *server.offline.lock().unwrap() = false;
    // The agent creates the same file before the edit is sent.
    server.server_edit("new.md", Some("agent\n"));
    r.sync(&server).unwrap();
    let got = server.received.lock().unwrap().clone();
    assert_eq!(got[0].base.as_deref(), Some("0"), "the server sees both sides created it");
}

#[test]
fn a_refused_edit_is_kept_aside_and_the_file_goes_back_to_the_servers() {
    let server = Fake::with(&[("a.md", "1\n"), ("b.md", "b\n")]);
    let (tmp, r) = replica();
    r.sync(&server).unwrap();
    *server.refuse.lock().unwrap() = true;
    write(&r, "a.md", "2\n");
    let rep = r.sync(&server).unwrap();
    assert_eq!(rep.rejected, ["a.md: bad path"]);
    assert_eq!(r.pending(), 0);
    assert_eq!(text(&r, "a.md").as_deref(), Some("1\n"), "the server's version is back");
    // A second refusal, after the outbox emptied, keeps the first.
    write(&r, "b.md", "c\n");
    r.sync(&server).unwrap();
    assert_eq!(r.rejected(), 2);
    let kept: Vec<String> = std::fs::read_dir(tmp.path().join("rejected"))
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    assert!(kept.iter().any(|k| k.contains("\"2\\n\"")) && kept.iter().any(|k| k.contains("\"c\\n\"")));
}

#[test]
fn binary_files_travel_as_base64() {
    let server = Fake::with(&[]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    r.write("photo.bin", &[0, 159, 146, 150], None).unwrap();
    r.sync(&server).unwrap();
    assert_eq!(server.at(server.head())["photo.bin"], vec![0, 159, 146, 150]);
}

#[test]
fn a_path_the_device_cant_store_is_skipped_not_fatal() {
    let server = Fake::with(&[("notes\\draft.md", "x"), ("a.md", "a\n")]);
    let (_t, r) = replica();
    let rep = r.sync(&server).unwrap();
    assert_eq!(rep.skipped, ["notes\\draft.md"]);
    assert_eq!(text(&r, "a.md").as_deref(), Some("a\n"));
    assert_eq!(r.head().as_deref(), Some("0"));
}

#[test]
fn an_edit_the_copy_cant_take_leaves_no_outbox_entry() {
    let server = Fake::with(&[("a.md", "a\n")]);
    let (tmp, r) = replica();
    r.sync(&server).unwrap();
    // A folder where the file should go: the write fails.
    std::fs::create_dir_all(tmp.path().join("files/b.md/x")).unwrap();
    assert!(r.write("b.md", b"b\n", None).is_err());
    assert_eq!(r.pending(), 0);
    // Folding into an entry is undone too.
    write(&r, "a.md", "1\n");
    std::fs::remove_file(tmp.path().join("files/a.md")).unwrap();
    std::fs::create_dir_all(tmp.path().join("files/a.md/x")).unwrap();
    assert!(r.write("a.md", b"2\n", None).is_err());
    r.sync(&server).unwrap();
    assert_eq!(server.now("a.md").as_deref(), Some("1\n"));
}

#[test]
fn writes_do_not_wait_for_the_server() {
    /// A server whose commit answers only when told to.
    struct Slow {
        inner: Fake,
        started: Mutex<mpsc::Sender<()>>,
        go: Mutex<mpsc::Receiver<()>>,
    }
    impl Remote for Slow {
        fn changes(&self, since: Option<&str>) -> Result<Changes> {
            self.inner.changes(since)
        }
        fn file(&self, path: &str, at: &str) -> Result<Vec<u8>> {
            self.inner.file(path, at)
        }
        fn commit(&self, e: &Outgoing) -> std::result::Result<Committed, SendError> {
            self.started.lock().unwrap().send(()).unwrap();
            self.go.lock().unwrap().recv().unwrap();
            self.inner.commit(e)
        }
    }
    let (started_tx, started) = mpsc::channel();
    let (go, go_rx) = mpsc::channel();
    let server = Arc::new(Slow { inner: Fake::with(&[("a.md", "1\n")]), started: Mutex::new(started_tx), go: Mutex::new(go_rx) });
    let (_t, r) = replica();
    r.sync(&server.inner).unwrap();
    write(&r, "a.md", "2\n");
    let syncing = std::thread::spawn({
        let (r, server) = (r.clone(), server.clone());
        move || r.sync(server.as_ref()).unwrap()
    });
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    // The commit is on its way: a write goes through now.
    let (done_tx, done) = mpsc::channel();
    std::thread::spawn({
        let r = r.clone();
        move || done_tx.send(r.write("a.md", b"3\n", None)).unwrap()
    });
    let written = done.recv_timeout(Duration::from_secs(5)).expect("the write waited for the server");
    assert!(written.is_ok());
    go.send(()).unwrap();
    // The second entry is sent in the same sync.
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    go.send(()).unwrap();
    let rep = syncing.join().unwrap();
    assert_eq!(rep.sent, 2);
    assert_eq!(server.inner.now("a.md").as_deref(), Some("3\n"));
}

#[test]
fn paths_stay_inside_the_copy() {
    let (_t, r) = replica();
    for bad in ["../x", "/etc/passwd", ".git/config", ""] {
        assert!(r.write(bad, b"x", None).is_err(), "{bad}");
    }
}

// One test per counterexample the Lean model found (`proofs/spaces`).

#[test]
fn a_crash_after_pulling_a_file_still_sends_the_next_edit_on_its_commit() {
    // The pull writes the file; the app stops before the state is saved.
    let server = Fake::with(&[("a.md", "1\n")]);
    let (tmp, r) = replica();
    fault::arm("pull: state");
    assert!(r.sync(&server).is_err());
    let r = restart(&tmp);
    assert_eq!(text(&r, "a.md").as_deref(), Some("1\n"));
    assert_eq!(r.head(), None, "the state was not saved");
    write(&r, "a.md", "1\n2\n");
    r.sync(&server).unwrap();
    let got = server.received.lock().unwrap().clone();
    // Without a base the server can't merge the edit into the page: it
    // keeps its own version and saves the edit beside it as a conflict copy.
    assert_eq!(got[0].base.as_deref(), Some("0"), "sent on the commit the file came from");
}

#[test]
fn a_crash_between_an_entry_and_its_file_loses_nothing() {
    let server = Fake::with(&[("a.md", "1\n")]);
    let (tmp, r) = replica();
    r.sync(&server).unwrap();
    fault::arm("edit: file");
    assert!(r.write("a.md", b"1\n2\n", None).is_err());
    let r = restart(&tmp);
    assert_eq!(text(&r, "a.md").as_deref(), Some("1\n2\n"), "opening the copy writes the file from its entry");
    // A later save is made on what the page shows, and folds into the entry.
    let shown = text(&r, "a.md").unwrap();
    write(&r, "a.md", &format!("{shown}3\n"));
    r.sync(&server).unwrap();
    assert_eq!(server.now("a.md").as_deref(), Some("1\n2\n3\n"));
}

#[test]
fn a_crash_anywhere_in_a_refusal_puts_the_servers_version_back() {
    for point in ["push: refused state", "push: refused keep", "push: refused remove"] {
        let server = Fake::with(&[("a.md", "1\n")]);
        let (tmp, r) = replica();
        r.sync(&server).unwrap();
        *server.refuse.lock().unwrap() = true;
        write(&r, "a.md", "2\n");
        fault::arm(point);
        assert!(r.sync(&server).is_err(), "{point}");
        let r = restart(&tmp);
        r.sync(&server).unwrap();
        assert_eq!(text(&r, "a.md").as_deref(), Some("1\n"), "{point}: the server's version is back");
        assert_eq!((r.pending(), r.rejected()), (0, 1), "{point}");
    }
}

#[test]
fn an_edit_made_on_a_refused_one_goes_on_its_base() {
    let server = Fake::with(&[("a.md", "1\n")]);
    let (_t, r) = replica();
    r.sync(&server).unwrap();
    write(&r, "a.md", "1\n2\n");
    // The first entry is frozen and sent, but the server can't be reached.
    *server.offline.lock().unwrap() = true;
    assert!(r.sync(&server).unwrap().offline.is_some());
    // A second save, on top of the first; then the server refuses the first.
    write(&r, "a.md", "1\n2\n3\n");
    *server.offline.lock().unwrap() = false;
    *server.refusals.lock().unwrap() = 1;
    let rep = r.sync(&server).unwrap();
    assert_eq!(rep.rejected, ["a.md: too large"]);
    let got = server.received.lock().unwrap().clone();
    assert_eq!(got.last().unwrap().base.as_deref(), Some("0"), "the refused entry's base");
    assert_eq!(server.now("a.md").as_deref(), Some("1\n2\n3\n"), "the server gets both edits");
}

#[test]
fn a_crash_at_any_point_of_a_save_and_a_sync_loses_nothing() {
    let points = [
        "edit: entry",
        "edit: file",
        "push: freeze",
        "push: accepted state",
        "push: accepted remove",
        "pull: versions",
        "pull: file",
        "pull: state",
    ];
    for point in points {
        let server = Fake::with(&[("a.md", "a\n"), ("b.md", "b\n")]);
        let (tmp, r) = replica();
        r.sync(&server).unwrap();
        fault::arm(point);
        let saved = r.write("a.md", b"a\n1\n", None).is_ok();
        server.server_edit("b.md", Some("agent\n"));
        if !fault::crashed() {
            let _ = r.sync(&server);
        }
        assert!(fault::crashed(), "{point} was never reached");
        let r = restart(&tmp);
        for _ in 0..3 {
            r.sync(&server).unwrap();
        }
        if saved {
            assert_eq!(server.now("a.md").as_deref(), Some("a\n1\n"), "{point}: the save reached the server");
        }
        for p in ["a.md", "b.md"] {
            assert_eq!(text(&r, p), server.now(p), "{point}: {p} matches the server");
        }
        assert_eq!(r.pending(), 0, "{point}");
    }
}

#[test]
fn versions_stay_the_same_across_builds() {
    // The state keeps versions: the hash must never change.
    assert_eq!(version(b"abc"), "e71fa2190541574b-3");
}

#[test]
fn the_request_holds_only_the_protocol_fields() {
    let entry = Outgoing {
        change_id: "m1".into(),
        base: Some("0".into()),
        author: "Osom (test)".into(),
        message: "Edit a.md".into(),
        changes: vec![file_edit("a.md", Some(b"x"))],
        sent: true,
        from: Some("v".into()),
    };
    let wire = entry.wire();
    assert!(wire.get("sent").is_none() && wire.get("from").is_none());
    assert_eq!(wire["base"], "0");
}
