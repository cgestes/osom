//! Git-backed document spaces that many offline-first clients edit at once.
//!
//! A *space* is a folder inside a git repository whose working tree agents
//! also edit directly. Guarantees:
//!
//! - **A client's edit is stored before it is merged.** [`Space::commit`]
//!   first records the client's exact files as a commit whose parent is the
//!   version the client started from, under `refs/spaces/changes/<id>`.
//! - **Merges never drop content** (see [`merge`]).
//! - **Working-tree writes never clobber an unseen edit** (see `worktree`).
//! - **Retries are idempotent**: a repeated `change_id` returns the first
//!   answer.
//! - **One writer at a time**: every mutation holds an in-process mutex and
//!   an `flock` on `<git dir>/zeroclaw-spaces.lock`, which scripts can share.
//!
//! The engine is synchronous and shells out to `git` (≥ 2.43).

mod git;
pub mod merge;
mod worktree;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

pub use merge::{Conflict, ConflictKind};

use git::{Entry, Git, TempIndex};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("git {args} failed ({code}): {stderr}")]
    Git {
        args: String,
        code: i32,
        stderr: String,
    },
    #[error("git {0} timed out")]
    Timeout(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("invalid path '{0}'")]
    InvalidPath(String),
    #[error("invalid change id '{0}': use 8-64 characters from [A-Za-z0-9_-]")]
    InvalidChangeId(String),
    #[error("commit '{0}' not found")]
    UnknownCommit(String),
    /// The file is not in the commit it was looked up at; a client creating
    /// it sends it on `commit`.
    #[error("'{path}' is not in commit {commit}")]
    Absent { path: String, commit: String },
    /// Something in the way keeps `path` from being a file: a folder or a
    /// submodule at it, a file above it, or a name that differs only by case.
    #[error("'{path}' can't be a file: {why}")]
    NotAFile { path: String, why: String },
    #[error("disk space low: {available} bytes free, {needed} needed")]
    DiskFull { available: u64, needed: u64 },
    #[error("files under '{0}' kept changing during the write; try again")]
    Busy(String),
    #[error("'{0}' is not inside a git repository with a commit")]
    NotARepo(PathBuf),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A git author.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Author {
    pub name: String,
    pub email: String,
}

impl Author {
    pub fn new(name: impl Into<String>, email: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            email: email.into(),
        }
    }

    /// Edits nobody claimed: shells, SSH, other programs.
    pub fn external() -> Self {
        Self::new("external", "external@zeroclaw.invalid")
    }

    /// An agent, by alias: the author of the edits made in a space it owns.
    pub fn agent(alias: &str) -> Self {
        Self::new(alias, format!("{alias}@agents.zeroclaw.invalid"))
    }

    /// A client device, by the name it sends (`Margin (MacBook)`).
    pub fn device(name: &str) -> Self {
        Self::new(
            name,
            format!("{}@devices.zeroclaw.invalid", merge::slug(name)),
        )
    }
}

/// One file of a space at a commit.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub blob: String,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tree {
    pub head: String,
    pub files: Vec<FileEntry>,
}

/// A file's new blob since some commit; `None` when it was deleted.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub blob: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Changes {
    pub head: String,
    /// True when `since` was unknown: `changes` then lists every file, and
    /// the client should drop files that are not in it.
    pub full: bool,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub blob: String,
    pub commit: String,
    pub bytes: Vec<u8>,
}

/// An edit to one file of a space; `content: None` deletes it.
#[derive(Clone, Debug)]
pub struct Edit {
    pub path: String,
    pub content: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct CommitRequest {
    /// Client-generated id; a retry with the same id gets the same answer.
    pub change_id: String,
    /// The commit the client's copy was at. `None` or an unknown commit:
    /// every edited file is merged as if both sides created it.
    pub base: Option<String>,
    pub author: Author,
    pub message: String,
    pub edits: Vec<Edit>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommitResult {
    /// The client's own commit (its edits on top of `base`).
    pub commit: String,
    /// HEAD after the merge; the client syncs `changes?since=` its old head.
    pub head: String,
    /// True when others' changes were folded in.
    pub merged: bool,
    pub conflicts: Vec<Conflict>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogEntry {
    pub commit: String,
    pub author: String,
    pub time: String,
    pub message: String,
}

/// Published after every commit that moves HEAD.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    /// Repository top.
    pub repo: PathBuf,
    pub head: String,
    /// Repository-relative paths that changed.
    pub paths: Vec<String>,
    pub author: String,
}

/// Receives the [`Event`] of every commit that moves a repository's HEAD.
#[derive(Clone)]
pub struct EventSink(Arc<dyn Fn(&Event) + Send + Sync>);

impl EventSink {
    pub fn new(f: impl Fn(&Event) + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }
}

impl std::fmt::Debug for EventSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EventSink")
    }
}

/// The whole repository except `exclude` (repository-relative paths).
pub fn repo_pathspec(exclude: &[String]) -> Vec<String> {
    let mut spec = vec![":/".to_string()];
    spec.extend(exclude.iter().map(|e| format!(":(top,exclude,literal){e}")));
    spec
}

static LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);

/// A git repository whose working tree is live.
#[derive(Clone, Debug)]
pub struct Repo {
    top: PathBuf,
    git_dir: PathBuf,
    git: Git,
    lock: Arc<Mutex<()>>,
    /// Repository-relative folder → author of the uncommitted edits in it.
    owners: Vec<(String, Author)>,
    events: Option<EventSink>,
}

struct Locked<'a> {
    _mutex: MutexGuard<'a, ()>,
    _file: std::fs::File,
}

/// What one remote round did.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RemoteSync {
    pub merged: bool,
    pub pushed: bool,
    pub conflicts: Vec<Conflict>,
}

