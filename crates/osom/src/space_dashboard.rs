//! The space's dashboard, for whoever develops Osom: what its agent is
//! scheduled to do (ZeroClaw's jobs), what each run did, which job sends
//! each reminder, the agent's recent conversations, and every step of a
//! turn, tool calls included, read from ZeroClaw's log
//! (`osom_topics::activity`). It reads the gateway when it opens and on
//! Refresh. A conversation opens as a transcript pane (`TranscriptPane`)
//! that shows each answer's steps (`ConversationSteps`). A Mac and a
//! browser have it in the sidebar; an iPhone doesn't.
use super::*;
use hub::ZeroClaw;
use osom_topics::{CronJob, CronRun, JobKind, LoggedTurn, Session, Step};

/// What the dashboard shows: its overview, or one job or run.
#[derive(Clone, Debug, PartialEq)]
enum Focus {
    Overview,
    Job(CronJob),
    Run(CronJob, CronRun),
}

/// The runs of a job it lists; ZeroClaw keeps 50.
const RUNS: usize = 50;
/// The conversations it lists.
const CONVERSATIONS: usize = 30;
/// The log entries a run's steps are read from. A turn writes a dozen or so.
const RUN_ENTRIES: usize = 500;
/// The log entries a conversation's steps are read from: its latest hundred
/// turns or so.
const CONVERSATION_ENTRIES: usize = 1500;
/// The width of a job, a run or a conversation.
const DETAIL: &str = "flex flex-col gap-3.5 max-w-[860px] pt-3.5";

/// The gateway, read where a resource subscribes to the window's.
fn gateway(ui: Ui) -> Result<Arc<ZeroClaw>, String> {
    ui.live().map(|l| l.zc).ok_or_else(|| "Osom isn't connected to the gateway.".into())
}

/// `read`, after which, when it failed, the window asks whether the agent
/// can be reached: ZeroClaw down answers through osom-server, as an error.
async fn asking<T>(ui: Ui, read: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    let result = read.await;
    if result.is_err() {
        ui.suspect();
    }
    result
}

/// What a read shows: `reading` until it is done, its error, else `shown`.
fn read_or<T>(read: Option<&Result<T, String>>, reading: &str, shown: impl FnOnce(&T) -> Element) -> Element {
    match read {
        None => rsx! { div { class: EMPTY_SMALL, "{reading}" } },
        Some(Err(e)) => rsx! { Banner { text: e.clone(), tone: Tone::Alert } },
        Some(Ok(value)) => shown(value),
    }
}

/// `2026-12-02 11:35` in this device's time zone; the text as it is when
/// it isn't a time.
fn local(rfc3339: &str) -> String {
    dates::parse_time(rfc3339).map_or_else(|| rfc3339.to_string(), hub::local_datetime)
}

/// When a job runs next: a time, `paused` or `not scheduled`.
fn next_run(job: &CronJob) -> String {
    match (job.enabled, job.next_run.as_deref()) {
        (false, _) => "paused".into(),
        (true, Some(at)) => local(at),
        (true, None) => "not scheduled".into(),
    }
}

/// When a job last ran and how: `2026-12-02 10:35 · ok`, or `never`.
fn last_run(job: &CronJob) -> String {
    match (job.last_run.as_deref(), job.last_status.as_deref()) {
        (Some(at), Some(status)) => format!("{} · {status}", local(at)),
        (Some(at), None) => local(at),
        _ => "never".into(),
    }
}

#[component]
pub(super) fn SpaceDashboard() -> Element {
    let ui = use_context::<Ui>();
    let mut focus = use_signal(|| Focus::Overview);
    let reload = use_signal(|| 0_u32);
    // Everything here comes from ZeroClaw: while it can't be reached, the
    // dashboard says why, and reads again once it answers.
    let down = use_memo(move || ui.agent_down());
    // Read when the dashboard opens and on Refresh, and kept while a job or
    // a run is open, so Back shows them at once.
    let jobs = use_resource(move || {
        let zc = gateway(ui);
        let live = ui.live();
        let _ = (reload(), down());
        asking(ui, async move {
            let e = live.map(|l| l.endpoints).unwrap_or_default();
            Ok::<_, String>(model::space_jobs(zc?.cron_jobs().await?, &e.space, &[&e.agent, &e.comment_agent]))
        })
    });
    let sessions = use_resource(move || {
        let zc = gateway(ui);
        let _ = (reload(), down());
        asking(ui, async move { zc?.sessions().await })
    });
    // The open job's runs, read once for it.
    let job = use_memo(move || match &*focus.read() {
        Focus::Job(job) | Focus::Run(job, _) => Some(job.id.clone()),
        Focus::Overview => None,
    });
    let runs = use_resource(move || {
        let zc = gateway(ui);
        let job = job();
        let _ = down();
        asking(ui, async move {
            match job {
                Some(id) => zc?.cron_runs(&id, RUNS).await,
                None => Ok(Vec::new()),
            }
        })
    });
    let Some(live) = ui.live() else {
        return rsx! { div { class: EMPTY, "The dashboard reads the agent's jobs and log from the gateway. Connect to it first." } };
    };
    if down() {
        return rsx! { NeedsGateway { id: "dashboard-needs-gateway", what: "The agent's jobs, runs and conversations show", agent: true } };
    }
    match focus() {
        Focus::Overview => overview(ui, &live.endpoints, jobs, sessions, focus, reload),
        Focus::Job(job) => rsx! {
            PaneBar { back: "Dashboard", onback: move |_| focus.set(Focus::Overview), title: job.title(), detail: job.id.clone() }
            {job_page(&job, runs, focus)}
        },
        Focus::Run(job, run) => rsx! { RunPage { key: "{job.id}/{run.id}", job, run, focus } },
    }
}

