//! The reminder jobs osom-server keeps in ZeroClaw: one a day for each
//! chat a space's open reminders go to, posted by the space's bot.
//!
//! Which chat a reminder goes to is `osom_topics::Destinations`: its row's
//! `Deliver to`, its folder's chat (the README's "Reminders → chat" table,
//! else the channel map), a parent's, the space's default, the DM of the
//! person who connected the bot. Each job lists the rows it pings, so no
//! row is pinged twice or left out, and none of them names a bot by hand:
//! a job takes the space's bot as it is when the job is made.
//!
//! A space's jobs are made again after each commit that touches its README
//! or a `reminders.md` in it, and every space's every few minutes, so a new
//! bot or a newly linked chat needs nothing more. A job whose rows changed
//! is changed in place (`PATCH`); one that must post elsewhere is made
//! again, then the old one removed: a failure leaves the old one, and the
//! next round removes any extra copy. A job the user paused stays as it is. Once
//! every open reminder has a job, the hand-written sweeps they replace
//! (`reminder-sweeper…`) go, and the agent's other jobs that post through a
//! bot it no longer has post through its bot instead. Jobs written in
//! ZeroClaw's `config.toml` come back on each restart, so Osom only says
//! what to change there.
//!
//! It runs only with `[reminders] enabled = true` in `server.toml`.
use super::*;
use crate::config::{RemindersConfig, ResolvedSpace, SpaceConfig};
use crate::zeroclaw::read_token;
use osom_integrations::{TelegramChannel, sending_bot};
use osom_topics::{self as model, Destinations, Session, bot_talked_in, private_chat_with};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path as FsPath, PathBuf};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

/// What the jobs Osom keeps are called: `osom-reminders <chat id>`.
const PREFIX: &str = "osom-reminders ";
/// The hand-written sweeps the jobs replace.
const LEGACY: &str = "reminder-sweeper";
/// What a job's agent may use: read and edit the reminders pages.
const TOOLS: [&str; 3] = ["file_read", "file_edit", "glob_search"];
/// How often the jobs are checked when no commit asked.
const EVERY: Duration = Duration::from_secs(15 * 60);
/// How long a burst of commits is gathered into one round.
const SETTLE: Duration = Duration::from_secs(2);
/// What a job id is encoded as in a URL path: all but unreserved characters.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// What a space's jobs need to know of it.
pub(crate) struct SpaceFacts<'a> {
    pub agent: &'a str,
    pub title: &'a str,
    /// The space's folder in the agent's workspace, with a trailing `/`
    /// (`space/`); empty when it is the workspace itself.
    pub root: String,
}

/// One job to keep: when it runs, the chat it posts in and what the agent
/// is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Planned {
    pub schedule: String,
    pub to: String,
    pub prompt: String,
}

impl Planned {
    /// What it is called: `osom-reminders <chat id>`.
    pub fn name(&self) -> String {
        format!("{PREFIX}{}", self.to)
    }
}

/// The minute of the hour a chat's pings go out: the same each day, spread
/// over the hour so chats don't all wait on the agent at once.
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

