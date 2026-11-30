//! A space kept on this device, offline first.
//!
//! The device holds every file of the space, the commit they came from, and
//! an *outbox* of edits the server has not accepted yet. Reads and writes
//! never touch the network. [`Replica::sync`] sends the outbox in order, then
//! pulls what changed since the last sync.
//!
//! Nothing is ever lost:
//! - a write lands in a durable outbox entry, then in the device's copy,
//!   before it returns;
//! - an entry leaves the outbox only when the server answers with the commit
//!   that holds it; an entry the server refuses outright moves to
//!   `rejected/` and stays there, and the file goes back to the server's
//!   version on the next pull;
//! - once an entry has been sent it is never rewritten, so a retry after a
//!   lost answer can't silently replace what the server already stored
//!   under that `change_id`;
//! - a pull never overwrites a file that still has edits in the outbox.
//!
//! A file's version ([`version`]) is a hash of the device's copy, so a write
//! made over an older read is refused ([`WriteError::Conflict`]), whether a
//! pull or another writer changed the file since.
//!
//! An entry is sent on the commit the version it started from came from
//! (the state keeps the commits of each file's recent versions): the commit
//! the file was pulled at, or the commit the server made of the previous
//! entry for that file. The server merges from there. An entry made on top
//! of a refused one is sent on the refused one's base, so the server gets
//! both edits (or refuses both).
//!
//! A crash can fall between any two writes. Opening the copy puts each file
//! with pending edits back to its newest entry, and every step is ordered
//! so that what a crash leaves is either finished on restart or redone.
//! `proofs/spaces` models this in Lean: that no saved edit is ever lost is
//! proved for any number of steps and crashes; that the copy never gets
//! stuck out of step and that each base is right is checked by searching
//! every interleaving within bounds.
//!
//! A sync holds the lock only while it reads or changes the device's state,
//! never while it waits on the server, so writes never wait on the network.
//!
//! The server side is ZeroClaw's `/api/spaces` (see `docs/spaces-protocol.md`).

use base64::Engine;
pub use margin_core::files::WriteError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub type Result<T> = std::result::Result<T, String>;

pub use crate::api::{Change, Changes, Committed, Conflict, FileEdit, SendError};

/// An outbox entry: the body of `POST /api/spaces/{id}/commits`. It edits
/// one file.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Outgoing {
    pub change_id: String,
    /// Set with `sent`, from the file's base (see the module docs).
    pub base: Option<String>,
    pub author: String,
    pub message: String,
    pub changes: Vec<FileEdit>,
    /// Set (and saved) before the first send. A sent entry is never
    /// rewritten, only retried as it is. Not sent.
    #[serde(default)]
    pub sent: bool,
    /// The version of the file its edits start from ([`ABSENT`]: no file);
    /// its base is the commit of that version. Not sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

impl Outgoing {
    /// The request body: the protocol's fields only.
    pub fn wire(&self) -> serde_json::Value {
        serde_json::json!({
            "change_id": self.change_id,
            "base": self.base,
            "author": self.author,
            "message": self.message,
            "changes": self.changes,
        })
    }
}

/// The server, seen from the device.
pub trait Remote: Send + Sync {
    fn changes(&self, since: Option<&str>) -> Result<Changes>;
    fn file(&self, path: &str, at: &str) -> Result<Vec<u8>>;
    fn commit(&self, entry: &Outgoing) -> std::result::Result<Committed, SendError>;
}

