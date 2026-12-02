//! What a space's agent does and will do, as ZeroClaw reports it: its
//! scheduled jobs (`GET /api/cron`), their runs (`GET /api/cron/{id}/runs`),
//! and the steps of its turns, read from ZeroClaw's log (`GET /api/logs`).
//!
//! ZeroClaw saves only a conversation's text and a run's final output. The
//! steps in between (what the model wrote, each tool it called with its
//! arguments and output) are in its log. Each entry names the agent and the
//! conversation (`session_key`) or job (`cron_job_id`) it was for. The
//! entries of one turn share its id (`trace_id`).
use crate::chats::Turn;
use margin_core::dates;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// How the reminder jobs osom-server keeps are called:
/// `osom-reminders <space> <chat id>`.
pub const REMINDER_JOBS: &str = "osom-reminders ";

/// What the agent's own reminder sweeps are called, before osom-server's
/// jobs replaced them.
pub const REMINDER_SWEEPS: &str = "reminder-sweeper";

/// The name of the job that sends a space's reminders to one chat.
pub fn reminder_job_name(space: &str, chat: &str) -> String {
    format!("{REMINDER_JOBS}{space} {chat}")
}

/// The space and chat of one of osom-server's reminder jobs, from its name.
pub fn reminder_job(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix(REMINDER_JOBS)?.split_once(' ')
}

/// The rows a reminder job pings, read from the list osom-server writes in
/// its prompt (`   - `space/car/reminders.md`: `wof`, `tyres``): each page
/// in the agent's workspace, with the ids of its rows.
pub fn pinged_rows(prompt: &str) -> Vec<(String, Vec<String>)> {
    prompt
        .lines()
        .filter_map(|line| {
            let (page, ids) = line.trim_start().strip_prefix("- `")?.split_once("`: ")?;
            let ids: Vec<String> = ids
                .split(", ")
                .filter_map(|id| id.trim().strip_prefix('`')?.strip_suffix('`').map(String::from))
                .collect();
            (!ids.is_empty()).then(|| (page.to_string(), ids))
        })
        .collect()
}

/// One of ZeroClaw's scheduled jobs (`GET /api/cron`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct CronJob {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// The cron expression, as ZeroClaw shows it.
    #[serde(default)]
    pub expression: String,
    /// `{"kind": "cron", "expr", "tz"}`, `{"kind": "at", "at"}` or
    /// `{"kind": "every", "every_ms"}`.
    #[serde(default)]
    pub schedule: Value,
    /// `agent` or `shell`.
    #[serde(default)]
    pub job_type: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub agent_alias: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub delivery: JobDelivery,
    /// The only tools its agent may use; all of them when unset.
    #[serde(default)]
    pub allowed_tools: Option<Vec<String>>,
    /// `declarative` for a job written in ZeroClaw's `config.toml`.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub next_run: Option<String>,
    #[serde(default)]
    pub last_run: Option<String>,
    #[serde(default)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub last_output: Option<String>,
}

fn yes() -> bool {
    true
}

/// Where a job's answer is posted.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct JobDelivery {
    /// `announce` posts it; `none` keeps it.
    #[serde(default)]
    pub mode: String,
    /// `telegram.home`.
    #[serde(default)]
    pub channel: Option<String>,
    /// The chat id.
    #[serde(default)]
    pub to: Option<String>,
}

/// What a job is for, as far as Osom can tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobKind {
    /// One of osom-server's: it sends a space's reminders to one chat.
    Reminders { space: String, chat: String },
    /// One of the agent's own reminder sweeps.
    Sweep,
    /// Any other prompt for the agent.
    Agent,
    /// A shell command.
    Shell,
}

impl CronJob {
    /// Its name, else the first line of what it runs.
    pub fn title(&self) -> String {
        let named = self.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        let first = || {
            let what = self.prompt.as_deref().unwrap_or(&self.command);
            what.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(&self.id).to_string()
        };
        named.map_or_else(first, String::from)
    }

