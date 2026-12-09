//! The server's own settings, `~/.zeroclaw/osom/server.toml` (beside the
//! ZeroClaw it runs with): where ZeroClaw is, the spaces served, and the
//! committer. Space changes made through
//! `/api/spaces` rewrite this file (comments in it are not kept).
//!
//! A space is a folder in the workspace of the ZeroClaw agent that owns it.
//! Workspaces come from ZeroClaw's own `config.toml`, read-only
//! ([`Workspaces`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    /// Optional human-readable display name advertised by `/_osom/discover`
    /// (defaults to the machine's short hostname).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Address to listen on. Default `127.0.0.1:8445`; `tailscale serve`
    /// puts HTTPS in front of it.
    pub listen: String,
    /// The osom-web bundle served at `/`. Unset: the bundle built into the
    /// binary (feature `embed-web`), else none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_dir: Option<PathBuf>,
    /// Downloaded Google Web OAuth client JSON for space connections.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub google_client_file: Option<PathBuf>,
    /// Microsoft Entra app registration for space connections: a JSON file
    /// with its `client_id`, `client_secret`, `tenant` and `redirect_uris`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub microsoft_client_file: Option<PathBuf>,
    pub zeroclaw: ZeroClawConfig,
    /// The committer (`[sync]`).
    pub sync: SyncConfig,
    /// Where the server puts itself on the tailnet (`[tailscale]`).
    pub tailscale: TailscaleConfig,
    /// The reminder jobs it keeps in ZeroClaw (`[reminders]`).
    pub reminders: RemindersConfig,
    /// The spaces (`[spaces.<id>]`).
    pub spaces: BTreeMap<String, SpaceConfig>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            name: None,
            listen: "127.0.0.1:8445".into(),
            web_dir: None,
            google_client_file: None,
            microsoft_client_file: None,
            zeroclaw: ZeroClawConfig::default(),
            sync: SyncConfig::default(),
            tailscale: TailscaleConfig::default(),
            reminders: RemindersConfig::default(),
            spaces: BTreeMap::new(),
        }
    }
}

/// The reminder jobs the server keeps in ZeroClaw (`[reminders]`): one a
/// day for each chat a space's open reminders go to.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct RemindersConfig {
    /// Keep the jobs. Off by default: turning it on pauses the agents'
    /// `reminder-sweeper…` jobs; turning it off removes Osom's jobs and
    /// resumes them.
    pub enabled: bool,
    /// The IANA timezone of `hour`.
    pub timezone: String,
    /// The hour (0–23) the pings go out, each chat at a minute of its own
    /// spread over it.
    pub hour: u8,
    /// The `reminder-sweeper…` jobs Osom paused, by agent: it resumes them
    /// when it stops keeping that agent's jobs.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub paused: BTreeMap<String, BTreeSet<String>>,
}

impl Default for RemindersConfig {
    fn default() -> Self {
        Self { enabled: false, timezone: "Europe/Paris".into(), hour: 10, paused: BTreeMap::new() }
    }
}

/// How the server puts itself on the tailnet (`[tailscale]`): when it
/// starts, `tailscale serve` sends this HTTPS port to it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct TailscaleConfig {
    /// The HTTPS port on the tailnet. Default 8444; the apps' Find on
    /// Tailscale checks it and 443. `0` leaves Tailscale alone.
    pub https_port: u16,
}