impl Repo {
    /// The repository containing `dir`. It must have at least one commit.
    pub fn open(dir: &Path) -> Result<Self> {
        let probe = Git::new(dir);
        let out = probe.output(
            &["rev-parse", "--show-toplevel", "--absolute-git-dir"],
            None,
            &[],
            None,
        )?;
        if out.code != 0 {
            return Err(Error::NotARepo(dir.to_path_buf()));
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let mut lines = text.lines();
        let (Some(top), Some(git_dir)) = (lines.next(), lines.next()) else {
            return Err(Error::NotARepo(dir.to_path_buf()));
        };
        let top = PathBuf::from(top).canonicalize()?;
        let git = Git::new(&top);
        if git.resolve("HEAD^{commit}")?.is_none() {
            return Err(Error::NotARepo(dir.to_path_buf()));
        }
        let lock = LOCKS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(top.clone())
            .or_default()
            .clone();
        Ok(Self {
            top,
            git_dir: PathBuf::from(git_dir),
            git,
            lock,
            owners: Vec::new(),
            events: None,
        })
    }

    /// Author the uncommitted edits under the repository-relative folder
    /// `prefix` (empty: the whole repository) as `author` instead of
    /// [`Author::external`]. The longest matching folder wins.
    pub fn add_owner(&mut self, prefix: &str, author: Author) {
        self.owners.push((prefix.to_string(), author));
    }

    /// Report every commit that moves HEAD to `sink`.
    #[must_use]
    pub fn with_events(mut self, sink: EventSink) -> Self {
        self.events = Some(sink);
        self
    }

    fn publish(&self, events: &[Event]) {
        if let Some(sink) = &self.events {
            events.iter().for_each(|e| (sink.0)(e));
        }
    }

    fn owner_of(&self, path: &str) -> Author {
        self.owners
            .iter()
            .filter(|(prefix, _)| {
                prefix.is_empty()
                    || path
                        .strip_prefix(prefix.as_str())
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
            .max_by_key(|(prefix, _)| prefix.len())
            .map_or_else(Author::external, |(_, author)| author.clone())
    }

    pub fn top(&self) -> &Path {
        &self.top
    }

    fn lock(&self) -> Result<Locked<'_>> {
        let mutex = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.git_dir.join("zeroclaw-spaces.lock"))?;
        file.lock()?;
        Ok(Locked {
            _mutex: mutex,
            _file: file,
        })
    }

    fn head(&self) -> Result<String> {
        self.git
            .resolve("HEAD^{commit}")?
            .ok_or_else(|| Error::NotARepo(self.top.clone()))
    }

    /// Repository-relative files that differ from HEAD under `pathspec`,
    /// with the newest modification time among them.
    fn dirty(&self, pathspec: &[String]) -> Result<(Vec<String>, Option<SystemTime>)> {
        let mut args = vec![
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            "--ignore-submodules=all",
            "--",
        ];
        args.extend(pathspec.iter().map(String::as_str));
        let out = self
            .git
            .output(&args, None, &[("GIT_OPTIONAL_LOCKS", "0")], None)?;
        if out.code != 0 {
            return Err(Error::Git {
                args: "status".into(),
                code: out.code,
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            });
        }
        let mut paths = Vec::new();
        let mut newest: Option<SystemTime> = None;
        for rec in git::records(&out.stdout) {
            let Some(path) = rec.get(3..) else { continue };
            if is_engine_temp(path) {
                continue;
            }
            if let Ok(m) = std::fs::symlink_metadata(self.top.join(path)).and_then(|m| m.modified())
            {
                newest = Some(newest.map_or(m, |n| n.max(m)));
            }
            paths.push(path.to_string());
        }
        Ok((paths, newest))
    }

    /// Commit uncommitted working-tree changes under `pathspec`, one commit
    /// per author. Caller holds the lock.
    fn snapshot_locked(&self, pathspec: &[String], note: Option<&str>) -> Result<Vec<Event>> {
        let (paths, _) = self.dirty(pathspec)?;
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut by_author: BTreeMap<Author, Vec<String>> = BTreeMap::new();
        for p in paths {
            by_author.entry(self.owner_of(&p)).or_default().push(p);
        }
        let zero = self.git.zero_id()?;
        let mut events = Vec::new();
        for (author, paths) in by_author {
            let head = self.head()?;
            let mut updates = Vec::new();
            for p in &paths {
                match worktree::read(&self.top.join(p))? {
                    Some(disk) => {
                        let id = self.git.write_blob(&disk.bytes)?;
                        updates.push((
                            p.clone(),
                            Some(Entry {
                                mode: disk.mode.into(),
                                id,
                            }),
                        ));
                    }
                    None => updates.push((p.clone(), None)),
                }
            }
            let index = TempIndex::new(&self.git_dir);
            let ig = self.git.with_index(index.path());
            ig.run(&["read-tree", &head])?;
            git::index_info(&ig, &zero, &updates)?;
            let tree = ig.line(&["write-tree"])?;
            if tree == self.git.tree_of(&head)? {
                self.sync_index(&paths);
                continue;
            }
            let message = note
                .map(str::to_string)
                .unwrap_or_else(|| summary(&author.name, &paths));
            let commit = self.git.commit_tree(&tree, &[&head], &message, &author)?;
            self.git
                .update_ref("HEAD", &commit, &head, "spaces: snapshot")?;
            self.sync_index(&paths);
            events.push(Event {
                repo: self.top.clone(),
                head: commit,
                paths,
                author: author.name.clone(),
            });
        }
        Ok(events)
    }

    /// Make the shared index match HEAD for `paths`, so `git status` stays
    /// truthful for people and scripts. It runs after HEAD moved, so a
    /// failure is only reported: the commit stands, and the next snapshot
    /// syncs the paths again (they still look changed).
    fn sync_index(&self, paths: &[String]) {
        if paths.is_empty() {
            return;
        }
        let mut input = Vec::new();
        for p in paths {
            input.extend_from_slice(git::literal(p).as_bytes());
            input.push(0);
        }
        let lock = self.git_dir.join("index.lock");
        let mut waited = 0;
        loop {
            let result = self.git.run_with(
                &[
                    "reset",
                    "-q",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ],
                Some(&input),
                &[],
            );
            let Err(e) = result else {
                return;
            };
            // Another git command (an agent's `git status`, a shell prompt)
            // holds `index.lock` for a moment: wait for it, up to 2 s. A lock
            // older than a few seconds was left by a killed git: don't wait.
            let busy = matches!(&e, Error::Git { stderr, .. } if stderr.contains("index.lock"));
            let lock_is_fresh = match std::fs::metadata(&lock).and_then(|m| m.modified()) {
                Ok(at) => at.elapsed().is_ok_and(|age| age < Duration::from_secs(5)),
                Err(_) => true,
            };
            if !(busy && lock_is_fresh && waited < 40) {
                eprintln!(
                    "osom-spaces: {}: the git index stays behind HEAD for now: {e}",
                    self.top.display()
                );
                return;
            }
            waited += 1;
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Commit working-tree changes under `pathspec` once the newest of them
    /// is `quiet` old, or once they have been pending for `max_wait` (since
    /// `pending_since`, which the caller keeps between calls).
    pub fn commit_quiet(
        &self,
        pathspec: &[String],
        quiet: Duration,
        pending_since: &mut Option<SystemTime>,
        max_wait: Duration,
    ) -> Result<Vec<Event>> {
        let (paths, newest) = self.dirty(pathspec)?;
        if paths.is_empty() {
            *pending_since = None;
            return Ok(Vec::new());
        }
        let now = SystemTime::now();
        let since = *pending_since.get_or_insert(now);
        let calm = newest.is_none_or(|n| now.duration_since(n).unwrap_or_default() >= quiet);
        let overdue = now.duration_since(since).unwrap_or_default() >= max_wait;
        if !(calm || overdue) {
            return Ok(Vec::new());
        }
        let _g = self.lock()?;
        let events = self.snapshot_locked(pathspec, None)?;
        *pending_since = None;
        self.publish(&events);
        Ok(events)
    }

    /// Write the difference between `from` and `to` into the working tree.
    /// `Ok(false)`: someone edited a file meanwhile; nothing of theirs was
    /// lost, and the caller should snapshot and redo the merge.
    fn apply(
        &self,
        from: &str,
        to: &str,
        keep: &dyn Fn(&str) -> bool,
    ) -> Result<(bool, Vec<String>)> {
        let mut changed = Vec::new();
        for d in git::diff(&self.git, from, to, &[])? {
            if !keep(&d.path) {
                continue;
            }
            let placed = match (&d.old, &d.new) {
                (old, Some(new)) => {
                    let bytes = self.git.blob(&new.id)?;
                    worktree::write(
                        &self.git,
                        &self.top,
                        &d.path,
                        &bytes,
                        &new.mode,
                        old.as_ref().map(|e| e.id.as_str()),
                    )?
                }
                (Some(old), None) => worktree::remove(&self.git, &self.top, &d.path, &old.id)?,
                (None, None) => continue,
            };
            if let worktree::Placed::Displaced = placed {
                return Ok((false, changed));
            }
            changed.push(d.path);
        }
        Ok((true, changed))
    }

    /// Bring `incoming` into HEAD: fast-forward or merge, write the working
    /// tree, move HEAD. Retries when the working tree moves underneath.
    /// Caller holds the lock and has just snapshotted `pathspec`.
    fn integrate(
        &self,
        incoming: &str,
        author: &Author,
        message: &str,
        pathspec: &[String],
        scope: &merge::Scope<'_>,
    ) -> Result<(String, bool, Vec<Conflict>, Vec<Event>)> {
        let mut events = Vec::new();
        for _ in 0..5 {
            let head = self.head()?;
            if self.git.is_ancestor(incoming, &head)? {
                return Ok((head, false, Vec::new(), events));
            }
            let (target, merged, conflicts) = if self.git.is_ancestor(&head, incoming)? {
                (incoming.to_string(), false, Vec::new())
            } else {
                let m = merge::merge(
                    &self.git,
                    &self.git_dir,
                    &head,
                    incoming,
                    (author, message),
                    scope,
                )?;
                (m.commit, true, m.conflicts)
            };
            let (ok, changed) = self.apply(&head, &target, scope.keep)?;
            if !ok {
                // Commit what appeared, then merge again on top of it.
                events.extend(self.snapshot_locked(pathspec, None)?);
                continue;
            }
            self.git
                .update_ref("HEAD", &target, &head, "spaces: integrate")?;
            self.sync_index(&changed);
            events.push(Event {
                repo: self.top.clone(),
                head: target.clone(),
                paths: changed,
                author: author.name.clone(),
            });
            return Ok((target, merged, conflicts, events));
        }
        Err(Error::Busy(self.top.display().to_string()))
    }

    /// One round with the remote: commit everything (except `exclude`),
    /// fetch, merge what others pushed, push. Never force-pushes.
    pub fn sync_remote(
        &self,
        remote: &str,
        branch: &str,
        exclude: &[String],
        timeout: Duration,
    ) -> Result<RemoteSync> {
        let pathspec = repo_pathspec(exclude);
        let keep = |p: &str| {
            !exclude
                .iter()
                .any(|e| p == e || p.starts_with(&format!("{e}/")))
        };
        let scope = merge::Scope {
            keep: &keep,
            strip: "",
        };
        let tracking = format!("refs/spaces/remote/{branch}");
        let _g = self.lock()?;
        let mut events = self.snapshot_locked(&pathspec, None)?;
        let fetch = self.git.output(
            &[
                "fetch",
                "--no-tags",
                "--quiet",
                remote,
                &format!("+refs/heads/{branch}:{tracking}"),
            ],
            None,
            &[],
            Some(timeout),
        )?;
        if fetch.code != 0 {
            self.publish(&events);
            return Err(Error::Git {
                args: format!("fetch {remote} {branch}"),
                code: fetch.code,
                stderr: String::from_utf8_lossy(&fetch.stderr).trim().to_string(),
            });
        }
        let mut out = RemoteSync::default();
        if let Some(theirs) = self.git.resolve(&tracking)? {
            let author = Author::new(format!("{remote}/{branch}"), "remote@zeroclaw.invalid");
            let message = format!("Merge {remote}/{branch}");
            let (_, merged, conflicts, more) =
                self.integrate(&theirs, &author, &message, &pathspec, &scope)?;
            events.extend(more);
            out.merged = merged;
            out.conflicts = conflicts;
        }
        let head = self.head()?;
        let ahead = match self.git.resolve(&tracking)? {
            Some(theirs) => theirs != head,
            None => true,
        };
        if ahead {
            let push = self.git.output(
                &[
                    "push",
                    "--quiet",
                    remote,
                    &format!("HEAD:refs/heads/{branch}"),
                ],
                None,
                &[],
                Some(timeout),
            )?;
            out.pushed = push.code == 0;
            if push.code == 0 {
                self.git
                    .run(&["update-ref", &tracking, &head])
                    .map(|_| ())?;
            } else {
                self.publish(&events);
                return Err(Error::Git {
                    args: format!("push {remote} {branch}"),
                    code: push.code,
                    stderr: String::from_utf8_lossy(&push.stderr).trim().to_string(),
                });
            }
        }
        self.publish(&events);
        Ok(out)
    }

    /// Commit everything under `pathspec` now (e.g. before a shutdown), with
    /// an optional message such as an agent's commit note.
    pub fn snapshot(&self, pathspec: &[String], note: Option<&str>) -> Result<Vec<Event>> {
        let _g = self.lock()?;
        let events = self.snapshot_locked(pathspec, note)?;
        self.publish(&events);
        Ok(events)
    }
}

fn normalize_space_dir(dir: &Path) -> PathBuf {
    let clean_dir: PathBuf = dir
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect();
    if clean_dir.as_os_str().is_empty() {
        dir.to_path_buf()
    } else {
        clean_dir
    }
}

fn seed_initial_commit(dir: &Path, title: &str, author: &Author) -> Result<String> {
    let git = Git::new(dir);
    let display = if title.trim().is_empty() {
        dir.file_name().and_then(|n| n.to_str()).unwrap_or("Space")
    } else {
        title.trim()
    };
    let readme = dir.join("README.md");
    if !readme.exists() {
        std::fs::write(
            &readme,
            format!("# {display}\n\nTopics, procedures, and notes for {display}.\n"),
        )?;
    }
    let reminders = dir.join("reminders.md");
    if !reminders.exists() {
        std::fs::write(
            &reminders,
            "# Reminders\n\n| ID | What | Deadline | Status | Recurrence | Deliver to | Last ping | Next ping | Notes |\n|---|---|---|---|---|---|---|---|---|\n",
        )?;
    }
    git.run(&["add", "-A"])?;
    let env = [
        ("GIT_AUTHOR_NAME", author.name.as_str()),
        ("GIT_AUTHOR_EMAIL", author.email.as_str()),
    ];
    let msg = format!("Initialize space {display}");
    let out = git.output(&["commit", "-q", "-m", &msg], None, &env, None)?;
    if out.code != 0 {
        return Err(Error::Git {
            args: "commit".into(),
            code: out.code,
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    Space::open(dir)?.head()
}

/// Ensure `dir` exists as a git-backed space with at least one commit,
/// seeding starter `README.md` and `reminders.md` files if absent (never
/// overwriting existing files). Returns the space's `HEAD` commit SHA.
pub fn init_space(dir: &Path, title: &str, author: &Author) -> Result<String> {
    // Strip trailing `.` components so `create_dir_all` never fails with ENOENT
    // when a caller passes `<workspace>/.`.
    let dir = normalize_space_dir(dir);
    std::fs::create_dir_all(&dir)?;
    // Only reuse an existing repo rooted at `dir` itself; never silently attach
    // a newly created space to an unrelated enclosing git repository.
    if dir.join(".git").exists()
        && let Ok(existing) = Space::open(&dir)
    {
        return existing.head();
    }
    let git = Git::new(&dir);
    git.run(&["init", "-q", "-b", "main"])?;
    seed_initial_commit(&dir, title, author)
}

/// Validate a remote git URL accepted for importing a space.
///
/// Allows `https://`, `http://`, `ssh://`, and SCP-style `[user@]host:path`
/// URLs. Rejects `file://`, local filesystem paths, git's
/// `<transport>::<address>` remote-helper syntax, whitespace/control chars,
/// and a URL, user or host starting with `-` (option injection).
pub fn validate_remote_url(raw: &str) -> Result<&str> {
    let url = raw.trim();
    if url.is_empty() {
        return Err(Error::Invalid("git URL cannot be empty".into()));
    }
    if url.starts_with('-') || url.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err(Error::Invalid("invalid git URL".into()));
    }
    // `[user@]host`, with a host that can't pass for an option or a path.
    let valid_authority = |authority: &str| {
        let (user, host) = authority.rsplit_once('@').unwrap_or(("", authority));
        !host.is_empty() && !host.starts_with(['.', '-']) && !user.starts_with('-')
    };
    if let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("ssh://"))
    {
        if !valid_authority(rest.split('/').next().unwrap_or("")) {
            return Err(Error::Invalid("git URL must include a host".into()));
        }
        return Ok(url);
    }
    if url.contains("://") {
        return Err(Error::Invalid(
            "git URL must use https://, http://, ssh://, or user@host:path".into(),
        ));
    }
    // SCP-style; `host::address` would run a git remote helper instead.
    if let Some((authority, path)) = url.split_once(':')
        && !authority.contains('/')
        && valid_authority(authority)
        && !path.is_empty()
        && !path.starts_with(['/', ':'])
    {
        return Ok(url);
    }
    Err(Error::Invalid(
        "git URL must use https://, http://, ssh://, or user@host:path".into(),
    ))
}

/// `url` without the secrets it may carry: an `http(s)://` URL loses its
/// whole `user[:password]@` (tokens often stand in for the user), an
/// `ssh://` URL keeps its user but loses any password.
pub fn without_credentials(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let Some((userinfo, host)) = authority.rsplit_once('@') else {
        return url.to_string();
    };
    match userinfo.split_once(':') {
        _ if scheme != "ssh" => format!("{scheme}://{host}{path}"),
        Some((user, _)) => format!("{scheme}://{user}@{host}{path}"),
        None => url.to_string(),
    }
}

/// Validate an optional git branch name for cloning.
pub fn validate_git_branch(raw: &str) -> Result<&str> {
    let branch = raw.trim();
    if branch.is_empty()
        || branch.starts_with('-')
        || branch.starts_with('/')
        || branch.ends_with('/')
        || branch.ends_with('.')
        || branch.contains("..")
        || branch.contains("//")
        || branch.contains("@{")
        || branch.bytes().any(|b| {
            b <= 0x20 || b == 0x7f || matches!(b, b'~' | b'^' | b':' | b'?' | b'*' | b'[' | b'\\')
        })
    {
        return Err(Error::Invalid(format!("invalid git branch '{branch}'")));
    }
    Ok(branch)
}

/// The remote an imported space keeps for where it came from. Not `origin`,
/// so a server-wide `sync.remote = "origin"` never fetches from or pushes to
/// the imported repository.
pub const IMPORT_REMOTE: &str = "upstream";

/// The protocols a space may be imported over (`GIT_ALLOW_PROTOCOL`): this
/// also refuses every remote helper but these.
const IMPORT_PROTOCOLS: &str = "https:http:ssh";

/// Make git check out exactly the bytes it stores, the way the engine reads
/// and writes files (`--no-filters`): no eol conversion, no LFS or other
/// filters, whatever the imported `.gitattributes` say.
const RAW_ATTRIBUTES: &str = "* -text -eol -filter -ident -working-tree-encoding\n";

/// Clone a remote git repository into `dir` as a new space and return its
/// `HEAD` commit SHA.
///
/// Refuses a non-empty `dir` (or one another import is filling), and removes
/// what it cloned on any failure. Seeds starter files only when the remote
/// is completely empty (on `branch`, when given). The space keeps the remote
/// as [`IMPORT_REMOTE`], without the URL's credentials.
pub fn clone_space(
    dir: &Path,
    url: &str,
    branch: Option<&str>,
    title: &str,
    author: &Author,
    timeout: Duration,
) -> Result<String> {
    let url = validate_remote_url(url)?;
    let branch = match branch.map(str::trim).filter(|b| !b.is_empty()) {
        Some(b) => Some(validate_git_branch(b)?),
        None => None,
    };
    clone_space_inner(dir, url, branch, title, author, timeout, IMPORT_PROTOCOLS)
}

/// Folders an import is filling in this process.
static IMPORTING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// An import's hold on its folder: it owns `dir` until dropped, and removes
/// it then unless the import [`Self::succeeded`].
struct Claim {
    dir: PathBuf,
    keep: bool,
}

impl Claim {
    /// Hold `dir`, creating it, or taking over an empty one.
    fn new(dir: &Path) -> Result<Self> {
        let busy = || Error::Invalid(format!("target folder {} is not empty", dir.display()));
        if !IMPORTING
            .lock()
            .expect("imports lock")
            .insert(dir.to_path_buf())
        {
            return Err(busy());
        }
        // Until the folder is ours, dropping the claim only releases it.
        let mut claim = Self {
            dir: dir.to_path_buf(),
            keep: true,
        };
        if dir.exists() && std::fs::read_dir(dir)?.next().is_some() {
            return Err(busy());
        }
        std::fs::create_dir_all(dir)?;
        claim.keep = false;
        Ok(claim)
    }

    /// Start over in an empty folder.
    fn clear(&self) -> Result<()> {
        std::fs::remove_dir_all(&self.dir)?;
        Ok(std::fs::create_dir(&self.dir)?)
    }

    fn succeeded(mut self) {
        self.keep = true;
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if !self.keep {
            // A timed-out clone's helpers may still be exiting: retry a little.
            for _ in 0..10 {
                if std::fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        IMPORTING.lock().expect("imports lock").remove(&self.dir);
    }
}

fn clone_space_inner(
    dir: &Path,
    url: &str,
    branch: Option<&str>,
    title: &str,
    author: &Author,
    timeout: Duration,
    protocols: &str,
) -> Result<String> {
    let dir = normalize_space_dir(dir);
    let claim = Claim::new(&dir)?;
    let git = Git::new(&dir);
    let env = [("GIT_ALLOW_PROTOCOL", protocols)];
    let clone = |branch: Option<&str>| {
        let mut args = vec![
            "clone",
            "--no-checkout",
            "--no-hardlinks",
            "--origin",
            IMPORT_REMOTE,
        ];
        if let Some(b) = branch {
            args.extend(["--branch", b]);
        }
        args.extend(["--", url, "."]);
        git.output(&args, None, &env, Some(timeout))
    };

    let mut out = clone(branch)?;
    // `--branch` fails on a remote with no commits: clone it as it is and
    // seed the branch asked for.
    let mut seed_on = None;
    if out.code != 0
        && let Some(b) = branch
    {
        let heads = git.output(&["ls-remote", "--", url], None, &env, Some(timeout))?;
        if heads.code == 0 && heads.stdout.trim_ascii().is_empty() {
            claim.clear()?;
            out = clone(None)?;
            seed_on = Some(b);
        }
    }
    let clean_url = without_credentials(url);
    if out.code != 0 {
        return Err(Error::Git {
            args: "clone".into(),
            code: out.code,
            stderr: String::from_utf8_lossy(&out.stderr)
                .replace(url, &clean_url)
                .trim()
                .to_string(),
        });
    }
    std::fs::create_dir_all(dir.join(".git/info"))?;
    std::fs::write(dir.join(".git/info/attributes"), RAW_ATTRIBUTES)?;
    if clean_url != url {
        git.run(&["remote", "set-url", IMPORT_REMOTE, &clean_url])?;
    }

    let head = match git.resolve("HEAD")? {
        Some(sha) => {
            git.run(&["reset", "-q", "--hard"])?;
            sha
        }
        None => {
            if let Some(b) = seed_on {
                git.run(&["symbolic-ref", "HEAD", &format!("refs/heads/{b}")])?;
            }
            seed_initial_commit(&dir, title, author)?
        }
    };
    // Verify the cloned directory opens cleanly as a Space.
    Space::open(&dir)?;
    claim.succeeded();
    Ok(head)
}

/// A folder of a [`Repo`] that clients sync.
#[derive(Clone, Debug)]
pub struct Space {
    repo: Repo,
    /// Repository-relative folder, without a trailing slash; empty for the
    /// whole repository.
    prefix: String,
    /// Repository-relative paths left out of the space (see [`Self::excluding`]).
    exclude: Vec<String>,
}

impl Space {
    /// The space rooted at `dir`, which must exist inside a git repository.
    pub fn open(dir: &Path) -> Result<Self> {
        let repo = Repo::open(dir)?;
        let dir = dir.canonicalize()?;
        let rel = dir
            .strip_prefix(&repo.top)
            .map_err(|_| Error::InvalidPath(dir.display().to_string()))?;
        let prefix = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        Ok(Self {
            repo,
            prefix,
            exclude: Vec::new(),
        })
    }

    /// Never commit the repository-relative paths `exclude` from this
    /// space, like [`repo_pathspec`]'s `exclude` for the whole repository.
    #[must_use]
    pub fn excluding(mut self, exclude: &[String]) -> Self {
        self.exclude = exclude.to_vec();
        self
    }

    pub fn repo(&self) -> &Repo {
        &self.repo
    }

    /// Author the space's uncommitted edits as `author`: the agent whose
    /// workspace holds it.
    #[must_use]
    pub fn owned_by(mut self, author: Author) -> Self {
        let prefix = self.prefix.clone();
        self.repo.add_owner(&prefix, author);
        self
    }

    /// Report every commit that moves HEAD to `sink`.
    #[must_use]
    pub fn with_events(mut self, sink: EventSink) -> Self {
        self.repo = self.repo.with_events(sink);
        self
    }

    /// Repository-relative folder of the space.
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The space-relative path of a repository path, if it is inside.
    pub fn relative<'a>(&self, repo_path: &'a str) -> Option<&'a str> {
        if self.prefix.is_empty() {
            return Some(repo_path);
        }
        repo_path
            .strip_prefix(&self.prefix)
            .and_then(|r| r.strip_prefix('/'))
    }

    /// What keeps repo path `full` from being a file at `commit`: a folder or
    /// a submodule at it, a file above it, or an entry whose name differs
    /// from it only by case (they would be one file on macOS). `None` when
    /// it is a file there, or when it is free.
    fn obstacle(&self, commit: &str, full: &str) -> Result<Option<String>> {
        let git = &self.repo.git;
        let parts: Vec<&str> = full.split('/').collect();
        let parents: Vec<String> = (1..parts.len()).map(|i| parts[..i].join("/")).collect();
        let mut asked = parents.clone();
        asked.push(full.to_string());
        let found = git::ls_entries(git, commit, &asked)?;
        let shown = |p: &str| self.relative(p).unwrap_or(p).to_string();
        if let Some(parent) = parents
            .iter()
            .find(|p| found.get(*p).is_some_and(|e| e.mode != git::TREE_MODE))
        {
            return Ok(Some(format!("'{}' is a file", shown(parent))));
        }
        match found.get(full).map(|e| e.mode.as_str()) {
            Some(git::TREE_MODE) => return Ok(Some("it is a folder".into())),
            Some(git::GITLINK_MODE) => return Ok(Some("it is a submodule".into())),
            Some(_) => return Ok(None),
            None => {}
        }
        // Absent: look for a name that differs only by case, level by level
        // below the space's own folder.
        let first = if self.prefix.is_empty() {
            0
        } else {
            self.prefix.split('/').count()
        };
        for level in first..parts.len() {
            let dir = parts[..level].join("/");
            let listing = if dir.is_empty() {
                Vec::new()
            } else {
                vec![format!("{dir}/")]
            };
            let children = git::ls_entries(git, commit, &listing)?;
            let want = parts[..=level].join("/");
            if let Some(other) = children
                .keys()
                .find(|k| **k != want && k.to_lowercase() == want.to_lowercase())
            {
                return Ok(Some(format!(
                    "'{}' differs from it only by case",
                    shown(other)
                )));
            }
            if !children.contains_key(&want) {
                break;
            }
        }
        Ok(None)
    }

    fn full(&self, rel: &str) -> Result<String> {
        let clean = validate(rel)?;
        Ok(if self.prefix.is_empty() {
            clean
        } else {
            format!("{}/{clean}", self.prefix)
        })
    }

    fn pathspec(&self) -> Vec<String> {
        vec![if self.prefix.is_empty() {
            ":/".to_string()
        } else {
            git::literal(&self.prefix)
        }]
    }

    /// [`Self::pathspec`] without the excluded paths, for what gets
    /// committed. (`ls-tree` takes no exclude pathspec.)
    fn commit_pathspec(&self) -> Vec<String> {
        let mut spec = self.pathspec();
        spec.extend(
            self.exclude
                .iter()
                .map(|e| format!(":(top,exclude,literal){e}")),
        );
        spec
    }

    fn strip(&self) -> String {
        if self.prefix.is_empty() {
            String::new()
        } else {
            format!("{}/", self.prefix)
        }
    }

    /// Commit agent edits in the space so reads see them.
    fn fresh(&self) -> Result<String> {
        let (dirty, _) = self.repo.dirty(&self.commit_pathspec())?;
        if !dirty.is_empty() {
            let _g = self.repo.lock()?;
            let events = self.repo.snapshot_locked(&self.commit_pathspec(), None)?;
            self.repo.publish(&events);
        }
        self.repo.head()
    }

    /// The current commit, after committing pending agent edits in the space.
    pub fn head(&self) -> Result<String> {
        self.fresh()
    }

    /// HEAD as it is, without committing pending edits first (unlike
    /// [`Self::head`]).
    pub fn committed_head(&self) -> Result<String> {
        self.repo.head()
    }

    /// Every file of the space at HEAD.
    pub fn tree(&self) -> Result<Tree> {
        let head = self.fresh()?;
        let scope: Vec<String> = if self.prefix.is_empty() {
            Vec::new()
        } else {
            vec![self.prefix.clone()]
        };
        let entries = git::ls_tree(&self.repo.git, &head, &scope)?;
        let sizes = self.sizes(&head)?;
        let files = entries
            .into_iter()
            .filter(|(_, e)| e.mode != git::GITLINK_MODE)
            .filter_map(|(path, e)| {
                let rel = self.relative(&path)?.to_string();
                let size = sizes.get(&path).copied().unwrap_or(0);
                Some(FileEntry {
                    path: rel,
                    blob: e.id,
                    size,
                })
            })
            .collect();
        Ok(Tree { head, files })
    }

    fn sizes(&self, commit: &str) -> Result<BTreeMap<String, u64>> {
        let mut args = vec!["ls-tree", "-r", "-z", "--long", "--full-tree", commit, "--"];
        let spec = self.pathspec();
        args.extend(spec.iter().map(String::as_str));
        let mut out = BTreeMap::new();
        for rec in git::records(&self.repo.git.run(&args)?) {
            let Some((meta, path)) = rec.split_once('\t') else {
                continue;
            };
            if let Some(size) = meta.split_whitespace().nth(3).and_then(|s| s.parse().ok()) {
                out.insert(path.to_string(), size);
            }
        }
        Ok(out)
    }

    /// A file at `at` (default HEAD).
    pub fn read(&self, rel: &str, at: Option<&str>) -> Result<File> {
        self.read_with_limit(rel, at, None)
    }

    /// Read one file from the current commit without snapshotting other edits or
    /// allocating a blob larger than the caller can accept.
    pub fn read_committed(&self, rel: &str, max_bytes: u64) -> Result<File> {
        self.read_with_limit(rel, Some(&self.committed_head()?), Some(max_bytes))
    }

    fn read_with_limit(&self, rel: &str, at: Option<&str>, max_bytes: Option<u64>) -> Result<File> {
        let full = self.full(rel)?;
        let commit = match at {
            Some(c) => self
                .repo
                .git
                .resolve(&format!("{c}^{{commit}}"))?
                .ok_or_else(|| Error::UnknownCommit(c.to_string()))?,
            None => self.fresh()?,
        };
        let entries = git::ls_tree(&self.repo.git, &commit, std::slice::from_ref(&full))?;
        let rel = self.relative(&full).unwrap_or(&full).to_string();
        let entry = match entries.get(&full) {
            Some(e) if e.mode == git::GITLINK_MODE => {
                return Err(Error::NotAFile {
                    path: rel,
                    why: "it is a submodule".into(),
                });
            }
            Some(e) => e,
            None => {
                return Err(match self.obstacle(&commit, &full)? {
                    Some(why) => Error::NotAFile { path: rel, why },
                    None => Error::Absent { path: rel, commit },
                });
            }
        };
        if let Some(limit) = max_bytes {
            let size = self.repo.git.run(&["cat-file", "-s", &entry.id])?;
            let size = String::from_utf8_lossy(&size).trim().parse::<u64>()
                .map_err(|_| Error::Invalid("git returned an invalid blob size".into()))?;
            if size > limit {
                return Err(Error::Invalid(format!("'{rel}' exceeds the {limit} byte limit")));
            }
        }
        Ok(File {
            path: rel.to_string(),
            blob: entry.id.clone(),
            commit,
            bytes: self.repo.git.blob(&entry.id)?,
        })
    }

    /// What changed in the space between `since` and HEAD.
    pub fn changes(&self, since: Option<&str>) -> Result<Changes> {
        let head = self.fresh()?;
        let known = match since {
            Some(s) => self.repo.git.resolve(&format!("{s}^{{commit}}"))?,
            None => None,
        };
        let Some(since) = known else {
            let tree = self.tree()?;
            return Ok(Changes {
                head: tree.head,
                full: true,
                changes: tree
                    .files
                    .into_iter()
                    .map(|f| Change {
                        path: f.path,
                        blob: Some(f.blob),
                    })
                    .collect(),
            });
        };
        let changes = git::diff(&self.repo.git, &since, &head, &self.pathspec())?
            .into_iter()
            .filter_map(|d| {
                Some(Change {
                    path: self.relative(&d.path)?.to_string(),
                    blob: d.new.map(|e| e.id),
                })
            })
            .collect();
        Ok(Changes {
            head,
            full: false,
            changes,
        })
    }

    /// Commits that touched a file, newest first.
    pub fn history(&self, rel: &str, limit: usize) -> Result<Vec<LogEntry>> {
        let full = self.full(rel)?;
        let n = format!("-{}", limit.clamp(1, 500));
        let out = self.repo.git.run(&[
            "log",
            &n,
            "--format=%H%x1f%an%x1f%aI%x1f%s%x1e",
            "--",
            &git::literal(&full),
        ])?;
        Ok(String::from_utf8_lossy(&out)
            .split('\u{1e}')
            .filter_map(|rec| {
                let mut f = rec.trim().split('\u{1f}');
                Some(LogEntry {
                    commit: f.next()?.to_string(),
                    author: f.next()?.to_string(),
                    time: f.next()?.to_string(),
                    message: f.next()?.to_string(),
                })
            })
            .filter(|e| !e.commit.is_empty())
            .collect())
    }

    /// Store a client's edits, then merge them into HEAD (see crate docs).
    pub fn commit(&self, req: &CommitRequest) -> Result<CommitResult> {
        validate_change_id(&req.change_id)?;
        if req.edits.is_empty() {
            return Err(Error::Invalid("a commit needs at least one edit".into()));
        }
        let mut edits = Vec::with_capacity(req.edits.len());
        for e in &req.edits {
            edits.push((self.full(&e.path)?, e.content.as_deref()));
        }
        let git = &self.repo.git;
        let change_ref = format!("refs/spaces/changes/{}", req.change_id);
        let result_ref = format!("refs/spaces/results/{}", req.change_id);
        let _g = self.repo.lock()?;
        if let Some(stored) = git.resolve(&result_ref)? {
            let bytes = git.blob(&stored)?;
            return serde_json::from_slice(&bytes)
                .map_err(|e| Error::Invalid(format!("stored result: {e}")));
        }

        // 1. Durable intake: the client's files as a commit on its base.
        let client = match git.resolve(&change_ref)? {
            Some(c) => c,
            None => {
                let base = match &req.base {
                    Some(b) => git.resolve(&format!("{b}^{{commit}}"))?,
                    None => None,
                };
                // A file can't replace a folder or sit under a file: the
                // index would drop the other side without a word.
                for (full, content) in &edits {
                    if content.is_none() {
                        continue;
                    }
                    let rel = self.relative(full).unwrap_or(full).to_string();
                    let clash = edits.iter().find(|(other, c)| {
                        c.is_some()
                            && (other.starts_with(&format!("{full}/"))
                                || full.starts_with(&format!("{other}/")))
                    });
                    let why = match (clash, &base) {
                        (Some((other, _)), _) => Some(format!(
                            "this commit also writes '{}'",
                            self.relative(other).unwrap_or(other)
                        )),
                        (None, Some(b)) => self.obstacle(b, full)?,
                        (None, None) => None,
                    };
                    if let Some(why) = why {
                        return Err(Error::NotAFile { path: rel, why });
                    }
                }
                let index = TempIndex::new(&self.repo.git_dir);
                let ig = git.with_index(index.path());
                let modes = match &base {
                    Some(b) => {
                        ig.run(&["read-tree", b])?;
                        let paths: Vec<String> = edits.iter().map(|(f, _)| f.clone()).collect();
                        git::ls_tree(git, b, &paths)?
                    }
                    None => {
                        ig.run(&["read-tree", "--empty"])?;
                        BTreeMap::new()
                    }
                };
                let mut updates = Vec::new();
                for (full, content) in &edits {
                    match content {
                        Some(bytes) => {
                            let id = git.write_blob(bytes)?;
                            // Keep an existing file's mode (executable, …).
                            let mode = modes
                                .get(full)
                                .map_or_else(|| "100644".to_string(), |e| e.mode.clone());
                            updates.push((full.clone(), Some(Entry { mode, id })));
                        }
                        None => updates.push((full.clone(), None)),
                    }
                }
                git::index_info(&ig, &git.zero_id()?, &updates)?;
                let tree = ig.line(&["write-tree"])?;
                if let Some(b) = &base
                    && tree == git.tree_of(b)?
                {
                    // Nothing changed relative to the client's base.
                    let result = CommitResult {
                        commit: b.clone(),
                        head: self.repo.head()?,
                        merged: false,
                        conflicts: Vec::new(),
                    };
                    let json =
                        serde_json::to_vec(&result).map_err(|e| Error::Invalid(e.to_string()))?;
                    let blob = git.write_blob(&json)?;
                    git.update_ref(&result_ref, &blob, &git.zero_id()?, "spaces: result")?;
                    return Ok(result);
                }
                let message = format!("{}\n\nChange-Id: {}\n", req.message.trim(), req.change_id);
                let parents: Vec<&str> = base.iter().map(String::as_str).collect();
                let c = git.commit_tree(&tree, &parents, &message, &req.author)?;
                git.update_ref(&change_ref, &c, &git.zero_id()?, "spaces: intake")?;
                c
            }
        };

        // 2. Commit agent edits first, then bring the client's commit in.
        let pathspec = self.commit_pathspec();
        let mut events = self.repo.snapshot_locked(&pathspec, None)?;
        let strip = self.strip();
        let prefix = self.prefix.clone();
        let keep = move |p: &str| prefix.is_empty() || p.starts_with(&format!("{prefix}/"));
        let scope = merge::Scope {
            keep: &keep,
            strip: &strip,
        };
        let message = format!("Merge {}: {}", req.author.name, req.message.trim());
        let (head, merged, conflicts, more) =
            self.repo
                .integrate(&client, &req.author, &message, &pathspec, &scope)?;
        events.extend(more);
        let result = CommitResult {
            commit: client,
            head,
            merged,
            conflicts,
        };
        let json = serde_json::to_vec(&result).map_err(|e| Error::Invalid(e.to_string()))?;
        let blob = git.write_blob(&json)?;
        git.update_ref(&result_ref, &blob, &git.zero_id()?, "spaces: result")?;
        self.repo.publish(&events);
        Ok(result)
    }

    /// [`Repo::commit_quiet`] for this space's folder only.
    pub fn commit_quiet(
        &self,
        quiet: Duration,
        pending_since: &mut Option<SystemTime>,
        max_wait: Duration,
    ) -> Result<Vec<Event>> {
        self.repo
            .commit_quiet(&self.commit_pathspec(), quiet, pending_since, max_wait)
    }

    /// Commit the space's pending working-tree edits now, with `note` as the
    /// message (an agent's own description of its change).
    pub fn snapshot(&self, note: Option<&str>) -> Result<Vec<Event>> {
        self.repo.snapshot(&self.commit_pathspec(), note)
    }
}

fn summary(author: &str, paths: &[String]) -> String {
    let names: Vec<&str> = paths.iter().take(3).map(String::as_str).collect();
    let more = if paths.len() > 3 {
        format!(" and {} more", paths.len() - 3)
    } else {
        String::new()
    };
    format!("{author}: edit {}{more}", names.join(", "))
}

/// Temporary files of an atomic write in progress (this engine's, and the
/// file tools' `.zeroclaw-write-*.tmp`): never content to commit.
fn is_engine_temp(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ours = name.starts_with('.')
        && name.contains(".zc-")
        && (name.ends_with(".tmp") || name.ends_with(".aside"));
    let tools = name.starts_with(".zeroclaw-write-") && name.ends_with(".tmp");
    ours || tools
}

/// A clean, relative, `/`-separated path that cannot leave the space or
/// touch git's own files.
fn validate(rel: &str) -> Result<String> {
    let bad = || Error::InvalidPath(rel.to_string());
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(bad());
    }
    let mut parts = Vec::new();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(p) => {
                let p = p.to_str().ok_or_else(bad)?;
                if p == ".git" {
                    return Err(bad());
                }
                parts.push(p);
            }
            Component::CurDir => {}
            _ => return Err(bad()),
        }
    }
    if parts.is_empty() {
        return Err(bad());
    }
    Ok(parts.join("/"))
}

fn validate_change_id(id: &str) -> Result<()> {
    let ok = (8..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(Error::InvalidChangeId(id.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside_the_space() {
        assert_eq!(
            validate("car/README.md").ok().as_deref(),
            Some("car/README.md")
        );
        assert_eq!(validate("./car//a.md").ok().as_deref(), Some("car/a.md"));
        for bad in [
            "",
            "../x",
            "/etc/passwd",
            "a/../../b",
            ".git/config",
            "a/.git/x",
            "a\\b",
        ] {
            assert!(validate(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn change_ids_are_bounded() {
        assert!(validate_change_id("01JD-abc_9").is_ok());
        assert!(validate_change_id("short").is_err());
        assert!(validate_change_id("has space!").is_err());
    }

    #[test]
    fn device_emails_are_slugs() {
        assert_eq!(
            Author::device("Margin (MacBook)").email,
            "margin-macbook@devices.zeroclaw.invalid"
        );
    }

    #[test]
    fn engine_temp_files_are_not_content() {
        assert!(is_engine_temp("car/.README.md.zc-12-0.tmp"));
        assert!(!is_engine_temp("car/README.md"));
    }

    #[test]
    fn remote_url_validation_allows_http_ssh_and_scp_and_rejects_local_or_flags() {
        for ok in [
            "https://github.com/cgestes/notes.git",
            "http://127.0.0.1:8080/repo.git",
            "ssh://git@github.com/cgestes/notes.git",
            "git@github.com:cgestes/notes.git",
            "host:org/repo.git",
        ] {
            assert_eq!(validate_remote_url(ok).ok(), Some(ok), "{ok:?} should pass");
        }
        for bad in [
            "",
            "   ",
            "-u/bin/sh",
            "--upload-pack=evil",
            "file:///etc/passwd",
            "/tmp/local-repo",
            "./relative-repo",
            "../parent-repo",
            "git@github.com:/abs/path",
            "https://github.com/org/repo\n--evil",
            "https://",
            "ftp://example.com/repo.git",
            "fd::0",
            "ext::sh",
            "helper::https://example.com/repo.git",
            "git@-oProxyCommand=evil:repo.git",
            "-oProxyCommand=evil@host:repo.git",
            "ssh://-oProxyCommand=evil/repo.git",
            "ssh://-user@host/repo.git",
            "https://-host/repo.git",
            "https://user@/repo.git",
        ] {
            assert!(validate_remote_url(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn remote_urls_lose_their_credentials() {
        for (url, clean) in [
            (
                "https://user:ghp_secret@github.com/o/r.git",
                "https://github.com/o/r.git",
            ),
            (
                "https://ghp_secret@github.com/o/r.git",
                "https://github.com/o/r.git",
            ),
            ("ssh://git:pw@host/o/r.git", "ssh://git@host/o/r.git"),
            ("ssh://git@host/o/r.git", "ssh://git@host/o/r.git"),
            ("git@github.com:o/r.git", "git@github.com:o/r.git"),
            ("https://github.com/o/r.git", "https://github.com/o/r.git"),
        ] {
            assert_eq!(without_credentials(url), clean, "{url}");
        }
    }

    #[test]
    fn an_import_keeps_raw_bytes_never_leaves_a_folder_behind_and_holds_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("work");
        let g = Git::new(&work);
        std::fs::create_dir_all(&work).unwrap();
        g.run(&["init", "-q", "-b", "main"]).unwrap();
        std::fs::write(work.join(".gitattributes"), "* text eol=crlf\n").unwrap();
        std::fs::write(work.join("notes.md"), "a\nb\n").unwrap();
        g.run(&["add", "-A"]).unwrap();
        let env = [
            ("GIT_AUTHOR_NAME", "Tester"),
            ("GIT_AUTHOR_EMAIL", "t@example.invalid"),
        ];
        assert_eq!(
            g.output(&["commit", "-q", "-m", "init"], None, &env, None)
                .unwrap()
                .code,
            0
        );
        let clone = |dir: &Path, url: &str, branch: Option<&str>| {
            clone_space_inner(
                dir,
                url,
                branch,
                "",
                &Author::agent("t"),
                Duration::from_secs(30),
                "file",
            )
        };

        // Bytes on disk are the stored blob, whatever `.gitattributes` asks.
        let imported = tmp.path().join("imported");
        clone(&imported, work.to_str().unwrap(), None).unwrap();
        assert_eq!(std::fs::read(imported.join("notes.md")).unwrap(), b"a\nb\n");
        let remotes = Git::new(&imported).run(&["remote"]).unwrap();
        assert_eq!(String::from_utf8_lossy(&remotes).trim(), IMPORT_REMOTE);

        // A failed clone removes the folder it made.
        let missing = tmp.path().join("missing");
        assert!(clone(&missing, tmp.path().join("nope").to_str().unwrap(), None).is_err());
        assert!(!missing.exists());

        // An empty remote cloned on a branch is seeded on that branch, in
        // the space's own name.
        let empty = tmp.path().join("empty.git");
        std::fs::create_dir_all(&empty).unwrap();
        Git::new(&empty)
            .run(&["init", "-q", "--bare", "-b", "main"])
            .unwrap();
        let seeded = tmp.path().join("family-notes");
        clone(&seeded, empty.to_str().unwrap(), Some("notes")).unwrap();
        let branch = Git::new(&seeded)
            .run(&["symbolic-ref", "--short", "HEAD"])
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&branch).trim(), "notes");
        assert!(
            std::fs::read_to_string(seeded.join("README.md"))
                .unwrap()
                .starts_with("# family-notes\n")
        );

        // A folder another import holds is refused, and left alone.
        let held = tmp.path().join("held");
        let claim = Claim::new(&held).unwrap();
        assert!(clone(&held, work.to_str().unwrap(), None).is_err());
        assert!(held.exists());
        drop(claim);
        assert!(!held.exists(), "an abandoned claim removes its folder");
        clone(&held, work.to_str().unwrap(), None).unwrap();
    }

    #[test]
    fn branch_validation_rejects_flags_and_invalid_ref_syntax() {
        for ok in ["main", "develop", "release/v1.0", "feature_x-1"] {
            assert_eq!(validate_git_branch(ok).ok(), Some(ok));
        }
        for bad in [
            "", "-b", "--evil", "a..b", "a b", "foo~1", "foo:bar", "/leading",
        ] {
            assert!(validate_git_branch(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn clone_space_preserves_history_supports_branches_and_seeds_empty_remotes() {
        let tmp = tempfile::tempdir().unwrap();
        let origin = tmp.path().join("origin.git");
        let work = tmp.path().join("work");
        std::fs::create_dir_all(&origin).unwrap();
        Git::new(&origin)
            .run(&["init", "-q", "--bare", "-b", "main"])
            .unwrap();

        // Clone an empty remote -> seeds README.md + reminders.md with an initial commit.
        let seeded = tmp.path().join("seeded");
        let seeded_head = clone_space_inner(
            &seeded,
            origin.to_str().unwrap(),
            None,
            "Seeded",
            &Author::agent("seeded"),
            Duration::from_secs(30),
            "file",
        )
        .unwrap();
        assert!(!seeded_head.is_empty());
        assert!(seeded.join("README.md").exists());
        assert!(seeded.join("reminders.md").exists());

        // Populate origin on `main` and a second branch `notes`.
        std::fs::create_dir_all(&work).unwrap();
        let g = Git::new(&work);
        g.run(&["init", "-q", "-b", "main"]).unwrap();
        std::fs::write(work.join("README.md"), "# Imported\n").unwrap();
        g.run(&["add", "-A"]).unwrap();
        let env = [
            ("GIT_AUTHOR_NAME", "Tester"),
            ("GIT_AUTHOR_EMAIL", "t@example.invalid"),
        ];
        assert_eq!(
            g.output(&["commit", "-q", "-m", "init"], None, &env, None)
                .unwrap()
                .code,
            0
        );
        let main_head = g.resolve("HEAD").unwrap().unwrap();
        g.run(&["remote", "add", "origin", origin.to_str().unwrap()])
            .unwrap();
        g.run(&["push", "-q", "origin", "main"]).unwrap();

        g.run(&["checkout", "-q", "-b", "notes"]).unwrap();
        std::fs::write(work.join("topic.md"), "# Branch topic\n").unwrap();
        g.run(&["add", "-A"]).unwrap();
        assert_eq!(
            g.output(&["commit", "-q", "-m", "branch"], None, &env, None)
                .unwrap()
                .code,
            0
        );
        let notes_head = g.resolve("HEAD").unwrap().unwrap();
        g.run(&["push", "-q", "origin", "notes"]).unwrap();

        // Clone default branch -> preserves exact commit history without overwriting files.
        let imported = tmp.path().join("imported");
        let head = clone_space_inner(
            &imported,
            origin.to_str().unwrap(),
            None,
            "Imported",
            &Author::agent("imported"),
            Duration::from_secs(30),
            "file",
        )
        .unwrap();
        assert_eq!(head, main_head);
        assert_eq!(
            std::fs::read_to_string(imported.join("README.md")).unwrap(),
            "# Imported\n"
        );

        // Clone specific branch `notes`.
        let on_branch = tmp.path().join("on-branch");
        let bhead = clone_space_inner(
            &on_branch,
            origin.to_str().unwrap(),
            Some("notes"),
            "Notes",
            &Author::agent("notes"),
            Duration::from_secs(30),
            "file",
        )
        .unwrap();
        assert_eq!(bhead, notes_head);
        assert!(on_branch.join("topic.md").exists());

        // Non-empty target folder must be refused without clobbering existing files.
        let occupied = tmp.path().join("occupied");
        std::fs::create_dir_all(&occupied).unwrap();
        std::fs::write(occupied.join("keep.txt"), "precious").unwrap();
        assert!(
            clone_space_inner(
                &occupied,
                origin.to_str().unwrap(),
                None,
                "Occupied",
                &Author::agent("occupied"),
                Duration::from_secs(30),
                "file",
            )
            .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(occupied.join("keep.txt")).unwrap(),
            "precious"
        );
    }
}
