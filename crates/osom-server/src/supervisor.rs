//! Keep ZeroClaw running (`[zeroclaw] daemon`).
//!
//! `auto` uses a ZeroClaw that already answers (a systemd unit, a terminal)
//! and starts `zeroclaw daemon` itself only when none does, as ZeroCode and
//! the desktop app do. A daemon it started is restarted with backoff when it
//! exits, and stopped with SIGTERM when this server stops: ZeroClaw then
//! finishes the turns in flight, which can take minutes, so the wait has no
//! deadline (the service manager's stop timeout bounds it). The daemon runs
//! in its own process group, so a Ctrl-C in the terminal reaches only this
//! server, which stops it in order.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tokio::process::{Child, Command};
use tokio::sync::watch;

use crate::config::{DaemonMode, ZeroClawConfig, expand_home};
use crate::zeroclaw::ZeroClaw;

/// Exits this close together count as a crash loop.
const CRASH_WINDOW: Duration = Duration::from_secs(120);
const CRASH_LIMIT: usize = 5;

/// The `zeroclaw` executable: `binary` when set, else `$ZEROCLAW_BIN`, else
/// next to this program, then on `PATH`, then in `~/.cargo/bin`.
pub fn find_binary(cfg: &ZeroClawConfig) -> Option<PathBuf> {
    if let Some(bin) = &cfg.binary {
        return Some(expand_home(bin));
    }
    if let Some(bin) = std::env::var_os("ZEROCLAW_BIN").filter(|b| !b.is_empty()) {
        return Some(PathBuf::from(bin));
    }
    let name = if cfg!(windows) {
        "zeroclaw.exe"
    } else {
        "zeroclaw"
    };
    let beside = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)));
    let on_path = std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join(name))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let cargo = expand_home(Path::new("~/.cargo/bin")).join(name);
    beside
        .into_iter()
        .chain(on_path)
        .chain(std::iter::once(cargo))
        .find(|p| p.is_file())
}

fn spawn(binary: &Path, dir: &Path) -> std::io::Result<Child> {
    let mut cmd = Command::new(binary);
    cmd.arg("--config-dir")
        .arg(dir)
        .arg("daemon")
        .stdin(std::process::Stdio::null());
    #[cfg(unix)]
    cmd.process_group(0);
    cmd.spawn()
}

/// Ask `child` to stop and wait for it.
async fn stop_child(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = child
        .id()
        .and_then(|id| rustix::process::Pid::from_raw(id as i32))
    {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
    }
    #[cfg(not(unix))]
    let _ = child.start_kill();
    let started = Instant::now();
    loop {
        tokio::select! {
            _ = child.wait() => return,
            () = tokio::time::sleep(Duration::from_secs(30)) => eprintln!(
                "osom-server: ZeroClaw is finishing its turns before it stops ({}s)",
                started.elapsed().as_secs()
            ),
        }
    }
}

/// Wait `d`, or less if `stop` turns true. Returns whether to stop.
async fn pause(stop: &mut watch::Receiver<bool>, d: Duration) -> bool {
    if *stop.borrow() {
        return true;
    }
    tokio::select! {
        () = tokio::time::sleep(d) => *stop.borrow(),
        _ = stop.changed() => true,
    }
}

/// Run until `stop` turns true, keeping ZeroClaw up as `cfg.daemon` says.
pub async fn run(cfg: ZeroClawConfig, zc: ZeroClaw, mut stop: watch::Receiver<bool>) {
    if cfg.daemon == DaemonMode::Off {
        return;
    }
    let dir = cfg.dir();
    let mut exits: Vec<Instant> = Vec::new();
    let mut backoff = Duration::from_secs(1);
    let mut attached = false;
    let mut said_missing = false;
    loop {
        if zc.healthy().await {
            if !attached {
                eprintln!(
                    "osom-server: using the ZeroClaw already running at {}",
                    zc.base()
                );
                attached = true;
            }
            if pause(&mut stop, Duration::from_secs(10)).await {
                return;
            }
            continue;
        }
        if attached {
            eprintln!("osom-server: ZeroClaw stopped answering at {}", zc.base());
            attached = false;
            // A service manager may be restarting it: give it a moment.
            if pause(&mut stop, Duration::from_secs(15)).await {
                return;
            }
            continue;
        }
        if cfg.daemon == DaemonMode::Attach {
            if !said_missing {
                eprintln!(
                    "osom-server: no ZeroClaw at {} (daemon = \"attach\": not starting one)",
                    zc.base()
                );
                said_missing = true;
            }
            if pause(&mut stop, Duration::from_secs(10)).await {
                return;
            }
            continue;
        }
        let Some(binary) = find_binary(&cfg) else {
            if !said_missing {
                eprintln!(
                    "osom-server: no ZeroClaw at {} and no `zeroclaw` to start: \
                     set [zeroclaw] binary",
                    zc.base()
                );
                said_missing = true;
            }
            if pause(&mut stop, Duration::from_secs(60)).await {
                return;
            }
            continue;
        };
        let mut child = match spawn(&binary, &dir) {
            Ok(child) => child,
            Err(e) => {
                eprintln!("osom-server: cannot start {}: {e}", binary.display());
                if pause(&mut stop, Duration::from_secs(60)).await {
                    return;
                }
                continue;
            }
        };
        eprintln!(
            "osom-server: started ZeroClaw ({} --config-dir {} daemon, pid {})",
            binary.display(),
            dir.display(),
            child.id().unwrap_or_default()
        );
        let started = Instant::now();
        tokio::select! {
            status = child.wait() => {
                let status = status.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string());
                eprintln!("osom-server: ZeroClaw exited ({status})");
            }
            _ = stop.changed() => {
                stop_child(&mut child).await;
                return;
            }
        }
        // A daemon that ran a while was healthy: start counting afresh.
        if started.elapsed() > CRASH_WINDOW {
            exits.clear();
            backoff = Duration::from_secs(1);
        }
        let now = Instant::now();
        exits.retain(|t| now.duration_since(*t) < CRASH_WINDOW);
        exits.push(now);
        let wait = if exits.len() >= CRASH_LIMIT {
            eprintln!(
                "osom-server: ZeroClaw exited {CRASH_LIMIT} times in {}s; check its config \
                 (`zeroclaw --config-dir {} daemon` shows why). Trying again in 10 minutes; \
                 the spaces stay available.",
                CRASH_WINDOW.as_secs(),
                dir.display()
            );
            exits.clear();
            Duration::from_secs(600)
        } else {
            backoff
        };
        backoff = (backoff * 2).min(Duration::from_secs(60));
        if pause(&mut stop, wait).await {
            return;
        }
    }
}