impl Default for TailscaleConfig {
    fn default() -> Self {
        Self { https_port: 8444 }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DaemonMode {
    /// Use a running ZeroClaw; start one when none answers.
    #[default]
    Auto,
    /// Use a running ZeroClaw; never start one.
    Attach,
    /// Leave ZeroClaw alone entirely (no daemon checks).
    Off,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ZeroClawConfig {
    /// The gateway. Default `http://127.0.0.1:42617`. Plain HTTP only: it is
    /// on this machine.
    pub url: String,
    /// ZeroClaw's folder (`--config-dir`): its `config.toml` and, by
    /// default, `agents/<alias>/workspace`. Default `~/.zeroclaw`.
    pub dir: PathBuf,
    /// Whether this server starts ZeroClaw.
    pub daemon: DaemonMode,
    /// The `zeroclaw` executable. Unset: `$ZEROCLAW_BIN`, then next to this
    /// binary, then `PATH`, then `~/.cargo/bin`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<PathBuf>,
    /// This server's own device token, used to follow agent turns. Unset:
    /// `<dir>/osom/zeroclaw-token` (written by `osom-server pair`, which
    /// keeps it out of git).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_file: Option<PathBuf>,
}

impl Default for ZeroClawConfig {
    fn default() -> Self {
        Self {
            url: "http://127.0.0.1:42617".into(),
            dir: PathBuf::from("~/.zeroclaw"),
            daemon: DaemonMode::Auto,
            binary: None,
            token_file: None,
        }
    }
}

impl ZeroClawConfig {
    pub fn dir(&self) -> PathBuf {
        expand_home(&self.dir)
    }

    pub fn token_file(&self) -> PathBuf {
        self.token_file
            .as_deref()
            .map(expand_home)
            .unwrap_or_else(|| self.dir().join("osom").join("zeroclaw-token"))
    }
}

/// The committer: the only thing that commits (and pushes) the repositories
/// holding the spaces. Agents' edits inside a space are committed after
/// `space_quiet_secs`, the rest of each repository after `quiet_secs`; with a
/// `remote`, each round fetches, merges what others pushed and pushes (never
/// force). Turn off other auto-commit jobs on the same repositories.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SyncConfig {
    /// Run the committer. Default `true`.
    pub enabled: bool,
    /// Quiet period before agent edits inside a space are committed.
    pub space_quiet_secs: u64,
    /// Quiet period before other edits in the repository are committed.
    pub quiet_secs: u64,
    /// Commit pending edits after this long even if they keep changing.
    pub max_wait_secs: u64,
    /// Git remote to fetch from and push to. Empty: none.
    pub remote: String,
    /// Branch on the remote.
    pub branch: String,
    /// Seconds between remote rounds.
    pub remote_interval_secs: u64,
    /// Network timeout for one fetch or push.
    pub timeout_secs: u64,
    /// Repository-relative paths never committed or merged.
    pub exclude: Vec<String>,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            space_quiet_secs: 5,
            quiet_secs: 120,
            max_wait_secs: 1800,
            remote: String::new(),
            branch: "main".into(),
            remote_interval_secs: 300,
            timeout_secs: 60,
            exclude: vec!["config.toml".into()],
        }
    }
}

/// A space (`[spaces.<id>]`): a folder of an agent's workspace that clients
/// sync offline-first through `/api/spaces/<id>`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SpaceConfig {
    #[serde(skip_serializing_if = "osom_integrations::ConnectionChoices::empty")]
    pub connections: osom_integrations::ConnectionChoices,
    /// Display names from Telegram getMe, keyed by the actual ZeroClaw channel.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub telegram_usernames: BTreeMap<String, String>,
    /// Who connected each bot in Osom (a numeric ID or a username), keyed by
    /// its channel: whose DM the space's reminders go to by default.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub telegram_owners: BTreeMap<String, String>,
    /// Serve this space. `false` archives it; its repository stays.
    pub enabled: bool,
    /// Alias of the agent whose workspace holds the folder.
    pub agent: String,
    /// Agent that clients ask to answer comments. Passed to clients only.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub review_agent: String,
    /// Folder relative to that workspace, e.g. `topics` or `.`.
    pub path: String,
    /// Name shown by clients. Default: the id.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
}

impl Default for SpaceConfig {
    fn default() -> Self {
        Self {
            connections: Default::default(),
            telegram_usernames: Default::default(),
            telegram_owners: Default::default(),
            enabled: true,
            agent: String::new(),
            review_agent: String::new(),
            path: ".".into(),
            title: String::new(),
        }
    }
}

