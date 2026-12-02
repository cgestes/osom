//! The reminder jobs osom-server keeps in ZeroClaw: one a day for each
//! chat a space's open reminders go to, posted by the space's bot.
//!
//! Which chat a reminder goes to is `osom_topics::Destinations`: its row's
//! `Deliver to`, its folder's chat (the README's "Reminders → chat" table,
//! else the channel map), a parent's, the space's default, the DM of the
//! person who connected the bot. Each job lists the rows it pings, so no
//! row is pinged twice or left out, and none of them names a bot by hand.
//! A job is the space's (`osom-reminders <space> <chat>`), so spaces that
//! share an agent never touch each other's.
//!
//! A space's jobs are checked after each commit that touches its README or
//! a `reminders.md` in it, and every space's every few minutes, so a new bot
//! or a newly linked chat needs nothing more. A job whose rows changed is
//! changed in place (`PATCH`); one that must post elsewhere is made again,
//! then the old one removed: a failure leaves the old one, and the next
//! round removes any extra copy. A job the user paused stays as it is, and
//! what Osom can't know this round (who a DM is, which bot is in a chat)
//! leaves the jobs that depend on it as they are.
//!
//! Once every open reminder of an agent's spaces has a job, the agent's
//! hand-written sweeps (`reminder-sweeper…`) are paused, and Osom notes
//! which (`[reminders] paused`). When it stops keeping an agent's jobs (it
//! is turned off, or the agent has no space left), it removes its jobs and
//! resumes those sweeps. A job that posts through a bot the agent hasn't
//! got is only said, with the command that changes it: Osom doesn't guess
//! at jobs it didn't make. Jobs written in ZeroClaw's `config.toml` come
//! back on each restart, so for those Osom only says what to change there.
//!
//! It keeps jobs only with `[reminders] enabled = true` in `server.toml`.
use super::*;
use crate::config::{RemindersConfig, ResolvedSpace, ServerConfig, SpaceConfig, Workspaces};
use crate::zeroclaw::read_token;
use osom_integrations::{TelegramChannel, sending_bot};
use osom_topics::{self as model, Destinations, REMINDER_SWEEPS, Session, bot_talked_in, private_chat_with, reminder_job, reminder_job_name};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path as FsPath, PathBuf};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

/// What a job's agent may use: read and edit the reminders pages.
const TOOLS: [&str; 3] = ["file_read", "file_edit", "glob_search"];
/// How often every space's jobs are checked.
const EVERY: Duration = Duration::from_secs(15 * 60);
/// How long a burst of commits is gathered into one round.
const SETTLE: Duration = Duration::from_secs(2);
/// What a job id is encoded as in a URL path: all but unreserved characters.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// What a space's jobs need to know of it.
pub(crate) struct SpaceFacts<'a> {
    pub id: &'a str,
    pub agent: &'a str,
    pub title: &'a str,
    /// The space's folder in the agent's workspace, with a trailing `/`
    /// (`space/`); empty when it is the workspace itself.
    pub root: String,
}

/// One job to keep: what it is called, when it runs, the chat it posts in
/// and what the agent is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Planned {
    pub name: String,
    pub schedule: String,
    pub to: String,
    pub prompt: String,
}

/// The minute of the hour a chat's pings go out: the same each day, spread
/// over the hour in five-minute steps, so chats don't all wait on the agent
/// at once (two chats may share one).
fn minute(chat: &str) -> u32 {
    let hash = chat.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    (hash % 12) * 5
}

/// The jobs a space needs, and the open reminders that can't have one yet.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    pub jobs: Vec<Planned>,
    /// Open reminders whose chat is unknown: the DM, while no one is.
    pub waiting: usize,
}

/// The jobs a space needs, from its README and its reminders pages (by
/// path in the space): one per chat its open reminders go to. `owner` is
/// the chat id of the person who connected the space's bot.
pub(crate) fn plan(space: &SpaceFacts, readme: &str, pages: &[(String, String)], owner: Option<&str>, at: &RemindersConfig) -> Plan {
    let destinations = Destinations::new(readme, owner);
    let mut waiting = 0;
    // chat → (its label, rows by page)
    let mut chats: BTreeMap<String, (String, BTreeMap<String, Vec<String>>)> = BTreeMap::new();
    for (path, text) in pages {
        for r in model::reminders_in(path, text).into_iter().filter(model::Reminder::open) {
            let to = destinations.deliver(model::reminder_folder(&r.source), &r.deliver_to);
            let Some(chat) = to.chat else {
                waiting += 1;
                continue;
            };
            let (_, rows) = chats.entry(chat).or_insert_with(|| (to.label, BTreeMap::new()));
            rows.entry(path.clone()).or_default().push(r.id);
        }
    }
    let jobs = chats
        .into_iter()
        .map(|(chat, (label, rows))| Planned {
            name: reminder_job_name(space.id, &chat),
            schedule: format!("{} {} * * *", minute(&chat), at.hour.min(23)),
            prompt: prompt(space, &label, model::is_dm(&chat), &rows, &at.timezone),
            to: chat,
        })
        .collect();
    Plan { jobs, waiting }
}