    pub fn kind(&self) -> JobKind {
        let name = self.name.as_deref().unwrap_or_default();
        if let Some((space, chat)) = reminder_job(name) {
            return JobKind::Reminders { space: space.into(), chat: chat.into() };
        }
        if name.starts_with(REMINDER_SWEEPS) {
            return JobKind::Sweep;
        }
        if self.job_type == "shell" { JobKind::Shell } else { JobKind::Agent }
    }

    /// When it runs: `0 10 * * * · Europe/Paris`, `once at 2026-12-24T09:00:00Z`, `every 15 min`.
    pub fn when(&self) -> String {
        let s = &self.schedule;
        match s["kind"].as_str().unwrap_or_default() {
            "at" => format!("once at {}", s["at"].as_str().unwrap_or_default()),
            "every" => {
                let ms = s["every_ms"].as_u64().unwrap_or_default();
                match ms / 1000 {
                    secs if secs % 3600 == 0 && secs > 0 => format!("every {} h", secs / 3600),
                    secs if secs % 60 == 0 && secs > 0 => format!("every {} min", secs / 60),
                    secs => format!("every {secs} s"),
                }
            }
            _ => {
                let expr = s["expr"].as_str().filter(|e| !e.is_empty()).unwrap_or(&self.expression);
                match s["tz"].as_str().filter(|t| !t.is_empty()) {
                    Some(tz) => format!("{expr} · {tz}"),
                    None => expr.to_string(),
                }
            }
        }
    }

    /// Where its answer goes: `telegram.home → -1001234`, or `kept` when it isn't posted.
    pub fn posts_to(&self) -> String {
        let d = &self.delivery;
        if d.mode.is_empty() || d.mode == "none" {
            return "kept, not posted".into();
        }
        let channel = d.channel.as_deref().unwrap_or("its channel");
        match d.to.as_deref() {
            Some(to) => format!("{channel} → {to}"),
            None => channel.into(),
        }
    }

    /// Written in ZeroClaw's `config.toml`: it comes back on each restart.
    pub fn declared(&self) -> bool {
        self.source == "declarative"
    }

    /// Its last run ended in an error.
    pub fn failed(&self) -> bool {
        self.last_status.as_deref().is_some_and(|s| s != "ok")
    }
}

/// The jobs of a space: those of its agents (`agents`), except the reminder
/// jobs of the other spaces they serve, and the reminder jobs named after
/// it. Space ids match in any case. Those that run next come first, and
/// paused ones last.
pub fn space_jobs<'a>(jobs: &'a [CronJob], space: &str, agents: &[&str]) -> Vec<&'a CronJob> {
    let mut out: Vec<&CronJob> = jobs
        .iter()
        .filter(|j| match j.kind() {
            JobKind::Reminders { space: of, .. } => of.eq_ignore_ascii_case(space),
            _ => agents.contains(&j.agent_alias.as_str()),
        })
        .collect();
    out.sort_by(|a, b| (!a.enabled, &a.next_run).cmp(&(!b.enabled, &b.next_run)));
    out
}

/// One run of a job (`GET /api/cron/{id}/runs`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct CronRun {
    pub id: i64,
    #[serde(default)]
    pub job_id: String,
    pub started_at: String,
    pub finished_at: String,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    /// `ok` or `error`.
    #[serde(default)]
    pub status: String,
    /// What it answered, or why it failed (cut at 16 KB).
    #[serde(default)]
    pub output: Option<String>,
    /// `delivered`, `failed`, `skipped` or `not_required`.
    #[serde(default)]
    pub delivery: Option<String>,
}

impl CronRun {
    pub fn ok(&self) -> bool {
        self.status == "ok"
    }

    /// The log's entries of this run lie within these bounds (`since_ts`,
    /// `until_ts`), a second wider than the run each side. They are written
    /// as the log writes its timestamps, which ZeroClaw compares as text.
    pub fn log_window(&self) -> Option<(String, String)> {
        let start = dates::parse_time(&self.started_at)?;
        let end = dates::parse_time(&self.finished_at)?;
        Some((log_time(start - 1), log_time(end + 2)))
    }
}