/// `~/...` expanded against `$HOME`.
pub fn expand_home(path: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => home().join(rest),
        Err(_) => path.to_path_buf(),
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `$OSOM_SERVER_CONFIG`, else `~/.zeroclaw/osom/server.toml`: the server's
/// files live in ZeroClaw's folder, in `osom/`.
pub fn default_config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("OSOM_SERVER_CONFIG") {
        return PathBuf::from(p);
    }
    home().join(".zeroclaw").join("osom").join("server.toml")
}

/// A relative path with at least one component and no `..`, root or prefix.
pub fn is_safe_relative(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return false;
    }
    Path::new(trimmed)
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// The settings, shared and live: readers take a snapshot, changes are
/// written to disk first and then published. The file wins: a change made
/// beside the server (an edit, `osom-server import-zeroclaw`) is picked up,
/// and an update starts from the file as it is.
#[derive(Clone)]
pub struct ConfigStore {
    current: Arc<RwLock<Loaded>>,
    path: Option<PathBuf>,
    write: Arc<tokio::sync::Mutex<()>>,
}

/// The settings in use and the file version they came from.
struct Loaded {
    config: Arc<ServerConfig>,
    modified: Option<SystemTime>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The settings in `path`; a missing file is the defaults.
fn read_settings(path: &Path) -> Result<ServerConfig, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ServerConfig::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

impl ConfigStore {
    /// Load `path`; a missing file is the defaults (written on the first
    /// change).
    pub fn load(path: &Path) -> Result<Self, String> {
        let stamp = modified(path);
        let config = read_settings(path)?;
        Ok(Self {
            current: Arc::new(RwLock::new(Loaded {
                config: Arc::new(config),
                modified: stamp,
            })),
            path: Some(path.to_path_buf()),
            write: Arc::default(),
        })
    }

    /// Settings that are never saved (tests).
    pub fn in_memory(config: ServerConfig) -> Self {
        Self {
            current: Arc::new(RwLock::new(Loaded {
                config: Arc::new(config),
                modified: None,
            })),
            path: None,
            write: Arc::default(),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Where the settings are saved, for messages.
    pub fn describe(&self) -> String {
        self.path
            .as_deref()
            .map_or_else(|| "(not saved)".into(), |p| p.display().to_string())
    }

    /// The settings now, reread when the file changed. A file that no longer
    /// parses is reported once and the settings in use are kept.
    pub fn get(&self) -> Arc<ServerConfig> {
        if let Some(path) = &self.path {
            let stamp = modified(path);
            if self.current.read().expect("config lock").modified != stamp {
                let mut current = self.current.write().expect("config lock");
                match read_settings(path) {
                    Ok(config) => current.config = Arc::new(config),
                    Err(e) => eprintln!("osom-server: keeping the settings in use: {e}"),
                }
                current.modified = stamp;
            }
        }
        Arc::clone(&self.current.read().expect("config lock").config)
    }

    /// Change the settings: `f` edits a copy of the file as it is now, which
    /// is saved and then published. Changes are serialized; an error, or a
    /// file that doesn't parse, leaves everything as it was.
    pub async fn update<T>(
        &self,
        f: impl FnOnce(&mut ServerConfig) -> Result<T, String>,
    ) -> Result<T, String> {
        let _guard = self.write.lock().await;
        let mut next = match &self.path {
            Some(path) => read_settings(path)?,
            None => ServerConfig::clone(&self.get()),
        };
        let out = f(&mut next)?;
        if let Some(path) = &self.path {
            save(path, &next)?;
        }
        *self.current.write().expect("config lock") = Loaded {
            config: Arc::new(next),
            modified: self.path.as_deref().and_then(modified),
        };
        Ok(out)
    }
}

/// Write `config` to `path` through a synced temporary file and a rename.
pub fn save(path: &Path, config: &ServerConfig) -> Result<(), String> {
    use std::io::Write;
    let text = toml::to_string_pretty(config).map_err(|e| e.to_string())?;
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("server.toml"),
        std::process::id()
    ));
    let mut file = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Agents' workspaces, from ZeroClaw's `config.toml` (read-only, reread when
/// it changes): `agents.<alias>.workspace.path`, else
/// `<zeroclaw dir>/agents/<alias>/workspace`.
pub struct Workspaces {
    dir: PathBuf,
    cache: Mutex<Option<(SystemTime, Arc<toml::Table>)>>,
}

impl Workspaces {
    pub fn new(zeroclaw_dir: PathBuf) -> Self {
        Self {
            dir: zeroclaw_dir,
            cache: Mutex::new(None),
        }
    }

    /// ZeroClaw's config, or an empty table when it is missing or unreadable.
    fn table(&self) -> Arc<toml::Table> {
        let path = self.dir.join("config.toml");
        let Ok(modified) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
            return Arc::default();
        };
        let mut cache = self.cache.lock().expect("workspaces lock");
        if let Some((at, table)) = cache.as_ref()
            && *at == modified
        {
            return Arc::clone(table);
        }
        let table: Arc<toml::Table> = Arc::new(
            std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| text.parse().ok())
                .unwrap_or_default(),
        );
        *cache = Some((modified, Arc::clone(&table)));
        table
    }

