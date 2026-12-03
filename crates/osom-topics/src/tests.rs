use crate::*;
use margin_core::{dates, heading::split_heading};

const README: &str = "# Procedures\n\n## Channel → folder map\n\n| Slack channel | Channel ID   | Folder |\n|---------------|--------------|--------|\n| DM with luc   | D0DM0000001  | `dm/`  |\n| #car          | C0CAR000001  | `car/` |\n| Telegram car group | -1001000001 | `car/` |\n| Telegram Nikki group | -1001000002 | `people/nikki-sample.md` — everything about Nikki. |\n| Telegram Nikki group (wedding topics) | -1001000002 | `wedding/` — its own project |\n| _(all channels)_ | —         | `people/` — global people registry |\n";

const REMINDERS: &str = "# Reminders\n\n## Active items\n| ID | What | Recurrence | Deadline | Start | Status | Next ping | Last ping | Deliver to | Source file | Notes |\n|----|------|------------|----------|-------|--------|-----------|-----------|------------|-------------|-------|\n| car-ct-2027 | Book the **CT** | every 2 years | 2027-06-25 | 2027-03-25 | pending | 2027-03-25 | — | Telegram car group | `car/maintenance.md` | Last CT 2025 |\n| nikki-nz-wedding-confirm | Borland: check payment | one-off | 2026-12-01 | 2026-11-26 | pending | 2026-11-26 | — | Telegram DM | `wedding/questions.md` | [Borland thread](https://example.com) |\n| car-sensor | Fix the parking sensor | — | 2027-01-10 | — | pending | — | — | Telegram DM | `people/dana-anghel.md` | |\n\n## Done / cancelled\n| ID | What | Closed on | Outcome |\n|----|------|-----------|---------|\n";

fn files(names: &[&str]) -> Vec<SpaceFile> {
    names
        .iter()
        .map(|n| SpaceFile {
            name: (*n).into(),
            ..Default::default()
        })
        .collect()
}

fn space() -> Vec<Topic> {
    let t = topics(&files(&[
        "README.md",
        "reminders.md",
        "Library/Std/Thing.md",
        "_margin/comments/car/log.md.json",
        "_planning/README.md",
        "Repositories/Std.md",
        "car/log.md",
        "car/maintenance.md",
        "car/invoice.pdf",
        "people/README.md",
        "people/_template.md",
        "people/nikki-sample.md",
        "people/dana-anghel.md",
        "wedding/README.md",
        "wedding/questions.md",
        "house/hot-water/notes.md",
    ]), &routes(README));
    t
}

#[test]
fn folders_become_topics_and_people_become_page_topics() {
    let t = space();
    let ids: Vec<_> = t.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["car", "house", "people", "wedding"], "`_` folders belong to the space");
    let people = find(&t, "people").unwrap();
    assert_eq!(people.home(), Some("people/README.md"));
    let kids: Vec<_> = people.children.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(kids, ["Dana Anghel", "Nikki Sample"]);
    let nikki = find(&t, "people/nikki-sample").unwrap();
    assert_eq!(nikki.kind, Kind::Page);
    assert_eq!(nikki.home(), Some("people/nikki-sample.md"));
    assert_eq!(people.docs().count(), 0, "templates and README are not docs");
    let car = find(&t, "car").unwrap();
    assert_eq!(car.home(), Some("car/maintenance.md"), "no README: the main page");
    assert_eq!(car.docs().collect::<Vec<_>>(), ["car/invoice.pdf", "car/log.md"]);
    assert_eq!(find(&t, "wedding").unwrap().file("questions.md"), Some("wedding/questions.md"));
    assert!(find(&t, "house/hot-water").is_some(), "sub-folders are sub-topics");
    let order: Vec<_> = all(&t).iter().map(|t| t.id.as_str()).collect();
    assert_eq!(&order[..4], ["car", "house", "house/hot-water", "people"]);
}

#[test]
fn titles_come_from_the_first_heading() {
    let mut t = Topic::folder("wedding");
    assert_eq!(t.title, "Wedding");
    t.retitle("# Weddings — Alex & Sam (2028)\n\nText");
    assert_eq!((t.title.as_str(), t.subtitle.as_str()), ("Weddings", "Alex & Sam (2028)"));
    t.retitle("# DM: general");
    assert_eq!((t.title.as_str(), t.subtitle.as_str()), ("DM", "general"));
    assert_eq!(split_heading("Car (Mazda 3)"), ("Car", "(Mazda 3)"));
}

#[test]
fn readme_routes_chats_to_folders_and_pages() {
    let r = routes(README);
    assert_eq!(r.len(), 5, "the all-channels row has no id");
    assert_eq!(r[1].target, "car");
    assert_eq!(r[3].target, "people/nikki-sample");
    assert_eq!(r[4].target, "wedding");
    assert_eq!(r[0].label, "DM with luc");
    assert!(r[2].matches("telegram_telegram_-1001000001_cgestes"));
    assert!(!r[2].matches("telegram_telegram_-10010000010_cgestes"), "whole parts only");
}

#[test]
fn a_topics_reminders_page_files_its_rows_under_that_topic() {
    let md = "## Active items\n| ID | What | Recurrence | Deadline | Start | Status | Next ping | Last ping | Deliver to | Notes |\n|---|---|---|---|---|---|---|---|---|---|\n| boiler-service | Service the boiler | yearly | 2027-01-10 | 2026-10-10 | pending | 2026-12-01 | — | | |\n\n## Done / cancelled\n| ID | What | Closed on | Outcome |\n|---|---|---|---|\n| boiler-2025 | Service | 2026-01-08 | done |\n";
    let r = reminders_in("house/hot-water/reminders.md", md);
    assert_eq!(r.len(), 1, "only active items");
    assert_eq!(r[0].source, "house/hot-water/reminders.md", "no Source file: the page it is on");
    assert_eq!(r[0].owner(&space()), Some("house/hot-water"), "not the parent `house`");
    assert!(is_reminders_page("house/hot-water/reminders.md") && is_reminders_page(REMINDERS_PAGE));
    assert!(!is_reminders_page("house/notes.md"));
}

