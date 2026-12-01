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
//! The jobs are made again after each commit that touches a README or a
//! `reminders.md`, and every few minutes, so a new bot or a newly linked
//! chat needs nothing more. A job is replaced by making the new one, then
//! removing the old: a failure leaves the old one, and the next round
//! removes any extra copy. A job the user paused stays as it is. Once
//! every open reminder has a job, the hand-written sweeps they replace
//! (`reminder-sweeper…`) go, and the agent's other jobs that post through a
//! bot it no longer has post through its bot instead. Jobs written in
//! ZeroClaw's `config.toml` come back on each restart, so Osom only says
//! what to change there.
//!
//! It runs only with `[reminders] enabled = true` in `server.toml`.
use super::*;
use axum::response::IntoResponse;
use crate::config::{RemindersConfig, ResolvedSpace};
use crate::zeroclaw::read_token;
use osom_integrations::{TelegramChannel, sending_bot};
use std::collections::BTreeSet;
use osom_topics::{self as model, Destinations};
use std::collections::BTreeMap;
use std::path::{Path as FsPath, PathBuf};
use tokio::sync::broadcast::error::RecvError;

/// What the jobs Osom keeps are called: `osom-reminders <chat id>`.
const PREFIX: &str = "osom-reminders ";
/// The hand-written sweeps the jobs replace.
const LEGACY: &str = "reminder-sweeper";
/// What a job's agent may use: read and edit the reminders pages.
const TOOLS: [&str; 3] = ["file_read", "file_edit", "glob_search"];
/// How often the jobs are checked when no commit asked.
const EVERY: Duration = Duration::from_secs(15 * 60);

/// What a space's jobs need to know of it.
pub(crate) struct SpaceFacts<'a> {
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
            name: format!("{PREFIX}{chat}"),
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

/// The keys of ZeroClaw's `sessions` (`GET /api/sessions`).
fn session_keys(sessions: &Value) -> Vec<&str> {
    let all = sessions["sessions"].as_array().into_iter().flatten();
    all.filter_map(|s| s["session_id"].as_str().or_else(|| s["key"].as_str())).collect()
}

/// The chat id of the person who connected `bot`: their numeric ID, or for
/// a `@username`, the private chat the bot has with them, from the keys of
/// ZeroClaw's sessions (`telegram_<alias>_<chat>_<username>`). Telegram
/// tells no bot the ID behind a username.
fn owner_chat(bot: &TelegramChannel, keys: &[&str]) -> Option<String> {
    let first = bot.owner()?;
    if model::is_dm(first) {
        return Some(first.to_owned());
    }
    let username = first.trim_start_matches('@');
    let prefix = format!("telegram_{}_", bot.channel.alias());
    keys.iter().find_map(|key| {
        let (chat, user) = key.strip_prefix(&prefix)?.split_once('_')?;
        (model::is_dm(chat) && user.eq_ignore_ascii_case(username)).then(|| chat.to_owned())
    })
}

/// The bot that posts in `chat` (`-100…`, `-100…:2`): of the space's bots
/// ZeroClaw `runs`, one that has talked there (a session key
/// `telegram_<alias>_<chat>_…`), else `default`.
fn bot_for<'a>(chat: &str, runs: &[&'a TelegramChannel], keys: &[&str], default: &'a TelegramChannel) -> &'a TelegramChannel {
    if runs.len() < 2 {
        return default;
    }
    let chat = chat.split(':').next().unwrap_or(chat);
    let talked = |b: &&TelegramChannel| {
        let prefix = format!("telegram_{}_{chat}_", b.channel.alias());
        keys.iter().any(|k| k.starts_with(&prefix))
    };
    runs.iter().copied().find(talked).unwrap_or(default)
}

/// What changed in ZeroClaw for one space.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Done {
    pub made: Vec<String>,
    pub removed: Vec<String>,
    /// What Osom leaves to someone: a job it can't remake, or one in
    /// ZeroClaw's `config.toml` to change there.
    pub left: Vec<String>,
}

fn name(job: &Value) -> &str {
    job["name"].as_str().unwrap_or_default()
}