    /// `[agents.<alias>]` of ZeroClaw's config.
    pub fn agent(&self, alias: &str) -> Option<toml::Table> {
        self.table()
            .get("agents")?
            .as_table()?
            .get(alias)?
            .as_table()
            .cloned()
    }

    /// Check the grant ZeroClaw persisted, including changes made while a tool
    /// process was running or after an interrupted disconnect.
    pub(crate) fn has_mcp_bundle(&self, agent: &str, name: &str) -> bool {
        let cfg = self.table();
        // Use the same grant check as the settings API on ZeroClaw's stored TOML.
        let relevant = serde_json::json!({
            "agents": cfg.get("agents"),
            "mcp": cfg.get("mcp"),
            "mcp_bundles": cfg.get("mcp_bundles"),
        });
        crate::integrations::has_mcp_bundle(&relevant, agent, name)
    }

    /// The first enabled agent (an agent is enabled unless it says otherwise).
    pub fn first_enabled_agent(&self) -> Option<toml::Table> {
        let table = self.table();
        let agents = table.get("agents")?.as_table()?;
        agents
            .values()
            .filter_map(toml::Value::as_table)
            .find(|a| a.get("enabled").and_then(toml::Value::as_bool) != Some(false))
            .cloned()
    }

    /// The folder ZeroClaw gives agent `alias`, resolved as ZeroClaw's
    /// `agent_workspace_dir` does: `workspace.path` exactly as written (no
    /// `~`; a relative path is relative to the daemon's working folder, so
    /// use absolute ones), else `<dir>/agents/<alias>/workspace`.
    pub fn agent_workspace(&self, alias: &str) -> PathBuf {
        let custom = self.agent(alias).and_then(|a| {
            a.get("workspace")?
                .as_table()?
                .get("path")?
                .as_str()
                .map(PathBuf::from)
        });
        custom.unwrap_or_else(|| self.dir.join("agents").join(alias).join("workspace"))
    }
}

/// A served space, resolved to its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedSpace {
    pub id: String,
    pub dir: PathBuf,
    /// Alias of the agent whose workspace holds the space.
    pub agent: String,
    /// Repository-relative paths never committed (`[sync] exclude`).
    pub exclude: Vec<String>,
}

impl ResolvedSpace {
    /// Space `id`, if it is declared, enabled, and stays inside its agent's
    /// workspace.
    pub fn resolve(config: &ServerConfig, workspaces: &Workspaces, id: &str) -> Option<Self> {
        let space = config.spaces.get(id).filter(|s| s.enabled)?;
        if space.agent.is_empty() || !is_safe_relative(&space.path) {
            return None;
        }
        Some(Self {
            id: id.to_string(),
            dir: workspaces
                .agent_workspace(&space.agent)
                .join(space.path.trim()),
            agent: space.agent.clone(),
            exclude: config.sync.exclude.clone(),
        })
    }