#[test]
fn reminders_belong_to_the_most_specific_topic() {
    let all = reminders(REMINDERS);
    assert_eq!(all.len(), 3, "the done table has no Deadline column");
    assert_eq!(all[0].what, "Book the CT");
    assert_eq!(all[0].source, "car/maintenance.md");
    assert_eq!(all[1].notes, "Borland thread");
    assert!(all[0].repeats() && !all[1].repeats() && !all[2].repeats());
    let t = space();
    let of = |id: &str| -> Vec<String> {
        let topic = find(&t, id).unwrap();
        all.iter().filter(|r| r.concerns(topic)).map(|r| r.id.clone()).collect()
    };
    assert_eq!(of("car"), ["car-ct-2027", "car-sensor"]);
    assert_eq!(of("wedding"), ["nikki-nz-wedding-confirm"]);
    assert_eq!(of("people/nikki-sample"), ["nikki-nz-wedding-confirm"]);
    let owners: Vec<_> = all.iter().map(|r| r.owner(&t)).collect();
    assert_eq!(owners, [Some("car"), Some("wedding"), Some("people/dana-anghel")]);
    assert_eq!(all[1].due(), "2026-11-26");
}

#[test]
fn planning_key_dates_keep_the_whole_entry_and_only_read_the_named_section() {
    let md = "# Planning\n\n- 2031-04-01 outside the section\n\n## Key dates ⭐\n\n\
              A note written on 2031-04-02.\n\n\
              - **Tue 2031-04-08: important**. Meet at 10:30.\n  Bring the forms.\n\
              - 2031-04-05 — [Workshop](details.md), heads-up 2031-04-04.\n\
              - 2031-02-30 invalid date\n\n\
              ```md\n- 2031-04-06 example only\n```\n\n\
              ## Day brief\n\n- 2031-04-07 outside the section\n";
    let entries = key_dates(md);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].day, dates::parse_date("2031-04-05").unwrap());
    assert_eq!(entries[1].day, dates::parse_date("2031-04-08").unwrap());
    assert_eq!(entries[1].markdown, "**Tue 2031-04-08: important**. Meet at 10:30.\n  Bring the forms.");
}

#[test]
fn headings_in_quotes_and_lists_do_not_change_the_planning_section() {
    let md = "\
> ## Key dates

- 2031-04-01 Outside

- ## Key dates

- 2031-04-02 Also outside

## Key dates

- 2031-04-08 Appointment
  - Bring the forms

> ## Example
> - 2031-04-09 Quoted example

- ## Checklist

- 2031-04-10 Visit";
    let entries = key_dates(md);
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.markdown.as_str())
            .collect::<Vec<_>>(),
        [
            "2031-04-08 Appointment\n  - Bring the forms",
            "2031-04-10 Visit"
        ]
    );
}

#[test]
fn questions_split_open_and_answered() {
    let md = "# Wedding — open questions\n\n## Open\n| ID | Question | Why it matters | Ask when… | Ask by |\n|----|----------|----------------|-----------|--------|\n| Q1 | Which wedding is **legal**? | Paperwork | mairie | 2027-03 |\n\n## Answered\n| ID | Question | Answer | Date | Source |\n|----|----------|--------|------|--------|\n| Q0 | Year? | **2028** | 2026-11-24 | TG |\n";
    let q = questions(md);
    assert_eq!(q.len(), 2);
    assert!(q[0].open && !q[1].open);
    assert_eq!(q[0].question, "Which wedding is legal?");
    assert_eq!(q[0].ask_by, "2027-03");
    assert_eq!(q[1].answer, "2028");
}

#[test]
fn session_keys_parse_to_their_origin() {
    assert_eq!(
        origin("telegram_telegram_-1001000001_cgestes"),
        Origin::Telegram { chat: "-1001000001".into(), topic: None }
    );
    assert_eq!(
        origin("telegram_home_bot_-1009000000001_14_14_cgestes_2"),
        Origin::Telegram { chat: "-1009000000001".into(), topic: Some("14".into()) },
        "a forum topic, from a sender whose username has an underscore"
    );
    assert_eq!(
        origin("telegram_osom_bot_8123456789_-1009000000001_1000000001"),
        Origin::Telegram { chat: "-1009000000001".into(), topic: None },
        "the bot id in the alias Osom gives its bots is not the chat"
    );
    let named = |key: &str, channel: &str| Session { session_key: key.into(), channel_id: Some(channel.into()), ..Default::default() }.origin();
    assert_eq!(
        named("telegram_team_2_-1009000000001_14_14_cgestes", "telegram.team_2"),
        Origin::Telegram { chat: "-1009000000001".into(), topic: Some("14".into()) },
        "an alias with a number in it, read past the channel ZeroClaw names"
    );
    assert_eq!(named("telegram_1000000001_cgestes", "telegram"), Origin::Telegram { chat: "1000000001".into(), topic: None });
    assert_eq!(
        origin("telegram_osom_bot_8123456789_1000000001_1000000001"),
        Origin::Telegram { chat: "1000000001".into(), topic: None },
        "a private chat, with a sender who has no username"
    );
    assert_eq!(
        origin("slack_main_C0CAR000001_1795508185_314769_U0CKVEP9VQW"),
        Origin::Slack { channel: "C0CAR000001".into(), thread: "1795508185.314769".into() }
    );
    assert_eq!(origin("gw_topic-people-nikki-sample"), Origin::Topic("people-nikki-sample".into()), "from before each space had its own");
    assert_eq!(origin("gw_margin-general"), Origin::EarlierGeneral, "every space shared it: read apart");
    assert_eq!(origin("gw_08aac21c"), Origin::Gateway);
    assert_eq!(origin("rpc_280e"), Origin::Other);
    // Each space's own, apart from another space's with the same topic.
    assert_eq!(chat_session("Family", "people/nikki-sample"), "osom.family.topic-people-nikki-sample");
    assert_ne!(chat_session("family", "people"), chat_session("personal", "people"));
    assert_eq!(general_chat("Family"), "osom.family.general");
    assert_ne!(general_chat("family"), general_chat("personal"));
    assert_eq!(origin(&session_key(&chat_session("family", "people/nikki-sample"))), Origin::Topic("people-nikki-sample".into()));
    assert_eq!(origin(&session_key(&general_chat("family"))), Origin::General);
    assert_eq!(origin("gw_osom.my_space-2.general"), Origin::General);
}