/// What the agent is asked each day for one chat.
fn prompt(space: &SpaceFacts, label: &str, dm: bool, rows: &BTreeMap<String, Vec<String>>, tz: &str) -> String {
    let root = if space.root.is_empty() { "the workspace" } else { space.root.as_str() };
    let list: Vec<String> = rows
        .iter()
        .map(|(path, ids)| {
            let ids: Vec<String> = ids.iter().map(|id| format!("`{id}`")).collect();
            format!("   - `{}{path}`: {}", space.root, ids.join(", "))
        })
        .collect();
    let (to, answer, everyone) = if dm {
        ("in this private chat", "sent to the person", "")
    } else {
        ("in this group", "posted to the group", " Anyone in the group can answer.")
    };
    let lines = [
        format!("You are {}, sending today's reminders of the {} space {to} ({label}).", space.agent, space.title),
        format!("1. Reminders live in each topic's `reminders.md` (\"Active items\" table) in your space, `{root}`. The osom-space skill (\"Reminders\") has the rules; follow it. Today's date is in your context ({tz})."),
        "2. Handle these rows only. Osom sends every other row to its own chat:".into(),
        list.join("\n"),
        "3. An item is DUE if Status is `pending` or `booked` AND `Next ping` <= today. Ignore `done` and `cancelled`.".into(),
        format!("4. If NOTHING is due: your ENTIRE final output must be the single token `NO_REPLY`. No explanation, no reasoning, no text before or after it (anything else gets {answer}). Do not edit any file."),
        format!("5. If items are due, write ONE short, warm Telegram message covering all of them. For each: what it is, the deadline, time left (flag clearly if overdue). For `booked` items, remind about the appointment tomorrow. For `pending` items, end with a gentle question: is it done or booked, and when should I ping again?{everyone} Max 1-2 emojis. Never mention tools, files, crons or your own reasoning."),
        "6. Then update each pinged row, in the file it is in: `Last ping` = today, `Next ping` = today + one third of the days left until the deadline (rounded, minimum 1 day, never after the deadline). If overdue: Next ping = today + 2 days, or today + 1 day if Recurrence is weekly or shorter. For `booked` items, after the day-before ping, set Next ping to `—`.".into(),
        "7. Don't run git: osom-server commits and pushes the space.".into(),
        "Your final output is exactly the message to send (or exactly NO_REPLY), nothing else.".into(),
    ];
    lines.join("\n")
}

/// The space's README and its reminders pages, read from its folder, but
/// not from the folders of the spaces inside it (`nested`). Any error but a
/// missing README fails: a README read as empty would send every reminder
/// to the DM.
fn read_space(dir: &FsPath, nested: &[PathBuf]) -> std::io::Result<(String, Vec<(String, String)>)> {
    fn walk(dir: &FsPath, at: &str, nested: &[PathBuf], out: &mut Vec<(String, String)>) -> std::io::Result<()> {
        let mut entries = std::fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || nested.iter().any(|n| *n == e.path()) {
                continue;
            }
            let path = if at.is_empty() { name.clone() } else { format!("{at}/{name}") };
            if e.file_type()?.is_dir() {
                walk(&e.path(), &path, nested, out)?;
            } else if model::is_reminders_page(&path) {
                out.push((path, std::fs::read_to_string(e.path())?));
            }
        }
        Ok(())
    }
    let readme = match std::fs::read_to_string(dir.join("README.md")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        read => read?,
    };
    let mut pages = Vec::new();
    walk(dir, "", nested, &mut pages)?;
    Ok((readme, pages))
}

/// What a round reads of ZeroClaw once, for every space it keeps.
struct Gateway {
    cfg: Value,
    registry: Value,
    cron: Value,
    /// `None` when they weren't read, or ZeroClaw couldn't say: then what
    /// depends on them stays as it is.
    sessions: Option<Vec<Session>>,
}