    /// Every declared, enabled and valid space.
    #[cfg(test)]
    pub fn all(config: &ServerConfig, workspaces: &Workspaces) -> Vec<Self> {
        config
            .spaces
            .keys()
            .filter_map(|id| Self::resolve(config, workspaces, id))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspaces_come_from_zeroclaw_config_or_its_default_layout() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            tmp.path().join("config.toml"),
            "[agents.luc]\nmodel_provider = \"anthropic.main\"\n\
             [agents.scribe.workspace]\npath = \"/srv/luc\"\n\
             [agents.rel.workspace]\npath = \"elsewhere\"\n",
        )
        .expect("write");
        let ws = Workspaces::new(tmp.path().to_path_buf());
        assert_eq!(
            ws.agent_workspace("luc"),
            tmp.path().join("agents/luc/workspace")
        );
        assert_eq!(ws.agent_workspace("scribe"), PathBuf::from("/srv/luc"));
        assert_eq!(
            ws.agent_workspace("rel"),
            PathBuf::from("elsewhere"),
            "as ZeroClaw uses it: relative to the daemon's folder"
        );
        assert_eq!(
            ws.agent_workspace("unknown"),
            tmp.path().join("agents/unknown/workspace")
        );
        assert!(ws.agent("luc").is_some());
        assert!(ws.agent("unknown").is_none());
    }

    #[test]
    fn the_server_goes_on_the_tailnet_unless_told_not_to() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("server.toml");
        std::fs::write(&path, "listen = \"127.0.0.1:8445\"\n").expect("write");
        assert_eq!(read_settings(&path).expect("settings").tailscale.https_port, 8444);
        std::fs::write(&path, "[tailscale]\nhttps_port = 0\n").expect("write");
        assert_eq!(read_settings(&path).expect("settings").tailscale.https_port, 0);
    }

    #[test]
    fn a_space_cannot_leave_its_agents_workspace() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let ws = Workspaces::new(tmp.path().to_path_buf());
        let mut config = ServerConfig::default();
        for (id, path) in [
            ("ok", "topics"),
            ("dot", "."),
            ("up", "../family"),
            ("abs", "/etc"),
            ("empty", ""),
        ] {
            config.spaces.insert(
                id.into(),
                SpaceConfig {
                    agent: "luc".into(),
                    path: path.into(),
                    ..SpaceConfig::default()
                },
            );
        }
        let resolved: Vec<String> = ResolvedSpace::all(&config, &ws)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(resolved, vec!["dot", "ok"]);
    }

    #[tokio::test]
    async fn changes_are_saved_and_read_back() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("osom/server.toml");
        let store = ConfigStore::load(&path).expect("defaults");
        assert_eq!(*store.get(), ServerConfig::default());
        store
            .update(|c| {
                c.spaces.insert(
                    "home".into(),
                    SpaceConfig {
                        agent: "luc".into(),
                        path: "topics".into(),
                        title: "Home".into(),
                        ..SpaceConfig::default()
                    },
                );
                Ok(())
            })
            .await
            .expect("saved");
        let again = ConfigStore::load(&path).expect("reloads");
        assert_eq!(again.get(), store.get());
        // A change beside the server is picked up, and kept by the next update.
        let mut edited = ServerConfig::clone(&store.get());
        edited.sync.remote = "origin".into();
        std::thread::sleep(std::time::Duration::from_millis(20));
        save(&path, &edited).expect("edit on disk");
        assert_eq!(store.get().sync.remote, "origin", "reread");
        store
            .update(|c| {
                c.listen = "127.0.0.1:9999".into();
                Ok(())
            })
            .await
            .expect("saved");
        let again = ConfigStore::load(&path).expect("reloads");
        assert_eq!(
            again.get().sync.remote,
            "origin",
            "the edit survived the update"
        );
        assert_eq!(again.get().listen, "127.0.0.1:9999");
        let failed: Result<(), String> = store.update(|_| Err("no".into())).await;
        assert!(failed.is_err());
        assert_eq!(
            ConfigStore::load(&path).expect("still there").get(),
            store.get()
        );
    }
}