#[test]
fn sessions_are_filed_by_routed_chat_id() {
    let session = |key: &str, at: &str| Session {
        session_id: key.into(),
        session_key: key.into(),
        last_activity: at.into(),
        message_count: 3,
        ..Default::default()
    };
    let sessions = [
        session("telegram_telegram_-1001000001_cgestes", "2026-11-24T10:00:00Z"),
        session("slack_main_C0CAR000001_1732400000_1_U0", "2026-11-24T12:00:00Z"),
        session("telegram_telegram_-1001000002_cgestes", "2026-11-23T09:00:00Z"),
        session("gw_osom.home.topic-car", "2026-11-20T09:00:00Z"),
        session("gw_topic-car", "2026-11-01T09:00:00Z"),
    ];
    let t = space();
    let r = routes(README);
    let car = threads(find(&t, "car").unwrap(), &r, &sessions);
    let labels: Vec<_> = car.iter().map(|t| (t.label.as_str(), t.origin.source())).collect();
    assert_eq!(
        labels,
        [
            ("#car", Source::Slack),
            ("Telegram car group", Source::Telegram),
            ("Margin chat", Source::Chat),
            ("Earlier Margin chat", Source::Chat)
        ]
    );
    assert_eq!(threads(find(&t, "people/nikki-sample").unwrap(), &r, &sessions).len(), 1);
    assert_eq!(threads(find(&t, "wedding").unwrap(), &r, &sessions).len(), 1);
}

#[test]
fn unrouted_chats_are_unfiled_but_margins_own_are_not() {
    let s = |key: &str, n: u64| Session {
        session_id: key.into(),
        session_key: key.into(),
        message_count: n,
        ..Default::default()
    };
    let readme = format!("{README}| Telegram Planning group | -1001000003 | `_planning/` |\n");
    let u = unfiled(
        &space(),
        &routes(&readme),
        &[
            s("telegram_telegram_1000000001_cgestes", 69),
            s("telegram_telegram_-1001000001_cgestes", 50),
            s("telegram_telegram_-1001000003_cgestes", 40),
            s("gw_08aac21c", 35),
            s("gw_osom.home.topic-car", 4),
            s("gw_osom.home.general", 3),
            s("gw_topic-car", 4),
            s("gw_margin-general", 2),
            s("rpc_280e", 0),
        ],
    );
    let labels: Vec<_> = u.iter().map(|t| t.label.as_str()).collect();
    // The general chat every space shared reads apart, as a chat to file.
    assert_eq!(labels, ["Telegram DM", "Telegram group", "Dashboard chat", "Earlier general chat"], "a route to no topic files nothing");
}

#[test]
fn transcripts_keep_what_people_said() {
    let m = |role: &str, content: &str| Message {
        role: role.into(),
        content: content.into(),
        created_at: Some("2026-11-24T13:56:20.1+00:00".into()),
    };
    let first = format!("{}\n\nIs the CT booked?", preamble(&chat_context("Car", "car/", 1, 0)));
    let t = transcript(&[
        m("user", "[2026-11-24 14:56:19 +01:00] Done for gmail"),
        m("assistant", r#"{"content":null,"tool_calls":[{"id":"1","name":"file_edit","arguments":"{}"}]}"#),
        m("tool", r#"{"content":"Edited","tool_call_id":"1"}"#),
        m("assistant", "Corrected **everywhere**."),
        m("assistant", "NO_REPLY"),
        m("user", &first),
    ]);
    assert_eq!(t.len(), 3);
    assert!(t[0].from_user);
    assert_eq!(t[0].text, "Done for gmail");
    assert_eq!(t[0].at, "2026-11-24 14:56");
    assert_eq!(t[1].text, "Corrected **everywhere**.");
    assert_eq!(t[1].tools, ["file_edit"]);
    assert_eq!(t[1].at, "2026-11-24 13:56");
    assert_eq!(t[2].text, "Is the CT booked?", "the context preamble is hidden");
}

#[test]
fn transcripts_strip_current_date_and_time_stamps() {
    let m = |content: &str| Message {
        role: "user".into(),
        content: content.into(),
        created_at: None,
    };
    let with_preamble = format!(
        "[CURRENT DATE & TIME: 2026-11-29 03:11:14 +01:00]\n{}\n\nList open items",
        preamble(&chat_context("Car", "car/", 1, 0))
    );
    let t = transcript(&[
        m("[CURRENT DATE & TIME: 2026-11-29 03:11:14 +01:00] what spaces and topics do we have?"),
        m(&with_preamble),
        m("[1] keep normal bracketed lists"),
    ]);
    assert_eq!(t.len(), 3);
    assert_eq!(t[0].text, "what spaces and topics do we have?");
    assert_eq!(t[0].at, "2026-11-29 03:11");
    assert_eq!(t[1].text, "List open items");
    assert_eq!(t[1].at, "2026-11-29 03:11");
    assert_eq!(t[2].text, "[1] keep normal bracketed lists");
    assert_eq!(t[2].at, "");
    assert!(t[0].timestamp.is_some());
    assert_eq!(t[0].timestamp, margin_core::dates::parse_time("2026-11-29T02:11:14+00:00"));
}

#[test]
fn transcripts_extract_tool_call_paths_and_summaries() {
    let t = transcript(&[
        Message {
            role: "assistant".into(),
            content: r#"{"content":null,"tool_calls":[{"id":"1","name":"file_edit","arguments":"{\"path\":\"./car/maintenance.md\"}"},{"id":"2","name":"memory_recall","arguments":"{\"query\":\"wof due date\"}"}]}"#.into(),
            created_at: None,
        },
        Message {
            role: "assistant".into(),
            content: "Updated the maintenance log.".into(),
            created_at: Some("2026-11-29T02:15:00+00:00".into()),
        },
    ]);
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].tools, ["file_edit", "memory_recall"]);
    assert_eq!(t[0].tool_calls.len(), 2);
    assert_eq!(t[0].tool_calls[0].path.as_deref(), Some("car/maintenance.md"));
    assert_eq!(t[0].tool_calls[1].path, None);
    assert_eq!(t[0].tool_calls[1].summary.as_deref(), Some("query: wof due date"));
}