/// What a sync did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Outbox entries the server accepted.
    pub sent: usize,
    /// Files the pull wrote or removed.
    pub pulled: Vec<String>,
    /// Files the server merged with overlapping edits (both sides kept).
    pub conflicts: Vec<String>,
    /// Edits the server refused, with its reason; kept in `rejected/`.
    pub rejected: Vec<String>,
    /// Server paths this device can't store; left out of the copy.
    pub skipped: Vec<String>,
    /// Why the sync stopped early; what is left waits for the next one.
    pub offline: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct State {
    /// The commit the copy was last fully pulled at.
    head: Option<String>,
    /// The server blob each file was last pulled at.
    blobs: BTreeMap<String, String>,
    /// For each file, the commit each of its recent versions came from,
    /// oldest first: an entry is sent on the commit of the version it
    /// started from.
    #[serde(default)]
    versions: BTreeMap<String, Vec<(String, String)>>,
    /// Kept by copies made before `versions`: the commit each file came from.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bases: BTreeMap<String, String>,
    /// Pull every file on the next sync (after a refused entry, to put the
    /// server's version back).
    #[serde(default)]
    resync: bool,
}

/// Versions kept per file. An entry needs the newest one, or the one before
/// it when a crash fell between noting a pulled version and writing it.
const KEPT_VERSIONS: usize = 8;

/// The version of a file that isn't there.
pub const ABSENT: &str = "absent";

impl State {
    /// Version `version` of `path` came from `commit`.
    fn note(&mut self, path: &str, version: String, commit: &str) {
        let list = self.versions.entry(path.to_string()).or_default();
        list.retain(|(v, _)| *v != version);
        list.push((version, commit.to_string()));
        let extra = list.len().saturating_sub(KEPT_VERSIONS);
        list.drain(..extra);
    }

    fn knows(&self, path: &str, version: &str) -> bool {
        self.versions.get(path).is_some_and(|l| l.iter().any(|(v, _)| v == version))
    }

    /// The commit an entry starting from version `from` is sent on.
    fn base_for(&self, path: &str, from: Option<&str>) -> Option<String> {
        let known = from.and_then(|v| {
            let list = self.versions.get(path)?;
            list.iter().rev().find(|(x, _)| x == v).map(|(_, c)| c.clone())
        });
        // Entries queued before versions were kept.
        known.or_else(|| self.bases.get(path).cloned()).or_else(|| self.head.clone())
    }
}

/// A file of the device's copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalFile {
    pub path: String,
    pub size: u64,
    /// Changes whenever the file's bytes do, read without them ([`stamp`]).
    pub stamp: String,
}

/// A file's stamp: its modification time, inode and size. Every write puts
/// a new file in place ([`write_atomic`]), with a new inode, so a file's
/// stamp never comes back once its bytes change.
fn stamp(meta: &std::fs::Metadata) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!("{}.{:09}-{}-{}", meta.mtime(), meta.mtime_nsec(), meta.ino(), meta.len())
    }
    #[cfg(not(unix))]
    {
        let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).unwrap_or_default();
        format!("{}.{:09}-{}", modified.as_secs(), modified.subsec_nanos(), meta.len())
    }
}

/// The version of a file's bytes: what a write must match to go through.
/// FNV-1a, so it stays the same across builds (the state keeps versions).
pub fn version(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}-{}", bytes.len())
}

/// The bytes an edit leaves; `None` for a delete.
fn edit_bytes(c: &FileEdit) -> Result<Option<Vec<u8>>> {
    if c.delete {
        return Ok(None);
    }
    match (&c.content, &c.content_b64) {
        (Some(t), _) => Ok(Some(t.as_bytes().to_vec())),
        (None, Some(b)) => base64::engine::general_purpose::STANDARD
            .decode(b)
            .map(Some)
            .map_err(|e| format!("{}: {e}", c.path)),
        (None, None) => Ok(Some(Vec::new())),
    }
}

/// The version an edit leaves.
fn edit_version(c: &FileEdit) -> Result<String> {
    Ok(edit_bytes(c)?.map_or_else(|| ABSENT.to_string(), |b| version(&b)))
}

/// The device's copy of one space. Cheap to clone; clones share the locks.
#[derive(Clone)]
pub struct Replica {
    dir: PathBuf,
    author: String,
    /// Held while the state changes (with `lock` on disk).
    state_lock: Arc<Mutex<()>>,
    /// Held for a whole sync (with `sync.lock` on disk): one at a time.
    sync_lock: Arc<Mutex<()>>,
}