// ── Overview ────────────────────────────────────────────────────────────────

fn overview(
    ui: Ui,
    endpoints: &Endpoints,
    jobs: Resource<Result<Vec<CronJob>, String>>,
    sessions: Resource<Result<Vec<Session>, String>>,
    mut focus: Signal<Focus>,
    mut reload: Signal<u32>,
) -> Element {
    let agent = &endpoints.agent;
    let read = jobs.read();
    let read = read.as_ref();
    let open_job = move |i: usize| {
        EventHandler::new(move |_| {
            if let Some(Ok(all)) = &*jobs.read() {
                focus.set(Focus::Job(all[i].clone()));
            }
        })
    };
    rsx! {
        div { class: CRUMB, "{ui.active_space_title()}" }
        div { class: "flex items-center gap-3.5", div { class: "flex-auto min-w-0",
            h1 { class: PAGE_H1, "Dashboard" }
            div { class: PAGE_META, "What @{agent} is set to do and what it did, as ZeroClaw reports it." }
        }
            Button { id: "dashboard-refresh", label: "Refresh", text: "Refresh", icon: Icon::Refresh, variant: Variant::Ghost,
                onclick: move |_| reload += 1 }
        }
        div { class: "flex flex-row items-start gap-3.5 mt-4 max-[1080px]:flex-col max-[1080px]:items-stretch",
            div { class: "flex flex-col gap-3.5 min-w-0 flex-[1.25_1_0]",
                Card { id: "dashboard-jobs",
                    CardTitle { text: "Scheduled jobs", icon: Icon::Clock, note: read.and_then(|j| j.as_ref().ok()).map(|j| j.len().to_string()) }
                    {read_or(read, "Reading the jobs…", |jobs| rsx! {
                        if jobs.is_empty() { div { class: EMPTY_SMALL, "No job runs for @{agent}." } }
                        Rows {
                            for (i, job) in jobs.iter().enumerate() {
                                div { key: "{job.id}", id: "dashboard-job-{i}", {job_row(job, open_job(i))} }
                            }
                        }
                    })}
                }
                if let Some(Ok(jobs)) = read { {reminders(ui, jobs, focus)} }
            }
            div { class: "flex flex-col gap-3.5 min-w-0 flex-[1_1_0]",
                Card { id: "dashboard-conversations",
                    CardTitle { text: "Conversations", icon: Icon::Chat, note: "latest first" }
                    {read_or(sessions.read().as_ref(), "Reading the conversations…", |all| {
                        let shown = conversations(all, &[agent, &endpoints.comment_agent]);
                        rsx! {
                            if shown.is_empty() { div { class: EMPTY_SMALL, "@{agent} has no conversation yet." } }
                            Rows {
                                for (i, s) in shown.into_iter().enumerate() {
                                    div { key: "{s.key()}", id: "dashboard-conversation-{i}", {conversation_row(ui, s)} }
                                }
                            }
                        }
                    })}
                }
            }
        }
    }
}

/// The agent's conversations that have messages, latest first.
fn conversations<'a>(all: &'a [Session], agents: &[&str]) -> Vec<&'a Session> {
    let mut out: Vec<&Session> = all
        .iter()
        .filter(|s| s.message_count > 0 && s.agent_alias.as_deref().is_some_and(|a| !a.is_empty() && agents.contains(&a)))
        .collect();
    out.sort_by(|a, b| b.last_activity.cmp(&a.last_activity));
    out.truncate(CONVERSATIONS);
    out
}

fn job_row(job: &CronJob, onclick: EventHandler<()>) -> Element {
    let glyph = match job.kind() {
        JobKind::Reminders { .. } => Icon::Calendar,
        JobKind::Sweep => Icon::Repeat,
        JobKind::Agent => Icon::Spark,
        JobKind::Shell => Icon::Code,
    };
    rsx! {
        Row { title: job.title(), snippet: Some(job.when()).filter(|w| !w.is_empty()), leading: rsx! { {ui::icon(glyph)} },
            sub: rsx! {
                SubItem { text: if job.enabled { format!("next {}", next_run(job)) } else { next_run(job) }, icon: Icon::Clock }
                SubItem { text: if job.last_run.is_some() { format!("last {}", last_run(job)) } else { "never ran".into() },
                    icon: if job.failed() { Icon::AlertTriangle } else { Icon::Check } }
                SubItem { text: job.posts_to(), icon: Icon::Send }
            },
            trailing: (!job.agent_alias.is_empty()).then(|| format!("@{}", job.agent_alias)),
            onclick: move |_| onclick.call(()) }
    }
}