/// The space's bots, as Space settings lists them, with who connected each.
fn space_bots(gw: &Gateway, space: &SpaceConfig) -> Vec<TelegramChannel> {
    let mut bots = telegram::inventory(&gw.cfg, &space.agent, &gw.registry, &space.telegram_usernames);
    bot_api::note_owners(&mut bots, space);
    bots
}

/// Whether a space's jobs need ZeroClaw's sessions: its bot's owner is
/// known by username (their private chat with it), or it has several bots
/// (which one has talked in a private chat).
fn asks_sessions(bots: &[TelegramChannel]) -> bool {
    let owner = sending_bot(bots).and_then(TelegramChannel::owner);
    bots.iter().filter(|b| b.runs()).count() > 1 || owner.is_some_and(|o| !model::is_dm(o))
}

/// Read what `spaces` need of ZeroClaw, once.
async fn read_gateway(state: &AppState, token: &Token, spaces: &[&SpaceConfig]) -> ApiResult<Gateway> {
    let (cfg, registry, cron) = tokio::try_join!(
        gateway(state, token, Method::GET, "/api/config", None),
        gateway(state, token, Method::GET, "/api/channels", None),
        gateway(state, token, Method::GET, "/api/cron", None),
    )?;
    let mut gw = Gateway { cfg, registry, cron, sessions: None };
    if spaces.iter().any(|space| asks_sessions(&space_bots(&gw, space))) {
        let listed = gateway(state, token, Method::GET, "/api/sessions", None).await.ok();
        gw.sessions = listed.and_then(|l| serde_json::from_value(l["sessions"].clone()).ok());
    }
    Ok(gw)
}

/// What changed in ZeroClaw for one space, and what its plan said.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Done {
    pub made: Vec<String>,
    /// Jobs changed in place: their rows, hour, timezone or pause.
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    /// What Osom leaves to someone: a job on a bot the agent hasn't got, or
    /// one in ZeroClaw's `config.toml` to change there.
    pub left: Vec<String>,
    /// The space's jobs, and its open reminders that can't have one yet.
    pub jobs: usize,
    pub waiting: usize,
}

impl Done {
    fn changed(&self) -> bool {
        !self.made.is_empty() || !self.updated.is_empty() || !self.removed.is_empty()
    }
}

fn name(job: &Value) -> &str {
    job["name"].as_str().unwrap_or_default()
}

fn agent_jobs<'g>(gw: &'g Gateway, agent: &str) -> impl Iterator<Item = &'g Value> {
    gw.cron["jobs"].as_array().into_iter().flatten().filter(move |j| j["agent_alias"] == agent)
}

/// Whether a job is ZeroClaw's own copy of one in its `config.toml`: it
/// comes back on each restart, so Osom changes it only by saying how.
fn declared(job: &Value) -> bool {
    job["source"] == "declarative"
}

/// The space a job Osom made is for: `osom-reminders <space> <chat>`.
fn job_space(job: &Value) -> Option<&str> {
    reminder_job(name(job)).map(|(space, _)| space)
}

/// `/api/cron/<job's id>`.
fn job_path(job: &Value) -> Option<String> {
    Some(format!("/api/cron/{}", utf8_percent_encode(job["id"].as_str()?, SEGMENT)))
}

/// Remove `job` from ZeroClaw.
async fn remove(state: &AppState, token: &Token, job: &Value, done: &mut Done) -> ApiResult<()> {
    if let Some(path) = job_path(job) {
        gateway(state, token, Method::DELETE, &path, None).await?;
        done.removed.push(name(job).to_owned());
    }
    Ok(())
}

/// Pause or resume `job`.
async fn set_enabled(state: &AppState, token: &Token, job: &Value, enabled: bool, done: &mut Done) -> ApiResult<()> {
    if let Some(path) = job_path(job) {
        let change = json!({"agent": job["agent_alias"], "enabled": enabled});
        gateway(state, token, Method::PATCH, &path, Some(change)).await?;
        done.updated.push(name(job).to_owned());
    }
    Ok(())
}

