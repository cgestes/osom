//! Commands that run without a window: setup, pairing, a text summary of
//! the topics, and one real comment turn.
use crate::cli::{Cli, Command, SpaceCommand};
use crate::live::{Live, load, sync_warning};
use margin_runtime::worker;
use margin_core::comments as file;
use osom_hub::{self as hub, Ask, CreateSpaceRequest, Endpoints, Space, UpdateSpaceRequest};

/// Run a command that needs no window. Returns an exit code when one ran.
pub fn run(cli: &Cli) -> Option<i32> {
    let result = match &cli.command {
        Some(Command::Setup { gateway, legacy_url, .. }) => {
            setup(legacy_url.as_deref().unwrap_or(gateway))
        }
        Some(Command::Discover) => discover(),
        Some(Command::Pair { code }) => pair(code),
        Some(Command::CommentTest { page, quote, request }) => comment_test(page, quote, request),
        Some(Command::Space { action }) => space_cmd(action),
        _ if cli.topics_args().print => print(),
        _ => return None,
    };
    Some(match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("osom: {e}");
            1
        }
    })
}

fn setup(gateway: &str) -> Result<(), String> {
    let base = Endpoints::load().unwrap_or_default();
    let next = base.with_gateway(gateway)?;
    next.save()?;
    println!("Saved gateway {} to {}", next.zeroclaw, Endpoints::path().display());
    Ok(())
}

fn discover() -> Result<(), String> {
    let current = Endpoints::load().map(|e| e.zeroclaw).unwrap_or_default();
    let found = hub::block_on(hub::discovery::discover_stream(&current, |_| {}));
    if found.gateways.is_empty() {
        if let Some(msg) = found.message {
            return Err(msg);
        }
        println!("No Osom gateways answered on Tailscale.");
        return Ok(());
    }
    for gw in found.gateways {
        let paired = if gw.paired { "paired" } else { "unpaired" };
        let latency = gw
            .latency_ms
            .map(|ms| format!("{ms}ms"))
            .unwrap_or_else(|| "-".into());
        let kind = match gw.kind {
            hub::discovery::GatewayKind::Service => "service",
            hub::discovery::GatewayKind::Host => "host",
            hub::discovery::GatewayKind::Site => "site",
            hub::discovery::GatewayKind::Saved => "saved",
        };
        let active = if !current.is_empty() && gw.url == current { "*" } else { " " };
        println!("{active} {:<18} {:<44} {:<8} {:<8} {latency}", gw.name, gw.url, kind, paired);
    }
    Ok(())
}

fn pair(code: &str) -> Result<(), String> {
    let e = Endpoints::load()?;
    let sessions = hub::block_on(async { hub::pair(&e, code).await?.sessions().await })?;
    println!(
        "Paired with {}. The token is in {}; {} sessions are visible.",
        e.zeroclaw,
        hub::token::location(&e.account()?),
        sessions.len()
    );
    Ok(())
}

/// Ask the comment agent about `quote` in `page`, exactly as the editor does
/// on a new thread, on a throwaway session; print what the editor would show.
fn comment_test(page: &str, quote: &str, request: &str) -> Result<(), String> {
    let e = Endpoints::load()?;
    let zc = std::sync::Arc::new(e.zeroclaw());
    let space = Space::open(&e)?;
    let md = hub::block_on(async {
        space.sync().await?;
        space.read(page).await
    })?
    .text;
    let at = md.find(quote).ok_or_else(|| format!("`{quote}` is not in {page}"))?;
    let t = file::request::turn("connection-test", page, &md, at..at + quote.len(), request, None);
    let ask = Ask {
        agent: e.comment_agent.clone(),
        session: t.session.clone(),
        name: t.name,
        content: t.content,
        preamble: Some(t.preamble),
    };
    let answer = hub::block_on(worker::answer(zc.clone(), ask));
    let cleanup = hub::block_on(zc.delete_session(&t.session));
    for tool in &answer.tools {
        println!("[{} used {tool}]", e.comment_agent);
    }
    if let Some(err) = &answer.error {
        println!("[error] {err}");
    }
    println!("── reply ──\n{}", file::request::visible(&answer.text));
    match file::request::edit(&answer.text) {
        Some(edit) => println!("── proposal: {} ──\n- {quote}\n+ {}", edit.label, edit.replacement),
        None => println!("── no proposal ──"),
    }
    println!("session deleted: {}", cleanup.is_ok());
    answer.error.map_or(Ok(()), Err)
}