/// `2026-12-02T00:05:47.000Z`, as ZeroClaw's log writes a time.
fn log_time(unix: i64) -> String {
    dates::rfc3339(unix).replace('Z', ".000Z")
}

/// One entry of ZeroClaw's log (`GET /api/logs`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct LogEntry {
    #[serde(default)]
    pub id: String,
    /// `2026-12-02T00:05:47.086Z`.
    #[serde(rename = "@timestamp", default)]
    pub timestamp: String,
    /// `INFO`, `WARN`, `ERROR`.
    #[serde(default)]
    pub severity_text: String,
    /// `tool_call_start`, `llm_response`, `turn_final_response`.
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub trace_id: Option<String>,
    /// Who it was for: `agent_alias`, `session_key`, `cron_job_id`, and
    /// how long it took (`duration_ms`).
    #[serde(default)]
    pub zeroclaw: BTreeMap<String, Value>,
    #[serde(default)]
    pub attributes: Value,
}

/// A page of `GET /api/logs`, newest first.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct LogPage {
    #[serde(default)]
    pub events: Vec<LogEntry>,
    /// Nothing older matches.
    #[serde(default)]
    pub at_end: bool,
    /// ZeroClaw saves its log; without it, only what happened since it started is there.
    #[serde(default)]
    pub persistence_enabled: bool,
}

impl LogEntry {
    /// The turn it belongs to.
    fn turn(&self) -> Option<&str> {
        self.attributes["trace_id"].as_str().or(self.trace_id.as_deref()).filter(|t| !t.is_empty())
    }

    fn attribution(&self, key: &str) -> Option<String> {
        self.zeroclaw.get(key).and_then(Value::as_str).map(String::from)
    }

    fn text(&self, key: &str) -> Option<String> {
        match &self.attributes[key] {
            Value::String(s) => Some(s.clone()),
            Value::Null => None,
            other => Some(other.to_string()),
        }
    }

    fn number(&self, key: &str) -> u64 {
        self.attributes[key].as_u64().unwrap_or_default()
    }
}

/// One thing the agent did during a turn.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// What the model wrote along with the tools it called.
    Said(String),
    Tool(ToolStep),
    /// A warning or error logged during the turn.
    Problem(String),
}

/// A tool call and what it gave back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolStep {
    pub name: String,
    /// Its arguments, as indented JSON when they are JSON.
    pub arguments: String,
    /// `None` until the log has its result.
    pub output: Option<String>,
    pub error: Option<String>,
    pub ms: Option<u64>,
}

/// A turn of the agent as its log tells it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoggedTurn {
    pub id: String,
    /// Its first and last entries' times.
    pub started: String,
    pub finished: String,
    /// The conversation it answered (`gw_margin-general`, `telegram_…`).
    pub session: Option<String>,
    /// The job it ran for.
    pub job: Option<String>,
    pub model: Option<String>,
    pub steps: Vec<Step>,
    /// Its final answer (`NO_REPLY` when it said nothing).
    pub answer: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl LoggedTurn {
    pub fn tools(&self) -> usize {
        self.steps.iter().filter(|s| matches!(s, Step::Tool(_))).count()
    }
}

/// The turns in a set of log entries, oldest first. Entries outside any turn
/// are left out.
pub fn logged_turns(entries: &[LogEntry]) -> Vec<LoggedTurn> {
    let mut entries: Vec<&LogEntry> = entries.iter().filter(|e| e.turn().is_some()).collect();
    entries.sort_by(|a, b| (&a.timestamp, &a.id).cmp(&(&b.timestamp, &b.id)));
    let mut turns: Vec<LoggedTurn> = Vec::new();
    for e in entries {
        let id = e.turn().unwrap_or_default();
        let at = match turns.iter().position(|t| t.id == id) {
            Some(at) => at,
            None => {
                turns.push(LoggedTurn { id: id.into(), started: e.timestamp.clone(), ..Default::default() });
                turns.len() - 1
            }
        };
        let turn = &mut turns[at];
        turn.finished = e.timestamp.clone();
        turn.session = turn.session.take().or_else(|| e.attribution("session_key"));
        turn.job = turn.job.take().or_else(|| e.attribution("cron_job_id"));
        add(turn, e);
    }
    turns
}

