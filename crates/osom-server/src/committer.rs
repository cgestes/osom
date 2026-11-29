//! The committer (`[sync]`): the one thing that commits and pushes the git
//! repositories holding the spaces, and the bus that announces commits.
//!
//! Every tick it commits edits inside a space once they have been quiet for
//! `space_quiet_secs` (so clients see them within seconds), the rest of the
//! repository after `quiet_secs`, and with a `remote`, runs a fetch / merge /
//! push round every `remote_interval_secs`, backing off on failure. When
//! ZeroClaw reports that an agent's turn ended, that agent's spaces are
//! committed at once. Settings are read on every tick, so changes through
//! `/api/spaces` apply without a restart. All git work goes through
//! `osom-spaces`, under its lock.
//!
//! Uncommitted edits inside a space are authored by the agent that owns it;
//! edits elsewhere in the repository by `external`. Client edits arrive
//! through `/api/spaces` and carry the client's own author.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use osom_spaces::{Author, EventSink, Repo, Space};
use tokio::sync::{broadcast, mpsc, watch};

use crate::config::{ConfigStore, ResolvedSpace, SyncConfig, Workspaces};

const TICK: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(3600);

/// Every commit that moves a space repository's HEAD.
pub type Bus = broadcast::Sender<osom_spaces::Event>;

pub fn bus() -> Bus {
    broadcast::channel(64).0
}

/// Announce each commit on `bus`.
pub fn event_sink(bus: Bus) -> EventSink {
    // No subscribers is fine.
    EventSink::new(move |e| {
        let _ = bus.send(e.clone());
    })
}

/// Open `space`. Blocking: runs `git`. Its uncommitted edits are authored by
/// its agent, `[sync] exclude` is never committed, and its commits are
/// announced on `bus`.
pub fn open(space: &ResolvedSpace, bus: &Bus) -> osom_spaces::Result<Space> {
    Ok(Space::open(&space.dir)?
        .owned_by(Author::agent(&space.agent))
        .excluding(&space.exclude)
        .with_events(event_sink(bus.clone())))
}

/// What the committer keeps between ticks.
#[derive(Default)]
struct State {
    space_pending: BTreeMap<String, Option<SystemTime>>,
    repo_pending: BTreeMap<PathBuf, Option<SystemTime>>,
    next_remote: Option<Instant>,
    remote_backoff: Duration,
}

/// The spaces and settings one round works on.
struct Round {
    sync: SyncConfig,
    spaces: Vec<ResolvedSpace>,
}

impl Round {
    /// The spaces to work on (only those of agent `only`, when given);
    /// `None` when the committer is off or there are none.
    fn read(config: &ConfigStore, workspaces: &Workspaces, only: Option<&str>) -> Option<Self> {
        let config = config.get();
        if !config.sync.enabled {
            return None;
        }
        let spaces: Vec<ResolvedSpace> = config
            .spaces
            .iter()
            .filter(|(_, s)| only.is_none_or(|agent| s.agent == agent))
            .filter_map(|(id, _)| ResolvedSpace::resolve(&config, workspaces, id))
            .collect();
        (!spaces.is_empty()).then(|| Self {
            sync: config.sync.clone(),
            spaces,
        })
    }
}

/// Run the committer until `stop` turns true, then commit what is left.
/// `turns` carries the alias of each agent whose turn just ended.
pub async fn run(
    config: ConfigStore,
    workspaces: Arc<Workspaces>,
    bus: Bus,
    mut turns: mpsc::Receiver<String>,
    mut stop: watch::Receiver<bool>,
) {
    let mut state = State::default();
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        if *stop.borrow() {
            break;
        }
        tokio::select! {
            changed = stop.changed() => if changed.is_err() {
                break;
            },
            _ = tick.tick() => {
                let Some(work) = Round::read(&config, &workspaces, None) else {
                    state = State::default();
                    continue;
                };
                let bus = bus.clone();
                let Some(next) = run_blocking(state, move |s| round(s, &work, &bus)).await else {
                    return;
                };
                state = next;
            }
            Some(alias) = turns.recv() => {
                let Some(work) = Round::read(&config, &workspaces, Some(&alias)) else {
                    continue;
                };
                let bus = bus.clone();
                let Some(next) =
                    run_blocking(state, move |s| commit_spaces(s, &work.spaces, &bus)).await
                else {
                    return;
                };
                state = next;
            }
        }
    }
    // Leave nothing uncommitted on an orderly stop.
    if let Some(work) = Round::read(&config, &workspaces, None) {
        let _ = tokio::task::spawn_blocking(move || final_commit(&work, &bus)).await;
    }
}