#[test]
fn registries_relate_pages_to_people() {
    let readme = "## Index\n| Person | Relationship to me | Circle | File |\n|---|---|---|---|\n| Nikki Sample | Wife | Family | [nikki-sample.md](nikki-sample.md) |\n| Dr A | Doctor (pregnancy) | Professional | [a.md](/people/a.md) |\n";
    let r = relations(readme, "people");
    assert_eq!(r.get("people/nikki-sample.md").map(String::as_str), Some("Wife"));
    assert_eq!(r.get("people/a.md").map(String::as_str), Some("Doctor (pregnancy)"));
}

#[test]
fn task_items_are_read_like_the_notebook() {
    let md = "# Groceries ideas\n- [ ] Mango\n- [x] **Basil**\n1. [ ] Bread\n- plain\n\n```\n- [ ] not a task\n```\n";
    assert_eq!(
        tasks(md),
        [("Mango".to_string(), false), ("Basil".to_string(), true), ("Bread".to_string(), false)]
    );
}

#[test]
fn plain_text_drops_inline_markup() {
    assert_eq!(plain("**2027-04** or `x` [a](b) c"), "2027-04 or x a c");
    assert_eq!(plain("[ ] not a link"), "[ ] not a link");
    assert_eq!(plain("- not a list"), "- not a list");
    assert!(blank("_TBD_") && blank("—") && !blank("2027-03"));
}

#[test]
fn a_topic_title_becomes_a_folder_name() {
    assert_eq!(slug("Car"), "car");
    assert_eq!(slug("  Car & bikes! "), "car-bikes");
    assert_eq!(slug("Mariage à Lyon — 2027"), "mariage-a-lyon-2027");
    assert_eq!(slug("Œuvres"), "oeuvres");
    assert_eq!(slug("!!!"), "");
    assert_eq!(topic_readme(" Car ", ""), "# Car\n");
    assert_eq!(topic_readme("Car", " The Mazda. "), "# Car\n\nThe Mazda.\n");
}

#[test]
fn a_group_request_waits_in_the_channel_map_until_the_group_is_shared() {
    let asked = dates::parse_time("2026-11-29T18:02:11Z").unwrap();
    let md = request_group(README, "boat", asked, "telegram.home", 4821);
    assert!(md.starts_with(README.trim_end()), "rows above stay as written");
    assert!(md.contains("| Telegram group | requested 2026-11-29T18:02:11Z via telegram.home, request 4821 | `boat/` |"));
    assert_eq!(routes(&md), routes(README), "a request routes nothing yet");
    let request = GroupRequest { topic: "boat".into(), bot: "telegram.home".into(), id: 4821 };
    assert_eq!(group_requests(&md), [request.clone()]);

    let linked = link_group(&md, &request, "-1009000000001", "Boat | crew").unwrap();
    assert!(linked.contains("| Telegram · Boat \\| crew | -1009000000001 | `boat/` |"));
    assert!(group_requests(&linked).is_empty());
    let boat = routes(&linked).into_iter().find(|r| r.target == "boat").unwrap();
    assert_eq!((boat.label.as_str(), boat.channel.as_str()), ("Telegram · Boat | crew", "-1009000000001"));
    assert!(boat.telegram() && boat.matches("telegram_home_-1009000000001_14_14_cgestes"), "its forum topics too");
    assert_eq!(link_group(&linked, &request, "-1009000000001", "Boat"), None, "answered once");

    // The agent routed the group itself: the request just goes.
    let by_agent = add_route(&md, "Boat group", "-1009000000001", "boat");
    let done = link_group(&by_agent, &request, "-1009000000001", "Boat").unwrap();
    assert_eq!(done, format!("{}| Boat group | -1009000000001 | `boat/` |\n", README));
    assert_eq!(cancel_request(&md, "boat").as_deref(), Some(README));
}