/// The bot that posts in `chat`, of the space's bots ZeroClaw `runs`: in a
/// group, the first Telegram says is in it (`getChat`, with the tokens it
/// has); else the first that has talked there, as `sessions` say; else
/// `default`.
async fn bot_in<'b>(state: &AppState, chat: &str, runs: &[&'b TelegramChannel], tokens: &[(String, String)], sessions: Option<&[Session]>, default: &'b TelegramChannel) -> &'b TelegramChannel {
    if runs.len() < 2 {
        return default;
    }
    if chat.starts_with('-') {
        let group = chat.split(':').next().unwrap_or(chat);
        for bot in runs {
            let Some((_, token)) = tokens.iter().find(|(channel, _)| channel == bot.channel.as_str()) else { continue };
            if matches!(telegram_chats::get_chat(state, token, group).await, Ok(Some(_))) {
                return bot;
            }
        }
    }
    let talked = |b: &&&TelegramChannel| sessions.is_some_and(|s| bot_talked_in(s, b.channel.as_str(), chat));
    runs.iter().find(talked).copied().unwrap_or(default)
}

/// The folders of the spaces inside space `id`'s: its walk leaves them out.
fn nested_spaces(config: &ServerConfig, workspaces: &Workspaces, id: &str, dir: &FsPath) -> Vec<PathBuf> {
    config
        .spaces
        .keys()
        .filter(|other| other.as_str() != id)
        .filter_map(|other| ResolvedSpace::resolve(config, workspaces, other))
        .map(|other| other.dir)
        .filter(|other| other.starts_with(dir) && other.as_path() != dir)
        .collect()
}

/// Make space `id`'s jobs match what its pages say, as `token`, from what
/// the round read of ZeroClaw (`gw`).
async fn keep_space_with(state: &AppState, token: &Token, id: &str, gw: &Gateway) -> ApiResult<Done> {
    let config = state.config.get();
    let at = config.reminders.clone();
    let space = owner(&config, id)?;
    let Some(dir) = ResolvedSpace::resolve(&config, &state.workspaces, id).map(|s| s.dir) else { return Ok(Done::default()) };
    let agent = &gw.cfg["agents"][&space.agent];
    if !agent.is_object() || agent["enabled"] == false {
        return Err(fail(StatusCode::CONFLICT, "The space agent is unavailable in ZeroClaw."));
    }
    let bots = space_bots(gw, space);
    let Some(bot) = sending_bot(&bots) else { return Ok(Done::default()) };
    let runs: Vec<&TelegramChannel> = bots.iter().filter(|b| b.runs()).collect();
    let tokens = match runs.len() > 1 {
        true => bot_api::bot_tokens(&config.zeroclaw.dir(), &runs.iter().map(|b| b.channel.as_str()).collect::<Vec<_>>()),
        false => Vec::new(),
    };
    // The DM of whoever connected the bot: their ID, or the bot's private chat with them.
    let person = bot.owner().and_then(|o| match model::is_dm(o) {
        true => Some(o.to_owned()),
        false => gw.sessions.as_deref().and_then(|s| private_chat_with(s, bot.channel.as_str(), o)),
    });
    let path = space.path.trim_matches('/');
    let facts = SpaceFacts {
        id,
        agent: &space.agent,
        title: Some(space.title.trim()).filter(|t| !t.is_empty()).unwrap_or(id),
        root: if path.is_empty() || path == "." { String::new() } else { format!("{path}/") },
    };
    let nested = nested_spaces(&config, &state.workspaces, id, &dir);
    let unreadable = |e: String| fail(StatusCode::INTERNAL_SERVER_ERROR, format!("Could not read the space ({e})."));
    let (readme, pages) = tokio::task::spawn_blocking(move || read_space(&dir, &nested))
        .await
        .map_err(|e| unreadable(e.to_string()))?
        .map_err(|e| unreadable(e.to_string()))?;
    let plan = plan(&facts, &readme, &pages, person.as_deref(), &at);
    // Only this space's jobs, and none from ZeroClaw's config.toml.
    let mine: Vec<&Value> = agent_jobs(gw, &space.agent).filter(|j| !declared(j) && job_space(j) == Some(id)).collect();
    let running = |channel: &str| runs.iter().any(|b| b.channel.as_str() == channel);
    let mut done = Done { jobs: plan.jobs.len(), waiting: plan.waiting, ..Done::default() };
    for p in &plan.jobs {
        let named: Vec<&Value> = mine.iter().copied().filter(|j| name(j) == p.name).collect();
        // A job the user paused stays as it is.
        if named.iter().any(|j| j["enabled"] == false) {
            continue;
        }
        // The bot a job posts through stays while the space runs it: no guess moves it.
        let current = named.iter().filter(|j| j["delivery"]["to"] == p.to.as_str()).filter_map(|j| j["delivery"]["channel"].as_str()).find(|c| running(c));
        let channel = match current {
            Some(channel) => channel.to_owned(),
            None => bot_in(state, &p.to, &runs, &tokens, gw.sessions.as_deref(), bot).await.channel.to_string(),
        };
        let posts_there = |j: &Value| j["delivery"]["channel"] == channel.as_str() && j["delivery"]["to"] == p.to.as_str();
        let says = |j: &Value| {
            j["schedule"]["expr"] == p.schedule.as_str()
                && j["schedule"]["tz"] == at.timezone.as_str()
                // Compared trimmed, so a gateway that trims what it keeps doesn't get a change each round.
                && j["prompt"].as_str().map(str::trim) == Some(p.prompt.trim())
        };
        let kept = named.iter().position(|j| posts_there(j));
        match kept.map(|i| named[i]) {
            Some(job) if !says(job) => {
                let change = json!({"agent": space.agent, "prompt": p.prompt, "schedule": p.schedule, "tz": at.timezone});
                if let Some(path) = job_path(job) {
                    gateway(state, token, Method::PATCH, &path, Some(change)).await?;
                    done.updated.push(p.name.clone());
                }
            }
            Some(_) => {}
            None => {
                let body = json!({
                    "agent": space.agent,
                    "name": p.name,
                    "schedule": p.schedule,
                    "tz": at.timezone,
                    "job_type": "agent",
                    "prompt": p.prompt,
                    "delivery": {"mode": "announce", "channel": channel, "to": p.to, "best_effort": true},
                    "allowed_tools": TOOLS,
                    "uses_memory": true,
                });
                gateway(state, token, Method::POST, "/api/cron", Some(body)).await?;
                done.made.push(p.name.clone());
            }
        }
        // Every other copy goes: one that posted elsewhere, or one a failed round left.
        for (i, job) in named.iter().enumerate() {
            if Some(i) != kept {
                remove(state, token, job, &mut done).await?;
            }
        }
    }
    // Its jobs for chats none of its reminders go to any more. A paused one
    // stays, and so does a DM's while a reminder waits for its DM: that may
    // be the one this round couldn't name.
    for job in mine.iter().filter(|j| !plan.jobs.iter().any(|p| p.name == name(j))) {
        let dm = job["delivery"]["to"].as_str().is_some_and(model::is_dm);
        if job["enabled"] == false || (dm && plan.waiting > 0) {
            continue;
        }
        remove(state, token, job, &mut done).await?;
    }
    Ok(done)
}

