//! The space's dashboard, for whoever develops Osom: what its agent is
//! scheduled to do (ZeroClaw's jobs), what each run did, which job sends
//! each reminder, the agent's recent conversations, and every step of a
//! turn, tool calls included, read from ZeroClaw's log
//! (`osom_topics::activity`). It reads the gateway when it opens and on
//! Refresh. A Mac and a browser have it in the sidebar; an iPhone doesn't.
use super::*;
use osom_topics::{CronJob, CronRun, JobKind, LoggedTurn, Session, Step};

/// What the dashboard shows: its overview, or one job, run or conversation.
#[derive(Clone, Debug, PartialEq)]
enum Focus {
    Overview,
    Job(CronJob),
    Run(CronJob, CronRun),
    Conversation { key: String, title: String },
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
/// A prompt, a command or an output: mono text that wraps.
const TEXT_BLOCK: &str = "m-0 py-3 px-3.5 overflow-x-auto border border-solid border-line rounded-md bg-wash text-ink font-mono text-small/[1.55] font-normal whitespace-pre-wrap [overflow-wrap:anywhere]";

/// The space the window shows, and the agents whose work it is.
#[derive(Clone, Debug, PartialEq)]
struct Whose {
    space: String,
    title: String,
    agent: String,
    reviewer: String,
}

impl Whose {
    fn of(ui: &Ui, live: &Live) -> Self {
        let e = &live.endpoints;
        Self { space: e.space.clone(), title: ui.active_space_title(), agent: e.agent.clone(), reviewer: e.comment_agent.clone() }
    }

    fn agents(&self) -> [&str; 2] {
        [&self.agent, &self.reviewer]
    }
}

fn not_connected() -> String {
    "Osom isn't connected to the gateway.".into()
}

/// `2026-12-02 11:35` in this device's time zone; the text as it is when
/// it isn't a time.
fn local(rfc3339: &str) -> String {
    match dates::parse_time(rfc3339) {
        Some(t) => dates::local_datetime(t, hub::local_tz_offset_secs(t)),
        None => rfc3339.to_string(),
    }
}

fn took(ms: u64) -> String {
    if ms >= 1000 { format!("{:.1} s", ms as f64 / 1000.0) } else { format!("{ms} ms") }
}

fn first_line(text: &str) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().to_string()
}

#[component]
pub(super) fn SpaceDashboard() -> Element {
    let ui = use_context::<Ui>();
    let focus = use_signal(|| Focus::Overview);
    let Some(live) = ui.live() else {
        return rsx! { div { class: EMPTY, "The dashboard reads the agent's jobs and log from the gateway. Connect to it first." } };
    };
    let whose = Whose::of(&ui, &live);
    match focus() {
        Focus::Overview => rsx! { Overview { whose, focus } },
        Focus::Job(job) => rsx! { JobPage { key: "{job.id}", job, focus } },
        Focus::Run(job, run) => rsx! { RunPage { key: "{job.id}/{run.id}", job, run, focus } },
        Focus::Conversation { key, title } => rsx! { ConversationPage { key: "{key}", session: key, title, focus } },
    }
}

// ── Overview ────────────────────────────────────────────────────────────────