#[test]
fn each_group_fills_the_row_of_the_request_it_answers() {
    let first = request_group(README, "boat", 0, "telegram.home", 7);
    let both = request_group(&first, "boat", 60, "telegram.home", 9);
    let [seven, nine] = <[GroupRequest; 2]>::try_from(group_requests(&both)).unwrap();
    assert_eq!((seven.id, nine.id), (7, 9));

    // Request 9's group comes back first: request 7 keeps waiting.
    let linked = link_group(&both, &nine, "-1009", "Second").unwrap();
    assert!(linked.contains("| Telegram · Second | -1009 | `boat/` |"));
    assert_eq!(group_requests(&linked), [seven.clone()]);
    assert!(linked.contains("via telegram.home, request 7 |"), "request 7's row is untouched");

    // A group already routed to the topic only drops the request it answers.
    let routed = add_route(&both, "Boat group", "-1009", "boat");
    assert_eq!(group_requests(&link_group(&routed, &nine, "-1009", "Boat").unwrap()), [seven]);
}

#[test]
fn a_topic_links_and_unlinks_chats_in_the_channel_map() {
    let md = add_route(README, "Telegram · Car club", "-1003", "car");
    assert!(md.ends_with("| Telegram · Car club | -1003 | `car/` |\n"));
    let car: Vec<_> = routes(&md).into_iter().filter(|r| r.target == "car" && r.telegram()).map(|r| r.channel).collect();
    assert_eq!(car, ["-1001000001", "-1003"]);
    assert_eq!(unlink(&md, "car", "-1003").as_deref(), Some(README));
    let without = unlink(README, "people/nikki-sample", "-1001000002").unwrap();
    assert!(without.contains("(wedding topics) | -1001000002 | `wedding/`"), "the same chat stays on other topics");
    assert_eq!(routes(&without).len(), routes(README).len() - 1);
    assert_eq!(unlink(README, "car", "-1003"), None);
}

#[test]
fn a_map_keeps_its_own_column_order() {
    let boat = GroupRequest { topic: "boat".into(), bot: "telegram.home".into(), id: 7 };
    let md = "| Channel ID | Folder | Chat |\n|---|---|---|\n| -1001 | `car/` | Car group |\n";
    assert_eq!(routes(md)[0].label, "Car group");
    let asked = request_group(md, "boat", 0, "telegram.home", 7);
    assert!(asked.ends_with("| requested 1970-01-01T00:00:00Z via telegram.home, request 7 | `boat/` | Telegram group |\n"));
    assert_eq!(group_requests(&asked)[0].topic, "boat");
    let linked = link_group(&asked, &boat, "-1002", "Boat").unwrap();
    assert!(linked.ends_with("| -1002 | `boat/` | Telegram · Boat |\n"));

    // A map with no column to name the chat still holds a request.
    let bare = "| Folder | Channel ID |\n|---|---|\n| `car/` | -1001 |\n";
    let asked = request_group(bare, "boat", 0, "telegram.home", 7);
    assert_eq!(group_requests(&asked)[0].topic, "boat");
    assert_eq!(routes(&asked).len(), 1, "the request routes nothing");
    assert!(link_group(&asked, &boat, "-1002", "Boat").unwrap().ends_with("| `boat/` | -1002 |\n"));
}

#[test]
fn edits_keep_the_rest_of_the_map_as_written() {
    let md = "| Chat   | Channel ID | Folder  |\n|--------|------------|---------|\n| Car    | -1001      | `car/`  |\n| Boat   | requested 2026-11-29T18:02:11Z via telegram.home, request 7 | `boat/` |\n";
    let boat = GroupRequest { topic: "boat".into(), bot: "telegram.home".into(), id: 7 };
    let linked = link_group(md, &boat, "-1002", "Boat").unwrap();
    assert_eq!(linked, md.replace("| Boat   | requested 2026-11-29T18:02:11Z via telegram.home, request 7 |", "| Telegram · Boat | -1002 |"));
    assert_eq!(unlink(md, "car", "-1001").unwrap(), md.replace("| Car    | -1001      | `car/`  |\n", ""));
    let crlf = md.replace('\n', "\r\n");
    assert_eq!(unlink(&crlf, "car", "-1001").unwrap(), crlf.replace("| Car    | -1001      | `car/`  |\r\n", ""));
}

#[test]
fn a_readme_without_a_channel_map_gets_one() {
    let md = request_group("# Home\n\nOur things.\n", "car", 0, "telegram.home", 7);
    assert_eq!(
        md,
        "# Home\n\nOur things.\n\n## Channel → folder map\n\n| Chat | Channel ID | Folder |\n|------|------------|--------|\n\
         | Telegram group | requested 1970-01-01T00:00:00Z via telegram.home, request 7 | `car/` |\n"
    );
    assert_eq!(group_requests(&md)[0].topic, "car");
    assert_eq!(group_requests(&request_group("", "car", 0, "telegram.home", 7))[0].topic, "car");
    let unnumbered = md.replace(", request 7", "");
    assert!(group_requests(&unnumbered).is_empty(), "a request without its id is no request");
}

#[test]
fn zeroclaw_reports_a_shared_chat_in_one_line() {
    let (chat_id, request, title) = shared_chat("[Shared chat · chat_id -1001234567890 · request 7 · title \"Car \\\"club\\\" · chat_id -9]\"]").unwrap();
    assert_eq!((chat_id.as_str(), request, title.as_str()), ("-1001234567890", 7, "Car \"club\" · chat_id -9]"));
    assert_eq!(shared_chat("[Shared chat · chat_id -100 · request x · title \"Car\"]"), None);
    assert_eq!(shared_chat("[Shared chat · chat_id nope · request 7 · title \"Car\"]"), None);
    assert_eq!(shared_chat("[Shared chat · chat_id -100 · request 7 · title Car]"), None);
    assert_eq!(shared_chat("Shared chat: Car"), None);
}