/// Add what `e` says to its turn.
fn add(turn: &mut LoggedTurn, e: &LogEntry) {
    match e.message.as_deref().unwrap_or_default() {
        "llm_response" => {
            turn.input_tokens += e.number("input_tokens");
            turn.output_tokens += e.number("output_tokens");
            turn.model = turn.model.take().or_else(|| e.text("model"));
            let text = e.text("raw_response").unwrap_or_default();
            let calls = e.number("parsed_tool_calls") + e.number("native_tool_calls");
            if calls > 0 && !text.trim().is_empty() {
                turn.steps.push(Step::Said(text.trim().into()));
            } else if calls == 0 && !text.trim().is_empty() {
                // The final answer, unless `turn_final_response` says it.
                turn.answer.get_or_insert_with(|| text.trim().into());
            }
        }
        "tool_call_start" => turn.steps.push(Step::Tool(ToolStep {
            name: e.text("tool").unwrap_or_default(),
            arguments: indented(&e.text("arguments").unwrap_or_default()),
            ..Default::default()
        })),
        "tool_call_result" => {
            let name = e.text("tool").unwrap_or_default();
            let waiting = turn.steps.iter_mut().find_map(|s| match s {
                Step::Tool(t) if t.name == name && t.output.is_none() && t.error.is_none() => Some(t),
                _ => None,
            });
            let (output, error) = (e.text("output"), e.text("error_reason"));
            let ms = e.zeroclaw.get("duration_ms").and_then(Value::as_u64);
            match waiting {
                Some(t) => {
                    t.output = output;
                    t.error = error;
                    t.ms = ms;
                }
                None => turn.steps.push(Step::Tool(ToolStep { name, output, error, ms, ..Default::default() })),
            }
        }
        "turn_final_response" => turn.answer = e.text("text").map(|t| t.trim().into()),
        _ if matches!(e.severity_text.as_str(), "WARN" | "ERROR") => {
            turn.steps.push(Step::Problem(e.message.clone().unwrap_or_default()));
        }
        _ => {}
    }
}

/// JSON arguments, indented; anything else as it is.
fn indented(raw: &str) -> String {
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|v| serde_json::to_string_pretty(&v).ok())
        .unwrap_or_else(|| raw.into())
}

/// The turns of `run`, of the turns logged for its job.
pub fn run_turns<'a>(turns: &'a [LoggedTurn], run: &CronRun) -> Vec<&'a LoggedTurn> {
    let (Some(start), Some(end)) = (dates::parse_time(&run.started_at), dates::parse_time(&run.finished_at)) else {
        return Vec::new();
    };
    turns
        .iter()
        .filter(|t| dates::parse_time(&t.started).is_some_and(|at| at >= start - 1 && at <= end + 1))
        .collect()
}

