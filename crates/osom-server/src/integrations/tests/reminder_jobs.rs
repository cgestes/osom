use super::*;
use crate::integrations::reminder_jobs::{Done, keep_all, keep_space};
use std::collections::BTreeSet;

/// The mock's answer to `POST /api/cron`: the job, kept as ZeroClaw lists it.
pub(super) fn added(m: &Mock, body: &[u8]) -> Value {
    let body: Value = serde_json::from_slice(body).unwrap();
    let id = format!("job-{}", m.calls.lock().unwrap().len());
    let job = json!({
        "id": id,
        "agent_alias": body["agent"],
        "name": body["name"],
        "schedule": {"kind": "cron", "expr": body["schedule"], "tz": body["tz"]},
        "job_type": body["job_type"],
        "prompt": body["prompt"],
        "delivery": body["delivery"],
        "allowed_tools": body["allowed_tools"],
        "uses_memory": body["uses_memory"],
        "enabled": true,
    });
    m.cron.lock().unwrap().push(job.clone());
    job
}

/// The mock's answer to `PATCH /api/cron/{id}`: the job, with its prompt,
/// schedule and timezone changed as asked.
pub(super) fn patched(m: &Mock, id: &str, body: &[u8]) -> Value {
    let body: Value = serde_json::from_slice(body).unwrap();
    let mut cron = m.cron.lock().unwrap();
    let job = cron.iter_mut().find(|j| j["id"] == id).expect("a job to change");
    assert_eq!(body["agent"], job["agent_alias"]);
    if body.get("prompt").is_some() {
        job["prompt"] = body["prompt"].clone();
    }
    if body.get("schedule").is_some() {
        job["schedule"] = json!({"kind": "cron", "expr": body["schedule"], "tz": body["tz"]});
    }
    if let Some(enabled) = body.get("enabled") {
        job["enabled"] = enabled.clone();
    }
    json!({"status": "ok", "job": job})
}

/// A job as ZeroClaw lists it, posting to `to` through `channel`.
fn job(id: &str, agent: &str, name: &str, schedule: Value, channel: &str, to: &str) -> Value {
    json!({
        "id": id, "agent_alias": agent, "name": name, "schedule": schedule, "job_type": "agent",
        "prompt": format!("Do {name}."), "enabled": true, "uses_memory": true, "allowed_tools": ["file_read"],
        "delivery": {"mode": "announce", "channel": channel, "to": to, "best_effort": true},
    })
}

fn daily(expr: &str) -> Value {
    json!({"kind": "cron", "expr": expr, "tz": "Europe/Paris"})
}