#[component]
fn Overview(whose: Whose, focus: Signal<Focus>) -> Element {
    let ui = use_context::<Ui>();
    let mut reload = use_signal(|| 0_u32);
    let jobs = use_resource(move || {
        let live = ui.live();
        let _ = reload();
        async move { live.ok_or_else(not_connected)?.zc.cron_jobs().await }
    });
    let sessions = use_resource(move || {
        let live = ui.live();
        let _ = reload();
        async move { live.ok_or_else(not_connected)?.zc.sessions().await }
    });
    let mine: Option<Result<Vec<CronJob>, String>> = jobs.read().as_ref().map(|r| match r {
        Ok(all) => Ok(model::space_jobs(all, &whose.space, &whose.agents()).into_iter().cloned().collect()),
        Err(e) => Err(e.clone()),
    });
    let agent = whose.agent.clone();
    rsx! {
        div { class: CRUMB, "{whose.title}" }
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
                    CardTitle { text: "Scheduled jobs", icon: Icon::Clock, note: mine.as_ref().and_then(|m| m.as_ref().ok()).map(|m| m.len().to_string()) }
                    match mine.as_ref() {
                        None => rsx! { div { class: EMPTY_SMALL, "Reading the jobs…" } },
                        Some(Err(e)) => rsx! { Banner { text: e.clone(), tone: Tone::Alert } },
                        Some(Ok(jobs)) if jobs.is_empty() => rsx! { div { class: EMPTY_SMALL, "No job runs for @{agent}." } },
                        Some(Ok(jobs)) => rsx! {
                            Rows {
                                for (i, job) in jobs.iter().enumerate() {
                                    div { key: "{job.id}", id: "dashboard-job-{i}",
                                        JobRow { job: job.clone(), onclick: { let job = job.clone(); move |_| focus.set(Focus::Job(job.clone())) } }
                                    }
                                }
                            }
                        },
                    }
                }
                if let Some(Ok(jobs)) = mine.as_ref() {
                    Reminders { jobs: jobs.clone(), focus }
                }
            }
            div { class: "flex flex-col gap-3.5 min-w-0 flex-[1_1_0]",
                Card { id: "dashboard-conversations",
                    CardTitle { text: "Conversations", icon: Icon::Chat, note: "latest first" }
                    match sessions.read().as_ref() {
                        None => rsx! { div { class: EMPTY_SMALL, "Reading the conversations…" } },
                        Some(Err(e)) => rsx! { Banner { text: e.clone(), tone: Tone::Alert } },
                        Some(Ok(all)) => {
                            let shown = conversations(all, &whose.agents());
                            rsx! {
                                if shown.is_empty() { div { class: EMPTY_SMALL, "@{agent} has no conversation yet." } }
                                Rows {
                                    for (i, s) in shown.into_iter().enumerate() {
                                        ConversationRow { key: "{s.key()}", index: i, session: s.clone(), focus }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The agent's conversations that have messages, latest first.
fn conversations<'a>(all: &'a [Session], agents: &[&str]) -> Vec<&'a Session> {
    let mut out: Vec<&Session> = all
        .iter()
        .filter(|s| s.message_count > 0 && s.agent_alias.as_deref().is_some_and(|a| agents.contains(&a)))
        .collect();
    out.sort_by(|a, b| b.last_activity.cmp(&a.last_activity));
    out.truncate(CONVERSATIONS);
    out
}

#[component]
fn JobRow(job: CronJob, onclick: EventHandler<()>) -> Element {
    let glyph = match job.kind() {
        JobKind::Reminders { .. } => Icon::Calendar,
        JobKind::Sweep => Icon::Repeat,
        JobKind::Agent => Icon::Spark,
        JobKind::Shell => Icon::Code,
    };
    let next = match (job.enabled, job.next_run.as_deref()) {
        (false, _) => "paused".to_string(),
        (true, Some(at)) => format!("next {}", local(at)),
        (true, None) => "not scheduled".to_string(),
    };
    let last = match (job.last_run.as_deref(), job.last_status.as_deref()) {
        (Some(at), Some(status)) => format!("last {status} · {}", local(at)),
        (Some(at), None) => format!("last {}", local(at)),
        _ => "never ran".to_string(),
    };
    rsx! {
        Row { title: job.title(), snippet: Some(job.when()).filter(|w| !w.is_empty()), leading: rsx! { {ui::icon(glyph)} },
            sub: rsx! {
                SubItem { text: next, icon: Icon::Clock }
                SubItem { text: last, icon: if job.failed() { Icon::AlertTriangle } else { Icon::Check } }
                SubItem { text: job.posts_to(), icon: Icon::Send }
            },
            trailing: (job.agent_alias != "").then(|| format!("@{}", job.agent_alias)),
            onclick: move |_| onclick.call(()) }
    }
}

#[component]
fn ConversationRow(index: usize, session: Session, focus: Signal<Focus>) -> Element {
    let ui = use_context::<Ui>();
    let title = conversation_title(ui.ws.read().as_ref(), &session);
    let when = dates::parse_time(&session.last_activity).map(|t| calendar::ago(dates::now(), t)).unwrap_or_default();
    let key = session.key().to_string();
    rsx! {
        div { id: "dashboard-conversation-{index}",
            Row { title: title.clone(), trailing: when,
                sub: rsx! {
                    SubItem { text: key.clone() }
                    SubItem { text: format!("{} messages", session.message_count) }
                },
                onclick: move |_| focus.set(Focus::Conversation { key: key.clone(), title: title.clone() }) }
        }
    }
}

/// What a conversation is: the name the window gives its chat, else where it comes from.
fn conversation_title(ws: Option<&Workspace>, s: &Session) -> String {
    let key = s.key();
    if let Some(ws) = ws
        && let Some((t, th)) = ws.all().find_map(|t| t.threads.iter().find(|th| th.key == key).map(|th| (t, th)))
    {
        return format!("{} · {}", th.title, t.title);
    }
    if let Some(name) = s.name.as_deref().filter(|n| !n.trim().is_empty()) {
        return name.to_string();
    }
    match s.origin() {
        model::Origin::Topic(slug) => format!("Margin chat · {slug}"),
        model::Origin::General => "General chat".into(),
        model::Origin::Comment(_) => "Comment thread".into(),
        model::Origin::Telegram { chat, .. } => {
            let group = ws.and_then(|w| w.telegram_groups.iter().find(|g| g.chat_id == chat)).map(|g| g.label.clone());
            match group {
                Some(label) => label,
                None if chat.starts_with('-') => format!("Telegram group {chat}"),
                None => "Telegram DM".into(),
            }
        }
        model::Origin::Slack { channel, .. } => format!("Slack {channel}"),
        model::Origin::Gateway => "Dashboard chat".into(),
        model::Origin::Other => key.to_string(),
    }
}

/// Which job sends each open reminder of the space: osom-server's jobs list
/// the rows they ping in their prompts.
#[component]
fn Reminders(jobs: Vec<CronJob>, focus: Signal<Focus>) -> Element {
    let ui = use_context::<Ui>();
    let ws = ui.ws.read();
    let open: Vec<(Agenda, String)> = ws
        .as_ref()
        .map(|w| w.all().flat_map(|t| t.agenda.iter().filter(|a| a.primary).map(move |a| (a.clone(), t.title.clone()))).collect())
        .unwrap_or_default();
    let chats: Vec<(CronJob, String, Vec<String>)> = jobs
        .iter()
        .filter_map(|j| match j.kind() {
            JobKind::Reminders { chat, .. } => {
                let ids: Vec<String> = model::pinged_rows(j.prompt.as_deref().unwrap_or_default()).into_iter().flat_map(|(_, ids)| ids).collect();
                Some((j.clone(), chat_label(ws.as_ref(), &chat), ids))
            }
            _ => None,
        })
        .collect();
    let sent: BTreeSet<&str> = chats.iter().flat_map(|(_, _, ids)| ids.iter().map(String::as_str)).collect();
    let unsent: Vec<&(Agenda, String)> = open.iter().filter(|(a, _)| !sent.contains(a.tag.as_str())).collect();
    let title_of = |id: &str| open.iter().find(|(a, _)| a.tag == id).map_or_else(|| id.to_string(), |(a, _)| a.title.clone());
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
                for (i, (job, label, ids)) in chats.iter().enumerate() {
                    div { key: "{job.id}", id: "dashboard-reminder-job-{i}",
                        Row { title: label.clone(),
                            snippet: ids.iter().map(|id| title_of(id)).collect::<Vec<_>>().join(" · "),
                            leading: rsx! { {ui::icon(Icon::Send)} },
                            sub: rsx! {
                                SubItem { text: job.when(), icon: Icon::Clock }
                                SubItem { text: format!("{} rows", ids.len()) }
                                if job.failed() { SubItem { text: "last run failed", icon: Icon::AlertTriangle } }
                                if !job.enabled { SubItem { text: "paused" } }
                            },
                            onclick: { let job = job.clone(); move |_| focus.set(Focus::Job(job.clone())) } }
                    }
                }
            }
            if !unsent.is_empty() {
                div { class: "mt-3 mb-1 text-faint type-label uppercase", "Not sent by any job" }
                Rows {
                    for (a, topic) in unsent {
                        Row { key: "{a.tag}", title: a.title.clone(),
                            sub: rsx! {
                                SubItem { text: topic.clone(), icon: Icon::Folder }
                                SubItem { text: a.deliver_to.clone(), icon: Icon::Send }
                                SubItem { text: a.tag.clone() }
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

// ── A job, a run, a conversation ────────────────────────────────────────────

/// The bar above a job, a run or a conversation: back, what it is, its id.
#[component]
fn Bar(back: String, onback: EventHandler<()>, title: String, detail: String) -> Element {
    rsx! {
        div { class: PANEBAR,
            Button { id: "dashboard-back", label: format!("Back to {back}"), text: back, icon: Icon::Back, variant: Variant::Ghost,
                onclick: move |_| onback.call(()) }
            span { class: PANEBAR_CRUMB, "{title}" }
            span { class: "flex-auto" }
            span { class: "min-w-0 overflow-hidden text-faint type-mono-ui whitespace-nowrap text-ellipsis", "{detail}" }
        }
    }
}

/// Facts as label and value, one per line.
#[component]
fn Facts(rows: Vec<(&'static str, String)>) -> Element {
    rsx! {
        div { class: "flex flex-col gap-1.5",
            for (label, value) in rows {
                div { key: "{label}", class: "flex items-baseline gap-3 min-w-0",
                    span { class: "flex-none w-20 text-faint type-label uppercase", "{label}" }
                    span { class: "flex-auto min-w-0 text-ink text-body break-words", "{value}" }
                }
            }
        }
    }
}

fn job_facts(job: &CronJob) -> Vec<(&'static str, String)> {
    let kind = match job.kind() {
        JobKind::Reminders { chat, .. } => format!("osom-server's reminders for chat {chat}"),
        JobKind::Sweep => "the agent's own reminder sweep".into(),
        JobKind::Agent => "a prompt for the agent".into(),
        JobKind::Shell => "a shell command".into(),
    };
    let next = match (job.enabled, job.next_run.as_deref()) {
        (false, _) => "paused".to_string(),
        (true, Some(at)) => local(at),
        (true, None) => "not scheduled".into(),
    };
    let last = match (job.last_run.as_deref(), job.last_status.as_deref()) {
        (Some(at), Some(status)) => format!("{} · {status}", local(at)),
        (Some(at), None) => local(at),
        _ => "never".into(),
    };
    vec![
        ("What", kind),
        ("When", job.when()),
        ("Next", next),
        ("Last", last),
        ("Posts to", job.posts_to()),
        ("Agent", format!("@{}", job.agent_alias)),
        ("Tools", job.allowed_tools.as_ref().map_or_else(|| "all".into(), |t| t.join(", "))),
        ("Made", if job.declared() { "in ZeroClaw's config.toml: it comes back on each restart".into() } else { "through ZeroClaw's API".into() }),
        ("Id", job.id.clone()),
    ]
}

#[component]
fn JobPage(job: CronJob, focus: Signal<Focus>) -> Element {
    let ui = use_context::<Ui>();
    let id = job.id.clone();
    let runs = use_resource(move || {
        let live = ui.live();
        let id = id.clone();
        async move { live.ok_or_else(not_connected)?.zc.cron_runs(&id, RUNS).await }
    });
    let what = if job.job_type == "shell" { job.command.clone() } else { job.prompt.clone().unwrap_or_default() };
    rsx! {
        Bar { back: "Dashboard", onback: move |_| focus.set(Focus::Overview), title: job.title(), detail: job.id.clone() }
        div { class: "flex flex-col gap-3.5 max-w-[860px] pt-3.5",
            Card { id: "dashboard-job",
                CardTitle { text: "Job", icon: Icon::Clock }
                Facts { rows: job_facts(&job) }
            }
            Card {
                CardTitle { text: if job.job_type == "shell" { "Command" } else { "Prompt" }, icon: Icon::Spark, note: "as the job has it now" }
                pre { id: "dashboard-prompt", class: TEXT_BLOCK, "{what}" }
            }
            Card { id: "dashboard-runs",
                CardTitle { text: "Runs", icon: Icon::Repeat, note: "latest first" }
                match runs.read().as_ref() {
                    None => rsx! { div { class: EMPTY_SMALL, "Reading the runs…" } },
                    Some(Err(e)) => rsx! { Banner { text: e.clone(), tone: Tone::Alert } },
                    Some(Ok(runs)) if runs.is_empty() => rsx! { div { class: EMPTY_SMALL, "It hasn't run yet." } },
                    Some(Ok(runs)) => rsx! {
                        Rows {
                            for (i, run) in runs.iter().enumerate() {
                                div { key: "{run.id}", id: "dashboard-run-{i}",
                                    RunRow { run: run.clone(), onclick: { let (job, run) = (job.clone(), run.clone()); move |_| focus.set(Focus::Run(job.clone(), run.clone())) } }
                                }
                            }
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn RunRow(run: CronRun, onclick: EventHandler<()>) -> Element {
    let output = first_line(run.output.as_deref().unwrap_or_default());
    rsx! {
        Row { title: local(&run.started_at),
            snippet: (!output.is_empty()).then_some(output),
            leading: rsx! { Badge { text: run.status.clone(), tone: if run.ok() { Tone::Ok } else { Tone::Alert } } },
            sub: rsx! {
                if let Some(ms) = run.duration_ms { SubItem { text: took(ms), icon: Icon::Clock } }
                if let Some(d) = run.delivery.as_deref() { SubItem { text: d.replace('_', " "), icon: Icon::Send } }
            },
            onclick: move |_| onclick.call(()) }
    }
}

#[component]
fn RunPage(job: CronJob, run: CronRun, focus: Signal<Focus>) -> Element {
    let ui = use_context::<Ui>();
    let (job_id, window) = (job.id.clone(), run.log_window());
    let steps = use_resource(move || {
        let live = ui.live();
        let (job_id, window) = (job_id.clone(), window.clone());
        async move {
            let zc = live.ok_or_else(not_connected)?.zc;
            let (since, until) = window.ok_or("This run's times can't be read.")?;
            let page = zc.log(("cron_job_id", &job_id), Some((&since, &until)), RUN_ENTRIES).await?;
            Ok::<_, String>((model::logged_turns(&page.events), page.persistence_enabled))
        }
    });
    let output = run.output.clone().filter(|o| !o.trim().is_empty());
    let facts = vec![
        ("Status", run.status.clone()),
        ("Started", local(&run.started_at)),
        ("Took", run.duration_ms.map(took).unwrap_or_default()),
        ("Posted", run.delivery.as_deref().unwrap_or("—").replace('_', " ")),
    ];
    let back = job.title();
    rsx! {
        Bar { back, onback: { let job = job.clone(); move |_| focus.set(Focus::Job(job.clone())) },
            title: format!("Run of {}", local(&run.started_at)), detail: format!("run {}", run.id) }
        div { class: "flex flex-col gap-3.5 max-w-[860px] pt-3.5",
            Card { Facts { rows: facts } }
            Card {
                CardTitle { text: "Output", icon: Icon::Send, note: "what it answered, or why it failed" }
                match output {
                    Some(o) => rsx! { pre { id: "dashboard-output", class: TEXT_BLOCK, "{o}" } },
                    None => rsx! { div { class: EMPTY_SMALL, "No output." } },
                }
            }
            Card { id: "dashboard-steps",
                CardTitle { text: "Steps", icon: Icon::Spark, note: "from ZeroClaw's log" }
                match steps.read().as_ref() {
                    None => rsx! { div { class: EMPTY_SMALL, "Reading ZeroClaw's log…" } },
                    Some(Err(e)) => rsx! { Banner { text: e.clone(), tone: Tone::Alert } },
                    Some(Ok((turns, saved))) => {
                        let turns: Vec<LoggedTurn> = model::run_turns(turns, &run).into_iter().cloned().collect();
                        rsx! {
                            if turns.is_empty() { div { class: EMPTY_SMALL, {no_steps(*saved)} } }
                            for turn in turns { TurnSteps { key: "{turn.id}", turn, answer: true } }
                        }
                    }
                }
            }
        }
    }
}

/// Why the log has no steps for a run or a conversation.
fn no_steps(saved: bool) -> String {
    if saved {
        "ZeroClaw's log no longer has these steps: it keeps its latest entries only (log_persistence under [observability] in its config.toml).".into()
    } else {
        "ZeroClaw doesn't save its log, so only what happened since it started is there.".into()
    }
}

#[component]
fn ConversationPage(session: String, title: String, focus: Signal<Focus>) -> Element {
    let ui = use_context::<Ui>();
    let key = session.clone();
    let data = use_resource(move || {
        let live = ui.live();
        let key = key.clone();
        async move {
            let zc = live.ok_or_else(not_connected)?.zc;
            let lines = model::transcript(&zc.messages(&key).await?);
            let page = zc.log(("session_key", &key), None, CONVERSATION_ENTRIES).await?;
            Ok::<_, String>((lines, model::logged_turns(&page.events), page.at_end, page.persistence_enabled))
        }
    });
    rsx! {
        Bar { back: "Dashboard", onback: move |_| focus.set(Focus::Overview), title, detail: session.clone() }
        div { id: "dashboard-conversation", class: "flex flex-col gap-3.5 max-w-[860px] pt-3.5",
            match data.read().as_ref() {
                None => rsx! { div { class: EMPTY_SMALL, "Reading the conversation and ZeroClaw's log…" } },
                Some(Err(e)) => rsx! { Banner { text: e.clone(), tone: Tone::Alert } },
                Some(Ok((lines, turns, at_end, saved))) => {
                    let (wrote, left) = model::match_turns(lines, turns);
                    rsx! {
                        if lines.is_empty() { div { class: EMPTY, "No saved messages." } }
                        if !lines.is_empty() && turns.is_empty() { div { class: EMPTY_SMALL, {no_steps(*saved)} } }
                        for (i, line) in lines.iter().enumerate() {
                            {
                                let at = display_at(line);
                                rsx! {
                                    Message { key: "{i}", author: if line.from_user { "user" } else { "agent" }, body: line.text.clone(), ai: !line.from_user,
                                        at: (!at.is_empty()).then_some(at), style: MessageStyle::Card,
                                        rich: rsx! { MarkdownView { text: line.text.clone(), compact: true } },
                                        if let Some(t) = wrote[i] { TurnSteps { turn: turns[t].clone() } }
                                    }
                                }
                            }
                        }
                        if !left.is_empty() {
                            Card { id: "dashboard-unshown",
                                CardTitle { text: "Turns not in the conversation", icon: Icon::Info, note: "a silent answer, or a turn the saved conversation dropped" }
                                for t in left { TurnSteps { key: "{turns[t].id}", turn: turns[t].clone(), answer: true } }
                            }
                        }
                        if !*at_end { div { class: "text-faint text-small", "Older steps are further back in ZeroClaw's log than the dashboard reads." } }
                    }
                }
            }
        }
    }
}

/// When a turn ran, on what model, and what it cost in tokens.
fn turn_meta(t: &LoggedTurn) -> String {
    let mut parts = vec![local(&t.started)];
    if let Some(model) = &t.model {
        parts.push(model.clone());
    }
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
/// `answer` (a run's, or a turn no line of the conversation shows).
#[component]
fn TurnSteps(turn: LoggedTurn, #[props(default)] answer: bool) -> Element {
    let meta = turn_meta(&turn);
    rsx! {
        div { class: "dashboard-turn flex flex-col gap-2 mt-2 pt-2 border-0 border-t border-dashed border-line",
            div { class: "text-faint type-mono-ui", "{meta}" }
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
         "job_type":"agent","command":"","prompt":"You are family, sending today's reminders.\n   - `space/car/reminders.md`: `wof`, `tyres`","agent_alias":"family","enabled":true,
         "delivery":{"mode":"announce","channel":"telegram.home","to":"-1001"},"source":"imperative","allowed_tools":["file_read","file_edit"],
         "next_run":"2026-12-03T09:35:00Z","last_run":"2026-12-02T09:35:00Z","last_status":"ok","last_output":"WOF is due Friday 🚗"},
        {"id":"brief","name":"day brief","job_type":"agent","prompt":"Write the day's brief.","agent_alias":"family","enabled":true,"next_run":"2026-12-03T06:00:00Z","delivery":{"mode":"none"}},
        {"id":"theirs","name":"ced's backup","job_type":"shell","command":"backup.sh","agent_alias":"ced","enabled":true}
    ]}"##;

    const RUNS: &str = r##"{"runs":[{"id":7,"job_id":"r-home","started_at":"2026-12-02T09:35:00.100000+00:00","finished_at":"2026-12-02T09:35:04.500000+00:00",
        "duration_ms":4400,"status":"ok","output":"WOF is due Friday 🚗","delivery":"delivered"}]}"##;

    /// Newest first, as `GET /api/logs` answers: the run's turn, and one of the day before.
    const RUN_LOG: &str = r##"{"events":[
        {"id":"5","@timestamp":"2026-12-02T09:35:04.400Z","severity_text":"INFO","message":"turn_final_response","zeroclaw":{"agent_alias":"family","cron_job_id":"r-home"},"attributes":{"text":"WOF is due Friday 🚗","trace_id":"run"}},
        {"id":"4","@timestamp":"2026-12-02T09:35:03.000Z","severity_text":"INFO","message":"tool_call_result","zeroclaw":{"agent_alias":"family","cron_job_id":"r-home","duration_ms":9},"attributes":{"tool":"file_read","output":"| wof | WOF | 2026-12-05 | pending |","trace_id":"run"}},
        {"id":"3","@timestamp":"2026-12-02T09:35:02.000Z","severity_text":"INFO","message":"tool_call_start","zeroclaw":{"agent_alias":"family","cron_job_id":"r-home"},"attributes":{"tool":"file_read","arguments":"{\"path\":\"space/car/reminders.md\"}","trace_id":"run"}},
        {"id":"2","@timestamp":"2026-12-02T09:35:01.000Z","severity_text":"INFO","message":"llm_response","zeroclaw":{"agent_alias":"family","cron_job_id":"r-home"},"attributes":{"raw_response":"Reading the reminders.","parsed_tool_calls":1,"input_tokens":900,"output_tokens":20,"model":"claude","trace_id":"run"}},
        {"id":"1","@timestamp":"2026-12-01T09:35:01.000Z","severity_text":"INFO","message":"turn_final_response","zeroclaw":{"agent_alias":"family","cron_job_id":"r-home"},"attributes":{"text":"NO_REPLY","trace_id":"yesterday"}}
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
                ("GET", "/api/cron") => JOBS,
                ("GET", "/api/cron/r-home/runs?limit=50") => RUNS,
                ("GET", "/api/sessions") => SESSIONS,
                ("GET", "/api/sessions/gw_margin-general/messages") => MESSAGES,
                ("GET", t) if t.starts_with("/api/logs?") && t.contains("&cron_job_id=r-home&since_ts=") => RUN_LOG,
                ("GET", t) if t.starts_with("/api/logs?") && t.contains("&session_key=gw_margin-general") => CHAT_LOG,
                _ => return ("404 Not Found", format!(r#"{{"error":"no {target}"}}"#)),
            };
            ("200 OK", body.to_string())
        })
    }

    fn agenda(title: &str, tag: &str, deliver_to: &str) -> Agenda {
        Agenda { title: title.into(), tag: tag.into(), deliver_to: deliver_to.into(), primary: true, ..Default::default() }
    }

    /// The window on the dashboard of the space `home`, whose agent is `family`.
    fn dashboard(url: &str) -> dioxus_native::DioxusDocument {
        let mut doc = window(Start::new(Some("dashboard"), None, None), (1320, 900));
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.error.set(None);
            ui.live.set(Some(Live {
                endpoints: Endpoints { comment_agent: "scribe_family".into(), ..Endpoints::new("home", url, "family") },
                space: None,
                zc: Arc::new(hub::ZeroClaw::new(url, Some("test-token".into()))),
            }));
        });
        // The window reads the space when it opens: with no copy of it here,
        // it shows none. Let it, before showing the workspace below.
        render(&mut doc);
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.ws.set(Some(Workspace {
                topics: vec![TopicView {
                    id: "car".into(),
                    title: "Car".into(),
                    agenda: vec![agenda("WOF", "wof", "Telegram · Car"), agenda("Tyres", "tyres", "Telegram · Car"), agenda("Insurance", "insurance", "Telegram DM")],
                    ..Default::default()
                }],
                reminder_choices: vec![model::ChatChoice { label: "Telegram · Car".into(), chat: "-1001".into() }],
                ..Default::default()
            }));
        });
        render(&mut doc);
        doc
    }

    fn wait_for(doc: &mut dioxus_native::DioxusDocument, id: &str, needle: &str) {
        settle(doc, Duration::from_secs(10), |doc| doc.inner.borrow().get_element_by_id(id).is_some() && text(doc, id).contains(needle));
        render(doc);
        assert!(text(doc, id).contains(needle), "{id}: {}", text(doc, id));
    }

    #[test]
    fn the_dashboard_shows_a_spaces_jobs_and_what_a_run_and_a_conversation_did() {
        let gateway = gateway();
        let mut doc = dashboard(&gateway.url);

        // The space's jobs, not another agent's.
        wait_for(&mut doc, "dashboard-jobs", "day brief");
        let jobs = text(&doc, "dashboard-jobs");
        assert!(jobs.contains("osom-reminders home -1001") && jobs.contains("35 10 * * * · Europe/Paris"), "{jobs}");
        assert!(!jobs.contains("backup"), "{jobs}");
        // Which job sends each reminder, and which no job sends.
        let reminders = text(&doc, "dashboard-reminders");
        assert!(reminders.contains("2 of 3 open sent by a job") && reminders.contains("Telegram · Car") && reminders.contains("WOF · Tyres"), "{reminders}");
        assert!(reminders.contains("Not sent by any job") && reminders.contains("Insurance"), "{reminders}");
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
        assert!(!steps.contains("NO_REPLY"), "the day before's run is another run: {steps}");

        // Back to the job, then the dashboard; a conversation and what each answer took.
        tap(&mut doc, "dashboard-back");
        wait_for(&mut doc, "dashboard-runs", "delivered");
        tap(&mut doc, "dashboard-back");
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
        tap(&mut doc, "dashboard-back");
        wait_for(&mut doc, "dashboard-runs", "delivered");
        tap(&mut doc, "dashboard-back");
        wait_for(&mut doc, "dashboard-conversations", "Osom · General");
        tap(&mut doc, "dashboard-conversation-0");
        shot(&mut doc, "conversation", "dashboard-unshown", "NO_REPLY");
    }
}