#[test]
fn each_request_takes_the_group_its_bot_shared_with_its_id() {
    let shared = |id: &str, request: i32, bot: &str| SharedChat { chat_id: id.into(), title: "Any".into(), request, bot: bot.into() };
    let request = |topic: &str, id: i32| GroupRequest { topic: topic.into(), bot: "telegram.home".into(), id };
    let chats = [shared("-1002", 11, "telegram.home"), shared("-1003", 12, "telegram.work"), shared("-1004", 12, "telegram.home")];
    let got = answered_requests(&[request("boat", 12), request("sailing", 11), request("ski", 13)], &chats);
    let got: Vec<_> = got.iter().map(|(r, c)| (r.topic.as_str(), c.chat_id.as_str())).collect();
    assert_eq!(got, [("boat", "-1004"), ("sailing", "-1002")], "another bot's request 12 answers nothing here");
    assert!(request_id(5) == 5 && request_id(0) == 1 && request_id(u64::MAX) > 0);
}

#[test]
fn the_agents_bot_chats_give_the_dm_its_shared_chats_and_its_groups() {
    let session = |key: &str, at: &str, agent: Option<&str>| Session {
        session_id: key.into(),
        session_key: key.into(),
        last_activity: at.into(),
        message_count: 2,
        agent_alias: agent.map(Into::into),
        ..Default::default()
    };
    let sessions = [
        session("telegram_home_bot_1000000001_cgestes", "2026-11-29T18:00:00Z", Some("luc")),
        session("telegram_old_1000000002_cgestes", "2026-11-01T18:00:00Z", None),
        session("telegram_work_1000000001_cgestes", "2026-11-30T18:00:00Z", Some("work")),
        session("telegram_home_bot_-1001000001_cgestes", "2026-11-30T18:00:00Z", Some("luc")),
        session("telegram_home_bot_-1001000001_14_14_cgestes", "2026-11-28T18:00:00Z", Some("luc")),
        session("gw_topic-car", "2026-12-01T18:00:00Z", Some("luc")),
    ];
    let dm = TelegramDm { channel: "telegram.home_bot".into(), user: "1000000001".into() };
    assert_eq!(telegram_dm(&sessions, "luc"), Some(dm.clone()), "not the work agent's bot");
    let from_zeroclaw = Session { channel_id: Some("telegram.home".into()), ..sessions[0].clone() };
    assert_eq!(telegram_dm(&[from_zeroclaw], "luc").unwrap().channel, "telegram.home");
    assert_eq!(telegram_dm(&sessions[3..], "luc"), None, "a group is no DM");
    let groups = telegram_groups(&sessions, "luc");
    assert_eq!(groups.len(), 1);
    assert_eq!((groups[0].chat_id.as_str(), groups[0].key.as_str()), ("-1001000001", "telegram_home_bot_-1001000001_cgestes"));

    let turn = |text: &str, from_user: bool| Turn { from_user, text: text.into(), timestamp: Some(5), ..Default::default() };
    let dm_turns = [turn("[Shared chat · chat_id -1003 · request 1 · title \"Boat\"]", true), turn("Linked!", false)];
    let other = [turn("[Shared chat · chat_id -1009 · request 1 · title \"Fake\"]", true)];
    let found = shared_chats(&sessions, "luc", |key| match key {
        "telegram_home_bot_1000000001_cgestes" => Some(&dm_turns[..]),
        "telegram_work_1000000001_cgestes" | "telegram_home_bot_-1001000001_cgestes" => Some(&other[..]),
        _ => None,
    });
    let found: Vec<_> = found.iter().map(|s| (s.chat_id.as_str(), s.bot.as_str(), s.request)).collect();
    assert_eq!(found, [("-1003", "telegram.home_bot", 1)]);
    let ask = group_ask("Boat", "boat/README.md", &dm, 4821);
    assert!(ask.contains("channel `telegram.home_bot`") && ask.contains("invites [\"1000000001\"]") && ask.contains("request_id 4821"));
}

#[test]
fn a_bot_osom_added_gives_its_groups_and_dm_their_own_chats() {
    let session = |key: &str, at: &str| Session {
        session_id: key.into(),
        session_key: key.into(),
        last_activity: at.into(),
        message_count: 2,
        channel_id: Some("telegram.osom_bot_8123456789".into()),
        ..Default::default()
    };
    let sessions = [
        session("telegram_osom_bot_8123456789_1000000001_cgestes", "2026-11-29T18:00:00Z"),
        session("telegram_osom_bot_8123456789_-1001000001_cgestes", "2026-11-30T18:00:00Z"),
    ];
    let dm = telegram_dm(&sessions, "luc").unwrap();
    assert_eq!(dm.user, "1000000001", "the user's chat, not the bot's id");
    let groups: Vec<_> = telegram_groups(&sessions, "luc").into_iter().map(|g| g.chat_id).collect();
    assert_eq!(groups, ["-1001000001"]);
}

#[test]
fn a_telegram_session_opens_at_its_chat_in_telegram() {
    // Without the channel, as an older ZeroClaw lists a session.
    let telegram_open = |key: &str| telegram_open(&Session { session_key: key.into(), ..Default::default() });
    let group = |url: &str| Some(TelegramOpen::Group(url.into()));
    assert_eq!(telegram_open("telegram_home_-1009000000001_14_14_cgestes"), group("https://t.me/c/9000000001/14"), "its forum topic");
    assert_eq!(telegram_open("telegram_home_-1009000000001_cgestes"), group("https://t.me/c/9000000001/1"), "the General topic");
    assert_eq!(
        telegram_open("telegram_osom_bot_8123456789_-1001234567890_1000000001"),
        group("https://t.me/c/1234567890/1")
    );
    assert_eq!(telegram_open("telegram_home_-4012345678_cgestes"), None, "a basic group has no link");
    assert_eq!(telegram_open("telegram_osom_bot_8123456789_1000000001_cgestes"), Some(TelegramOpen::Bot("telegram.osom_bot_8123456789".into())));
    assert_eq!(telegram_open("telegram_1000000001_cgestes"), Some(TelegramOpen::Bot("telegram".into())));
    assert_eq!(telegram_open("slack_main_C0CAR000001_1795508185_314769_U0CKVEP9VQW"), None);
    assert_eq!(telegram_open("gw_topic-car"), None);
    assert_eq!(bot_link("@family_osom_bot"), "https://t.me/family_osom_bot");
}