impl Fixture {
    /// Write `text` at `path` in the family space.
    fn space_file(&self, path: &str, text: &str) {
        let file = self.state.config.get().zeroclaw.dir().join("agents/family/workspace").join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    /// Each job: (agent, name, the bot it posts through, the chat).
    fn jobs(&self) -> Vec<(String, String, String, String)> {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let mut jobs: Vec<_> = self.provider.cron.lock().unwrap().iter()
            .map(|j| (text(&j["agent_alias"]), text(&j["name"]), text(&j["delivery"]["channel"]), text(&j["delivery"]["to"])))
            .collect();
        jobs.sort();
        jobs
    }

    /// The names of the jobs, sorted by agent then name.
    fn names(&self) -> Vec<String> {
        self.jobs().into_iter().map(|j| j.1).collect()
    }

    fn job(&self, name: &str) -> Value {
        self.provider.cron.lock().unwrap().iter().find(|j| j["name"] == name).cloned().unwrap_or_else(|| panic!("no job {name}"))
    }

    /// Keep the family space's jobs.
    async fn keep(&self) -> Done {
        let Ok(done) = keep_space(&self.state, &Token("device-a".into()), "family").await else { panic!("the jobs weren't kept") };
        done
    }

    /// What a round made and removed.
    async fn changes(&self) -> (Vec<String>, Vec<String>) {
        let done = self.keep().await;
        (done.made, done.removed)
    }

    /// A full round, with `[reminders] enabled` as `on`.
    async fn round(&self, on: bool) {
        self.state.config.update(|c| {
            c.reminders.enabled = on;
            Ok(())
        }).await.unwrap();
        keep_all(&self.state, &Token("device-a".into()), None, &mut Default::default()).await;
    }

    /// Connect the fixture bot, allowing `identity`.
    async fn connect(&self, identity: &str) {
        let connect = json!({"token": TOKEN, "identity": identity});
        assert_eq!(self.request("/api/spaces/family/connections/telegram", "device-a", Some(connect)).await.0, 200);
    }
}

const ROWS: &str = "## Active items\n| ID | What | Deadline | Status | Next ping | Deliver to |\n|---|---|---|---|---|---|\n";
const BOT: &str = "telegram.osom_bot_12345";
const OWNER: &str = "1789202166";
const CAR: &str = "osom-reminders family -1001";

fn dm(chat: &str) -> String {
    format!("osom-reminders family {chat}")
}

#[tokio::test]
async fn a_spaces_reminders_get_one_job_per_chat_through_its_bot() {
    let f = fixture().await;
    f.connect(OWNER).await;
    f.space_file("README.md", "# Family\n\n| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram · Car | -1001 | `car/` |\n");
    f.space_file("car/mazda-3/reminders.md", &format!("{ROWS}| car-ct | Book the CT | 2027-06-25 | pending | 2027-03-25 | |\n| car-old | Old one | 2025-01-01 | done | — | |\n"));
    f.space_file("people/reminders.md", &format!("{ROWS}| nikki-gift | Gift | 2026-12-20 | pending | 2026-12-01 | |\n"));
    f.space_file("tui/reminders.md", &format!("{ROWS}| tui-vax | Vaccines | 2026-12-05 | pending | 2026-12-02 | Telegram · Car |\n"));
    *f.provider.cron.lock().unwrap() = vec![job("theirs", "other", "osom-reminders other -1001", daily("0 10 * * *"), "telegram.x", "-1001")];

    f.keep().await;
    let owned = |name: &str, to: &str| ("family".to_string(), name.to_string(), BOT.to_string(), to.to_string());
    let theirs = ("other".to_string(), "osom-reminders other -1001".to_string(), "telegram.x".to_string(), "-1001".to_string());
    assert_eq!(f.jobs(), [owned(CAR, "-1001"), owned(&dm(OWNER), OWNER), theirs], "a job per chat through the space's bot; another space's left alone");

    let car = f.job(CAR);
    let prompt = car["prompt"].as_str().unwrap();
    assert!(prompt.contains("`car/mazda-3/reminders.md`: `car-ct`") && prompt.contains("`tui/reminders.md`: `tui-vax`"), "{prompt}");
    assert!(!prompt.contains("car-old"), "a done row isn't pinged");
    assert!(prompt.contains("in this group (Telegram · Car)") && prompt.contains("Anyone in the group can answer"), "{prompt}");
    assert_eq!(car["schedule"]["tz"], "Europe/Paris");
    assert!(car["schedule"]["expr"].as_str().unwrap().ends_with(" 10 * * *"), "{car}");
    assert_eq!(car["allowed_tools"], json!(["file_read", "file_edit", "glob_search"]));
    assert!(f.job(&dm(OWNER))["prompt"].as_str().unwrap().contains("`people/reminders.md`: `nikki-gift`"), "a person's reminder goes to the DM, not a group");

    // Nothing changed: nothing is made or removed.
    let posts = || f.provider.calls.lock().unwrap().iter().filter(|(m, p, _)| m == "POST" && p == "/api/cron").count();
    let before = posts();
    assert_eq!(f.changes().await, (vec![], vec![]));
    assert_eq!(posts(), before);

    // The tui row goes to the DM now; the people row is done: both jobs change in place, keeping their runs.
    let ids = (f.job(CAR)["id"].clone(), f.job(&dm(OWNER))["id"].clone());
    f.space_file("tui/reminders.md", &format!("{ROWS}| tui-vax | Vaccines | 2026-12-05 | pending | 2026-12-02 | Telegram DM |\n"));
    f.space_file("people/reminders.md", &format!("{ROWS}| nikki-gift | Gift | 2026-12-20 | done | — | |\n"));
    let done = f.keep().await;
    assert_eq!((done.made, done.removed), (vec![], vec![]));
    assert_eq!(done.updated, [CAR.to_string(), dm(OWNER)]);
    assert_eq!((f.job(CAR)["id"].clone(), f.job(&dm(OWNER))["id"].clone()), ids);
    let prompt = f.job(&dm(OWNER))["prompt"].as_str().unwrap().to_owned();
    assert!(prompt.contains("`tui/reminders.md`: `tui-vax`") && !prompt.contains("nikki-gift"), "{prompt}");

    // A chat no reminder goes to any more loses its job.
    f.space_file("car/mazda-3/reminders.md", ROWS);
    f.keep().await;
    assert!(f.names().iter().all(|n| n != CAR), "{:?}", f.names());
}

#[tokio::test]
async fn a_bot_allowed_by_username_sends_to_its_private_chat_with_them() {
    let f = fixture().await;
    f.connect("@test_person").await;
    f.space_file("people/reminders.md", &format!("{ROWS}| mel-gift | Gift | 2026-12-20 | pending | 2026-12-01 | |\n"));
    assert_eq!(f.changes().await, (vec![], vec![]), "no private chat with them yet: the DM's rows wait");

    *f.provider.sessions.lock().unwrap() = vec![json!({"session_id": "telegram_osom_bot_12345_4242_test_person"})];
    f.keep().await;
    assert_eq!(f.jobs(), [("family".to_string(), dm("4242"), BOT.to_string(), "4242".to_string())]);

    // ZeroClaw can't say who they are this round: their DM's job stays as it is.
    *f.provider.next_error.lock().unwrap() = Some(("/api/sessions".into(), StatusCode::INTERNAL_SERVER_ERROR));
    let done = f.keep().await;
    assert_eq!((done.made, done.removed, done.waiting), (vec![], vec![], 1));
    assert_eq!(f.names(), [dm("4242")]);
}

#[tokio::test]
async fn a_space_without_a_bot_keeps_its_jobs_as_they_are() {
    let f = fixture().await;
    f.space_file("car/reminders.md", &format!("{ROWS}| car-ct | Book the CT | 2027-06-25 | pending | 2027-03-25 | |\n"));
    let sweep = job("old", "family", "reminder-sweeper", daily("0 10 * * *"), "telegram.tka", OWNER);
    *f.provider.cron.lock().unwrap() = vec![sweep];
    assert_eq!(f.keep().await, Done::default());
    assert_eq!(f.jobs().len(), 1, "no bot: nothing to post through, so nothing replaced");
}

#[tokio::test]
async fn a_failed_rounds_extra_copies_go_in_the_next() {
    let f = fixture().await;
    f.connect(OWNER).await;
    f.space_file("README.md", "| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram · Car | -1001 | `car/` |\n");
    f.space_file("car/reminders.md", &format!("{ROWS}| car-ct | Book the CT | 2027-06-25 | pending | 2027-03-25 | |\n"));
    f.keep().await;
    let good = f.job(CAR);
    // A round made a new copy, then failed before removing the old one.
    let mut old = good.clone();
    old["id"] = json!("left-over");
    old["prompt"] = json!("An older list of rows.");
    f.provider.cron.lock().unwrap().push(old);

    let (made, removed) = f.changes().await;
    assert!(made.is_empty(), "nothing is made again: {made:?}");
    assert_eq!(removed, [CAR]);
    assert_eq!(f.names(), [CAR]);
    assert_eq!(f.job(CAR)["id"], good["id"], "the right copy stays");
}

#[tokio::test]
async fn the_sweeps_are_paused_once_every_reminder_has_a_job_and_resumed_when_osom_lets_go() {
    let f = fixture().await;
    f.connect("@test_person").await;
    f.space_file("README.md", "| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram · Car | -1001 | `car/` |\n");
    f.space_file("car/reminders.md", &format!("{ROWS}| car-ct | Book the CT | 2027-06-25 | pending | 2027-03-25 | |\n"));
    f.space_file("people/reminders.md", &format!("{ROWS}| mel-gift | Gift | 2026-12-20 | pending | 2026-12-01 | |\n"));
    let mut declared = job("cfg-sweep", "family", "reminder-sweeper-cfg", daily("0 9 * * *"), BOT, OWNER);
    declared["source"] = json!("declarative");
    *f.provider.cron.lock().unwrap() = vec![job("dm", "family", "reminder-sweeper-dm", daily("20 10 * * *"), BOT, OWNER), declared];
    let enabled = |name: &str| f.job(name)["enabled"].clone();

    f.round(true).await;
    assert_eq!(f.names(), [CAR, "reminder-sweeper-cfg", "reminder-sweeper-dm"]);
    assert_eq!(enabled("reminder-sweeper-dm"), true, "the gift has no chat yet: the old DM sweep still pings it");

    *f.provider.sessions.lock().unwrap() = vec![json!({"session_id": "telegram_osom_bot_12345_4242_test_person"})];
    f.round(true).await;
    assert_eq!(f.names(), [CAR, dm("4242").as_str(), "reminder-sweeper-cfg", "reminder-sweeper-dm"]);
    assert_eq!(enabled("reminder-sweeper-dm"), false, "every reminder has a job now: the sweep is paused, not removed");
    assert_eq!(enabled("reminder-sweeper-cfg"), true, "a sweep in ZeroClaw's config.toml is only said");
    let paused = f.state.config.get().reminders.paused.clone();
    assert_eq!(paused.get("family").map(|ids| ids.iter().cloned().collect::<Vec<_>>()), Some(vec!["dm".to_string()]));

    // Turned off: Osom's jobs go, and the sweep it paused pings again.
    f.round(false).await;
    assert_eq!(f.names(), ["reminder-sweeper-cfg", "reminder-sweeper-dm"]);
    assert_eq!(enabled("reminder-sweeper-dm"), true);
    assert!(f.state.config.get().reminders.paused.is_empty());
}

#[tokio::test]
async fn jobs_on_a_bot_the_agent_hasnt_got_are_said_not_touched() {
    let f = fixture().await;
    f.connect(OWNER).await;
    let unnamed = |id: &str, channel: &str, to: &str| job(id, "family", "", daily("0 8 * * *"), channel, to);
    let mut declared = job("cfg", "family", "tui-weight", daily("0 10 * * 5"), "telegram.tka", "-1002");
    declared["source"] = json!("declarative");
    let before = vec![
        unnamed("a", BOT, "-5599"),
        unnamed("b", "telegram.old", "-7777"),
        job("tobuy", "family", "tobuy-nudge", daily("0 19 */2 * *"), "telegram.tka", "-5599"),
        job("sweep", "family", "reminder-sweeper-car", daily("5 10 * * *"), "telegram.tka", "-1001"),
        declared,
    ];
    *f.provider.cron.lock().unwrap() = before.clone();
    let mut said = BTreeSet::new();
    f.state.config.update(|c| { c.reminders.enabled = true; Ok(()) }).await.unwrap();
    keep_all(&f.state, &Token("device-a".into()), None, &mut said).await;
    assert_eq!(*f.provider.cron.lock().unwrap(), before, "nothing made, moved or removed");
    let notes: Vec<&String> = said.iter().filter(|n| n.contains("hasn't got")).collect();
    let expect = [
        "agent family: b (no name) posts through telegram.old, which family hasn't got: run `zeroclaw cron update b -a family --channel telegram.osom_bot_12345`",
        "agent family: reminder-sweeper-car posts through telegram.tka, which family hasn't got: run `zeroclaw cron update sweep -a family --channel telegram.osom_bot_12345`",
        "agent family: tobuy-nudge posts through telegram.tka, which family hasn't got: run `zeroclaw cron update tobuy -a family --channel telegram.osom_bot_12345`",
        "agent family: tui-weight posts through telegram.tka, which family hasn't got: set its channel to telegram.osom_bot_12345 in ZeroClaw's config.toml",
    ];
    assert_eq!(notes, expect.iter().collect::<Vec<_>>());
}

#[tokio::test]
async fn a_paused_job_stays_paused() {
    let f = fixture().await;
    f.connect(OWNER).await;
    f.space_file("car/reminders.md", &format!("{ROWS}| car-ct | Book the CT | 2027-06-25 | pending | 2027-03-25 | |\n"));
    f.keep().await;
    let mut paused = f.job(&dm(OWNER));
    paused["enabled"] = json!(false);
    *f.provider.cron.lock().unwrap() = vec![paused.clone()];
    f.space_file("car/reminders.md", &format!("{ROWS}| car-ct | Book the CT | 2027-06-25 | pending | 2027-03-25 | |\n| car-tyres | Tyres | 2027-01-10 | pending | — | |\n"));
    assert_eq!(f.changes().await, (vec![], vec![]), "new rows don't remake it");
    f.space_file("car/reminders.md", ROWS);
    assert_eq!(f.changes().await, (vec![], vec![]), "no rows left: it isn't removed either");
    assert_eq!(f.job(&dm(OWNER)), paused);
}

#[tokio::test]
async fn the_dm_is_who_connected_the_bot_not_who_sorts_first() {
    let f = fixture().await;
    f.connect("@zz_cedric").await;
    f.connect("4242").await;
    *f.provider.sessions.lock().unwrap() = vec![json!({"session_id": "telegram_osom_bot_12345_777_zz_cedric"})];
    f.space_file("people/reminders.md", &format!("{ROWS}| mel-gift | Gift | 2026-12-20 | pending | 2026-12-01 | |\n"));
    f.keep().await;
    assert_eq!(f.names(), [dm("777")], "the person let in second sorts first, and isn't the owner");
    let owners = f.state.config.get().spaces["family"].telegram_owners.clone();
    assert_eq!(owners.get(BOT).map(String::as_str), Some("zz_cedric"));
}

#[tokio::test]
async fn adding_someone_to_a_bot_with_no_owner_noted_keeps_its_first_person() {
    let f = fixture().await;
    f.connect("zz_cedric").await;
    // A bot set up before Osom noted owners.
    f.state.config.update(|c| { c.spaces.get_mut("family").unwrap().telegram_owners.clear(); Ok(()) }).await.unwrap();
    f.connect("4242").await;
    let owners = f.state.config.get().spaces["family"].telegram_owners.clone();
    assert_eq!(owners.get(BOT).map(String::as_str), Some("zz_cedric"), "Add a person never makes the one added the owner");
}

#[tokio::test]
async fn an_archived_or_gone_spaces_jobs_go_and_only_its() {
    let f = fixture().await;
    f.connect(OWNER).await;
    f.space_file("car/reminders.md", &format!("{ROWS}| car-ct | Book the CT | 2027-06-25 | pending | 2027-03-25 | |\n"));
    f.round(true).await;
    f.provider.cron.lock().unwrap().extend([
        job("gone", "family", "osom-reminders gone -1", daily("0 10 * * *"), BOT, "-1"),
        job("theirs", "other", "osom-reminders other -2", daily("0 10 * * *"), "telegram.x", "-2"),
    ]);
    f.round(true).await;
    assert_eq!(f.names(), [dm(OWNER).as_str(), "osom-reminders other -2"], "a space no longer in the settings loses its jobs");

    f.state.config.update(|c| { c.spaces.get_mut("family").unwrap().enabled = false; Ok(()) }).await.unwrap();
    f.round(true).await;
    assert_eq!(f.names(), ["osom-reminders other -2"], "archived: its jobs go, another space's stay");
}

#[tokio::test]
async fn a_second_bot_posts_in_the_groups_it_is_in() {
    let f = fixture().await;
    f.connect(OWNER).await;
    const SECOND: &str = "777:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
    f.provider.bot(SECOND, 777, "second_bot");
    let connect = json!({"token": SECOND, "identity": OWNER});
    assert_eq!(f.request("/api/spaces/family/connections/telegram", "device-a", Some(connect)).await.0, 200);
    f.zeroclaw_token("osom_bot_12345", TOKEN);
    f.zeroclaw_token("osom_bot_777", SECOND);
    f.provider.sees(SECOND, json!({"id": -1001, "type": "supergroup", "title": "Car"}));
    f.space_file("README.md", "| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram · Car | -1001 | `car/` |\n");
    f.space_file("car/reminders.md", &format!("{ROWS}| car-ct | Book the CT | 2027-06-25 | pending | 2027-03-25 | |\n"));
    f.keep().await;
    assert_eq!(f.job(CAR)["delivery"]["channel"], "telegram.osom_bot_777", "Telegram says the second bot is in the group");

    // Telegram can't say any more: the job keeps the bot it has.
    f.provider.chats.lock().unwrap().clear();
    f.space_file("car/reminders.md", &format!("{ROWS}| car-ct | Book the CT | 2027-06-25 | pending | 2027-03-25 | |\n| car-tyres | Tyres | 2027-01-10 | pending | — | |\n"));
    let done = f.keep().await;
    assert_eq!((done.made, done.updated), (vec![], vec![CAR.to_string()]));
    assert_eq!(f.job(CAR)["delivery"]["channel"], "telegram.osom_bot_777");
}

#[tokio::test]
async fn a_commit_asks_only_for_the_spaces_it_touches() {
    let f = fixture().await;
    let config = f.state.config.get();
    let repo = config.zeroclaw.dir().join("agents/family/workspace");
    let event = |paths: &[&str]| osom_spaces::Event {
        repo: repo.clone(),
        head: "c1".into(),
        paths: paths.iter().map(|p| p.to_string()).collect(),
        author: "tka".into(),
    };
    let spaces = |paths: &[&str]| crate::integrations::reminder_jobs::touched(&config, &f.state.workspaces, &event(paths));
    assert_eq!(spaces(&["car/reminders.md"]), ["family".to_string()].into());
    assert_eq!(spaces(&["Readme.MD"]), ["family".to_string()].into(), "the space's own README, in any case");
    assert!(spaces(&["car/README.md"]).is_empty(), "a topic's page holds no channel map");
    assert!(spaces(&["car/notes/2026-12-01.md"]).is_empty());
}