/// Remove `job` from ZeroClaw.
async fn remove(state: &AppState, token: &Token, job: &Value, done: &mut Done) -> ApiResult<()> {
    if let Some(id) = job["id"].as_str() {
        gateway(state, token, Method::DELETE, &format!("/api/cron/{}", encode(id)), None).await?;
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

/// Make space `id`'s jobs match what its pages say, as `token`.
pub(crate) async fn keep_space(state: &AppState, token: &Token, id: &str) -> ApiResult<Done> {
    let config = state.config.get();
    let at = config.reminders.clone();
    let space = owner(&config, id)?;
    let Some(dir) = ResolvedSpace::resolve(&config, &state.workspaces, id).map(|s| s.dir) else { return Ok(Done::default()) };
    let bots = bot_api::space_bots(state, id, token).await?;
    let Some(bot) = sending_bot(&bots) else { return Ok(Done::default()) };
    let runs: Vec<&TelegramChannel> = bots.iter().filter(|b| b.runs()).collect();
    // Which bot is in which chat, and the private chat with someone known by
    // username: asked only when needed, and unknown when ZeroClaw can't say.
    let asks = runs.len() > 1 || bot.owner().is_some_and(|o| !model::is_dm(o));
    let sessions = match asks {
        true => gateway(state, token, Method::GET, "/api/sessions", None).await.unwrap_or_default(),
        false => Value::Null,
    };
    let keys = session_keys(&sessions);
    let person = owner_chat(bot, &keys);
    let path = space.path.trim_matches('/');
    let facts = SpaceFacts {
        agent: &space.agent,
        title: Some(space.title.trim()).filter(|t| !t.is_empty()).unwrap_or(id),
        root: if path.is_empty() || path == "." { String::new() } else { format!("{path}/") },
    };
    let (readme, pages) = read_space(&dir).map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, format!("Could not read the space ({e}).")))?;
    let plan = plan(&facts, &readme, &pages, person.as_deref(), &at);
    let listed = gateway(state, token, Method::GET, "/api/cron", None).await?;
    let agents: Vec<&Value> = listed["jobs"].as_array().into_iter().flatten().filter(|j| j["agent_alias"] == space.agent.as_str()).collect();
    // A job in ZeroClaw's config.toml comes back on each restart: Osom changes only the others.
    let (jobs, declared): (Vec<&Value>, Vec<&Value>) = agents.into_iter().partition(|j| j["source"] != "declarative");
    let ours = |channel: &str| bots.iter().any(|b| b.channel.as_str() == channel);
    let stale = |j: &Value| {
        let channel = j["delivery"]["channel"].as_str().unwrap_or_default();
        j["delivery"]["mode"] == "announce" && channel.starts_with("telegram.") && !ours(channel) && j["enabled"] != false
    };
    let mut done = Done::default();
    for p in &plan.jobs {
        let named: Vec<&Value> = jobs.iter().copied().filter(|j| name(j) == p.name).collect();
        // A job the user paused stays as it is.
        if named.iter().any(|j| j["enabled"] == false) {
            continue;
        }
        let channel = bot_for(&p.to, &runs, &keys, bot).channel.as_str();
        let same = |j: &Value| {
            j["schedule"]["expr"] == p.schedule.as_str()
                && j["schedule"]["tz"] == at.timezone.as_str()
                // Compared trimmed, so a gateway that trims what it keeps doesn't get a new job each round.
                && j["prompt"].as_str().map(str::trim) == Some(p.prompt.trim())
                && j["delivery"]["channel"] == channel
                && j["delivery"]["to"] == p.to.as_str()
        };
        let kept = named.iter().position(|j| same(j));
        if kept.is_none() {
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
        // Every other copy goes: the one just replaced, or one a failed round left.
        for (i, job) in named.iter().enumerate() {
            if Some(i) != kept {
                remove(state, token, job, &mut done).await?;
            }
        }
    }
    // Jobs Osom made for chats no reminder goes to any more.
    for job in jobs.iter().filter(|j| name(j).starts_with(PREFIX) && !plan.jobs.iter().any(|p| p.name == name(j))) {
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
            let Some(body) = remade(job, bot_for(to, &runs, &keys, bot).channel.as_str()) else {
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

/// Keep every space's jobs, as `token`. What Osom leaves to change in
/// ZeroClaw's config.toml is said once (`said`).
async fn keep_all(state: &AppState, token: &Token, said: &mut BTreeSet<String>) {
    let config = state.config.get();
    if !config.reminders.enabled {
        return;
    }
    let spaces: Vec<String> = config.spaces.iter().filter(|(_, s)| s.enabled).map(|(id, _)| id.clone()).collect();
    for id in spaces {
        match keep_space(state, token, &id).await {
            Ok(done) => {
                if !done.made.is_empty() || !done.removed.is_empty() {
                    eprintln!("osom-server: space {id}: reminder jobs made {:?}, removed {:?}", done.made, done.removed);
                }
                for note in done.left.into_iter().filter(|n| said.insert(format!("{id}: {n}"))) {
                    eprintln!("osom-server: space {id}: job {note}");
                }
            }
            Err(e) => {
                let response = e.into_response();
                let status = response.status();
                let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap_or_default();
                eprintln!("osom-server: space {id}: reminder jobs not kept ({status}: {})", String::from_utf8_lossy(&body));
            }
        }
    }
}

/// Whether a commit's `paths` touch what the jobs are made from.
fn touches(paths: &[String]) -> bool {
    paths.iter().any(|p| p.ends_with("README.md") || model::is_reminders_page(p))
}

/// Keep the jobs while the server runs: now, after each commit that
/// touches a README or a reminders page, and every few minutes. The
/// server's own ZeroClaw token, in `token_file`, is read each time, so a
/// later `osom-server pair` is enough.
pub async fn run(state: AppState, token_file: PathBuf) {
    let mut commits = state.bus.subscribe();
    let mut tick = tokio::time::interval(EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut said = BTreeSet::new();
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            event = commits.recv() => match event {
                Ok(e) if touches(&e.paths) => {}
                Ok(_) => continue,
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            },
        }
        if let Some(token) = read_token(&token_file) {
            keep_all(&state, &Token(token), &mut said).await;
        }
    }
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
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
        let names: Vec<&str> = jobs.iter().map(|j| j.name.as_str()).collect();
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

    fn bot(id: u64, people: &[&str]) -> TelegramChannel {
        TelegramChannel {
            channel: osom_integrations::TelegramChannelId::osom_bot(id),
            username: None,
            bot_id: None,
            enabled: true,
            unconfirmed: false,
            people: people.iter().map(|p| p.to_string()).collect(),
            names: Default::default(),
            token_readable: true,
            reads_groups: None,
        }
    }

    #[test]
    fn the_owners_dm_is_their_id_or_the_bots_private_chat_with_them() {
        let sessions = json!({"sessions": [
            {"session_id": "telegram_osom_bot_905_-1005801346517_cgestes"},
            {"session_id": "telegram_telegram_1789202166_cgestes"},
            {"key": "telegram_osom_bot_905_1789202166_cgestes"},
        ]});
        let keys = session_keys(&sessions);
        assert_eq!(owner_chat(&bot(905, &["4242", "cgestes"]), &keys).as_deref(), Some("4242"), "a numeric ID is the chat");
        assert_eq!(owner_chat(&bot(905, &["@CGestes"]), &keys).as_deref(), Some("1789202166"), "the bot's own private chat, not a group's or another bot's");
        assert_eq!(owner_chat(&bot(905, &["someone"]), &keys), None, "no chat with them yet");
        assert_eq!(owner_chat(&bot(905, &[]), &keys), None);
    }

    #[test]
    fn a_chat_goes_through_a_bot_that_has_talked_there() {
        let (first, second) = (bot(1, &[]), bot(2, &[]));
        let runs = [&first, &second];
        let keys = ["telegram_osom_bot_2_-1005801346517_cgestes", "telegram_osom_bot_2_-1005750174301_2_2_cgestes"];
        assert_eq!(bot_for("-1005801346517", &runs, &keys, &first).channel, second.channel);
        assert_eq!(bot_for("-1005750174301:2", &runs, &keys, &first).channel, second.channel, "a forum topic's group");
        assert_eq!(bot_for("-1001", &runs, &keys, &first).channel, first.channel, "no bot has talked there: the first");
        assert_eq!(bot_for("-1005801346517", &[&first], &keys, &first).channel, first.channel, "one bot: no need to ask");
    }

    #[test]
    fn a_space_that_cant_be_read_fails_rather_than_reads_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_space(dir.path()).unwrap(), (String::new(), Vec::new()), "no README yet is an empty one");
        std::fs::create_dir(dir.path().join("README.md")).unwrap();
        assert!(read_space(dir.path()).is_err(), "a README that can't be read stops the round");
    }

    #[test]
    fn a_chats_minute_stays_the_same_and_inside_the_hour() {
        for chat in ["-1001", "1789202166", "-1005750174301:2"] {
            assert_eq!(minute(chat), minute(chat));
            assert!(minute(chat) < 60 && minute(chat) % 5 == 0);
        }
    }

    #[test]
    fn commits_to_a_readme_or_reminders_page_ask_for_the_jobs() {
        assert!(touches(&["space/car/reminders.md".into()]));
        assert!(touches(&["space/README.md".into()]));
        assert!(!touches(&["space/car/notes/2026-12-01.md".into()]));
    }
}