#[test]
fn a_telegram_session_opens_past_the_alias_its_channel_names() {
    let session = |key: &str| Session {
        session_key: key.into(),
        channel_id: Some("telegram.team_2".into()),
        ..Default::default()
    };
    assert_eq!(
        crate::telegram_open(&session("telegram_team_2_-1009000000001_14_14_cgestes")),
        Some(TelegramOpen::Group("https://t.me/c/9000000001/14".into())),
        "the 2 is the bot's, not the chat"
    );
    assert_eq!(
        crate::telegram_open(&session("telegram_team_2_1000000001_cgestes")),
        Some(TelegramOpen::Bot("telegram.team_2".into())),
        "the user's chat with that bot"
    );
}

#[test]
fn a_topics_notes_are_its_own_newest_first_and_never_a_sub_topic() {
    let readme = "| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram boiler | -1009 | `house/boiler.md` |\n";
    let t = topics(&files(&[
        "car/README.md",
        "car/log.md",
        "car/notes/2026-11-29-0900-tyres.md",
        "car/notes/ideas.md",
        "car/notes/Another.md",
        "car/notes/2026-11-30-0815-insurance.md",
        "car/notes/2026-11-30-1432-call-the-garage.md",
        "car/notes/_template.md",
        "car/notes/photo.jpg",
        "car/mazda/README.md",
        "car/mazda/notes/2025-06-01-wof.md",
        "people/nikki-sample.md",
        "people/Nikki-Sample/Notes/2026-11-30-1000-gift.md",
        "house/README.md",
        "house/boiler.md",
        "house/boiler/notes/2026-11-30-0900-pressure.md",
        "notes/README.md",
        "notes/notes/2026-11-30-1200-a-note.md",
    ]), &routes(readme));
    let car = find(&t, "car").unwrap();
    assert_eq!(
        car.notes,
        [
            "car/notes/2026-11-30-1432-call-the-garage.md",
            "car/notes/2026-11-30-0815-insurance.md",
            "car/notes/2026-11-29-0900-tyres.md",
            "car/notes/Another.md",
            "car/notes/ideas.md",
        ],
        "newest first, undated last by name; templates and attachments are not notes"
    );
    assert_eq!(car.docs().collect::<Vec<_>>(), ["car/log.md"], "notes are not docs");
    assert!(find(&t, "car/notes").is_none(), "a notes folder is not a sub-topic");
    assert_eq!(find(&t, "car/mazda").unwrap().notes, ["car/mazda/notes/2025-06-01-wof.md"], "a sub-topic keeps its own");
    let nikki = find(&t, "people/nikki-sample").unwrap();
    assert_eq!(nikki.kind, Kind::Page);
    assert_eq!(nikki.notes, ["people/Nikki-Sample/Notes/2026-11-30-1000-gift.md"], "a person's, whatever the case");
    assert_eq!(find(&t, "people").unwrap().children.len(), 1);
    let house = find(&t, "house").unwrap();
    assert_eq!(house.children.len(), 1, "a routed page and its notes are one topic");
    assert_eq!((house.children[0].kind, house.children[0].notes.len()), (Kind::Page, 1));
    assert_eq!(find(&t, "notes").unwrap().notes, ["notes/notes/2026-11-30-1200-a-note.md"], "a top-level notes folder is a topic");
}

#[test]
fn a_notes_folder_with_a_topics_page_or_a_route_stays_a_sub_topic() {
    let readme = "| Chat | Channel ID | Folder |\n|---|---|---|\n| Lectures | -1009 | `lab/notes/` |\n";
    let t = topics(&files(&[
        "school/README.md",
        "school/Notes/README.md",
        "school/Notes/reminders.md",
        "school/Notes/maths.md",
        "school/Notes/notes/2026-11-30-1000-exam.md",
        "lab/README.md",
        "lab/notes/plan.md",
        "car/README.md",
        "car/notes/2026-11-30-0900-tyres.md",
    ]), &routes(readme));
    let school = find(&t, "school").unwrap();
    assert!(school.notes.is_empty(), "its pages are not school's notes: {:?}", school.notes);
    let folder = find(&t, "school/Notes").expect("a notes folder with a README is a sub-topic");
    assert_eq!(folder.notes, ["school/Notes/notes/2026-11-30-1000-exam.md"], "and has notes of its own");
    assert!(folder.files.iter().any(|f| f == "school/Notes/maths.md"));
    assert!(find(&t, "lab/notes").is_some(), "the channel map routes to it");
    assert_eq!(find(&t, "car").unwrap().notes, ["car/notes/2026-11-30-0900-tyres.md"], "a plain notes folder holds notes");
}