/// A conversation opens as a transcript pane, with its steps.
fn conversation_row(ui: Ui, session: &Session) -> Element {
    let title = conversation_title(ui.ws.read().as_ref(), session);
    let when = dates::parse_time(&session.last_activity).map(|t| calendar::ago(dates::now(), t)).unwrap_or_default();
    let key = session.key().to_string();
    rsx! {
        Row { title: title.clone(), trailing: when,
            sub: rsx! {
                SubItem { text: key.clone() }
                SubItem { text: format!("{} messages", session.message_count) }
            },
            onclick: move |_| ui.open(Pane::Thread(key.clone(), title.clone())) }
    }
}

/// What a conversation is: the name the window gives its chat or its
/// Telegram group, its own name, else where it comes from.
fn conversation_title(ws: Option<&Workspace>, s: &Session) -> String {
    let key = s.key();
    let filed = ws.and_then(|ws| ws.all().find_map(|t| t.threads.iter().find(|th| th.key == key).map(|th| format!("{} · {}", th.title, t.title))));
    let group = || match s.origin() {
        model::Origin::Telegram { chat, .. } => ws.and_then(|w| w.telegram_groups.iter().find(|g| g.chat_id == chat)).map(|g| g.label.clone()),
        _ => None,
    };
    let named = || s.name.clone().filter(|n| !n.trim().is_empty());
    filed.or_else(group).or_else(named).unwrap_or_else(|| s.label())
}

/// Which job sends each open reminder of the space, a topic's or not:
/// osom-server's jobs list the rows they ping in their prompts, by page and
/// id (`model::job_rows`). A paused job sends none.
fn reminders(ui: Ui, jobs: &[CronJob], mut focus: Signal<Focus>) -> Element {
    let ws = ui.ws.read();
    let open: &[OpenReminder] = ws.as_ref().map_or(&[], |w| &w.reminders);
    let pages: Vec<&str> = open.iter().map(|r| r.page.as_str()).collect::<BTreeSet<_>>().into_iter().collect();
    let chats: Vec<(&CronJob, String, Vec<(String, String)>)> = jobs
        .iter()
        .filter_map(|j| match j.kind() {
            JobKind::Reminders { chat, .. } => Some((j, chat_label(ws.as_ref(), &chat), model::job_rows(j, &pages))),
            _ => None,
        })
        .collect();
    let sent: BTreeSet<(&str, &str)> = chats
        .iter()
        .filter(|(job, _, _)| job.enabled)
        .flat_map(|(_, _, rows)| rows.iter().map(|(page, id)| (page.as_str(), id.as_str())))
        .collect();
    let unsent: Vec<&OpenReminder> = open.iter().filter(|r| !sent.contains(&(r.page.as_str(), r.id.as_str()))).collect();
    let title_of = |(page, id): &(String, String)| open.iter().find(|r| &r.page == page && &r.id == id).map_or_else(|| id.clone(), |r| r.title.clone());
    rsx! {
        Card { id: "dashboard-reminders",
            CardTitle { text: "Reminders", icon: Icon::Calendar, note: format!("{} of {} open sent by a job", open.len() - unsent.len(), open.len()) }
            if chats.is_empty() {
                div { class: EMPTY_SMALL,
                    "No reminder job for this space. osom-server keeps one a day for each chat with "
                    code { "enabled = true" } " under " code { "[reminders]" } " in its server.toml."
                }
            }
            Rows {
                for (i, (job, label, rows)) in chats.iter().enumerate() {
                    div { key: "{job.id}", id: "dashboard-reminder-job-{i}",
                        Row { title: label.clone(),
                            snippet: rows.iter().map(title_of).collect::<Vec<_>>().join(" · "),
                            leading: rsx! { {ui::icon(Icon::Send)} },
                            sub: rsx! {
                                if !job.when().is_empty() { SubItem { text: job.when(), icon: Icon::Clock } }
                                SubItem { text: if rows.len() == 1 { "1 row".to_string() } else { format!("{} rows", rows.len()) } }
                                if job.failed() { SubItem { text: "last run failed", icon: Icon::AlertTriangle } }
                                if !job.enabled { SubItem { text: "paused: sends none", icon: Icon::AlertTriangle } }
                            },
                            onclick: { let job = (*job).clone(); move |_| focus.set(Focus::Job(job.clone())) } }
                    }
                }
            }
            if !unsent.is_empty() {
                div { class: "mt-3 mb-1 text-faint type-label uppercase", "Not sent by any job" }
                Rows {
                    for r in unsent {
                        Row { key: "{r.page}#{r.id}", title: r.title.clone(),
                            sub: rsx! {
                                SubItem { text: r.topic.clone().unwrap_or_else(|| "no topic".into()), icon: Icon::Folder }
                                SubItem { text: r.deliver_to.clone(), icon: Icon::Send }
                                SubItem { text: format!("{} · {}", r.page, r.id) }
                            } }
                    }
                }
            }
        }
    }
}

/// A chat's name in the space: its row in the README, the DM, else its id.
fn chat_label(ws: Option<&Workspace>, chat: &str) -> String {
    let named = ws.and_then(|w| w.reminder_choices.iter().find(|c| c.chat == chat)).map(|c| c.label.clone());
    named.unwrap_or_else(|| if model::is_dm(chat) { format!("Telegram DM {chat}") } else { format!("Telegram {chat}") })
}

// ── A job and a run ─────────────────────────────────────────────────────────