impl Replica {
    /// The copy kept in `dir` (created if missing); `author` names this
    /// device in commits, e.g. `Osom (MacBook)`.
    pub fn open(dir: &Path, author: &str) -> Result<Self> {
        for sub in ["files", "outbox", "rejected"] {
            std::fs::create_dir_all(dir.join(sub)).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let replica = Self {
            dir: dir.to_path_buf(),
            author: author.to_string(),
            state_lock: Arc::default(),
            sync_lock: Arc::default(),
        };
        replica.replay()?;
        Ok(replica)
    }

    /// Put each file with pending edits back to its newest entry: a crash
    /// between writing an entry and writing its file leaves the file
    /// behind, and a later save made on it would replace the entry.
    fn replay(&self) -> Result<()> {
        let _g = self.guard()?;
        let mut newest: BTreeMap<String, FileEdit> = BTreeMap::new();
        for p in self.outbox_files()? {
            // An entry that can't be read is left for the sync to report.
            if let Ok(entry) = read_entry(&p) {
                for c in entry.changes {
                    newest.insert(c.path.clone(), c);
                }
            }
        }
        for (path, c) in newest {
            let target = self.file_path(&path)?;
            match edit_bytes(&c)? {
                Some(bytes) => {
                    if read_file(&target).map_err(|e| e.to_string())?.as_deref() != Some(bytes.as_slice()) {
                        write_atomic(&target, &bytes)?;
                    }
                }
                None => remove_file(&target)?,
            }
        }
        Ok(())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Hold `lock` in this process and `file` across processes.
    fn hold<'a>(&self, lock: &'a Mutex<()>, file: &str) -> Result<(MutexGuard<'a, ()>, std::fs::File)> {
        let g = lock.lock().unwrap_or_else(|e| e.into_inner());
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join(file))
            .map_err(|e| e.to_string())?;
        flock(&f)?;
        Ok((g, f))
    }

    fn guard(&self) -> Result<(MutexGuard<'_, ()>, std::fs::File)> {
        self.hold(&self.state_lock, "lock")
    }

