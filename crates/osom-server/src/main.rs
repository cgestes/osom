use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand};
use osom_server::config::{
    ConfigStore, DaemonMode, ResolvedSpace, SpaceConfig, SyncConfig, Workspaces,
    default_config_path, expand_home,
};
use osom_server::web::WebSource;
use osom_server::zeroclaw::{self, ZeroClaw};
use osom_server::{AppState, committer, supervisor};
use tokio::sync::{mpsc, watch};

/// Osom's server beside ZeroClaw: the spaces and their committer, osom-web,
/// and the ZeroClaw gateway on one origin. Starts ZeroClaw when none runs.
#[derive(Parser)]
#[command(name = "osom-server", version)]
struct Cli {
    /// Settings file. Default: `$OSOM_SERVER_CONFIG`, else
    /// `~/.zeroclaw/osom/server.toml`.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Serve (the default).
    Serve {
        /// Address to listen on, instead of `listen` in the settings.
        #[arg(long)]
        listen: Option<String>,
        /// osom-web bundle to serve, instead of `web_dir` in the settings.
        #[arg(long)]
        web_dir: Option<PathBuf>,
        /// Don't start ZeroClaw, whatever `[zeroclaw] daemon` says.
        #[arg(long)]
        no_daemon: bool,
        /// Don't put the server on the tailnet, whatever `[tailscale]
        /// https_port` says.
        #[arg(long)]
        no_tailscale: bool,
    },
    /// Give this server its own ZeroClaw device token, so it commits an
    /// agent's edits as soon as its turn ends.
    Pair {
        /// A code from `zeroclaw gateway get-paircode --new`. Without it, the
        /// local `zeroclaw` CLI is asked for one.
        code: Option<String>,
    },
    /// Copy `[spaces.*]` and `[spaces_sync]` from ZeroClaw's `config.toml`
    /// (written by the old ZeroClaw fork) into these settings.
    ImportZeroclaw {
        /// ZeroClaw's folder. Default: `[zeroclaw] dir`.
        #[arg(long)]
        from: Option<PathBuf>,
        /// Replace spaces that already exist here.
        #[arg(long)]
        force: bool,
    },
    /// Google Workspace tools on stdio, granted to one space agent by ZeroClaw.
    GoogleTools { space: String, agent: String },
    /// Outlook mail and calendar tools on stdio, granted to one space agent by ZeroClaw.
    MicrosoftTools { space: String, agent: String },
    /// List the spaces, their folders and their heads.
    Spaces,
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    let path = cli.config.unwrap_or_else(default_config_path);
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let result = runtime.block_on(async {
        let store = ConfigStore::load(&path)?;
        match cli.command.unwrap_or(Cmd::Serve {
            listen: None,
            web_dir: None,
            no_daemon: false,
            no_tailscale: false,
        }) {
            Cmd::Serve {
                listen,
                web_dir,
                no_daemon,
                no_tailscale,
            } => serve(store, listen, web_dir, no_daemon, no_tailscale).await,
            Cmd::Pair { code } => pair(store, code).await,
            Cmd::ImportZeroclaw { from, force } => import_zeroclaw(store, from, force).await,
            Cmd::GoogleTools { space, agent } => osom_server::integrations::serve_google_tools(store, &space, &agent).await,
            Cmd::MicrosoftTools { space, agent } => osom_server::integrations::serve_microsoft_tools(store, &space, &agent).await,
            Cmd::Spaces => spaces(store).await,
        }
    });
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("osom-server: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn serve(
    store: ConfigStore,
    listen: Option<String>,
    web_dir: Option<PathBuf>,
    no_daemon: bool,
    no_tailscale: bool,
) -> Result<(), String> {
    let config = store.get();
    // Bind first: a server that can't listen must not leave a ZeroClaw it
    // started behind.
    let listen = listen.unwrap_or(config.listen.clone());
    let listener = tokio::net::TcpListener::bind(&listen)
        .await
        .map_err(|e| format!("cannot listen on {listen}: {e}"))?;
    let https_port = if no_tailscale { 0 } else { config.tailscale.https_port };
    if https_port != 0
        && let Ok(local) = listener.local_addr()
    {
        tokio::spawn(async move {
            match osom_server::expose::expose(https_port, local).await {
                Ok(at) => eprintln!("osom-server: on the tailnet at {at}"),
                Err(e) => eprintln!(
                    "osom-server: not on the tailnet: {e}. Set [tailscale] https_port = 0 \
                     to leave Tailscale alone."
                ),
            }
        });
    }

    let zc = ZeroClaw::new(&config.zeroclaw.url);
    let workspaces = Arc::new(Workspaces::new(config.zeroclaw.dir()));
    let bus = committer::bus();
    // `--web-dir` is relative to the current folder, `web_dir` to the
    // settings file.
    let web_dir = web_dir.or_else(|| {
        let dir = expand_home(config.web_dir.as_deref()?);
        let base = store
            .path()
            .and_then(|p| p.parent())
            .unwrap_or(Path::new("."));
        Some(base.join(dir))
    });
    let web = WebSource::pick(web_dir);

    let mut daemon = config.zeroclaw.clone();
    if no_daemon {
        daemon.daemon = DaemonMode::Off;
    }
    let (stop_daemon, daemon_stop) = watch::channel(false);
    let supervisor = tokio::spawn(supervisor::run(daemon, zc.clone(), daemon_stop));

    // Agent turns, to commit an agent's edits as soon as its turn ends.
    let (turn_tx, turn_rx) = mpsc::channel(64);
    let token_file = config.zeroclaw.token_file();
    match zeroclaw::read_token(&token_file) {
        Some(token) => {
            tokio::spawn(zc.clone().follow_turns(token, turn_tx));
        }
        None => eprintln!(
            "osom-server: no device token at {} (run `osom-server pair`): agents' edits \
             are committed after {}s of quiet rather than when their turn ends",
            token_file.display(),
            config.sync.space_quiet_secs
        ),
    }
    let (stop_committer, committer_stop) = watch::channel(false);
    let committer = tokio::spawn(committer::run(
        store.clone(),
        workspaces.clone(),
        bus.clone(),
        turn_rx,
        committer_stop,
    ));

    let state = AppState {
        tailnet: osom_server::tailnet::TailnetCache::new(&config.zeroclaw.dir()),
        integrations: Default::default(),
        config: store.clone(),
        workspaces,
        bus,
        zeroclaw: Some(zc.clone()),
        web: Arc::new(web.clone()),
    };
    // The reminder jobs in ZeroClaw follow the spaces' reminders.
    tokio::spawn(osom_server::integrations::reminder_jobs::run(state.clone(), token_file.clone()));
    eprintln!(
        "osom-server: listening on http://{listen} ({} space(s), osom-web: {}, ZeroClaw: {}, settings: {})",
        config.spaces.values().filter(|s| s.enabled).count(),
        web.describe(),
        zc.base(),
        store.describe(),
    );

    let (graceful_tx, graceful_rx) = tokio::sync::oneshot::channel::<()>();
    let app = osom_server::router(state).into_make_service_with_connect_info::<SocketAddr>();
    let mut server = tokio::spawn(
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = graceful_rx.await;
            })
            .into_future(),
    );
    shutdown_signal().await;
    eprintln!("osom-server: stopping");
    let _ = graceful_tx.send(());
    // Event streams never end on their own: give requests a moment, then go.
    if tokio::time::timeout(Duration::from_secs(5), &mut server)
        .await
        .is_err()
    {
        server.abort();
    }
    // ZeroClaw first: it finishes its turns, and their edits are then in the
    // committer's last commit.
    let _ = stop_daemon.send(true);
    let _ = supervisor.await;
    let _ = stop_committer.send(true);
    let _ = committer.await;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = term => {}
    }
}