fn job_page(job: &CronJob, runs: Resource<Result<Vec<CronRun>, String>>, mut focus: Signal<Focus>) -> Element {
    let kind = match job.kind() {
        JobKind::Reminders { chat, .. } => format!("osom-server's reminders for chat {chat}"),
        JobKind::Sweep => "the agent's own reminder sweep".into(),
        JobKind::Agent => "a prompt for the agent".into(),
        JobKind::Shell => "a shell command".into(),
    };
    let facts = vec![
        ("What", kind),
        ("When", job.when()),
        ("Next", next_run(job)),
        ("Last", last_run(job)),
        ("Posts to", job.posts_to()),
        ("Agent", format!("@{}", job.agent_alias)),
        ("Tools", job.allowed_tools.as_ref().map_or_else(|| "all".into(), |t| t.join(", "))),
        ("Made", if job.declared() { "in ZeroClaw's config.toml: it comes back on each restart".into() } else { "through ZeroClaw's API".into() }),
        ("Id", job.id.clone()),
    ];
    let (label, script) = job.script();
    let open_run = move |i: usize| {
        EventHandler::new(move |_| {
            if let (Focus::Job(job), Some(Ok(all))) = (focus(), &*runs.read()) {
                focus.set(Focus::Run(job, all[i].clone()));
            }
        })
    };
    rsx! {
        div { class: DETAIL,
            Card { CardTitle { text: "Job", icon: Icon::Clock } Facts { id: "dashboard-job", rows: facts } }
            Card {
                CardTitle { text: label, icon: Icon::Spark, note: "as the job has it now" }
                CodeBlock { id: "dashboard-prompt", text: script }
            }
            Card { id: "dashboard-runs",
                CardTitle { text: "Runs", icon: Icon::Repeat, note: "latest first" }
                {read_or(runs.read().as_ref(), "Reading the runs…", |runs| rsx! {
                    if runs.is_empty() { div { class: EMPTY_SMALL, "It hasn't run yet." } }
                    Rows {
                        for (i, run) in runs.iter().enumerate() {
                            div { key: "{run.id}", id: "dashboard-run-{i}", {run_row(run, open_run(i))} }
                        }
                    }
                })}
            }
        }
    }
}

/// A run in a job's list: when, how it ended, and its output's first line.
fn run_row(run: &CronRun, onclick: EventHandler<()>) -> Element {
    let output = first_line(run.output.as_deref().unwrap_or_default(), 120);
    rsx! {
        Row { title: local(&run.started_at),
            snippet: (!output.is_empty()).then_some(output),
            leading: rsx! { Badge { text: run.status.clone(), tone: if run.ok() { Tone::Ok } else { Tone::Alert } } },
            sub: rsx! {
                if let Some(ms) = run.duration_ms { SubItem { text: ui::duration(ms), icon: Icon::Clock } }
                if let Some(d) = run.delivery.as_deref() { SubItem { text: d.replace('_', " "), icon: Icon::Send } }
            },
            onclick: move |_| onclick.call(()) }
    }
}

/// A run: its facts, its output, and its steps, read from ZeroClaw's log
/// between its start and end.
#[component]
fn RunPage(job: CronJob, run: CronRun, focus: Signal<Focus>) -> Element {
    let ui = use_context::<Ui>();
    // A shell command runs no agent turn, so the log has no steps for it.
    let shell = job.kind() == JobKind::Shell;
    let (id, read) = (job.id.clone(), run.clone());
    let steps = use_resource(move || {
        let (zc, job, run) = (gateway(ui), id.clone(), read.clone());
        asking(ui, async move {
            if shell {
                return Ok((Vec::new(), true, true));
            }
            let page = zc?.run_log(&job, &run, RUN_ENTRIES).await?;
            Ok::<_, String>((model::logged_turns(&page.events), page.at_end, page.persistence_enabled))
        })
    });
    let facts = vec![
        ("Status", run.status.clone()),
        ("Started", local(&run.started_at)),
        ("Took", run.duration_ms.map(ui::duration).unwrap_or_default()),
        ("Posted", run.delivery.as_deref().unwrap_or("—").replace('_', " ")),
    ];
    let output = run.output.clone().filter(|o| !o.trim().is_empty());
    rsx! {
        PaneBar { back: job.title(), onback: move |_| focus.set(Focus::Job(job.clone())),
            title: format!("Run of {}", local(&run.started_at)), detail: format!("run {}", run.id) }
        div { class: DETAIL,
            Card { Facts { rows: facts } }
            Card {
                CardTitle { text: "Output", icon: Icon::Send, note: "what it answered, or why it failed" }
                match output {
                    Some(o) => rsx! { CodeBlock { id: "dashboard-output", text: o } },
                    None => rsx! { div { class: EMPTY_SMALL, "No output." } },
                }
            }
            Card { id: "dashboard-steps",
                CardTitle { text: "Steps", icon: Icon::Spark, note: "from ZeroClaw's log" }
                if shell {
                    div { class: EMPTY_SMALL, "A shell command runs no agent turn: its output is all there is." }
                } else {
                    {read_or(steps.read().as_ref(), "Reading ZeroClaw's log…", |(turns, at_end, saved)| rsx! {
                        {log_notes(turns.is_empty(), *at_end, *saved)}
                        for turn in turns { div { key: "{turn.id}", {turn_steps(turn, true)} } }
                    })}
                }
            }
        }
    }
}

// ── A conversation ──────────────────────────────────────────────────────────