/// Make space `id`'s jobs match what its pages say, as `token`.
#[cfg(test)]
pub(crate) async fn keep_space(state: &AppState, token: &Token, id: &str) -> ApiResult<Done> {
    let config = state.config.get();
    let gw = read_gateway(state, token, &[owner(&config, id)?]).await?;
    keep_space_with(state, token, id, &gw).await
}

/// After a round over all of `agent`'s spaces (`spaces`: each one's Done,
/// `None` when its round failed): pause the agent's sweeps once every open
/// reminder of its spaces has a job, and say which of its jobs post through
/// a bot it hasn't got (`bot`, its spaces' bot, is the one to use).
async fn keep_agent(state: &AppState, token: &Token, gw: &Gateway, agent: &str, spaces: &[Option<&Done>], bot: Option<&TelegramChannel>) -> ApiResult<Done> {
    let mut done = Done::default();
    let replaced = spaces.iter().all(|d| d.is_some_and(|d| d.waiting == 0)) && spaces.iter().flatten().any(|d| d.jobs > 0);
    let sweeps: Vec<&Value> = agent_jobs(gw, agent).filter(|j| name(j).starts_with(REMINDER_SWEEPS) && j["enabled"] != false).collect();
    if replaced {
        for job in &sweeps {
            if declared(job) {
                done.left.push(format!("{} is in ZeroClaw's config.toml: remove it there, osom-reminders jobs replace it", name(job)));
                continue;
            }
            set_enabled(state, token, job, false, &mut done).await?;
            let id = job["id"].as_str().unwrap_or_default().to_owned();
            state
                .config
                .update(|c| {
                    c.reminders.paused.entry(agent.to_owned()).or_default().insert(id);
                    Ok(())
                })
                .await
                .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
        }
    }
    let Some(bot) = bot else { return Ok(done) };
    let bots: Vec<&str> = gw.cfg["agents"][agent]["channels"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    for job in agent_jobs(gw, agent).filter(|j| j["enabled"] != false && job_space(j).is_none()) {
        let channel = job["delivery"]["channel"].as_str().unwrap_or_default();
        if job["delivery"]["mode"] != "announce" || !channel.starts_with("telegram.") || bots.contains(&channel) {
            continue;
        }
        let what = match name(job) {
            "" => format!("{} (no name)", job["id"].as_str().unwrap_or_default()),
            named => named.to_owned(),
        };
        let how = match declared(job) {
            true => format!("set its channel to {} in ZeroClaw's config.toml", bot.channel),
            false => format!("run `zeroclaw cron update {} -a {agent} --channel {}`", job["id"].as_str().unwrap_or_default(), bot.channel),
        };
        done.left.push(format!("{what} posts through {channel}, which {agent} hasn't got: {how}"));
    }
    Ok(done)
}

/// Stop keeping what Osom no longer keeps: its jobs for a space that isn't
/// one it keeps any more (archived, gone, or all of them when it is turned
/// off), and, for an agent none of whose spaces it keeps, the sweeps it
/// paused, which it resumes. `kept` is the spaces it keeps, with their
/// agents.
async fn let_go(state: &AppState, token: &Token, gw: &Gateway, kept: &BTreeMap<&str, &str>) -> ApiResult<Done> {
    let mut done = Done::default();
    let jobs = gw.cron["jobs"].as_array().into_iter().flatten();
    for job in jobs.filter(|j| !declared(j)) {
        let Some(space) = job_space(job) else { continue };
        if kept.get(space).is_none_or(|agent| job["agent_alias"] != *agent) {
            remove(state, token, job, &mut done).await?;
        }
    }
    let paused = state.config.get().reminders.paused.clone();
    for (agent, ids) in paused.iter().filter(|(agent, _)| !kept.values().any(|a| a == agent)) {
        for job in agent_jobs(gw, agent).filter(|j| j["id"].as_str().is_some_and(|id| ids.contains(id)) && j["enabled"] == false) {
            set_enabled(state, token, job, true, &mut done).await?;
        }
        state
            .config
            .update(|c| {
                c.reminders.paused.remove(agent);
                Ok(())
            })
            .await
            .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    }
    Ok(done)
}

/// Say what a round did for `who` (a space, an agent), and what it leaves
/// to someone, once (`said`).
fn report(who: &str, done: &Done, said: &mut BTreeSet<String>) {
    if done.changed() {
        eprintln!("osom-server: {who}: reminder jobs made {:?}, updated {:?}, removed {:?}", done.made, done.updated, done.removed);
    }
    for note in done.left.iter().filter(|n| said.insert(format!("{who}: {n}"))) {
        eprintln!("osom-server: {who}: job {note}");
    }
}

/// Keep the jobs, as `token`, reading ZeroClaw once: of the spaces in
/// `only`, or in a full round (`None`) of every space, then each agent's
/// sweeps, and let go of what Osom no longer keeps. What it leaves to
/// someone is said once (`said`).
pub(crate) async fn keep_all(state: &AppState, token: &Token, only: Option<&BTreeSet<String>>, said: &mut BTreeSet<String>) {
    let config = state.config.get();
    let on = config.reminders.enabled;
    // The spaces it keeps, with their agents.
    let kept: BTreeMap<&str, &str> = config.spaces.iter().filter(|(_, s)| on && s.enabled).map(|(id, s)| (id.as_str(), s.agent.as_str())).collect();
    let ids: Vec<&str> = kept.keys().copied().filter(|id| only.is_none_or(|o| o.contains(*id))).collect();
    // A full round runs even with nothing to keep: it lets go of what Osom kept before.
    if ids.is_empty() && only.is_some() {
        return;
    }
    let spaces: Vec<&SpaceConfig> = ids.iter().filter_map(|id| config.spaces.get(*id)).collect();
    let gw = match read_gateway(state, token, &spaces).await {
        Ok(gw) => gw,
        Err(e) => return eprintln!("osom-server: reminder jobs not kept: {}", telegram::error_text(e, "ZeroClaw didn't answer").await),
    };
    let mut rounds: BTreeMap<&str, Option<Done>> = BTreeMap::new();
    for id in &ids {
        match keep_space_with(state, token, id, &gw).await {
            Ok(done) => {
                report(&format!("space {id}"), &done, said);
                rounds.insert(id, Some(done));
            }
            Err(e) => {
                eprintln!("osom-server: space {id}: reminder jobs not kept: {}", telegram::error_text(e, "unknown error").await);
                rounds.insert(id, None);
            }
        }
    }
    // An agent's sweeps, and letting go, need every space's round.
    if only.is_some() {
        return;
    }
    let agents: BTreeSet<&str> = kept.values().copied().collect();
    for agent in agents {
        let of_agent: Vec<Option<&Done>> = kept.iter().filter(|(_, a)| **a == agent).map(|(id, _)| rounds.get(id).and_then(Option::as_ref)).collect();
        let bot = kept
            .iter()
            .find(|(_, a)| **a == agent)
            .and_then(|(id, _)| config.spaces.get(*id))
            .map(|space| space_bots(&gw, space))
            .and_then(|bots| sending_bot(&bots).cloned());
        match keep_agent(state, token, &gw, agent, &of_agent, bot.as_ref()).await {
            Ok(done) => report(&format!("agent {agent}"), &done, said),
            Err(e) => eprintln!("osom-server: agent {agent}: sweeps not kept: {}", telegram::error_text(e, "unknown error").await),
        }
    }
    match let_go(state, token, &gw, &kept).await {
        Ok(done) => report("reminders", &done, said),
        Err(e) => eprintln!("osom-server: reminder jobs not let go: {}", telegram::error_text(e, "unknown error").await),
    }
}

/// The spaces a commit touched what their jobs are made from: their root
/// README, or a reminders page in them. Space paths match in any case.
pub(crate) fn touched(config: &ServerConfig, workspaces: &Workspaces, event: &osom_spaces::Event) -> BTreeSet<String> {
    let real = |p: &FsPath| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let repo = real(&event.repo);
    config
        .spaces
        .keys()
        .filter_map(|id| {
            let space = ResolvedSpace::resolve(config, workspaces, id)?;
            let folder = real(&space.dir).strip_prefix(&repo).ok()?.to_string_lossy().replace('\\', "/");
            let inside = |p: &str| match folder.as_str() {
                "" => Some(p.to_owned()),
                folder => {
                    let at = format!("{folder}/");
                    p.get(..at.len()).filter(|head| head.eq_ignore_ascii_case(&at)).map(|_| p[at.len()..].to_owned())
                }
            };
            let feeds = |p: &String| inside(p).is_some_and(|p| p.eq_ignore_ascii_case("README.md") || model::is_reminders_page(&p.to_ascii_lowercase()));
            event.paths.iter().any(feeds).then(|| id.clone())
        })
        .collect()
}

/// Keep the jobs while the server runs: every space's now and every few
/// minutes, whatever commits come, and a space's after a commit touches its
/// README or a reminders page, a burst of commits at once. The server's own ZeroClaw
/// token, in `token_file`, is read each time, so a later `osom-server
/// pair` is enough.
pub async fn run(state: AppState, token_file: PathBuf) {
    let mut commits = state.bus.subscribe();
    let mut tick = tokio::time::interval(EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut said = BTreeSet::new();
    loop {
        // `None` keeps every space.
        let only: Option<BTreeSet<String>> = tokio::select! {
            _ = tick.tick() => None,
            event = commits.recv() => match event {
                Ok(first) => {
                    tokio::time::sleep(SETTLE).await;
                    let mut events = vec![first];
                    let mut lagged = false;
                    loop {
                        match commits.try_recv() {
                            Ok(e) => events.push(e),
                            Err(TryRecvError::Lagged(_)) => lagged = true,
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Closed) => return,
                        }
                    }
                    let config = state.config.get();
                    let spaces: BTreeSet<String> = events.iter().flat_map(|e| touched(&config, &state.workspaces, e)).collect();
                    match (lagged, spaces.is_empty()) {
                        (true, _) => None,
                        (false, true) => continue,
                        (false, false) => Some(spaces),
                    }
                }
                Err(RecvError::Lagged(_)) => None,
                Err(RecvError::Closed) => return,
            },
        };
        if let Some(token) = read_token(&token_file) {
            keep_all(&state, &Token(token), only.as_ref(), &mut said).await;
        }
        // Only a full round puts off the next: a commit's leaves it due.
        if only.is_none() {
            tick.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: &str = "| ID | What | Deadline | Status | Deliver to |\n|---|---|---|---|---|\n";

    fn facts() -> SpaceFacts<'static> {
        SpaceFacts { id: "family", agent: "tka", title: "Family", root: "space/".into() }
    }

    #[test]
    fn each_chat_gets_one_job_listing_the_rows_it_pings() {
        let readme = "| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram trips topic | -1005750174301:2 | `trips/` |\n";
        let pages = vec![
            ("trips/antalya/reminders.md".to_string(), format!("{ROWS}| trip-visa | Visa | 2026-12-10 | pending | |\n| trip-old | Old | 2026-01-01 | cancelled | |\n")),
            ("wedding/reminders.md".to_string(), format!("{ROWS}| wed-cake | Cake | 2027-01-10 | booked | |\n")),
        ];
        let at = RemindersConfig::default();
        let Plan { jobs, waiting } = plan(&facts(), readme, &pages, Some("1789202166"), &at);
        assert_eq!(waiting, 0);
        let names: Vec<&str> = jobs.iter().map(|j| j.name.as_str()).collect();
        assert_eq!(names, ["osom-reminders family -1005750174301:2", "osom-reminders family 1789202166"]);
        let trips = &jobs[0];
        assert_eq!(trips.to, "-1005750174301:2", "a forum topic keeps its thread");
        assert_eq!(trips.schedule, format!("{} 10 * * *", minute(&trips.to)));
        assert!(trips.prompt.contains("   - `space/trips/antalya/reminders.md`: `trip-visa`"), "{}", trips.prompt);
        assert!(!trips.prompt.contains("trip-old"));
        assert!(trips.prompt.contains("You are tka, sending today's reminders of the Family space in this group (Telegram trips topic)."));
        assert!(jobs[1].prompt.contains("in this private chat (Telegram DM)") && !jobs[1].prompt.contains("Anyone in the group"), "{}", jobs[1].prompt);

        // The app's dashboard reads which rows a job pings from its prompt.
        assert_eq!(model::pinged_rows(&trips.prompt), [("space/trips/antalya/reminders.md".to_string(), vec!["trip-visa".to_string()])]);

        let unknown = plan(&facts(), readme, &pages, None, &at);
        assert_eq!((unknown.jobs.len(), unknown.waiting), (1, 1), "no one known for the DM yet: its row waits, and says so");
        let later = RemindersConfig { hour: 8, ..at };
        assert!(plan(&facts(), readme, &pages, None, &later).jobs[0].schedule.ends_with(" 8 * * *"));
        assert!(!RemindersConfig::default().enabled, "off until a server turns it on");
    }

    #[test]
    fn a_space_doesnt_read_the_spaces_inside_it() {
        let dir = tempfile::tempdir().unwrap();
        for page in ["car/reminders.md", "work/reminders.md", "work/tax/reminders.md"] {
            std::fs::create_dir_all(dir.path().join(page).parent().unwrap()).unwrap();
            std::fs::write(dir.path().join(page), ROWS).unwrap();
        }
        let (_, pages) = read_space(dir.path(), &[dir.path().join("work/")]).unwrap();
        assert_eq!(pages.into_iter().map(|(p, _)| p).collect::<Vec<_>>(), ["car/reminders.md"]);
    }

    #[test]
    fn a_space_that_cant_be_read_fails_rather_than_reads_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_space(dir.path(), &[]).unwrap(), (String::new(), Vec::new()), "no README yet is an empty one");
        std::fs::create_dir(dir.path().join("README.md")).unwrap();
        assert!(read_space(dir.path(), &[]).is_err(), "a README that can't be read stops the round");
    }

    #[test]
    fn a_chats_minute_is_inside_the_hour() {
        for chat in ["-1001", "1789202166", "-1005750174301:2"] {
            assert!(minute(chat) < 60 && minute(chat) % 5 == 0);
        }
    }

    #[test]
    fn a_bot_whose_owner_is_known_by_username_or_one_of_several_asks_for_sessions() {
        let bot = |n: u64, people: &[&str]| TelegramChannel {
            people: people.iter().map(|p| p.to_string()).collect(),
            ..TelegramChannel::new(osom_integrations::TelegramChannelId::osom_bot(n))
        };
        assert!(!asks_sessions(&[bot(1, &["4242"])]));
        assert!(asks_sessions(&[bot(1, &["@cgestes"])]), "their private chat says who they are");
        assert!(asks_sessions(&[bot(1, &["4242"]), bot(2, &[])]), "which bot is in a chat");
    }
}