async fn pair(store: ConfigStore, code: Option<String>) -> Result<(), String> {
    let cfg = store.get().zeroclaw.clone();
    let zc = ZeroClaw::new(&cfg.url);
    let code = match code {
        Some(code) => code,
        None => {
            let binary = supervisor::find_binary(&cfg).ok_or(
                "no `zeroclaw` found to ask for a pairing code: pass one \
                 (`zeroclaw gateway get-paircode --new`) or set [zeroclaw] binary",
            )?;
            zeroclaw::mint_pairing_code(&binary, &cfg.dir()).await?
        }
    };
    let token = zc.pair(&code).await?;
    let path = cfg.token_file();
    zeroclaw::write_private(&path, &token)?;
    println!(
        "Paired with ZeroClaw at {}. Token saved to {}.",
        zc.base(),
        path.display()
    );
    Ok(())
}

async fn import_zeroclaw(
    store: ConfigStore,
    from: Option<PathBuf>,
    force: bool,
) -> Result<(), String> {
    let dir = from.unwrap_or_else(|| store.get().zeroclaw.dir());
    let path = dir.join("config.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let table: toml::Table = text
        .parse()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    // Read the fork's tables with the fork's defaults: its committer was off
    // unless enabled, and a space without a path wasn't served.
    let mut spaces = Vec::new();
    let mut unserved = Vec::new();
    if let Some(declared) = table.get("spaces").and_then(toml::Value::as_table) {
        for (id, value) in declared {
            let has_path = value
                .get("path")
                .and_then(toml::Value::as_str)
                .is_some_and(|p| !p.trim().is_empty());
            if !has_path {
                unserved.push(id.clone());
                continue;
            }
            let space: SpaceConfig = value
                .clone()
                .try_into()
                .map_err(|e| format!("[spaces.{id}]: {e}"))?;
            spaces.push((id.clone(), space));
        }
    }
    let sync: Option<SyncConfig> = match table.get("spaces_sync").cloned() {
        Some(mut value) => {
            if let Some(t) = value.as_table_mut() {
                t.entry("enabled").or_insert(toml::Value::Boolean(false));
            }
            Some(
                value
                    .try_into()
                    .map_err(|e| format!("[spaces_sync]: {e}"))?,
            )
        }
        None => None,
    };
    if spaces.is_empty() && sync.is_none() {
        println!(
            "{} has no [spaces.*] or [spaces_sync]: nothing to import.",
            path.display()
        );
        return Ok(());
    }
    let (added, skipped, sync_copied) = store
        .update(|c| {
            let mut added = Vec::new();
            let mut skipped = Vec::new();
            for (id, space) in &spaces {
                if c.spaces.contains_key(id) && !force {
                    skipped.push(id.clone());
                } else {
                    c.spaces.insert(id.clone(), space.clone());
                    added.push(id.clone());
                }
            }
            // Settings already chosen here are kept unless --force.
            let sync_copied = match &sync {
                Some(sync) if force || c.sync == SyncConfig::default() => {
                    c.sync = sync.clone();
                    true
                }
                _ => false,
            };
            Ok((added, skipped, sync_copied))
        })
        .await?;
    println!("Imported into {}: spaces {added:?}", store.describe());
    if !skipped.is_empty() {
        println!("Kept the existing {skipped:?} (pass --force to replace them).");
    }
    if !unserved.is_empty() {
        println!("Left out {unserved:?}: no `path`, so the fork didn't serve them.");
    }
    match (sync.is_some(), sync_copied) {
        (true, true) => println!("Copied [spaces_sync] into [sync]."),
        (true, false) => println!("Kept the existing [sync] (pass --force to replace it)."),
        _ => {}
    }
    println!(
        "Next: remove [spaces.*] and [spaces_sync] from {} and run a ZeroClaw without the \
         spaces commits (the fork's `main` has none), so only osom-server commits these repositories.",
        path.display()
    );
    Ok(())
}

async fn spaces(store: ConfigStore) -> Result<(), String> {
    let config = store.get();
    let workspaces = Workspaces::new(config.zeroclaw.dir());
    let bus = committer::bus();
    if config.spaces.is_empty() {
        println!("No spaces in {}.", store.describe());
    }
    for (id, space) in &config.spaces {
        if !space.enabled {
            println!("{id}\tarchived");
            continue;
        }
        let Some(resolved) = ResolvedSpace::resolve(&config, &workspaces, id) else {
            println!("{id}\tinvalid: needs an agent and a path inside its workspace");
            continue;
        };
        let dir = resolved.dir.display().to_string();
        let bus = bus.clone();
        // Only look: `head()` would commit the agents' pending edits.
        let head =
            tokio::task::spawn_blocking(move || committer::open(&resolved, &bus)?.committed_head())
                .await
                .map_err(|e| e.to_string())?;
        match head {
            Ok(head) => println!("{id}\t{}\t{dir}\t{head}", space.agent),
            Err(e) => println!("{id}\t{}\t{dir}\terror: {e}", space.agent),
        }
    }
    Ok(())
}