    fn state(&self) -> State {
        std::fs::read(self.dir.join("state.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save_state(&self, s: &State) -> Result<()> {
        let json = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
        write_atomic(&self.dir.join("state.json"), &json)
    }

    /// The commit the copy was last fully pulled at; `None` before the
    /// first complete pull.
    pub fn head(&self) -> Option<String> {
        self.state().head
    }

    fn file_path(&self, rel: &str) -> Result<PathBuf> {
        Ok(self.dir.join("files").join(clean(rel)?))
    }

    pub fn read(&self, rel: &str) -> Result<Option<Vec<u8>>> {
        read_file(&self.file_path(rel)?).map_err(|e| format!("{rel}: {e}"))
    }

    /// Every file of the copy, sorted.
    pub fn list(&self) -> Result<Vec<LocalFile>> {
        let root = self.dir.join("files");
        let mut out = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            let entries = match std::fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.to_string()),
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if is_temporary(&path) {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_dir() {
                    stack.push(path);
                } else if let Ok(rel) = path.strip_prefix(&root) {
                    out.push(LocalFile {
                        path: slash_path(rel),
                        size: meta.len(),
                        stamp: stamp(&meta),
                    });
                }
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    /// The files directly in folder `rel` (no subfolders), as space paths.
    pub fn list_dir(&self, rel: &str) -> Result<Vec<String>> {
        let dir = self.file_path(rel)?;
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        let mut out: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && !is_temporary(&e.path()))
            .map(|e| format!("{}/{}", rel.trim_end_matches('/'), e.file_name().to_string_lossy()))
            .collect();
        out.sort();
        Ok(out)
    }

    /// Write a file if the copy is still at `if_version` (`None`: whatever
    /// is there): the copy changes now, the server on the next sync.
    /// Returns the new version.
    pub fn write(&self, rel: &str, bytes: &[u8], if_version: Option<&str>) -> std::result::Result<String, WriteError> {
        self.edit(rel, Some(bytes), if_version)?;
        Ok(version(bytes))
    }

    pub fn delete(&self, rel: &str) -> Result<()> {
        self.edit(rel, None, None).map_err(|e| e.to_string())
    }

    fn edit(&self, rel: &str, bytes: Option<&[u8]>, if_version: Option<&str>) -> std::result::Result<(), WriteError> {
        let failed = WriteError::Failed;
        let rel = clean(rel).map_err(failed)?;
        let _g = self.guard().map_err(failed)?;
        let target = self.dir.join("files").join(&rel);
        let now = read_file(&target).map_err(|e| failed(format!("{rel}: {e}")))?;
        let from = now.as_deref().map_or_else(|| ABSENT.to_string(), version);
        if let Some(expected) = if_version
            && from != expected
        {
            return Err(WriteError::Conflict);
        }
        // A file that never was here starts from the commit the copy is at.
        let mut state = self.state();
        if now.is_none()
            && !state.knows(&rel, ABSENT)
            && let Some(head) = state.head.clone()
        {
            state.note(&rel, ABSENT.to_string(), &head);
            self.save_state(&state).map_err(failed)?;
        }
        // The outbox entry first: if the copy can't take the edit, the entry
        // goes back to what it was, and after a crash in between, opening
        // the copy writes the file from the entry.
        let (entry, before) = self.queue(&rel, bytes, &from).map_err(failed)?;
        let applied = crash_point("edit: file").and_then(|()| match bytes {
            Some(b) => write_atomic(&target, b),
            None => remove_file(&target),
        });
        if let Err(e) = applied {
            let _ = match before {
                Some(b) => write_atomic(&entry, &b),
                None => remove_file(&entry),
            };
            return Err(failed(e));
        }
        Ok(())
    }

    /// Add an edit made on version `from` to the outbox. Returns the
    /// entry's file and what it held before (`None`: a new entry).
    fn queue(&self, rel: &str, bytes: Option<&[u8]>, from: &str) -> Result<(PathBuf, Option<Vec<u8>>)> {
        let edit = file_edit(rel, bytes);
        let files = self.outbox_files()?;
        crash_point("edit: entry")?;
        // Fold into the newest entry when it is unsent and edits this file:
        // one entry per editing burst, starting where the burst started.
        if let Some(last) = files.last() {
            let before = std::fs::read(last).map_err(|e| e.to_string())?;
            if let Ok(mut entry) = serde_json::from_slice::<Outgoing>(&before)
                && !entry.sent
                && entry.changes.len() == 1
                && entry.changes[0].path == rel
            {
                entry.changes[0] = edit;
                write_atomic(last, &to_json(&entry)?)?;
                return Ok((last.clone(), Some(before)));
            }
        }
        let seq = files
            .last()
            .and_then(|p| p.file_stem()?.to_str()?.parse::<u64>().ok())
            .map_or(1, |n| n + 1);
        let path = self.dir.join("outbox").join(format!("{seq:012}.json"));
        let entry = Outgoing {
            change_id: change_id(),
            base: None,
            author: self.author.clone(),
            message: format!("Edit {rel}"),
            changes: vec![edit],
            sent: false,
            from: Some(from.to_string()),
        };
        write_atomic(&path, &to_json(&entry)?)?;
        Ok((path, None))
    }

    /// The outbox's entry files, in send order.
    fn outbox_files(&self) -> Result<Vec<PathBuf>> {
        json_files(&self.dir.join("outbox"))
    }

    /// The files edits in the outbox touch.
    fn pending_paths(&self) -> Result<BTreeSet<String>> {
        let mut out = BTreeSet::new();
        for p in self.outbox_files()? {
            out.extend(read_entry(&p)?.changes.into_iter().map(|c| c.path));
        }
        Ok(out)
    }

    /// Edits waiting for the server.
    pub fn pending(&self) -> usize {
        self.outbox_files().map_or(0, |f| f.len())
    }

    /// Edits the server refused, kept in `rejected/`.
    pub fn rejected(&self) -> usize {
        json_files(&self.dir.join("rejected")).map_or(0, |f| f.len())
    }

    /// Send the outbox, then pull. Stops at the first send that can't go
    /// through now, keeping it and everything after it for next time.
    pub fn sync(&self, remote: &dyn Remote) -> Result<Report> {
        let _one = self.hold(&self.sync_lock, "sync.lock")?;
        let mut report = Report::default();
        if self.push(remote, &mut report)? {
            self.pull(remote, &mut report)?;
        }
        Ok(report)
    }

    /// Send outbox entries in order. Returns `false` when one must wait.
    fn push(&self, remote: &dyn Remote, report: &mut Report) -> Result<bool> {
        loop {
            // Freeze the first entry: give it its base and mark it sent.
            let (path, entry) = {
                let _g = self.guard()?;
                let Some(path) = self.outbox_files()?.into_iter().next() else {
                    return Ok(true);
                };
                let mut entry = read_entry(&path)?;
                if !entry.sent {
                    // Entries queued before versions were kept carry their own.
                    if entry.base.is_none() {
                        let state = self.state();
                        entry.base = entry.changes.first().and_then(|c| state.base_for(&c.path, entry.from.as_deref()));
                    }
                    entry.sent = true;
                    crash_point("push: freeze")?;
                    write_atomic(&path, &to_json(&entry)?)?;
                }
                (path, entry)
            };
            let answer = remote.commit(&entry);
            let _g = self.guard()?;
            let mut state = self.state();
            match answer {
                Ok(done) => {
                    // An edit made on this version is sent on this commit.
                    for c in &entry.changes {
                        state.note(&c.path, edit_version(c)?, &done.commit);
                    }
                    crash_point("push: accepted state")?;
                    self.save_state(&state)?;
                    crash_point("push: accepted remove")?;
                    remove_file(&path)?;
                    report.sent += 1;
                    report.conflicts.extend(done.conflicts.into_iter().map(|c| c.path));
                }
                Err(SendError::Retry(why)) => {
                    report.offline = Some(why);
                    return Ok(false);
                }
                Err(SendError::Refused(why)) => {
                    // The state first: the copy holds what the server
                    // refused, so the next pull puts the server's version
                    // back, and an edit made on the refused one goes on its
                    // base. A crash before the entry leaves the outbox only
                    // means it is sent, and refused, again.
                    for c in &entry.changes {
                        state.blobs.remove(&c.path);
                        if let Some(base) = &entry.base {
                            state.note(&c.path, edit_version(c)?, base);
                        }
                    }
                    state.resync = true;
                    crash_point("push: refused state")?;
                    self.save_state(&state)?;
                    let kept = serde_json::json!({ "reason": why, "entry": entry });
                    let name = format!("{}.json", entry.change_id);
                    crash_point("push: refused keep")?;
                    write_atomic(&self.dir.join("rejected").join(name), kept.to_string().as_bytes())?;
                    crash_point("push: refused remove")?;
                    remove_file(&path)?;
                    let paths: Vec<&str> = entry.changes.iter().map(|c| c.path.as_str()).collect();
                    report.rejected.push(format!("{}: {why}", paths.join(", ")));
                }
            }
        }
    }

    /// Fetch what changed since the last pull, keeping files with pending
    /// edits untouched. The head moves only when every file arrived.
    fn pull(&self, remote: &dyn Remote, report: &mut Report) -> Result<()> {
        let state = self.state();
        let since = if state.resync { None } else { state.head.clone() };
        let changes = match remote.changes(since.as_deref()) {
            Ok(c) => c,
            Err(why) => {
                report.offline = Some(why);
                return Ok(());
            }
        };
        // Fetch without the lock: edits made meanwhile are skipped below.
        let pending = self.pending_paths()?;
        let mut fetched: Vec<(String, Option<(String, Vec<u8>)>)> = Vec::new();
        let mut complete = true;
        for c in &changes.changes {
            if clean(&c.path).as_deref() != Ok(c.path.as_str()) {
                report.skipped.push(c.path.clone());
                continue;
            }
            if pending.contains(&c.path) {
                continue;
            }
            let here = self.dir.join("files").join(&c.path).exists();
            match &c.blob {
                None if here || state.blobs.contains_key(&c.path) => fetched.push((c.path.clone(), None)),
                None => {}
                Some(blob) if here && state.blobs.get(&c.path) == Some(blob) => {}
                Some(blob) => match remote.file(&c.path, &changes.head) {
                    Ok(bytes) => fetched.push((c.path.clone(), Some((blob.clone(), bytes)))),
                    Err(why) => {
                        report.offline = Some(why);
                        complete = false;
                        break;
                    }
                },
            }
        }
        let _g = self.guard()?;
        let pending = self.pending_paths()?;
        let mut state = self.state();
        fetched.retain(|(path, _)| !pending.contains(path));
        // Files the server no longer has, unless they are being edited.
        let mut gone = Vec::new();
        if changes.full && complete {
            let listed: BTreeSet<&str> = changes.changes.iter().map(|c| c.path.as_str()).collect();
            gone = self
                .list()?
                .into_iter()
                .map(|f| f.path)
                .filter(|p| !listed.contains(p.as_str()) && !pending.contains(p))
                .collect();
        }
        // Note each version before its file is written: an edit made on the
        // new file then finds its commit even if a crash comes before the
        // state below is saved.
        for (path, file) in &fetched {
            let v = file.as_ref().map_or_else(|| ABSENT.to_string(), |(_, bytes)| version(bytes));
            state.note(path, v, &changes.head);
        }
        for path in &gone {
            state.note(path, ABSENT.to_string(), &changes.head);
        }
        if !fetched.is_empty() || !gone.is_empty() {
            crash_point("pull: versions")?;
            self.save_state(&state)?;
        }
        for (path, file) in fetched {
            let target = self.dir.join("files").join(&path);
            // A file the copy already holds as the server does (this
            // device's own edit, coming back) is left as it is: nothing
            // changed, so nothing was pulled.
            let unchanged = file
                .as_ref()
                .is_some_and(|(_, bytes)| read_file(&target).ok().flatten().as_deref() == Some(bytes.as_slice()));
            let applied = crash_point("pull: file").and_then(|()| match &file {
                _ if unchanged => Ok(()),
                Some((_, bytes)) => write_atomic(&target, bytes),
                None => remove_file(&target),
            });
            if let Err(e) = applied {
                report.offline.get_or_insert(e);
                complete = false;
                continue;
            }
            match file {
                Some((blob, _)) => state.blobs.insert(path.clone(), blob),
                None => state.blobs.remove(&path),
            };
            if !unchanged {
                report.pulled.push(path);
            }
        }
        for path in gone {
            if complete {
                crash_point("pull: file")?;
                remove_file(&self.dir.join("files").join(&path))?;
                state.blobs.remove(&path);
                report.pulled.push(path);
            }
        }
        if complete {
            state.head = Some(changes.head);
            state.resync = false;
        }
        crash_point("pull: state")?;
        self.save_state(&state)
    }
}

fn file_edit(rel: &str, bytes: Option<&[u8]>) -> FileEdit {
    match bytes {
        None => FileEdit {
            path: rel.to_string(),
            content: None,
            content_b64: None,
            delete: true,
        },
        Some(b) => match std::str::from_utf8(b) {
            Ok(text) => FileEdit {
                path: rel.to_string(),
                content: Some(text.to_string()),
                content_b64: None,
                delete: false,
            },
            Err(_) => FileEdit {
                path: rel.to_string(),
                content: None,
                content_b64: Some(base64::engine::general_purpose::STANDARD.encode(b)),
                delete: false,
            },
        },
    }
}

fn to_json(e: &Outgoing) -> Result<Vec<u8>> {
    serde_json::to_vec_pretty(e).map_err(|e| e.to_string())
}

fn read_entry(path: &Path) -> Result<Outgoing> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// The `.json` files of a folder, sorted.
fn json_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json") && !is_temporary(p))
        .collect();
    paths.sort();
    Ok(paths)
}

fn read_file(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Remove a file; one that is already gone is fine.
fn remove_file(path: &Path) -> Result<()> {
    crash_point("")?;
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn slash_path(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// A unique id the server accepts: 8-64 characters of `[A-Za-z0-9_-]`.
fn change_id() -> String {
    use rand::Rng;
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    format!("m{ms:013x}-{:016x}", rand::thread_rng().r#gen::<u64>())
}

/// A relative path inside the space, `/`-separated.
fn clean(rel: &str) -> Result<String> {
    let bad = || format!("invalid path '{rel}'");
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(bad());
    }
    let mut parts = Vec::new();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(p) => parts.push(p.to_str().ok_or_else(bad)?.to_string()),
            Component::CurDir => {}
            _ => return Err(bad()),
        }
    }
    if parts.is_empty() || parts.iter().any(|p| p == ".git") {
        return Err(bad());
    }
    Ok(parts.join("/"))
}

const TEMPORARY: &str = ".margin-tmp";

fn is_temporary(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n.to_string_lossy().ends_with(TEMPORARY))
}

/// Write via a synced temporary file and a rename, so a crash or a full disk
/// leaves either the old file or the new one, never a torn one.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    crash_point("")?;
    let dir = path.parent().ok_or_else(|| format!("{}: no parent", path.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}{TEMPORARY}", std::process::id()));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok::<_, std::io::Error>(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("{}: {e}", path.display()))
}

/// Where a test stops the app. Every disk write passes `""`: after a
/// crash, nothing more reaches the disk.
#[cfg(test)]
fn crash_point(at: &str) -> Result<()> {
    fault::at(at)
}

#[cfg(not(test))]
#[inline(always)]
fn crash_point(_: &str) -> Result<()> {
    Ok(())
}

/// Crash injection for tests: the armed point fails, and so does every
/// write after it, as if the app had stopped there.
#[cfg(test)]
pub(crate) mod fault {
    use std::cell::RefCell;

    thread_local! {
        static ARMED: RefCell<(Option<String>, bool)> = const { RefCell::new((None, false)) };
    }

    pub fn arm(point: &str) {
        ARMED.with(|a| *a.borrow_mut() = (Some(point.to_string()), false));
    }

    /// The app starts again.
    pub fn reset() {
        ARMED.with(|a| *a.borrow_mut() = (None, false));
    }

    pub fn crashed() -> bool {
        ARMED.with(|a| a.borrow().1)
    }

    pub(super) fn at(point: &str) -> super::Result<()> {
        ARMED.with(|a| {
            let mut a = a.borrow_mut();
            if a.1 || (!point.is_empty() && a.0.as_deref() == Some(point)) {
                a.1 = true;
                return Err(format!("crashed at {point}"));
            }
            Ok(())
        })
    }
}

#[cfg(unix)]
fn flock(file: &std::fs::File) -> Result<()> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    const LOCK_EX: i32 = 2;
    loop {
        // SAFETY: the descriptor belongs to `file`, alive for the call.
        if unsafe { flock(file.as_raw_fd(), LOCK_EX) } == 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::Interrupted {
            return Err(err.to_string());
        }
    }
}

#[cfg(not(unix))]
fn flock(_file: &std::fs::File) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests;