/// A saved conversation and the turns logged for it: for each of its lines,
/// the turn that wrote it (an answer whose text the turn gave), and the
/// turns no line shows (a `NO_REPLY`, or a turn the saved conversation no
/// longer holds), oldest first.
pub fn match_turns(lines: &[Turn], turns: &[LoggedTurn]) -> (Vec<Option<usize>>, Vec<usize>) {
    let mut used = vec![false; turns.len()];
    let mut next = 0;
    let wrote: Vec<Option<usize>> = lines
        .iter()
        .map(|line| {
            if line.from_user {
                return None;
            }
            let said = line.text.trim();
            // The turns are in order: look from the last one matched.
            let found = (next..turns.len()).find(|&i| !used[i] && turns[i].answer.as_deref().is_some_and(|a| a.trim() == said))?;
            used[found] = true;
            next = found + 1;
            Some(found)
        })
        .collect();
    let left = (0..turns.len()).filter(|&i| !used[i]).collect();
    (wrote, left)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(json: &str) -> CronJob {
        serde_json::from_str(json).unwrap()
    }

    /// A job as `GET /api/cron` lists it.
    fn reminders(space: &str, agent: &str) -> String {
        format!(
            r#"{{"id":"r-{space}","name":"osom-reminders {space} -1001","expression":"35 10 * * *","schedule":{{"kind":"cron","expr":"35 10 * * *","tz":"Europe/Paris"}},
            "job_type":"agent","command":"","prompt":"You are {agent}…\n   - `space/car/reminders.md`: `wof`, `tyres`\n   - `space/reminders.md`: `tax`","agent_alias":"{agent}","enabled":true,
            "delivery":{{"mode":"announce","channel":"telegram.home","to":"-1001","best_effort":true}},"source":"imperative",
            "next_run":"2026-12-03T09:35:00Z","last_run":"2026-12-02T09:35:00Z","last_status":"ok","last_output":"NO_REPLY"}}"#
        )
    }

    #[test]
    fn a_space_has_its_agents_jobs_but_not_the_reminder_jobs_of_another_space() {
        let jobs = vec![
            job(&reminders("home", "family")),
            job(&reminders("Garden", "family")),
            job(r#"{"id":"brief","name":"day brief","job_type":"agent","prompt":"Brief","agent_alias":"family","enabled":true,"next_run":"2026-12-03T07:00:00Z"}"#),
            job(r#"{"id":"sweep","name":"reminder-sweeper-car","job_type":"agent","agent_alias":"family","enabled":false,"next_run":"2026-12-03T08:00:00Z"}"#),
            job(r#"{"id":"other","name":"backup","job_type":"shell","command":"backup.sh","agent_alias":"ced","enabled":true}"#),
        ];
        let ids: Vec<&str> = space_jobs(&jobs, "home", &["family", "scribe_family"]).iter().map(|j| j.id.as_str()).collect();
        assert_eq!(ids, ["brief", "r-home", "sweep"], "next to run first, paused last");
        let ids: Vec<&str> = space_jobs(&jobs, "garden", &[]).iter().map(|j| j.id.as_str()).collect();
        assert_eq!(ids, ["r-Garden"], "a space's id matches in any case");
    }

    #[test]
    fn a_job_says_what_it_is_when_it_runs_and_where_it_posts() {
        let r = job(&reminders("home", "family"));
        assert_eq!(r.kind(), JobKind::Reminders { space: "home".into(), chat: "-1001".into() });
        assert_eq!(r.title(), "osom-reminders home -1001");
        assert_eq!(r.when(), "35 10 * * * · Europe/Paris");
        assert_eq!(r.posts_to(), "telegram.home → -1001");
        assert!(!r.failed() && !r.declared());

        let once = job(r#"{"id":"x","name":null,"prompt":"\n  Call the garage\nthen report","schedule":{"kind":"at","at":"2026-12-24T09:00:00Z"},"delivery":{"mode":"none"},"last_status":"error","source":"declarative"}"#);
        assert_eq!(once.title(), "Call the garage", "an unnamed job is its prompt's first line");
        assert_eq!(once.when(), "once at 2026-12-24T09:00:00Z");
        assert_eq!(once.posts_to(), "kept, not posted");
        assert!(once.failed() && once.declared());
        assert_eq!(job(r#"{"id":"e","schedule":{"kind":"every","every_ms":900000}}"#).when(), "every 15 min");
        assert_eq!(job(r#"{"id":"s","name":"reminder-sweeper","job_type":"agent"}"#).kind(), JobKind::Sweep);
        assert_eq!(job(r#"{"id":"s","job_type":"shell","command":"ls"}"#).kind(), JobKind::Shell);
    }

    #[test]
    fn a_reminder_job_names_its_space_and_chat_and_lists_the_rows_it_pings() {
        assert_eq!(reminder_job(&reminder_job_name("home", "-1001")), Some(("home", "-1001")));
        assert_eq!(reminder_job("day brief"), None);
        let prompt = job(&reminders("home", "family")).prompt.unwrap();
        assert_eq!(
            pinged_rows(&prompt),
            vec![
                ("space/car/reminders.md".to_string(), vec!["wof".to_string(), "tyres".to_string()]),
                ("space/reminders.md".to_string(), vec!["tax".to_string()]),
            ]
        );
    }

    /// The entries of `GET /api/logs` for one turn that read a file, newest
    /// first, as ZeroClaw wrote them.
    const TURN: &str = r#"{"events":[
        {"id":"9","@timestamp":"2026-12-02T00:05:47.086Z","severity_text":"INFO","message":"turn_final_response","zeroclaw":{"agent_alias":"personal","session_key":"gw_probe"},"attributes":{"iteration":2,"text":"The first line is `# Personal`.","trace_id":"t1"}},
        {"id":"8","@timestamp":"2026-12-02T00:05:47.086Z","severity_text":"INFO","message":"llm_response","zeroclaw":{"agent_alias":"personal","session_key":"gw_probe"},"attributes":{"input_tokens":25386,"output_tokens":31,"model":"claude","parsed_tool_calls":0,"native_tool_calls":0,"raw_response":"The first line is `# Personal`.","trace_id":"t1"}},
        {"id":"7","@timestamp":"2026-12-02T00:05:47.054Z","severity_text":"INFO","message":"task complete","zeroclaw":{"agent_alias":"personal"},"attributes":{}},
        {"id":"6","@timestamp":"2026-12-02T00:05:45.916Z","severity_text":"INFO","message":"tool_call_result","zeroclaw":{"agent_alias":"personal","session_key":"gw_probe","duration_ms":14},"attributes":{"error_reason":null,"output":"1: # Personal\n[3 lines total]","tool":"file_read","trace_id":"t1"}},
        {"id":"5","@timestamp":"2026-12-02T00:05:45.902Z","severity_text":"INFO","message":"tool_call_start","zeroclaw":{"agent_alias":"personal","session_key":"gw_probe"},"attributes":{"arguments":"{\"path\":\"README.md\"}","tool":"file_read","trace_id":"t1"}},
        {"id":"4","@timestamp":"2026-12-02T00:05:45.901Z","severity_text":"INFO","message":"llm_response","zeroclaw":{"agent_alias":"personal","session_key":"gw_probe"},"attributes":{"input_tokens":25302,"output_tokens":49,"model":"claude","parsed_tool_calls":1,"native_tool_calls":1,"raw_response":"Let me read it.","trace_id":"t1"}},
        {"id":"3","@timestamp":"2026-12-02T00:05:44.855Z","severity_text":"INFO","message":"llm_request","zeroclaw":{"agent_alias":"personal","session_key":"gw_probe"},"attributes":{"messages_count":3,"trace_id":"t1"}}
    ],"at_end":true,"persistence_enabled":true}"#;

    #[test]
    fn a_turn_is_its_logged_steps_in_order_with_its_answer_and_tokens() {
        let page: LogPage = serde_json::from_str(TURN).unwrap();
        assert!(page.at_end && page.persistence_enabled);
        let turns = logged_turns(&page.events);
        assert_eq!(turns.len(), 1, "an entry outside any turn is left out");
        let t = &turns[0];
        assert_eq!((t.id.as_str(), t.session.as_deref(), t.job.as_deref()), ("t1", Some("gw_probe"), None));
        assert_eq!((t.started.as_str(), t.finished.as_str()), ("2026-12-02T00:05:44.855Z", "2026-12-02T00:05:47.086Z"));
        assert_eq!(
            t.steps,
            vec![
                Step::Said("Let me read it.".into()),
                Step::Tool(ToolStep {
                    name: "file_read".into(),
                    arguments: "{\n  \"path\": \"README.md\"\n}".into(),
                    output: Some("1: # Personal\n[3 lines total]".into()),
                    error: None,
                    ms: Some(14),
                }),
            ]
        );
        assert_eq!(t.answer.as_deref(), Some("The first line is `# Personal`."));
        assert_eq!((t.input_tokens, t.output_tokens, t.model.as_deref()), (50688, 80, Some("claude")));
        assert_eq!(t.tools(), 1);
    }

    #[test]
    fn a_failed_tool_and_a_warning_are_steps_and_an_unfinished_call_has_no_output() {
        let entry = |id: &str, severity: &str, message: &str, attributes: &str| -> LogEntry {
            serde_json::from_str(&format!(
                r#"{{"id":"{id}","@timestamp":"2026-12-02T10:00:0{id}.000Z","severity_text":"{severity}","message":"{message}","zeroclaw":{{"cron_job_id":"j1"}},"attributes":{attributes}}}"#
            ))
            .unwrap()
        };
        let turns = logged_turns(&[
            entry("1", "INFO", "tool_call_start", r#"{"tool":"shell","arguments":"ls -la","trace_id":"t"}"#),
            entry("2", "INFO", "tool_call_start", r#"{"tool":"shell","arguments":"pwd","trace_id":"t"}"#),
            entry("3", "WARN", "tool_call_result", r#"{"tool":"shell","output":"","error_reason":"denied","trace_id":"t"}"#),
            entry("4", "WARN", "Provider retry", r#"{"trace_id":"t"}"#),
        ]);
        let t = &turns[0];
        assert_eq!(t.job.as_deref(), Some("j1"));
        let Step::Tool(first) = &t.steps[0] else { panic!("{:?}", t.steps) };
        assert_eq!((first.arguments.as_str(), first.error.as_deref()), ("ls -la", Some("denied")), "a result goes to the first call waiting for it");
        let Step::Tool(second) = &t.steps[1] else { panic!("{:?}", t.steps) };
        assert_eq!((second.output.as_deref(), second.error.as_deref()), (None, None));
        assert_eq!(t.steps[2], Step::Problem("Provider retry".into()));
        assert_eq!(t.answer, None);
    }

    #[test]
    fn a_runs_turns_are_those_logged_while_it_ran() {
        let turn = |id: &str, started: &str| LoggedTurn { id: id.into(), started: started.into(), ..Default::default() };
        let turns = [turn("before", "2026-12-02T00:06:09.900Z"), turn("in", "2026-12-02T00:06:12.230Z"), turn("after", "2026-12-02T00:06:20.000Z")];
        let run: CronRun = serde_json::from_str(
            r##"{"id":1,"job_id":"j","started_at":"2026-12-02T00:06:12.217174+00:00","finished_at":"2026-12-02T00:06:13.919647+00:00","duration_ms":1702,"status":"ok","output":"# Personal","delivery":"not_required"}"##,
        )
        .unwrap();
        let ids: Vec<&str> = run_turns(&turns, &run).iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["in"]);
        assert!(run.ok());
        assert_eq!(
            run.log_window(),
            Some(("2026-12-02T00:06:11.000Z".to_string(), "2026-12-02T00:06:15.000Z".to_string())),
            "the bounds compare as text with the log's own times"
        );
        assert!(run.log_window().unwrap().0.as_str() < "2026-12-02T00:06:12.230Z");
    }

    #[test]
    fn each_answer_of_a_conversation_gets_the_turn_that_wrote_it() {
        let line = |from_user: bool, text: &str| Turn { from_user, text: text.into(), ..Default::default() };
        let turn = |answer: &str| LoggedTurn { answer: Some(answer.into()), ..Default::default() };
        let lines = [line(true, "hi"), line(false, "Hello!"), line(true, "and?"), line(false, "Done.\n"), line(false, "Older, not logged")];
        let turns = [turn("NO_REPLY"), turn("Hello!"), turn("Done.")];
        let (wrote, left) = match_turns(&lines, &turns);
        assert_eq!(wrote, [None, Some(1), None, Some(2), None]);
        assert_eq!(left, [0], "a silent turn shows in no line");
    }
}