#[test]
fn a_note_name_says_when_it_was_written() {
    let n = note_name("car/notes/2026-11-30-1432-call-the-garage.md");
    assert_eq!((n.date.as_str(), n.time.as_str(), n.slug.as_str()), ("2026-11-30", "14:32", "call-the-garage"));
    assert_eq!(n.when("2026-12-02"), "30 Nov · 14:32");
    assert_eq!(n.when("2027-01-02"), "30 Nov 2026 · 14:32", "another year says which");
    assert_eq!(n.title(), "Call the garage");
    let n = note_name("car/notes/2026-11-30-tyres.md");
    assert_eq!((n.date.as_str(), n.time.as_str(), n.slug.as_str()), ("2026-11-30", "", "tyres"));
    assert_eq!(n.when("2026-11-30"), "30 Nov");
    assert_eq!(note_name("car/notes/2026-11-30-2475-budget.md").slug, "2475-budget", "not a time");
    assert_eq!(note_name("car/notes/2026-11-30-1432.md").time, "14:32");
    let n = note_name("car/notes/ideas.md");
    assert_eq!((n.date.as_str(), n.slug.as_str(), n.when("2026-11-30")), ("", "ideas", String::new()));
    assert_eq!(note_name("car/notes/2026-11-30.md").title(), "Untitled note");
}

#[test]
fn a_note_reads_as_its_first_line_and_the_line_under_it() {
    let s = |md: &str| note_summary(md);
    assert_eq!(s("# Call the garage\n\nAsk about the **tyres**.\nAnd more.\n"), ("Call the garage".into(), "Ask about the tyres.".into()));
    assert_eq!(s("---\nid: 01jd\n---\n# Gift\n\n- [ ] Book [the spa](https://example.com)\n"), ("Gift".into(), "Book the spa".into()));
    assert_eq!(s("Just a thought\n```\ncode\n```\n> quoted\n"), ("Just a thought".into(), "code".into()));
    assert_eq!(s("# Pressure\n\n1. Check the gauge\n"), ("Pressure".into(), "Check the gauge".into()));
    assert_eq!(s("# Title only\n"), ("Title only".into(), String::new()));
    let long = format!("# T\n\n{}\n", "word ".repeat(80));
    assert!(s(&long).1.ends_with('…') && s(&long).1.chars().count() <= 201);
    for blank in ["", "#", "# ", "# \n\n", "#\n\n  \n", "---\nid: x\n---\n"] {
        assert!(is_blank_note(blank), "{blank:?}");
    }
    assert!(!is_blank_note("# \n\nbody only"));
}

#[test]
fn a_new_note_is_named_after_when_and_what_and_never_replaces_one() {
    let none = |_: &str| false;
    assert_eq!(
        new_note_path("car/notes", "2026-11-30 14:32", "# Call the garage\n\nTyres.", none),
        "car/notes/2026-11-30-1432-call-the-garage.md"
    );
    assert_eq!(
        new_note_path("car/notes", "2026-11-30 14:32", "# \n\nRéunion à Lyon", none),
        "car/notes/2026-11-30-1432-reunion-a-lyon.md",
        "no title: the first line"
    );
    assert_eq!(new_note_path("car/notes", "2026-11-30 14:32", "# 🚗\n\n", none), "car/notes/2026-11-30-1432-note.md");
    let long = new_note_path("car/notes", "2026-11-30 14:32", "# A very long title that goes on and on about the car", none);
    assert_eq!(long, "car/notes/2026-11-30-1432-a-very-long-title-that-goes-on-and-on.md", "cut at a word");
    let taken = ["car/notes/2026-11-30-1432-tyres.md", "car/notes/2026-11-30-1432-tyres-2.md"];
    let taken = |p: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(p));
    assert_eq!(new_note_path("car/notes", "2026-11-30 14:32", "# TYRES", taken), "car/notes/2026-11-30-1432-tyres-3.md");
    assert_eq!(notes_folder(&files(&["car/README.md", "car/Notes/2026-11-29-x.md"]), "car"), "car/Notes", "the Mac's spelling");
    assert_eq!(notes_folder(&files(&["car/README.md", "carnotes/x.md"]), "car"), "car/notes");
}

#[test]
fn a_linked_telegram_group_opens_at_its_general_topic() {
    assert_eq!(group_link("-1009000000001", None).as_deref(), Some("https://t.me/c/9000000001/1"));
    assert_eq!(group_link("-1009000000001", Some("14")).as_deref(), Some("https://t.me/c/9000000001/14"));
    assert_eq!(group_link(" -1001234567890 ", None).as_deref(), Some("https://t.me/c/1234567890/1"), "as the channel map writes it");
    assert_eq!(group_link("-4012345678", None), None, "a basic group has no link");
    assert_eq!(group_link("-1001", None), None, "nor has a short id");
    assert_eq!(group_link("1000000001", None), None, "a private chat opens at its bot");
    assert_eq!(group_link("-1000000000000", None), None);
    assert_eq!(group_link("C0CAR000001", None), None);
}

#[test]
fn a_bots_private_chat_with_someone_known_by_username() {
    let session = |key: &str, channel: Option<&str>| Session { session_id: key.into(), channel_id: channel.map(Into::into), ..Default::default() };
    let sessions = [
        session("telegram_osom_bot_905_-1005801346517_cgestes", None),
        session("telegram_telegram_1789202166_cgestes", None),
        session("telegram_osom_bot_905_1789202166_cgestes", Some("telegram.osom_bot_905")),
        session("telegram_osom_bot_905_-1005750174301_2_2_cgestes", None),
    ];
    assert_eq!(private_chat_with(&sessions, "telegram.osom_bot_905", "@CGestes").as_deref(), Some("1789202166"), "not a group's, nor another bot's");
    assert_eq!(private_chat_with(&sessions, "telegram.osom_bot_905", "someone"), None);
    assert!(bot_talked_in(&sessions, "telegram.osom_bot_905", "-1005801346517"));
    assert!(bot_talked_in(&sessions, "telegram.osom_bot_905", "-1005750174301:2"), "a forum topic's group");
    assert!(!bot_talked_in(&sessions, "telegram.telegram", "-1005801346517"));
}