/// The space's README and its reminders pages, read from its folder. Any
/// error but a missing README fails: a README read as empty would send
/// every reminder to the DM.
fn read_space(dir: &FsPath) -> std::io::Result<(String, Vec<(String, String)>)> {
    fn walk(dir: &FsPath, at: &str, out: &mut Vec<(String, String)>) -> std::io::Result<()> {
        let mut entries = std::fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = if at.is_empty() { name.clone() } else { format!("{at}/{name}") };
            if e.file_type()?.is_dir() {
                walk(&e.path(), &path, out)?;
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
    walk(dir, "", &mut pages)?;
    Ok((readme, pages))
}

/// What a round reads of ZeroClaw once, for every space it keeps.
struct Gateway {
    cfg: Value,
    registry: Value,
    cron: Value,
    /// Read only when a space needs them: unknown when ZeroClaw can't say.
    sessions: Vec<Session>,
}

/// The space's bots, as Space settings lists them, with who connected each.
fn space_bots(gw: &Gateway, space: &SpaceConfig) -> Vec<TelegramChannel> {
    let mut bots = telegram::inventory(&gw.cfg, &space.agent, &gw.registry, &space.telegram_usernames);
    bot_api::note_owners(&mut bots, space);
    bots
}

/// Whether a space's jobs need ZeroClaw's sessions: it has several bots
/// (which one is in a chat), or its bot's owner is known by username
/// (their private chat with it).
fn asks_sessions(bots: &[TelegramChannel]) -> bool {
    let owner = sending_bot(bots).and_then(TelegramChannel::owner);
    bots.iter().filter(|b| b.runs()).count() > 1 || owner.is_some_and(|o| !model::is_dm(o))
}

/// Read what spaces `ids` need of ZeroClaw, once.
async fn read_gateway(state: &AppState, token: &Token, ids: &[&str]) -> ApiResult<Gateway> {
    let (cfg, registry, cron) = tokio::try_join!(
        gateway(state, token, Method::GET, "/api/config", None),
        gateway(state, token, Method::GET, "/api/channels", None),
        gateway(state, token, Method::GET, "/api/cron", None),
    )?;
    let mut gw = Gateway { cfg, registry, cron, sessions: Vec::new() };
    let config = state.config.get();
    if ids.iter().filter_map(|id| config.spaces.get(*id)).any(|space| asks_sessions(&space_bots(&gw, space))) {
        let listed = gateway(state, token, Method::GET, "/api/sessions", None).await.unwrap_or_default();
        gw.sessions = serde_json::from_value(listed["sessions"].clone()).unwrap_or_default();
    }
    Ok(gw)
}

/// What changed in ZeroClaw for one space.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Done {
    pub made: Vec<String>,
    /// Jobs changed in place: their rows, hour or timezone.
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    /// What Osom leaves to someone: a job it can't remake, or one in
    /// ZeroClaw's `config.toml` to change there.
    pub left: Vec<String>,
}

fn name(job: &Value) -> &str {
    job["name"].as_str().unwrap_or_default()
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

/// The body that makes job `job` again, posting through `channel`.
fn remade(job: &Value, channel: &str) -> Option<Value> {
    let schedule = &job["schedule"];
    (schedule["kind"] == "cron").then_some(())?;
    let mut delivery = job["delivery"].clone();
    delivery["channel"] = json!(channel);
    Some(json!({
        "agent": job["agent_alias"],
        "name": job["name"],
        "schedule": schedule["expr"],
        "tz": schedule["tz"],
        "job_type": job["job_type"],
        "command": job["command"],
        "prompt": job["prompt"],
        "delivery": delivery,
        "session_target": job["session_target"],
        "model": job["model"],
        "allowed_tools": job["allowed_tools"],
        "uses_memory": job["uses_memory"],
    }))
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
    // The DM of whoever connected the bot: their ID, or the bot's private chat with them.
    let person = bot.owner().and_then(|o| match model::is_dm(o) {
        true => Some(o.to_owned()),
        false => private_chat_with(&gw.sessions, bot.channel.as_str(), o),
    });
    // The bot that posts in a chat: in a space with several, one that has talked there.
    let bot_for = |chat: &str| {
        let talked = |b: &&&TelegramChannel| bot_talked_in(&gw.sessions, b.channel.as_str(), chat);
        runs.iter().find(|b| runs.len() > 1 && talked(b)).copied().unwrap_or(bot)
    };
    let path = space.path.trim_matches('/');
    let facts = SpaceFacts {
        agent: &space.agent,
        title: Some(space.title.trim()).filter(|t| !t.is_empty()).unwrap_or(id),
        root: if path.is_empty() || path == "." { String::new() } else { format!("{path}/") },
    };
    let unreadable = |e: String| fail(StatusCode::INTERNAL_SERVER_ERROR, format!("Could not read the space ({e})."));
    let (readme, pages) = tokio::task::spawn_blocking(move || read_space(&dir))
        .await
        .map_err(|e| unreadable(e.to_string()))?
        .map_err(|e| unreadable(e.to_string()))?;
    let plan = plan(&facts, &readme, &pages, person.as_deref(), &at);
    let agents: Vec<&Value> = gw.cron["jobs"].as_array().into_iter().flatten().filter(|j| j["agent_alias"] == space.agent.as_str()).collect();
    // A job in ZeroClaw's config.toml comes back on each restart: Osom changes only the others.
    let (jobs, declared): (Vec<&Value>, Vec<&Value>) = agents.into_iter().partition(|j| j["source"] != "declarative");
    let ours = |channel: &str| bots.iter().any(|b| b.channel.as_str() == channel);
    let stale = |j: &Value| {
        let channel = j["delivery"]["channel"].as_str().unwrap_or_default();
        j["delivery"]["mode"] == "announce" && channel.starts_with("telegram.") && !ours(channel) && j["enabled"] != false
    };
    let mut done = Done::default();
    for p in &plan.jobs {
        let job_name = p.name();
        let named: Vec<&Value> = jobs.iter().copied().filter(|j| name(j) == job_name).collect();
        // A job the user paused stays as it is.
        if named.iter().any(|j| j["enabled"] == false) {
            continue;
        }
        let channel = bot_for(&p.to).channel.as_str();
        let posts_there = |j: &Value| j["delivery"]["channel"] == channel && j["delivery"]["to"] == p.to.as_str();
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
                    done.updated.push(job_name.clone());
                }
            }
            Some(_) => {}
            None => {
                let body = json!({
                    "agent": space.agent,
                    "name": job_name,
                    "schedule": p.schedule,
                    "tz": at.timezone,
                    "job_type": "agent",
                    "prompt": p.prompt,
                    "delivery": {"mode": "announce", "channel": channel, "to": p.to, "best_effort": true},
                    "allowed_tools": TOOLS,
                    "uses_memory": true,
                });
                gateway(state, token, Method::POST, "/api/cron", Some(body)).await?;
                done.made.push(job_name.clone());
            }
        }
        // Every other copy goes: one that posted elsewhere, or one a failed round left.
        for (i, job) in named.iter().enumerate() {
            if Some(i) != kept {
                remove(state, token, job, &mut done).await?;
            }
        }
    }
    // Jobs Osom made for chats no reminder goes to any more.
    for job in jobs.iter().filter(|j| name(j).starts_with(PREFIX) && !plan.jobs.iter().any(|p| p.name() == name(j))) {
        remove(state, token, job, &mut done).await?;
    }
    // The sweeps they replace, once every open reminder has a job.
    let replaced = !plan.jobs.is_empty() && plan.waiting == 0;
    if replaced {
        for job in jobs.iter().filter(|j| name(j).starts_with(LEGACY)) {
            remove(state, token, job, &mut done).await?;
        }
    }
    // A job that posts through a bot the agent no longer has posts through one of its bots.
    for job in jobs.iter().copied().filter(|j| !name(j).starts_with(PREFIX) && !name(j).starts_with(LEGACY) && stale(j)) {
        // A copy through a bot of the space is there already: a failed round left this one.
        let moved = jobs.iter().any(|j| name(j) == name(job) && ours(j["delivery"]["channel"].as_str().unwrap_or_default()));
        if !moved {
            let to = job["delivery"]["to"].as_str().unwrap_or_default();
            let Some(body) = remade(job, bot_for(to).channel.as_str()) else {
                done.left.push(format!("{} posts through a bot the agent hasn't got; Osom remakes only daily jobs", name(job)));
                continue;
            };
            gateway(state, token, Method::POST, "/api/cron", Some(body)).await?;
            done.made.push(name(job).to_owned());
        }
        remove(state, token, job, &mut done).await?;
    }
    for job in declared {
        if replaced && name(job).starts_with(LEGACY) {
            done.left.push(format!("{} is in ZeroClaw's config.toml: remove it there, osom-reminders jobs replace it", name(job)));
        } else if stale(job) {
            done.left.push(format!("{} is in ZeroClaw's config.toml: set its channel there to {}", name(job), bot.channel));
        }
    }
    Ok(done)
}