async fn run_blocking(
    mut state: State,
    f: impl FnOnce(&mut State) + Send + 'static,
) -> Option<State> {
    match tokio::task::spawn_blocking(move || {
        f(&mut state);
        state
    })
    .await
    {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("osom-server: the committer stopped: {e}");
            None
        }
    }
}

/// Commit the pending edits of `spaces` now (an agent's turn just ended).
fn commit_spaces(state: &mut State, spaces: &[ResolvedSpace], bus: &Bus) {
    for space in spaces {
        match open(space, bus).and_then(|s| s.snapshot(None)) {
            Ok(_) => {
                state.space_pending.insert(space.id.clone(), None);
            }
            Err(e) => eprintln!(
                "osom-server: space {}: post-turn commit failed: {e}",
                space.id
            ),
        }
    }
}

/// Add `space`'s repository to `repos`, with `agent` as the owner of the
/// space's folder, so repository-wide commits author space edits correctly.
fn add_repo(repos: &mut BTreeMap<PathBuf, Repo>, space: &Space, agent: &str) {
    match repos.entry(space.repo().top().to_path_buf()) {
        // The space's own repository already knows its owner.
        std::collections::btree_map::Entry::Vacant(slot) => {
            slot.insert(space.repo().clone());
        }
        std::collections::btree_map::Entry::Occupied(mut slot) => {
            slot.get_mut()
                .add_owner(space.prefix(), Author::agent(agent));
        }
    }
}

/// The wait before the next remote round after one failed.
fn next_backoff(current: Duration, interval: Duration) -> Duration {
    (current * 2).max(interval).min(MAX_BACKOFF.max(interval))
}

fn round(state: &mut State, work: &Round, bus: &Bus) {
    let sync = &work.sync;
    let max_wait = Duration::from_secs(sync.max_wait_secs);
    let declared: BTreeSet<&str> = work.spaces.iter().map(|s| s.id.as_str()).collect();
    state
        .space_pending
        .retain(|id, _| declared.contains(id.as_str()));

    let mut repos: BTreeMap<PathBuf, Repo> = BTreeMap::new();
    for resolved in &work.spaces {
        let space = match open(resolved, bus) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("osom-server: space {}: cannot open: {e}", resolved.id);
                continue;
            }
        };
        let pending = state.space_pending.entry(resolved.id.clone()).or_default();
        if let Err(e) = space.commit_quiet(
            Duration::from_secs(sync.space_quiet_secs),
            pending,
            max_wait,
        ) {
            eprintln!("osom-server: space {}: commit failed: {e}", resolved.id);
        }
        add_repo(&mut repos, &space, &resolved.agent);
    }
    state.repo_pending.retain(|top, _| repos.contains_key(top));

    let pathspec = osom_spaces::repo_pathspec(&sync.exclude);
    for (top, repo) in &repos {
        let pending = state.repo_pending.entry(top.clone()).or_default();
        if let Err(e) = repo.commit_quiet(
            &pathspec,
            Duration::from_secs(sync.quiet_secs),
            pending,
            max_wait,
        ) {
            eprintln!("osom-server: {}: commit failed: {e}", top.display());
        }
    }

    if sync.remote.is_empty() || state.next_remote.is_some_and(|at| Instant::now() < at) {
        return;
    }
    let interval = Duration::from_secs(sync.remote_interval_secs.max(10));
    let mut failed = false;
    for (top, repo) in &repos {
        match repo.sync_remote(
            &sync.remote,
            &sync.branch,
            &sync.exclude,
            Duration::from_secs(sync.timeout_secs.max(5)),
        ) {
            Ok(out) if out.merged || out.pushed => eprintln!(
                "osom-server: {}: synced with {} (merged: {}, pushed: {}, conflicts: {})",
                top.display(),
                sync.remote,
                out.merged,
                out.pushed,
                out.conflicts.len()
            ),
            Ok(_) => {}
            Err(e) => {
                failed = true;
                eprintln!("osom-server: {}: remote round failed: {e}", top.display());
            }
        }
    }
    state.remote_backoff = if failed {
        next_backoff(state.remote_backoff, interval)
    } else {
        Duration::ZERO
    };
    state.next_remote = Some(Instant::now() + interval.max(state.remote_backoff));
}