fn space_cmd(action: &SpaceCommand) -> Result<(), String> {
    let e = Endpoints::load()?;
    let zc = e.zeroclaw();
    hub::block_on(async {
        match action {
            SpaceCommand::List { archived } => {
                let spaces = zc.spaces_all(*archived).await?;
                for s in spaces {
                    let state = if s.enabled { "active" } else { "archived" };
                    let mark = if s.id == e.space { "*" } else { " " };
                    println!(
                        "{mark} {:<16} {:<20} agent=@{:<14} review=@{:<18} [{state}]",
                        s.id,
                        s.display_title(),
                        s.agent,
                        s.review_agent_or("scribe"),
                    );
                }
                Ok(())
            }
            SpaceCommand::Create { id, title, agent, review_agent, from, branch } => {
                let created = zc
                    .create_space(&CreateSpaceRequest {
                        id: id.clone(),
                        title: title.clone(),
                        agent: agent.clone(),
                        review_agent: review_agent.clone(),
                        path: None,
                        git_url: from.clone(),
                        branch: branch.clone(),
                        ..Default::default()
                    })
                    .await?;
                let verb = if from.is_some() { "Imported" } else { "Created" };
                println!(
                    "{verb} space {} ({}) · agent @{} · review @{}",
                    created.id,
                    created.display_title(),
                    created.agent,
                    created.review_agent_or("scribe"),
                );
                Ok(())
            }
            SpaceCommand::Rename { id, title } => {
                let updated = zc
                    .update_space(
                        id,
                        &UpdateSpaceRequest {
                            title: Some(title.clone()),
                            ..Default::default()
                        },
                    )
                    .await?;
                println!("Renamed {} → {}", updated.id, updated.display_title());
                Ok(())
            }
            SpaceCommand::Archive { id } => {
                zc.archive_space(id).await?;
                println!("Archived space {id} (git repository preserved on disk).");
                Ok(())
            }
            SpaceCommand::Restore { id } => {
                let restored = zc
                    .update_space(
                        id,
                        &UpdateSpaceRequest {
                            enabled: Some(true),
                            ..Default::default()
                        },
                    )
                    .await?;
                println!("Restored space {} ({}).", restored.id, restored.display_title());
                Ok(())
            }
        }
    })
}

fn print() -> Result<(), String> {
    let live = Live::new(Endpoints::load()?)?;
    let space = live.space.as_ref().ok_or_else(|| {
        "No space is selected. Run `osom space list` or `osom space create <id>`.".to_string()
    })?;
    hub::block_on(space.sync())?;
    let loaded = hub::block_on(load(&live, None, &Default::default()))?;
    for t in loaded.ws.all() {
        println!(
            "{}{} ({})  reminders {} · discussions {} · questions {} · notes {} · docs {} · lists {}",
            "  ".repeat(t.id.matches('/').count()),
            t.title,
            t.id,
            t.agenda.len(),
            t.threads.len(),
            t.questions.iter().filter(|q| q.open).count(),
            t.notes.len(),
            t.docs.len(),
            t.lists.len(),
        );
    }
    println!("Unfiled chats: {}", loaded.ws.inbox.len());
    for w in [loaded.warning, sync_warning(&space.status(), space.rejected_dir().as_deref())].into_iter().flatten() {
        println!("{w}");
    }
    if !live.zc.paired() {
        println!("Not paired: run `osom pair <code>` with the code from `zeroclaw gateway get-paircode --new`.");
    }
    Ok(())
}