/// Make space `id`'s jobs match what its pages say, as `token`.
#[cfg(test)]
pub(crate) async fn keep_space(state: &AppState, token: &Token, id: &str) -> ApiResult<Done> {
    let gw = read_gateway(state, token, &[id]).await?;
    keep_space_with(state, token, id, &gw).await
}

/// Keep the jobs of the spaces in `only`, or of every space, as `token`,
/// reading ZeroClaw once. What Osom leaves to change in ZeroClaw's
/// config.toml is said once (`said`).
async fn keep_all(state: &AppState, token: &Token, only: Option<&BTreeSet<String>>, said: &mut BTreeSet<String>) {
    let config = state.config.get();
    if !config.reminders.enabled {
        return;
    }
    let ids: Vec<&str> = config
        .spaces
        .iter()
        .filter(|(id, s)| s.enabled && only.is_none_or(|o| o.contains(*id)))
        .map(|(id, _)| id.as_str())
        .collect();
    if ids.is_empty() {
        return;
    }
    let gw = match read_gateway(state, token, &ids).await {
        Ok(gw) => gw,
        Err(e) => return eprintln!("osom-server: reminder jobs not kept: {}", telegram::error_text(e, "ZeroClaw didn't answer").await),
    };
    for id in ids {
        match keep_space_with(state, token, id, &gw).await {
            Ok(done) => {
                if !done.made.is_empty() || !done.updated.is_empty() || !done.removed.is_empty() {
                    eprintln!("osom-server: space {id}: reminder jobs made {:?}, updated {:?}, removed {:?}", done.made, done.updated, done.removed);
                }
                for note in done.left.into_iter().filter(|n| said.insert(format!("{id}: {n}"))) {
                    eprintln!("osom-server: space {id}: job {note}");
                }
            }
            Err(e) => eprintln!("osom-server: space {id}: reminder jobs not kept: {}", telegram::error_text(e, "unknown error").await),
        }
    }
}

