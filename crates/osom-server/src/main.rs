use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand};
use osom_server::config::{
    ConfigStore, DaemonMode, ResolvedSpace, SpaceConfig, SyncConfig, Workspaces,
    default_config_path,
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
    /// `~/.config/osom/server.toml`.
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
        }) {
            Cmd::Serve {
                listen,
                web_dir,
                no_daemon,
            } => serve(store, listen, web_dir, no_daemon).await,
            Cmd::Pair { code } => pair(store, code).await,
            Cmd::ImportZeroclaw { from, force } => import_zeroclaw(store, from, force).await,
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
) -> Result<(), String> {
    let config = store.get();
    let zc = ZeroClaw::new(&config.zeroclaw.url);
    let workspaces = Arc::new(Workspaces::new(config.zeroclaw.dir()));
    let bus = committer::bus();
    let web = WebSource::pick(web_dir.or(config.web_dir.clone()));
    let (stop_tx, stop_rx) = watch::channel(false);

    let mut daemon = config.zeroclaw.clone();
    if no_daemon {
        daemon.daemon = DaemonMode::Off;
    }
    let supervisor = tokio::spawn(supervisor::run(daemon, zc.clone(), stop_rx.clone()));

    // Agent turns, to commit an agent's edits as soon as its turn ends.
    let (turn_tx, turn_rx) = mpsc::channel(64);
    let token_file = config.zeroclaw.token_file();
    match zeroclaw::read_token(&token_file) {
        Some(token) => {
            tokio::spawn(zc.clone().follow_turns(token, turn_tx.clone()));
        }
        None => eprintln!(
            "osom-server: no device token at {} (run `osom-server pair`): agents' edits \
             are committed after {}s of quiet rather than when their turn ends",
            token_file.display(),
            config.sync.space_quiet_secs
        ),
    }
    let committer = tokio::spawn(committer::run(
        store.clone(),
        workspaces.clone(),
        bus.clone(),
        turn_rx,
        stop_rx.clone(),
    ));

    let state = AppState {
        config: store.clone(),
        workspaces,
        bus,
        auth: Some(zc.clone()),
        zeroclaw: Some(zc.clone()),
        web: Arc::new(web.clone()),
    };
    let listen = listen.unwrap_or(config.listen.clone());
    let listener = tokio::net::TcpListener::bind(&listen)
        .await
        .map_err(|e| format!("cannot listen on {listen}: {e}"))?;
    eprintln!(
        "osom-server: listening on http://{listen} ({} space(s), osom-web: {}, ZeroClaw: {}, settings: {})",
        config.spaces.values().filter(|s| s.enabled).count(),
        web.describe(),
        zc.base(),
        store
            .path()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
    );

    let (signal_tx, signal_rx) = watch::channel(false);
    tokio::spawn(async move {
        shutdown_signal().await;
        let _ = signal_tx.send(true);
    });
    let mut until_signal = signal_rx.clone();
    let app = osom_server::router(state).into_make_service_with_connect_info::<SocketAddr>();
    let server = tokio::spawn(
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = until_signal.wait_for(|stop| *stop).await;
            })
            .into_future(),
    );
    let mut signal = signal_rx;
    let _ = signal.wait_for(|stop| *stop).await;
    eprintln!("osom-server: stopping");
    // Event streams never end on their own: give requests a moment, then go.
    let server_abort = server.abort_handle();
    if tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .is_err()
    {
        server_abort.abort();
    }
    drop(turn_tx);
    let _ = stop_tx.send(true);
    let _ = committer.await;
    let _ = supervisor.await;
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
    let cfg = store.get().zeroclaw;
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
    zeroclaw::write_token(&path, &token)?;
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
    let mut spaces = Vec::new();
    if let Some(declared) = table.get("spaces").and_then(toml::Value::as_table) {
        for (id, value) in declared {
            let space: SpaceConfig = value
                .clone()
                .try_into()
                .map_err(|e| format!("[spaces.{id}]: {e}"))?;
            spaces.push((id.clone(), space));
        }
    }
    let sync: Option<SyncConfig> = match table.get("spaces_sync") {
        Some(value) => Some(
            value
                .clone()
                .try_into()
                .map_err(|e| format!("[spaces_sync]: {e}"))?,
        ),
        None => None,
    };
    if spaces.is_empty() && sync.is_none() {
        println!(
            "{} has no [spaces.*] or [spaces_sync]: nothing to import.",
            path.display()
        );
        return Ok(());
    }
    let (added, skipped) = store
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
            if let Some(sync) = &sync {
                c.sync = sync.clone();
            }
            Ok((added, skipped))
        })
        .await?;
    let saved = store
        .path()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    println!("Imported into {saved}: spaces {added:?}");
    if !skipped.is_empty() {
        println!("Kept the existing {skipped:?} (pass --force to replace them).");
    }
    if sync.is_some() {
        println!("Copied [spaces_sync] into [sync].");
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
        println!(
            "No spaces in {}.",
            store
                .path()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );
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
        let head = tokio::task::spawn_blocking(move || committer::open(&resolved, &bus)?.head())
            .await
            .map_err(|e| e.to_string())?;
        match head {
            Ok(head) => println!("{id}\t{}\t{dir}\t{head}", space.agent),
            Err(e) => println!("{id}\t{}\t{dir}\terror: {e}", space.agent),
        }
    }
    Ok(())
}