/// A conversation as saved, each answer with the steps that wrote it, then
/// the turns no message shows: the transcript pane's body on the dashboard.
#[component]
pub(super) fn ConversationSteps(session_key: String) -> Element {
    let ui = use_context::<Ui>();
    let down = use_memo(move || ui.agent_down());
    let data = use_resource(move || {
        let (zc, key) = (gateway(ui), session_key.clone());
        let _ = down();
        asking(ui, async move {
            let zc = zc?;
            let (messages, page) = futures_util::future::try_join(zc.messages(&key), zc.session_log(&key, CONVERSATION_ENTRIES)).await?;
            let lines = model::transcript(&messages);
            let turns = model::logged_turns(&page.events);
            let (wrote, left) = model::match_turns(&lines, &turns);
            Ok::<_, String>((lines, turns, wrote, left, page.at_end, page.persistence_enabled))
        })
    });
    if down() {
        return rsx! { div { class: DETAIL, NeedsGateway { id: "dashboard-needs-gateway", what: "The conversation and its steps show", agent: true } } };
    }
    rsx! {
        div { id: "dashboard-conversation", class: DETAIL,
            {read_or(data.read().as_ref(), "Reading the conversation and ZeroClaw's log…", |(lines, turns, wrote, left, at_end, saved)| rsx! {
                if lines.is_empty() { div { class: EMPTY, "No messages." } }
                {log_notes(turns.is_empty() && !lines.is_empty(), *at_end, *saved)}
                for (i, line) in lines.iter().enumerate() {
                    {transcript_message(i, line, wrote[i].map(|t| turn_steps(&turns[t], false)))}
                }
                if !left.is_empty() {
                    Card { id: "dashboard-unshown",
                        CardTitle { text: "Turns not in the conversation", icon: Icon::Info, note: "a silent answer, or a turn the saved conversation dropped" }
                        for &t in left { div { key: "{turns[t].id}", {turn_steps(&turns[t], true)} } }
                    }
                }
            })}
        }
    }
}

// ── Steps ───────────────────────────────────────────────────────────────────

/// What a read of the log leaves out: everything when `empty` (its entries
/// are gone, or it isn't saved), or its older entries when not `at_end`.
fn log_notes(empty: bool, at_end: bool, saved: bool) -> Element {
    let note = match (empty, saved) {
        (true, true) => "ZeroClaw's log no longer has these steps: it keeps its latest entries only (log_persistence under [observability] in its config.toml).",
        (true, false) => "ZeroClaw doesn't save its log, so only what happened since it started is there.",
        (false, _) if !at_end => "Older steps are further back in ZeroClaw's log than the dashboard reads.",
        _ => return rsx! {},
    };
    rsx! { div { class: EMPTY_SMALL, "{note}" } }
}

/// When a turn ran, on what model, and what it cost in tokens.
fn turn_meta(t: &LoggedTurn) -> String {
    let mut parts = vec![local(&t.started)];
    parts.extend(t.model.clone());
    parts.push(match t.tools() {
        1 => "1 tool call".into(),
        n => format!("{n} tool calls"),
    });
    if t.input_tokens + t.output_tokens > 0 {
        parts.push(format!("{} in · {} out tokens", t.input_tokens, t.output_tokens));
    }
    parts.join(" · ")
}

