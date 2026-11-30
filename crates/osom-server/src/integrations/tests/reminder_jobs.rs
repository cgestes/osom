use super::*;
use crate::integrations::reminder_jobs::{Done, keep_space};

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

    fn job(&self, name: &str) -> Value {
        self.provider.cron.lock().unwrap().iter().find(|j| j["name"] == name).cloned().unwrap_or_else(|| panic!("no job {name}"))
    }

    async fn keep(&self) -> Done {
        let Ok(done) = keep_space(&self.state, &Token("device-a".into()), "family").await else { panic!("the jobs weren't kept") };
        done
    }
}

const ROWS: &str = "## Active items\n| ID | What | Deadline | Status | Next ping | Deliver to |\n|---|---|---|---|---|---|\n";
const BOT: &str = "telegram.osom_bot_12345";
const OWNER: &str = "1789202166";

#[tokio::test]
async fn a_spaces_reminders_get_one_job_per_chat_through_its_bot() {
    let f = fixture().await;
    let connect = json!({"token": TOKEN, "identity": OWNER});
    assert_eq!(f.request("/api/spaces/family/connections/telegram", "device-a", Some(connect)).await.0, 200);
    f.space_file("README.md", "# Family\n\n| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram · Car | -1001 | `car/` |\n");
    f.space_file("car/mazda-3/reminders.md", &format!("{ROWS}| car-ct | Book the CT | 2027-06-25 | pending | 2027-03-25 | |\n| car-old | Old one | 2025-01-01 | done | — | |\n"));
    f.space_file("people/reminders.md", &format!("{ROWS}| nikki-gift | Gift | 2026-12-20 | pending | 2026-12-01 | |\n"));
    f.space_file("tui/reminders.md", &format!("{ROWS}| tui-vax | Vaccines | 2026-12-05 | pending | 2026-12-02 | Telegram · Car |\n"));
    *f.provider.cron.lock().unwrap() = vec![
        job("old-car", "family", "reminder-sweeper-car", daily("5 10 * * *"), "telegram.tka", "-1001"),
        job("tobuy", "family", "tobuy-amazon-nudge", daily("0 19 */2 * *"), "telegram.tka", "-5599"),
        job("once", "family", "pregnancy-1dec", json!({"kind": "at", "at": "2026-12-01T11:00:00Z"}), "telegram.tka", OWNER),
        job("theirs", "other", "reminder-sweeper", daily("0 10 * * *"), "telegram.tka", "42"),
    ];

    let done = f.keep().await;
    let owned = |name: &str, channel: &str, to: &str| ("family".to_string(), name.to_string(), channel.to_string(), to.to_string());
    assert_eq!(
        f.jobs(),
        [
            owned("osom-reminders -1001", BOT, "-1001"),
            owned(&format!("osom-reminders {OWNER}"), BOT, OWNER),
            owned("pregnancy-1dec", "telegram.tka", OWNER),
            owned("tobuy-amazon-nudge", BOT, "-5599"),
            ("other".into(), "reminder-sweeper".into(), "telegram.tka".into(), "42".into()),
        ],
        "a job per chat through the space's bot; the old sweep gone; the other daily job on the space's bot; \
         a one-shot job and another agent's left alone"
    );
    assert!(done.removed.contains(&"reminder-sweeper-car".to_string()), "{done:?}");

    let car = f.job("osom-reminders -1001");
    let prompt = car["prompt"].as_str().unwrap();
    assert!(prompt.contains("`car/mazda-3/reminders.md`: `car-ct`") && prompt.contains("`tui/reminders.md`: `tui-vax`"), "{prompt}");
    assert!(!prompt.contains("car-old"), "a done row isn't pinged");
    assert!(prompt.contains("in this group (Telegram · Car)") && prompt.contains("Anyone in the group can answer"), "{prompt}");
    assert_eq!(car["schedule"]["tz"], "Europe/Paris");
    assert!(car["schedule"]["expr"].as_str().unwrap().ends_with(" 10 * * *"), "{car}");
    assert_eq!(car["allowed_tools"], json!(["file_read", "file_edit", "glob_search"]));
    let dm = f.job(&format!("osom-reminders {OWNER}"));
    assert!(dm["prompt"].as_str().unwrap().contains("`people/reminders.md`: `nikki-gift`"), "a person's reminder goes to the DM, not a group");
    assert_eq!(f.job("tobuy-amazon-nudge")["schedule"], daily("0 19 */2 * *"), "remade as it was");

    // Nothing changed: nothing is made or removed.
    let posts = || f.provider.calls.lock().unwrap().iter().filter(|(m, p, _)| m == "POST" && p == "/api/cron").count();
    let before = posts();
    assert_eq!(f.keep().await, Done::default());
    assert_eq!(posts(), before);

    // The tui row goes to the DM now; the people row is done: the DM job is remade with the new row.
    f.space_file("tui/reminders.md", &format!("{ROWS}| tui-vax | Vaccines | 2026-12-05 | pending | 2026-12-02 | Telegram DM |\n"));
    f.space_file("people/reminders.md", &format!("{ROWS}| nikki-gift | Gift | 2026-12-20 | done | — | |\n"));
    let done = f.keep().await;
    assert_eq!(done.made, [format!("osom-reminders -1001"), format!("osom-reminders {OWNER}")], "{done:?}");
    let dm = f.job(&format!("osom-reminders {OWNER}"));
    assert!(dm["prompt"].as_str().unwrap().contains("`tui/reminders.md`: `tui-vax`") && !dm["prompt"].as_str().unwrap().contains("nikki-gift"));
    assert_eq!(f.jobs().iter().filter(|j| j.1.starts_with("osom-reminders")).count(), 2, "the old copies are gone");

    // A chat no reminder goes to any more loses its job.
    f.space_file("car/mazda-3/reminders.md", ROWS);
    f.keep().await;
    assert!(f.jobs().iter().all(|j| j.1 != "osom-reminders -1001"), "{:?}", f.jobs());
}

#[tokio::test]
async fn a_bot_allowed_by_username_sends_to_its_private_chat_with_them() {
    let f = fixture().await;
    let connect = json!({"token": TOKEN, "identity": "@test_person"});
    assert_eq!(f.request("/api/spaces/family/connections/telegram", "device-a", Some(connect)).await.0, 200);
    f.space_file("people/reminders.md", &format!("{ROWS}| mel-gift | Gift | 2026-12-20 | pending | 2026-12-01 | |\n"));
    assert_eq!(f.keep().await, Done::default(), "no private chat with them yet: the DM's rows wait");

    *f.provider.sessions.lock().unwrap() = vec![json!({"session_id": "telegram_osom_bot_12345_4242_test_person"})];
    f.keep().await;
    assert_eq!(f.jobs(), [("family".to_string(), "osom-reminders 4242".to_string(), BOT.to_string(), "4242".to_string())]);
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