/// The spaces a commit touched what their jobs are made from: their root
/// README, or a reminders page in them. Space paths match in any case.
pub(crate) fn touched(config: &crate::config::ServerConfig, workspaces: &crate::config::Workspaces, event: &osom_spaces::Event) -> BTreeSet<String> {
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
/// minutes, and a space's after a commit touches its README or a
/// reminders page, a burst of commits at once. The server's own ZeroClaw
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
        tick.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: &str = "| ID | What | Deadline | Status | Deliver to |\n|---|---|---|---|---|\n";

    fn facts() -> SpaceFacts<'static> {
        SpaceFacts { agent: "tka", title: "Family", root: "space/".into() }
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
        let names: Vec<String> = jobs.iter().map(Planned::name).collect();
        assert_eq!(names, ["osom-reminders -1005750174301:2", "osom-reminders 1789202166"]);
        let trips = &jobs[0];
        assert_eq!(trips.to, "-1005750174301:2", "a forum topic keeps its thread");
        assert_eq!(trips.schedule, format!("{} 10 * * *", minute(&trips.to)));
        assert!(trips.prompt.contains("   - `space/trips/antalya/reminders.md`: `trip-visa`"), "{}", trips.prompt);
        assert!(!trips.prompt.contains("trip-old"));
        assert!(trips.prompt.contains("You are tka, sending today's reminders of the Family space in this group (Telegram trips topic)."));
        assert!(jobs[1].prompt.contains("in this private chat (Telegram DM)") && !jobs[1].prompt.contains("Anyone in the group"), "{}", jobs[1].prompt);

        let unknown = plan(&facts(), readme, &pages, None, &at);
        assert_eq!((unknown.jobs.len(), unknown.waiting), (1, 1), "no one known for the DM yet: its row waits, and says so");
        let later = RemindersConfig { hour: 8, ..at };
        assert!(plan(&facts(), readme, &pages, None, &later).jobs[0].schedule.ends_with(" 8 * * *"));
        assert!(!RemindersConfig::default().enabled, "off until a server turns it on");
    }

    #[test]
    fn a_space_that_cant_be_read_fails_rather_than_reads_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_space(dir.path()).unwrap(), (String::new(), Vec::new()), "no README yet is an empty one");
        std::fs::create_dir(dir.path().join("README.md")).unwrap();
        assert!(read_space(dir.path()).is_err(), "a README that can't be read stops the round");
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