/// The steps of one turn as its log tells them, then its answer when
/// `answer` (a run's, or a turn no message of the conversation shows).
fn turn_steps(turn: &LoggedTurn, answer: bool) -> Element {
    rsx! {
        div { class: "dashboard-turn flex flex-col gap-2 mt-2 pt-2 border-0 border-t border-dashed border-line",
            div { class: "text-faint type-mono-ui", {turn_meta(turn)} }
            for (i, step) in turn.steps.iter().enumerate() {
                match step {
                    Step::Said(text) => rsx! {
                        div { key: "{i}", class: "pl-2.5 border-0 border-l-2 border-solid border-line text-muted",
                            MarkdownView { text: text.clone(), compact: true }
                        }
                    },
                    Step::Tool(t) => rsx! {
                        ToolCall { key: "{i}", name: t.name.clone(), arguments: t.arguments.clone(), output: t.output.clone(), error: t.error.clone(), ms: t.ms }
                    },
                    Step::Problem(p) => rsx! {
                        div { key: "{i}", class: "flex items-center gap-1.5 text-warn-ink text-small [&_.i]:w-3.5 [&_.i]:h-3.5", {ui::icon(Icon::AlertTriangle)} "{p}" }
                    },
                }
            }
            if answer {
                match turn.answer.as_deref() {
                    Some("NO_REPLY") => rsx! { div { class: "flex items-center gap-2 text-faint text-small", Badge { text: "NO_REPLY" } "It chose not to answer." } },
                    Some(a) => rsx! { div { class: "pl-2.5 border-0 border-l-2 border-solid border-accent", MarkdownView { text: a.to_string(), compact: true } } },
                    None => rsx! { div { class: "text-faint text-small", "The log has no answer for this turn." } },
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::test_support::{Server, serve, window};
    use margin_editor::testing::{render, settle, tap, text};
    use std::time::Duration;

    const JOBS: &str = r##"{"jobs":[
        {"id":"r-home","name":"osom-reminders home -1001","expression":"35 10 * * *","schedule":{"kind":"cron","expr":"35 10 * * *","tz":"Europe/Paris"},
         "job_type":"agent","command":"","prompt":"You are family, sending today's reminders in your space, `space/`.\n   - `space/car/reminders.md`: `wof`, `tyres`","agent_alias":"family","enabled":true,
         "delivery":{"mode":"announce","channel":"telegram.home","to":"-1001"},"source":"imperative","allowed_tools":["file_read","file_edit"],
         "next_run":"2026-12-03T09:35:00Z","last_run":"2026-12-02T09:35:00Z","last_status":"ok","last_output":"WOF is due Friday 🚗"},
        {"id":"brief","name":"day brief","job_type":"agent","prompt":"Write the day's brief.","agent_alias":"family","enabled":true,"next_run":"2026-12-03T06:00:00Z","delivery":{"mode":"none"}},
        {"id":"theirs","name":"ced's backup","job_type":"shell","command":"backup.sh","agent_alias":"ced","enabled":true},
        {"id":"r-dm","name":"osom-reminders home 42","job_type":"agent","prompt":"in your space, `space/`.\n   - `space/car/reminders.md`: `insurance`","agent_alias":"family","enabled":false,"delivery":{"mode":"announce","channel":"telegram.home","to":"42"}},
        {"id":"backup","name":"nightly backup","job_type":"shell","command":"backup.sh","agent_alias":"family","enabled":true,"next_run":"2026-12-04T01:00:00Z"}
    ]}"##;

    const SHELL_RUNS: &str = r##"{"runs":[{"id":3,"started_at":"2026-12-02T01:00:00Z","finished_at":"2026-12-02T01:00:02Z","duration_ms":2000,"status":"ok","output":"backed up 12 files","delivery":"not_required"}]}"##;

    const RUNS: &str = r##"{"runs":[{"id":7,"job_id":"r-home","started_at":"2026-12-02T09:35:00.100000+00:00","finished_at":"2026-12-02T09:35:04.500000+00:00",
        "duration_ms":4400,"status":"ok","output":"WOF is due Friday 🚗","delivery":"delivered"}]}"##;

    /// Newest first, as `GET /api/logs` answers for the run's start and end.
    const RUN_LOG: &str = r##"{"events":[
        {"id":"5","@timestamp":"2026-12-02T09:35:04.400Z","severity_text":"INFO","message":"turn_final_response","zeroclaw":{"agent_alias":"family","cron_job_id":"r-home"},"attributes":{"text":"WOF is due Friday 🚗","trace_id":"run"}},
        {"id":"4","@timestamp":"2026-12-02T09:35:03.000Z","severity_text":"INFO","message":"tool_call_result","zeroclaw":{"agent_alias":"family","cron_job_id":"r-home","duration_ms":9},"attributes":{"tool":"file_read","output":"| wof | WOF | 2026-12-05 | pending |","trace_id":"run"}},
        {"id":"3","@timestamp":"2026-12-02T09:35:02.000Z","severity_text":"INFO","message":"tool_call_start","zeroclaw":{"agent_alias":"family","cron_job_id":"r-home"},"attributes":{"tool":"file_read","arguments":"{\"path\":\"space/car/reminders.md\"}","trace_id":"run"}},
        {"id":"2","@timestamp":"2026-12-02T09:35:01.000Z","severity_text":"INFO","message":"llm_response","zeroclaw":{"agent_alias":"family","cron_job_id":"r-home"},"attributes":{"raw_response":"Reading the reminders.","parsed_tool_calls":1,"input_tokens":900,"output_tokens":20,"model":"claude","trace_id":"run"}}
    ],"at_end":true,"persistence_enabled":true}"##;

    const SESSIONS: &str = r##"{"sessions":[
        {"session_id":"margin-general","session_key":"gw_margin-general","agent_alias":"family","created_at":"2026-12-01T08:00:00Z","last_activity":"2026-12-02T09:00:00Z","message_count":2,"name":"Osom · General"},
        {"session_id":"x","session_key":"gw_x","agent_alias":"ced","created_at":"2026-12-01T08:00:00Z","last_activity":"2026-12-02T09:30:00Z","message_count":4}
    ]}"##;

    const MESSAGES: &str = r##"{"messages":[
        {"role":"user","content":"[CURRENT DATE & TIME: 2026-12-02 10:00:00 +01:00]\n\nWhat's due?"},
        {"role":"assistant","content":"The WOF, on Friday."}
    ]}"##;

    const CHAT_LOG: &str = r##"{"events":[
        {"id":"13","@timestamp":"2026-12-02T09:00:03.000Z","severity_text":"INFO","message":"turn_final_response","zeroclaw":{"agent_alias":"family","session_key":"gw_margin-general"},"attributes":{"text":"The WOF, on Friday.","trace_id":"c1"}},
        {"id":"12","@timestamp":"2026-12-02T09:00:02.000Z","severity_text":"INFO","message":"tool_call_result","zeroclaw":{"agent_alias":"family","session_key":"gw_margin-general"},"attributes":{"tool":"glob_search","output":"car/reminders.md","trace_id":"c1"}},
        {"id":"11","@timestamp":"2026-12-02T09:00:01.000Z","severity_text":"INFO","message":"tool_call_start","zeroclaw":{"agent_alias":"family","session_key":"gw_margin-general"},"attributes":{"tool":"glob_search","arguments":"{\"pattern\":\"**/reminders.md\"}","trace_id":"c1"}},
        {"id":"10","@timestamp":"2026-12-02T08:00:01.000Z","severity_text":"INFO","message":"turn_final_response","zeroclaw":{"agent_alias":"family","session_key":"gw_margin-general"},"attributes":{"text":"NO_REPLY","trace_id":"c0"}}
    ],"at_end":true,"persistence_enabled":true}"##;

    /// A gateway with the jobs, runs, conversations and log above.
    fn gateway() -> Server {
        serve(|method, target, _| {
            let body = match (method, target) {
                // It answers the window's checks as a gateway does.
                ("GET", "/_osom/health" | "/health" | "/api/spaces") => {
                    let (status, body) = crate::test_support::healthy(target);
                    return (status, body.to_string());
                }
                ("GET", "/api/cron") => JOBS,
                ("GET", "/api/cron/r-home/runs?limit=50") => RUNS,
                ("GET", "/api/cron/backup/runs?limit=50") => SHELL_RUNS,
                ("GET", "/api/sessions") => SESSIONS,
                ("GET", "/api/sessions/gw_margin-general/messages") => MESSAGES,
                ("GET", t) if t.starts_with("/api/logs?") && t.contains("&cron_job_id=r-home&since_ts=") => RUN_LOG,
                ("GET", t) if t.starts_with("/api/logs?") && t.contains("&session_key=gw_margin-general") => CHAT_LOG,
                _ => return ("404 Not Found", format!(r#"{{"error":"no {target}"}}"#)),
            };
            ("200 OK", body.to_string())
        })
    }

    fn open(id: &str, title: &str, page: &str, topic: Option<&str>) -> OpenReminder {
        OpenReminder { id: id.into(), title: title.into(), page: page.into(), topic: topic.map(String::from), deliver_to: "Telegram · Car".into() }
    }

    /// The window on the dashboard of the space `home`, whose agent is `family`.
    fn dashboard(url: &str) -> dioxus_native::DioxusDocument {
        let mut doc = window(Start::new(Some("dashboard"), None, None), (1320, 900));
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            // The window booted from this machine's setup: its sync would
            // tell of another space.
            ui.start_sync.call(None);
            ui.sync.set(hub::Status::default());
            ui.error.set(None);
            ui.live.set(Some(Live::of(Endpoints { comment_agent: "scribe_family".into(), ..Endpoints::new("home", url, "family") }, None, Arc::new(hub::ZeroClaw::new(url, Some("test-token".into()))))));
        });
        // The window reads the space when it opens: with no copy of it here,
        // it shows none. Let it, before showing the workspace below.
        render(&mut doc);
        show_space(&mut doc);
        doc
    }

    /// The window shows the space `home`, with its topic and reminders.
    fn show_space(doc: &mut dioxus_native::DioxusDocument) {
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.ws.set(Some(Workspace {
                topics: vec![TopicView { id: "car".into(), title: "Car".into(), ..Default::default() }],
                reminders: vec![
                    open("wof", "WOF", "car/reminders.md", Some("Car")),
                    open("tyres", "Tyres", "car/reminders.md", Some("Car")),
                    open("insurance", "Insurance", "car/reminders.md", Some("Car")),
                    // The space-wide page of an older space: no topic's.
                    open("tax", "Tax return", "reminders.md", None),
                ],
                reminder_choices: vec![model::ChatChoice { label: "Telegram · Car".into(), chat: "-1001".into() }],
                ..Default::default()
            }));
        });
        render(doc);
    }

    fn wait_for(doc: &mut dioxus_native::DioxusDocument, id: &str, needle: &str) {
        settle(doc, Duration::from_secs(10), |doc| doc.inner.borrow().get_element_by_id(id).is_some() && text(doc, id).contains(needle));
        render(doc);
        assert!(text(doc, id).contains(needle), "{id}: {}", text(doc, id));
    }

    #[test]
    fn the_dashboard_waits_for_the_agent_and_reads_again_once_it_answers() {
        use margin_editor::testing::has;
        use std::sync::atomic::{AtomicBool, Ordering};
        // osom-server answers; ZeroClaw behind it does while `up`.
        let up = Arc::new(AtomicBool::new(false));
        let gateway = {
            let up = up.clone();
            serve(move |_, target, _| {
                let body = match target {
                    "/_osom/health" => "ok",
                    _ if !up.load(Ordering::Relaxed) => return ("502 Bad Gateway", "ZeroClaw is not answering".to_string()),
                    "/health" => "{}",
                    "/api/spaces" => "[]",
                    "/api/cron" => JOBS,
                    "/api/sessions" => SESSIONS,
                    _ => return ("404 Not Found", format!(r#"{{"error":"no {target}"}}"#)),
                };
                ("200 OK", body.to_string())
            })
        };
        let mut doc = dashboard(&gateway.url);
        wait_for(&mut doc, "dashboard-needs-gateway", "once the agent answers");
        let waits = text(&doc, "dashboard-needs-gateway");
        assert!(waits.contains("The agent isn't answering") && !waits.contains("502"), "{waits}");

        up.store(true, Ordering::Relaxed);
        tap(&mut doc, "osom-reach-retry");
        let back = |doc: &dioxus_native::DioxusDocument| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().reach.peek().trouble().is_none());
        settle(&mut doc, Duration::from_secs(10), back);
        assert!(back(&doc), "the agent answers again");
        // Back, the window reads the space again: with no copy here, none.
        settle(&mut doc, Duration::from_secs(5), |doc| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().ws.peek().is_none()));
        show_space(&mut doc);
        wait_for(&mut doc, "dashboard-jobs", "day brief");
        assert!(!has(&doc, "dashboard-needs-gateway"));
    }

    #[test]
    fn the_dashboard_shows_a_spaces_jobs_and_what_a_run_and_a_conversation_did() {
        let gateway = gateway();
        let mut doc = dashboard(&gateway.url);

        // The space's jobs, not another agent's.
        wait_for(&mut doc, "dashboard-jobs", "day brief");
        let jobs = text(&doc, "dashboard-jobs");
        assert!(jobs.contains("osom-reminders home -1001") && jobs.contains("35 10 * * * · Europe/Paris"), "{jobs}");
        assert!(!jobs.contains("ced's backup"), "another agent's job: {jobs}");
        // Which job sends each reminder, and which no job sends.
        let reminders = text(&doc, "dashboard-reminders");
        assert!(reminders.contains("2 of 4 open sent by a job") && reminders.contains("Telegram · Car") && reminders.contains("WOF · Tyres"), "{reminders}");
        let unsent = &reminders[reminders.find("Not sent by any job").expect(&reminders)..];
        assert!(unsent.contains("Insurance"), "a paused job sends none: {unsent}");
        assert!(unsent.contains("Tax return") && unsent.contains("no topic"), "nor any job the reminder no topic owns: {unsent}");
        wait_for(&mut doc, "dashboard-conversations", "Osom · General");
        assert!(!text(&doc, "dashboard-conversations").contains("gw_x"), "another agent's conversation");

        // A job, its runs, and what a run did, step by step.
        tap(&mut doc, "dashboard-job-1");
        wait_for(&mut doc, "dashboard-runs", "WOF is due Friday");
        assert!(text(&doc, "dashboard-prompt").contains("`space/car/reminders.md`: `wof`, `tyres`"));
        assert!(text(&doc, "dashboard-job").contains("file_read, file_edit"));
        tap(&mut doc, "dashboard-run-0");
        wait_for(&mut doc, "dashboard-steps", "file_read");
        let steps = text(&doc, "dashboard-steps");
        assert!(steps.contains("Reading the reminders.") && steps.contains("space/car/reminders.md") && steps.contains("| wof | WOF |"), "{steps}");
        assert!(steps.contains("9 ms") && steps.contains("900 in · 20 out tokens"), "{steps}");

        // Back to the job, then the dashboard. A shell job's run has no steps
        // to read.
        tap(&mut doc, "pane-back");
        wait_for(&mut doc, "dashboard-runs", "delivered");
        tap(&mut doc, "pane-back");
        wait_for(&mut doc, "dashboard-job-2", "nightly backup");
        tap(&mut doc, "dashboard-job-2");
        wait_for(&mut doc, "dashboard-runs", "backed up 12 files");
        tap(&mut doc, "dashboard-run-0");
        wait_for(&mut doc, "dashboard-steps", "A shell command runs no agent turn");
        tap(&mut doc, "pane-back");
        wait_for(&mut doc, "dashboard-runs", "backed up");
        tap(&mut doc, "pane-back");

        // A conversation, as a transcript pane with what each answer took.
        wait_for(&mut doc, "dashboard-conversations", "Osom · General");
        tap(&mut doc, "dashboard-conversation-0");
        wait_for(&mut doc, "dashboard-unshown", "NO_REPLY");
        let shown = text(&doc, "dashboard-conversation");
        assert!(shown.contains("What's due?") && shown.contains("The WOF, on Friday.") && shown.contains("glob_search"), "{shown}");
        assert!(shown.contains("**/reminders.md"), "{shown}");
    }

    /// `cargo test -p osom topics_shots -- --ignored`: paints the dashboard,
    /// a job, a run and a conversation to `target/topics-shots/dashboard-*.png`.
    #[test]
    #[ignore = "writes screenshots"]
    fn topics_shots_dashboard() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().join("target/topics-shots");
        let gateway = gateway();
        let mut doc = dashboard(&gateway.url);
        let shot = |doc: &mut dioxus_native::DioxusDocument, name: &str, id: &str, needle: &str| {
            wait_for(doc, id, needle);
            margin_ui::testing::write_png(doc, dir.join(format!("dashboard-{name}.png")));
        };
        shot(&mut doc, "overview", "dashboard-conversations", "Osom · General");
        tap(&mut doc, "dashboard-job-1");
        shot(&mut doc, "job", "dashboard-runs", "delivered");
        tap(&mut doc, "dashboard-run-0");
        shot(&mut doc, "run", "dashboard-steps", "file_read");
        tap(&mut doc, "pane-back");
        wait_for(&mut doc, "dashboard-runs", "delivered");
        tap(&mut doc, "pane-back");
        wait_for(&mut doc, "dashboard-conversations", "Osom · General");
        tap(&mut doc, "dashboard-conversation-0");
        shot(&mut doc, "conversation", "dashboard-unshown", "NO_REPLY");
    }
}