fn final_commit(work: &Round, bus: &Bus) {
    let mut repos: BTreeMap<PathBuf, Repo> = BTreeMap::new();
    for resolved in &work.spaces {
        if let Ok(space) = open(resolved, bus) {
            add_repo(&mut repos, &space, &resolved.agent);
        }
    }
    let pathspec = osom_spaces::repo_pathspec(&work.sync.exclude);
    for (top, repo) in repos {
        if let Err(e) = repo.snapshot(&pathspec, None) {
            eprintln!("osom-server: {}: final commit failed: {e}", top.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ServerConfig, SpaceConfig};

    fn git(dir: &std::path::Path, args: &[&str]) -> String {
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

    fn repo_with_readme(dir: &std::path::Path) {
        std::fs::create_dir_all(dir).expect("mkdir");
        std::fs::write(dir.join("README.md"), "# Init\n").expect("write");
        git(dir, &["init", "-q"]);
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-qm", "init"]);
    }

    /// ZeroClaw's config, placing each `(alias, workspace)`.
    fn zeroclaw_dir(agents: &[(&str, &std::path::Path)]) -> (tempfile::TempDir, Arc<Workspaces>) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut text = String::new();
        for (alias, ws) in agents {
            text.push_str(&format!(
                "[agents.{alias}.workspace]\npath = {:?}\n",
                ws.display().to_string()
            ));
        }
        std::fs::write(tmp.path().join("config.toml"), text).expect("write");
        let ws = Arc::new(Workspaces::new(tmp.path().to_path_buf()));
        (tmp, ws)
    }

    fn space(agent: &str, path: &str) -> SpaceConfig {
        SpaceConfig {
            agent: agent.into(),
            path: path.into(),
            ..SpaceConfig::default()
        }
    }

    #[test]
    fn a_round_commits_quiet_space_edits_as_the_owner_and_leaves_fresh_ones() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let ws = tmp.path().join("ws");
        std::fs::create_dir_all(ws.join("topics")).expect("mkdir");
        std::fs::write(ws.join("topics/a.md"), "a\n").expect("write");
        git(&ws, &["init", "-q"]);
        git(&ws, &["add", "-A"]);
        git(&ws, &["commit", "-qm", "init"]);
        let (_zc, workspaces) = zeroclaw_dir(&[("luc", &ws)]);
        let mut config = ServerConfig::default();
        config.spaces.insert("home".into(), space("luc", "topics"));
        let work = Round {
            sync: SyncConfig {
                space_quiet_secs: 0,
                quiet_secs: 3600,
                ..SyncConfig::default()
            },
            spaces: ResolvedSpace::all(&config, &workspaces),
        };
        let bus = bus();
        let mut state = State::default();
        std::fs::write(ws.join("topics/a.md"), "a\nb\n").expect("write");
        std::fs::write(ws.join("notes.md"), "outside\n").expect("write");
        round(&mut state, &work, &bus);
        assert_eq!(
            git(&ws, &["status", "--porcelain"]),
            "?? notes.md",
            "the space edit is committed, the fresh outside edit waits"
        );
        assert_eq!(git(&ws, &["log", "-1", "--format=%an"]), "luc");
        final_commit(&work, &bus);
        assert_eq!(
            git(&ws, &["status", "--porcelain"]),
            "",
            "an orderly stop commits the rest"
        );
        assert_eq!(
            git(&ws, &["log", "-1", "--format=%an"]),
            "external",
            "the edit outside every space is external"
        );
    }

    #[test]
    fn commits_are_announced_on_the_bus() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let ws = tmp.path().join("ws");
        repo_with_readme(&ws);
        let (_zc, workspaces) = zeroclaw_dir(&[("luc", &ws)]);
        let mut config = ServerConfig::default();
        config.spaces.insert("home".into(), space("luc", "."));
        let bus = bus();
        let mut rx = bus.subscribe();
        std::fs::write(ws.join("README.md"), "# Changed\n").expect("write");
        let resolved = ResolvedSpace::resolve(&config, &workspaces, "home").expect("declared");
        open(&resolved, &bus)
            .expect("opens")
            .snapshot(None)
            .expect("snapshot");
        let event = rx.try_recv().expect("an event");
        assert_eq!(event.head, git(&ws, &["rev-parse", "HEAD"]));
        assert_eq!(event.paths, vec!["README.md".to_string()]);
        assert_eq!(event.author, "luc");
    }

    #[tokio::test]
    async fn a_finished_turn_commits_only_that_agents_spaces() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let personal = tmp.path().join("personal");
        let family = tmp.path().join("family");
        repo_with_readme(&personal);
        repo_with_readme(&family);
        std::fs::write(personal.join("README.md"), "# Personal updated\n").expect("write");
        std::fs::write(family.join("README.md"), "# Family dirty\n").expect("write");
        let (_zc, workspaces) = zeroclaw_dir(&[("luc", &personal), ("family", &family)]);

        // Start with no spaces; declare them afterwards, as `/api/spaces` would.
        let store = ConfigStore::in_memory(ServerConfig::default());
        let bus = bus();
        let mut frames = bus.subscribe();
        let (turn_tx, turn_rx) = mpsc::channel(8);
        let (stop_tx, stop_rx) = watch::channel(false);
        let handle = tokio::spawn(run(
            store.clone(),
            workspaces,
            bus.clone(),
            turn_rx,
            stop_rx,
        ));
        store
            .update(|c| {
                c.sync.space_quiet_secs = 3600;
                c.sync.quiet_secs = 3600;
                c.spaces.insert("personal".into(), space("luc", "."));
                c.spaces.insert("family".into(), space("family", "."));
                Ok(())
            })
            .await
            .expect("declared");
        turn_tx.send("luc".into()).await.expect("send");

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !git(&personal, &["status", "--porcelain"]).is_empty() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(
            git(&personal, &["status", "--porcelain"]),
            "",
            "luc's space committed"
        );
        assert_eq!(git(&personal, &["log", "-1", "--format=%an"]), "luc");
        assert!(
            !git(&family, &["status", "--porcelain"]).is_empty(),
            "family's space is left alone"
        );
        let announced = std::iter::from_fn(|| frames.try_recv().ok())
            .any(|e| e.paths == vec!["README.md".to_string()] && e.author == "luc");
        assert!(announced, "the commit is announced on the bus");

        stop_tx.send(true).expect("stop");
        handle.await.expect("committer stops");
        assert_eq!(
            git(&family, &["status", "--porcelain"]),
            "",
            "stopping commits what is left"
        );
    }

    #[test]
    fn remote_backoff_doubles_up_to_the_cap() {
        let minute = Duration::from_secs(60);
        assert_eq!(next_backoff(Duration::ZERO, minute), minute);
        assert_eq!(next_backoff(minute, minute), 2 * minute);
        assert_eq!(next_backoff(MAX_BACKOFF, minute), MAX_BACKOFF);
        let long = Duration::from_secs(7200);
        assert_eq!(
            next_backoff(MAX_BACKOFF, long),
            long,
            "an interval above the cap wins"
        );
    }
}
