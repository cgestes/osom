//! The phone's window, rendered headless at an iPhone's size.
use super::*;
use dioxus_native::DioxusDocument;
use margin_editor::testing::{has, render, text};

/// A finger's tap on `name` once the screen has slid in, as on a phone,
/// where a screen pushed a moment before has stopped moving. The tests
/// render without moving the clock, where a pushed screen would stay
/// mid-slide.
fn tap(doc: &mut DioxusDocument, name: &str) {
    settle_slide(doc);
    margin_editor::testing::tap(doc, name);
    settle_slide(doc);
}

/// Let a screen's slide (0.24 s) finish: the next frame is 10 s later.
fn settle_slide(doc: &mut DioxusDocument) {
    let mut dom = doc.inner.borrow_mut();
    let later = dom.frame_time() + std::time::Duration::from_secs(10);
    dom.resolve_frame(later);
}

/// A space with a little of everything.
fn sample() -> Workspace {
    let turn = |from_user: bool, text: &str, at: &str| ChatLine { from_user, text: text.into(), at: at.into(), ..Default::default() };
    let thread = |key: &str, source: Source, title: &str, snippet: &str, when: &str, sort: &str, unread: bool| ThreadRow {
        key: key.into(),
        source,
        title: title.into(),
        snippet: snippet.into(),
        place: "Home › Car".into(),
        when: when.into(),
        // The gateway's times carry their zone; these are the window's.
        sort: dates::parse_time(sort).map(|t| dates::rfc3339(t - hub::local_tz_offset_secs(t))).unwrap(),
        messages: 4,
        unread,
        ..Default::default()
    };
    let reminder = |title: &str, sort: &str| Agenda { title: title.into(), sort: sort.into(), primary: true, deliver_to: "Telegram car group".into(), ..Default::default() };
    Workspace {
        today: "2026-11-30".into(),
        agent: "personal".into(),
        inbox_title: "Inbox".into(),
        inbox_note: "Chats no route files".into(),
        inbox: vec![InboxItem {
            key: "tg-1".into(),
            source: Source::Telegram,
            place: "Home".into(),
            text: "Can you check when the plumber said he'd come back?".into(),
            when: "2 h ago".into(),
            suggestions: vec![("house".into(), "0.81".into())],
            channel: None,
        }],
        general_chat: vec![turn(true, "what's coming up this week?", "2026-11-30 08:02"), turn(false, "Three things: **Wed 3 Dec**, book the contrôle technique…", "2026-11-30 08:02")],
        topics: vec![
            TopicView {
                id: "car".into(),
                title: "Mazda".into(),
                subtitle: "CX-5 · 2019".into(),
                icon: Icon::Car,
                hue: Hue::Slate,
                next: "WOF · 14 Dec".into(),
                unread: true,
                vault_path: "car/".into(),
                overview_path: Some("car/README.md".into()),
                agenda: vec![reminder("Book contrôle technique", "2026-12-03"), reminder("WOF due", "2026-12-14")],
                threads: vec![
                    thread("t1", Source::Telegram, "Car group", "Garage says Thursday works for the service", "2 h", "2026-11-30T07:40:00", true),
                    thread("t2", Source::Chat, "Insurance options", "AA is the cheapest of three quotes", "Yesterday", "2026-11-29T18:00:00", false),
                ],
                notes: vec![NoteRow { path: "car/notes/2026-11-30-1432-call-the-garage.md".into(), title: "Call the garage".into(), snippet: "Ask about the front-left tyre".into(), when: "30 Nov · 14:32".into(), ..Default::default() }],
                questions: vec![QuestionRow { id: "Q1".into(), question: "Keep the car past 2027?".into(), why: "Decides whether to do the timing belt".into(), ask_when: "January".into(), ask_by: "personal".into(), answer: String::new(), open: true }],
                docs: vec![DocRow { kind: "PDF".into(), name: "Service quote.pdf".into(), meta: "12 Nov · 84 KB".into(), path: None }],
                lists: vec![Checklist { title: "Before the WOF".into(), meta: "car/wof.md".into(), items: vec![("Check the tyres".into(), true), ("Wash the car".into(), false)], ..Default::default() }],
                chat: vec![turn(true, "what did the garage quote?", "2026-11-30 08:10"), turn(false, "**$420** for the 60,000 km service:\n\n- oil and filters\n- brake fluid\n- spark plugs\n\nYou said to wait until January.", "2026-11-30 08:10")],
                ..Default::default()
            },
            TopicView {
                id: "house".into(),
                title: "House".into(),
                icon: Icon::Home,
                hue: Hue::Clay,
                next: "Plumber · Thu".into(),
                agenda: vec![Agenda { title: "Hot water cylinder check".into(), sort: "2026-12-04".into(), primary: true, ..Default::default() }],
                children: vec![TopicView { id: "house/garden".into(), title: "Garden".into(), icon: Icon::Home, hue: Hue::Pine, next: "Prune the roses".into(), ..Default::default() }],
                ..Default::default()
            },
            TopicView { id: "wedding".into(), title: "Wedding".into(), icon: Icon::Users, hue: Hue::Rose, next: "Venue deposit · 9 Dec".into(), unread: true, ..Default::default() },
            TopicView {
                id: "people".into(),
                title: "People".into(),
                icon: Icon::Users,
                hue: Hue::Pine,
                children: vec![TopicView { id: "people/alex".into(), title: "Alex".into(), icon: Icon::Users, hue: Hue::Plum, next: "Birthday · 22 Dec".into(), ..Default::default() }],
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

/// The window as an iPhone shows it, on the sample space.
fn phone(size: (u32, u32), scale: f32) -> DioxusDocument {
    let ws = sample();
    let car = ws.find("car").map(|t| t.chat.clone()).unwrap_or_default();
    let turns = HashMap::from([
        // A window with no space yet: its chats name none.
        (model::session_key(&model::general_chat("")), ws.general_chat.clone()),
        (model::session_key(&model::chat_session("", "car")), car),
    ]);
    let mut doc = crate::test_support::window_scaled(Start::new(None, None, None), size, scale);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        // A window with no space yet keeps them under none.
        ui.turns.set(HashMap::from([(String::new(), turns)]));
        ui.phone.set(true);
    });
    crate::test_support::show(&mut doc, ws);
    render(&mut doc);
    doc
}

fn route(doc: &DioxusDocument) -> Route {
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().route())
}

#[test]
fn a_phone_shows_one_screen_over_a_tab_bar() {
    let doc = phone((390, 844), 1.0);
    assert!(has(&doc, "osom-phone") && has(&doc, "phone-today"));
    assert!(!has(&doc, "osom-titlebar") && !has(&doc, "osom-sidebar"), "no panes on a phone");
    assert!(has(&doc, "phone-tab-today") && has(&doc, "phone-tab-topics") && has(&doc, "phone-tab-chat"));
    let today = text(&doc, "phone-today");
    assert!(today.contains("Book contrôle technique") && today.contains("Car group"), "{today}");
    assert!(text(&doc, "phone-to-file").contains("File in House"));
    assert!(text(&doc, "phone-tab-topics").contains('1'), "the chat to file counts on Topics");
    // The screen runs to the bottom; the tabs float over it, clear of its edges.
    let [_, top, _, height] = margin_editor::testing::bounds(&doc, "phone-today");
    assert_eq!(top + height, 844.0, "the list scrolls under the tabs");
    let [left, tab_top, _, tab_height] = margin_editor::testing::bounds(&doc, "phone-tab-today");
    assert!(left >= 20.0 && tab_top + tab_height <= 836.0, "the tabs float inside the screen: {left}, {}", tab_top + tab_height);
}

#[test]
fn a_topic_opens_over_the_list_and_back_returns_to_it() {
    let mut doc = phone((390, 844), 1.0);
    tap(&mut doc, "phone-tab-topics");
    let list = text(&doc, "phone-topics");
    assert!(list.contains("Mazda") && list.contains("Inbox") && list.contains("Alex"), "{list}");
    assert!(list.contains("1 sub-topic"), "{list}");
    tap(&mut doc, "phone-topic-car");
    assert!(has(&doc, "phone-topic"));
    assert_eq!(margin_editor::testing::attribute(&doc, "phone-nav-back", "aria-label").as_deref(), Some("Back to Topics"));
    let page = text(&doc, "phone-topic");
    assert!(page.contains("Next up") && page.contains("Discussions") && page.contains("Call the garage") && page.contains("Keep the car past 2027?"), "{page}");

    // See all shows a section of its own, back on the topic.
    tap(&mut doc, "phone-topic-threads-all");
    assert!(has(&doc, "phone-section"));
    assert_eq!(margin_editor::testing::attribute(&doc, "phone-nav-back", "aria-label").as_deref(), Some("Back to Mazda"));
    assert!(text(&doc, "phone-section").contains("Insurance options"));
    tap(&mut doc, "phone-nav-back");
    tap(&mut doc, "phone-nav-back");
    assert_eq!(route(&doc), Route::of(Place::Topics));
}

#[test]
fn a_tab_left_at_a_topic_the_space_no_longer_has_starts_afresh() {
    let mut doc = phone((390, 844), 1.0);
    tap(&mut doc, "phone-tab-topics");
    tap(&mut doc, "phone-topic-car");
    tap(&mut doc, "phone-tab-today");
    // The space is read again without the car.
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        let mut ws = sample();
        ws.topics.retain(|t| t.id != "car");
        ui.ws.set(Some(ws));
    });
    render(&mut doc);
    tap(&mut doc, "phone-tab-topics");
    assert_eq!(route(&doc), Route::of(Place::Topics), "Topics opens on its list, not the gone topic");
}

#[test]
fn a_topics_telegram_tile_says_where_its_reminders_go() {
    let mut doc = phone((390, 844), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        let mut ws = sample();
        ws.topics[0].reminders_to = Some(ReminderChats { automatic: "Telegram · Car".into(), chosen: None });
        ui.ws.set(Some(ws));
    });
    render(&mut doc);
    tap(&mut doc, "phone-tab-topics");
    tap(&mut doc, "phone-topic-car");
    tap(&mut doc, "topic-telegram");
    assert!(text(&doc, "topic-reminders-to").contains("Automatic · Telegram · Car"), "{}", text(&doc, "topic-reminders-to"));
}

#[test]
fn each_tab_keeps_its_steps_and_its_own_tap_returns_to_the_first() {
    let mut doc = phone((390, 844), 1.0);
    tap(&mut doc, "phone-tab-topics");
    tap(&mut doc, "phone-topic-car");
    tap(&mut doc, "phone-tab-today");
    assert_eq!(route(&doc), Route::of(Place::Today));
    tap(&mut doc, "phone-tab-topics");
    assert_eq!(route(&doc).place, Place::Topic("car".into()), "Topics is where it was left");
    tap(&mut doc, "phone-tab-topics");
    assert_eq!(route(&doc), Route::of(Place::Topics), "its tab again: the list");
}

#[test]
fn another_space_starts_every_tab_afresh() {
    let mut doc = phone((390, 844), 1.0);
    tap(&mut doc, "phone-tab-topics");
    tap(&mut doc, "phone-topic-car");
    tap(&mut doc, "phone-tab-chat");
    // What switching space does: the window starts over on Today.
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().start_over(Place::Today));
    render(&mut doc);
    settle_slide(&mut doc);
    assert_eq!(margin_editor::testing::attribute(&doc, "phone-tab-today", "aria-selected").as_deref(), Some("true"), "the tab bar follows");
    tap(&mut doc, "phone-tab-topics");
    assert_eq!(route(&doc), Route::of(Place::Topics), "no step of the space before");
}

#[test]
fn the_chat_tab_opens_on_the_general_conversation_with_every_chat_behind_it() {
    let mut doc = phone((390, 844), 1.0);
    tap(&mut doc, "phone-tab-chat");
    assert!(has(&doc, "phone-chat"));
    assert!(!has(&doc, "phone-tab-chat"), "a conversation takes the whole screen");
    assert!(text(&doc, "phone-nav").contains("General"));
    assert!(text(&doc, "phone-chat").contains("Three things"));
    assert!(has(&doc, "osom-chat-copy-1") && !has(&doc, "osom-chat-copy-0"), "the agent's answer can be copied");
    tap(&mut doc, "phone-nav-back");
    let chats = text(&doc, "phone-chat-list");
    let (topic, thread) = (chats.find("Mazda").unwrap(), chats.find("Car group").unwrap());
    assert!(topic < thread, "newest first: {chats}");
    assert!(chats.contains("Insurance options"));
}

#[test]
fn a_reply_still_frees_the_chat_after_stepping_back_from_it() {
    use margin_editor::testing::{click, commit_text, settle};
    // An agent that takes the question and keeps quiet until it goes away.
    let quiet = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let agent = format!("http://{}", quiet.local_addr().unwrap());
    let mut doc = phone((390, 844), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(Some(Live::of(Endpoints::new("home", &agent, "test"), None, Arc::new(hub::ZeroClaw::new(&agent, Some("token".into()))))));
    });
    render(&mut doc);
    tap(&mut doc, "phone-tab-chat");
    click(&mut doc, "osom-chat-field");
    commit_text(&mut doc, "what's due?");
    tap(&mut doc, "osom-chat-send");
    assert!(text(&doc, "phone-chat").contains("Thinking…"), "the agent is answering");
    // Back to the list of chats before it does: the chat screen goes.
    tap(&mut doc, "phone-nav-back");
    assert!(!has(&doc, "osom-chat-field"));
    // The agent goes away: the turn ends in an error, if it is still running.
    drop(quiet);
    settle(&mut doc, Duration::from_secs(3), |_| false);
    tap(&mut doc, "phone-chat-general");
    let chat = text(&doc, "phone-chat");
    assert!(!chat.contains("Thinking…") && !text(&doc, "phone-nav").contains("answering"), "the turn ended and freed the chat: {chat}");
}

#[test]
fn a_transcripts_last_lines_clear_the_tab_bar() {
    use margin_editor::testing::{bounds, id};
    let mut doc = phone((390, 844), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().open(Pane::Thread("t1".into(), "Car group".into())));
    render(&mut doc);
    settle_slide(&mut doc);
    let [_, tab_top, _, _] = bounds(&doc, "phone-tab-today");
    let [_, top, _, height] = bounds(&doc, "phone-transcript");
    let pad = f64::from(doc.inner.borrow().get_node(id(&doc, "phone-transcript")).unwrap().final_layout().padding.bottom);
    assert!(top + height - pad <= tab_top, "scrolled to its end, the last line sits above the tabs: {pad} px of room, tabs at {tab_top}");
}

#[test]
fn ask_opens_the_topics_chat_and_back_returns_to_the_topic() {
    let mut doc = phone((390, 844), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().go(Place::Topic("car".into())));
    render(&mut doc);
    tap(&mut doc, "phone-ask");
    assert_eq!(route(&doc).pane, Pane::Chat(model::chat_session("", "car")));
    assert!(text(&doc, "phone-nav").contains("Mazda"));
    assert!(text(&doc, "phone-chat").contains("$420"));
    tap(&mut doc, "phone-nav-back");
    assert!(has(&doc, "phone-topic"));
}

#[test]
fn the_round_button_opens_the_spaces_then_the_settings_and_done_closes_them() {
    let mut doc = phone((390, 844), 1.0);
    // From any screen with a bar: here a topic's, deep in Topics.
    tap(&mut doc, "phone-tab-topics");
    tap(&mut doc, "phone-topic-car");
    assert!(has(&doc, "phone-topic"));
    tap(&mut doc, "phone-settings");
    assert!(has(&doc, "phone-spaces-sheet"));
    let sheet = text(&doc, "phone-spaces-sheet");
    assert!(sheet.contains("Spaces") && sheet.contains("Manage spaces…") && sheet.contains("Gateway") && sheet.contains("Appearance"), "{sheet}");
    tap(&mut doc, "phone-spaces-done");
    assert!(!has(&doc, "phone-spaces-sheet"));
}

#[test]
fn settings_offer_to_pair_the_device_they_run_on() {
    let mut doc = phone((390, 844), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || {
        let agent = "http://127.0.0.1:9";
        consume_context::<Ui>().live.set(Some(Live::of(Endpoints::new("home", agent, "test"), None, Arc::new(hub::ZeroClaw::new(agent, None)))));
    });
    render(&mut doc);
    tap(&mut doc, "phone-settings");
    // The tests run on a Mac; the phone's layout also runs in a browser.
    assert_eq!(text(&doc, "phone-settings-pair"), "Pair this Mac…");
}

/// A finger (or a mouse, for a wheel) at `x`, `y` on the phone.
fn finger(doc: &DioxusDocument, x: f32, y: f32, buttons: blitz_traits::events::MouseEventButtons) -> blitz_traits::events::BlitzPointerEvent {
    let dom = doc.inner.borrow();
    let id = dom.get_element_by_id("osom-phone").unwrap();
    let mut p = dom.get_node(id).unwrap().synthetic_click_event_data(Modifiers::empty());
    p.id = blitz_traits::events::BlitzPointerId::finger(1);
    p.buttons = buttons;
    (p.coords.page_x, p.coords.client_x, p.coords.screen_x) = (x, x, x);
    (p.coords.page_y, p.coords.client_y, p.coords.screen_y) = (y, y, y);
    p
}

/// A finger put down at `from`, moved through `to`, and lifted there.
fn drag(doc: &mut DioxusDocument, from: (f32, f32), to: (f32, f32)) {
    use blitz_dom::Document;
    use blitz_traits::events::{MouseEventButtons, UiEvent, UiEventData};
    doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerMove(finger(doc, from.0, from.1, MouseEventButtons::None))));
    doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerDown(finger(doc, from.0, from.1, MouseEventButtons::Primary))));
    let mid = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerMove(finger(doc, mid.0, mid.1, MouseEventButtons::Primary))));
    doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerMove(finger(doc, to.0, to.1, MouseEventButtons::Primary))));
    doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerUp(finger(doc, to.0, to.1, MouseEventButtons::None))));
    render(doc);
}

#[test]
fn a_swipe_from_the_left_edge_goes_back() {
    let mut doc = phone((390, 844), 1.0);
    tap(&mut doc, "phone-tab-topics");
    tap(&mut doc, "phone-topic-car");
    drag(&mut doc, (6.0, 400.0), (200.0, 400.0));
    assert_eq!(route(&doc), Route::of(Place::Topics));
}

#[test]
fn a_screen_scrolled_past_its_title_shows_it_in_the_bar() {
    use blitz_dom::Document;
    use blitz_traits::events::{BlitzWheelDelta, BlitzWheelEvent, MouseEventButtons, UiEvent, UiEventData};
    let mut doc = phone((390, 500), 1.0);
    assert!(!text(&doc, "phone-nav").contains("Today"), "the large title says it");
    let at = finger(&doc, 200.0, 300.0, MouseEventButtons::None);
    doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerMove(at.clone())));
    doc.handle_ui_event(UiEvent::untimed(UiEventData::Wheel(BlitzWheelEvent { delta: BlitzWheelDelta::Pixels(0.0, -160.0), phase: Default::default(), source: Default::default(), coords: at.coords, buttons: MouseEventButtons::None, mods: Modifiers::empty(), element: at.element })));
    render(&mut doc);
    assert!(text(&doc, "phone-nav").contains("Today"), "scrolled away, the bar says it");
}

#[test]
fn a_pull_from_the_top_reads_the_space_again() {
    let mut doc = phone((390, 844), 1.0);
    drag(&mut doc, (200.0, 150.0), (200.0, 190.0));
    assert!(!has(&doc, "phone-pull"), "a short pull is a scroll");
    drag(&mut doc, (200.0, 150.0), (200.0, 330.0));
    assert!(text(&doc, "phone-pull").contains("Refreshing"));
}

#[test]
fn the_window_leaves_the_phone_layout_for_the_panes() {
    let mut doc = phone((390, 844), 1.0);
    tap(&mut doc, "phone-tab-chat");
    tap(&mut doc, "phone-nav-back");
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().phone.set(false));
    render(&mut doc);
    assert!(has(&doc, "osom-titlebar") && !has(&doc, "osom-phone"));
    assert_eq!(route(&doc), Route::of(Place::Today), "the Mac has no list of chats in the middle");
}

/// Paint the phone's screens into `target/phone-shots`, light and dark.
/// `cargo test -p osom phone_shots -- --ignored --nocapture`
#[test]
#[ignore = "writes screenshots"]
fn phone_shots() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("workspace root").join("target/phone-shots");
    for dark in [false, true] {
        let mut doc = phone((780, 1688), 2.0);
        if dark {
            doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().set_theme(hub::ThemePreference::Dark));
            render(&mut doc);
        }
        crate::test_support::in_app(&doc, |mut ui| {
            use crate::test_support::space_info;
            ui.spaces.set(vec![space_info("family", "Family"), space_info("personal", "Personal")]);
        });
        let mode = if dark { "dark" } else { "light" };
        let snap = |doc: &mut DioxusDocument, name: &str| {
            render(doc);
            margin_ui::testing::write_png(doc, dir.join(format!("{name}-{mode}.png")));
        };
        snap(&mut doc, "01-today");
        tap(&mut doc, "phone-tab-topics");
        snap(&mut doc, "02-topics");
        tap(&mut doc, "phone-topic-car");
        snap(&mut doc, "03-topic");
        tap(&mut doc, "phone-topic-threads-all");
        snap(&mut doc, "04-section");
        tap(&mut doc, "phone-tab-chat");
        snap(&mut doc, "05-chat");
        tap(&mut doc, "phone-nav-back");
        snap(&mut doc, "06-chats");
        tap(&mut doc, "phone-settings");
        snap(&mut doc, "07-spaces");
        tap(&mut doc, "phone-spaces-done");
        tap(&mut doc, "phone-tab-topics");
        tap(&mut doc, "phone-tab-topics");
        tap(&mut doc, "phone-inbox");
        snap(&mut doc, "08-inbox");
    }
}

/// Paint a page, a new note and a transcript on a phone into
/// `target/phone-shots`, on a copy of a space kept on this Mac.
/// `cargo test -p osom phone_page_shots -- --ignored --nocapture`
#[test]
#[ignore = "writes screenshots"]
fn phone_page_shots() {
    use margin_editor::testing::settle;
    use osom_hub::{SpaceApi, spaces::Replica};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("workspace root").join("target/phone-shots");
    let tmp = tempfile::tempdir().unwrap();
    let space = hub::Space::with(Replica::open(tmp.path(), "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
    hub::block_on(async {
        space.write("car/README.md", "# Car\n\nOur 2019 CX-5. Serviced at Ponsonby Motors.\n\n## Service\n\n- WOF due **14 Dec**\n- 60,000 km service quoted at $420\n", None).await.unwrap();
        space.write("car/notes/2026-11-30-1432-call-the-garage.md", "# Call the garage\n\nAsk about the front-left tyre and the WOF slot on Tuesday.\n", None).await.unwrap();
    });
    let mut doc = phone((780, 1688), 2.0);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(Some(Live::of(Endpoints::new("home", "http://127.0.0.1:1", "test"), Some(space.clone()), Arc::new(hub::ZeroClaw::new("http://127.0.0.1:1", None)))));
        ui.go(Place::Topic("car".into()));
        ui.open(Pane::Doc("car/README.md".into()));
    });
    settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "osom-phone").contains("Ponsonby"));
    settle_slide(&mut doc);
    render(&mut doc);
    margin_ui::testing::write_png(&doc, dir.join("09-page-light.png"));
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        ui.back();
        ui.new_note("car");
    });
    render(&mut doc);
    settle_slide(&mut doc);
    render(&mut doc);
    margin_ui::testing::write_png(&doc, dir.join("10-new-note-light.png"));
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        ui.close_pane();
        ui.open(Pane::Thread("t1".into(), "Car group".into()));
    });
    render(&mut doc);
    settle_slide(&mut doc);
    render(&mut doc);
    margin_ui::testing::write_png(&doc, dir.join("11-transcript-light.png"));
}

#[test]
fn a_new_topic_is_a_sheet_with_cancel_and_create_in_its_bar() {
    use margin_editor::testing::{attribute, click, commit_text};
    let mut doc = phone((390, 844), 1.0);
    tap(&mut doc, "phone-tab-topics");
    tap(&mut doc, "phone-new-topic");
    assert!(has(&doc, "new-topic-dialog") && has(&doc, "new-topic-cancel"));
    assert!(attribute(&doc, "new-topic-create", "disabled").is_some(), "nothing to create yet");
    click(&mut doc, "new-topic-title");
    commit_text(&mut doc, "Garden shed");
    assert!(text(&doc, "new-topic-dialog").contains("Saved as garden-shed/README.md"));
    tap(&mut doc, "new-topic-cancel");
    assert!(!has(&doc, "new-topic-dialog"));
}

#[test]
fn a_new_topics_place_is_picked_from_a_list_inside_the_sheet() {
    use margin_editor::testing::{click, commit_text};
    let mut doc = phone((390, 844), 1.0);
    tap(&mut doc, "phone-tab-topics");
    tap(&mut doc, "phone-new-topic");
    click(&mut doc, "new-topic-title");
    commit_text(&mut doc, "Tyres");
    tap(&mut doc, "new-topic-parent");
    let list = text(&doc, "new-topic-parents");
    assert!(list.contains("Top level") && list.contains("Mazda"), "{list}");
    assert!(!has(&doc, "new-topic-title"), "the list takes the sheet");
    tap(&mut doc, "new-topic-parent-car");
    assert!(text(&doc, "new-topic-parent").contains("Mazda"));
    assert!(text(&doc, "new-topic-dialog").contains("Saved as car/tyres/README.md"));
    tap(&mut doc, "new-topic-parent");
    tap(&mut doc, "new-topic-dialog-bar-back");
    assert!(has(&doc, "new-topic-title"), "back keeps the choice");
    assert!(text(&doc, "new-topic-parent").contains("Mazda"));
}

/// Paint the phone's setup, Connection and Spaces screens into
/// `target/phone-shots`. `cargo test -p osom phone_setup_shots -- --ignored`
#[test]
#[ignore = "writes screenshots"]
fn phone_setup_shots() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("workspace root").join("target/phone-shots");
    let mut doc = phone((780, 1688), 2.0);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.ws.set(None);
    });
    render(&mut doc);
    settle_slide(&mut doc);
    render(&mut doc);
    margin_ui::testing::write_png(&doc, dir.join("12-setup-light.png"));
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.ws.set(Some(sample()));
        ui.spaces.set(vec![
            hub::SpaceInfo { id: "personal".into(), title: "Personal".into(), agent: "personal".into(), enabled: true, ..Default::default() },
            hub::SpaceInfo { id: "family".into(), title: "Family".into(), agent: "family".into(), enabled: true, ..Default::default() },
        ]);
        ui.open_connection();
    });
    render(&mut doc);
    render(&mut doc);
    margin_ui::testing::write_png(&doc, dir.join("13-connection-light.png"));
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        ui.close_connection();
        ui.open_spaces();
    });
    render(&mut doc);
    render(&mut doc);
    margin_ui::testing::write_png(&doc, dir.join("14-spaces-light.png"));
    tap(&mut doc, "space-new");
    render(&mut doc);
    margin_ui::testing::write_png(&doc, dir.join("15-new-space-light.png"));
}

/// The space shown is named at the top right of every screen but a page's
/// (Today, a topic, its conversation, a transcript): what the screen
/// belongs to, and a tap away from the others.
#[test]
fn the_space_shown_names_every_screen_and_chooses_another() {
    use crate::test_support::in_app;
    let mut doc = phone((390, 844), 1.0);
    in_app(&doc, |mut ui| {
        ui.spaces.set(vec![
            hub::SpaceInfo { id: "personal".into(), title: "Personal".into(), agent: "personal".into(), enabled: true, ..Default::default() },
            hub::SpaceInfo { id: "old".into(), title: "Old".into(), enabled: false, ..Default::default() },
            hub::SpaceInfo { id: "family".into(), title: "Family".into(), agent: "family".into(), enabled: true, ..Default::default() },
        ]);
        let url = "http://127.0.0.1:1";
        ui.live.set(Some(Live::of(Endpoints::new("family", url, "family"), None, Arc::new(hub::ZeroClaw::new(url, None)))));
    });
    render(&mut doc);
    let named = |doc: &DioxusDocument| has(doc, "phone-settings") && text(doc, "phone-settings").contains("Family");
    assert!(named(&doc), "Today: {}", text(&doc, "phone-nav"));
    tap(&mut doc, "phone-tab-topics");
    assert!(named(&doc), "Topics");
    tap(&mut doc, "phone-topic-car");
    assert!(named(&doc), "a topic");
    tap(&mut doc, "phone-topic-chat");
    assert!(named(&doc), "its conversation");
    in_app(&doc, |ui| ui.open(Pane::Thread("telegram_telegram_-1001000001_cgestes".into(), "Car group".into())));
    render(&mut doc);
    assert!(named(&doc), "a transcript");
    in_app(&doc, |ui| ui.open(Pane::Doc("car/README.md".into())));
    render(&mut doc);
    assert!(!has(&doc, "phone-settings"), "a page has its editor's bar");
    in_app(&doc, |ui| ui.back());
    render(&mut doc);

    tap(&mut doc, "phone-settings");
    let sheet = text(&doc, "phone-spaces-sheet");
    assert!(sheet.contains("Personal") && sheet.contains("@family") && !sheet.contains("Old"), "{sheet}");
    tap(&mut doc, "phone-spaces-manage");
    assert!(!has(&doc, "phone-spaces-sheet"));
    assert!(in_app(&doc, |ui| *ui.spaces_modal.peek()), "Manage spaces… opens Spaces");
}

#[test]
fn the_space_shown_is_the_current_one_whatever_the_case_of_its_id() {
    let mut doc = phone((390, 844), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        // The Mac's copy keeps "Family"; the server lists "family".
        ui.live.set(Some(Live::of(Endpoints::new("Family", "http://127.0.0.1:1", "test"), None, Arc::new(hub::ZeroClaw::new("http://127.0.0.1:1", None)))));
        ui.open_spaces();
    });
    // The window reads the gateway's list as it opens; the server's comes after.
    margin_editor::testing::settle(&mut doc, Duration::from_millis(600), |_| false);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.spaces.set(vec![
            hub::SpaceInfo { id: "personal".into(), title: "Personal".into(), agent: "personal".into(), enabled: true, ..Default::default() },
            hub::SpaceInfo { id: "family".into(), title: "Family".into(), agent: "family".into(), enabled: true, ..Default::default() },
        ]);
    });
    render(&mut doc);
    assert!(text(&doc, "space-row-family").contains("current"), "{}", text(&doc, "space-row-family"));
    assert!(!text(&doc, "space-row-personal").contains("current"));
}

#[test]
fn on_a_phone_manage_spaces_lists_them_as_rows() {
    let mut doc = phone((390, 844), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.spaces.set(vec![
            hub::SpaceInfo { id: "personal".into(), title: "Personal".into(), agent: "personal".into(), enabled: true, ..Default::default() },
            hub::SpaceInfo { id: "family".into(), title: "Family".into(), agent: "family".into(), enabled: true, ..Default::default() },
        ]);
        ui.open_spaces();
    });
    render(&mut doc);
    assert!(has(&doc, "space-row-personal") && has(&doc, "space-row-family"));
    assert!(text(&doc, "space-row-family").contains("@family"));
    tap(&mut doc, "space-new");
    assert!(has(&doc, "new-space-wizard"), "New space… starts the wizard");
}

#[test]
fn a_chat_in_the_inbox_can_be_set_aside_as_not_a_topic() {
    let mut doc = phone((390, 844), 1.0);
    tap(&mut doc, "phone-tab-topics");
    tap(&mut doc, "phone-inbox");
    tap(&mut doc, "phone-not-topic-tg-1");
    let inbox = text(&doc, "phone-inbox-screen");
    assert!(inbox.contains("Every chat is filed under a topic.") && inbox.contains("Not a topic"), "{inbox}");
}

/// A phone at `car/README.md` holding `text`, opened at `path` (the page,
/// or one of its headings: `car/README.md#end`), once the page is read;
/// and the space's folder, kept while the phone reads it.
fn phone_page(text: &str, path: &str) -> (DioxusDocument, tempfile::TempDir) {
    use margin_editor::testing::settle;
    use osom_hub::{SpaceApi, spaces::Replica};
    let tmp = tempfile::tempdir().unwrap();
    let space = hub::Space::with(Replica::open(tmp.path(), "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
    hub::block_on(space.write("car/README.md", text, None)).unwrap();
    let mut doc = phone((390, 844), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(Some(Live::of(Endpoints::new("home", "http://127.0.0.1:1", "test"), Some(space.clone()), Arc::new(hub::ZeroClaw::new("http://127.0.0.1:1", None)))));
        ui.go(Place::Topic("car".into()));
        ui.open(Pane::Doc(path.into()));
    });
    settle(&mut doc, Duration::from_secs(5), |doc| has(doc, "paper"));
    settle_slide(&mut doc);
    (doc, tmp)
}

#[test]
fn a_page_on_a_phone_has_a_phones_bar_and_its_tools_at_the_bottom() {
    use margin_editor::testing::{attribute, bounds, click, commit_text};
    let (mut doc, _space) = phone_page("# Car\n\nOur CX-5.\n", "car/README.md");
    let bar = text(&doc, "doc-bar");
    assert!(bar.contains("Mazda") && !bar.contains("README"), "the topic's page has the topic's name: {bar}");
    assert!(attribute(&doc, "save-page", "disabled").is_some(), "nothing to save yet");
    assert!(!has(&doc, "toggle-debug"), "no developer's display");
    assert!(!text(&doc, "osom-phone").contains("3 words"), "no status bar");
    let [_, top, _, height] = bounds(&doc, "mode-bar");
    assert_eq!(top + height, 836.0, "the tools float just above the screen's bottom");
    let [_, page_top, _, page_height] = bounds(&doc, "note-scroll");
    assert_eq!((page_top, page_top + page_height), (0.0, 844.0), "the page scrolls under both bars");
    click(&mut doc, "paper");
    commit_text(&mut doc, "x");
    assert!(text(&doc, "doc-bar").contains("Edited"));
    assert!(attribute(&doc, "save-page", "disabled").is_none(), "an edit can be saved");
    tap(&mut doc, "toggle-comments");
    let [left, _, width, _] = bounds(&doc, "comments-pane");
    assert_eq!((left, width), (0.0, 390.0), "the comments cover the screen");
    assert!(text(&doc, "comments-pane").contains("tap Comment"));
    tap(&mut doc, "close-comments");
    assert!(!has(&doc, "comments-pane"));
}

/// The page's text in the space the phone writes to.
fn saved_page(doc: &DioxusDocument, path: &str) -> Option<String> {
    let space = doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().live().and_then(|l| l.space))?;
    hub::block_on(space.read_optional(path)).ok().flatten().map(|p| p.text)
}

#[test]
fn leaving_a_page_saves_its_edits() {
    use margin_editor::testing::{click, commit_text, settle};
    let (mut doc, _space) = phone_page("# Car\n\nOur CX-5.\n", "car/README.md");
    click(&mut doc, "paper");
    commit_text(&mut doc, "Blue. ");
    tap(&mut doc, "doc-bar-back");
    assert!(has(&doc, "phone-topic"), "back on the topic at once");
    settle(&mut doc, Duration::from_secs(5), |doc| saved_page(doc, "car/README.md").is_some_and(|t| t.contains("Blue.")));
    let saved = saved_page(&doc, "car/README.md").unwrap_or_default();
    assert_eq!(saved, "# Car\n\nOur CX-5.\nBlue. ");
}

#[test]
fn leaving_a_new_note_saves_it_and_an_empty_one_leaves_nothing() {
    use margin_editor::testing::{commit_text, settle};
    let notes = |doc: &DioxusDocument| -> Vec<String> {
        let space = doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().live().and_then(|l| l.space)).unwrap();
        hub::block_on(space.list()).unwrap().into_iter().map(|f| f.name).filter(|n| n.starts_with("car/notes/")).collect()
    };
    let (mut doc, _space) = phone_page("# Car\n", "car/README.md");
    let new_note = |doc: &mut DioxusDocument| {
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().new_note("car"));
        render(doc);
        settle_slide(doc);
    };
    new_note(&mut doc);
    tap(&mut doc, "doc-bar-back");
    settle(&mut doc, Duration::from_millis(500), |_| false);
    assert!(notes(&doc).is_empty(), "an empty note writes nothing");
    new_note(&mut doc);
    commit_text(&mut doc, "Tyre pressure");
    tap(&mut doc, "doc-bar-back");
    settle(&mut doc, Duration::from_secs(5), |doc| !notes(doc).is_empty());
    let written = notes(&doc);
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(saved_page(&doc, &written[0]).unwrap_or_default().contains("Tyre pressure"));
}

#[test]
fn a_code_blocks_tools_hang_under_it_on_a_phone_clear_of_its_code() {
    use margin_editor::testing::{bounds, settle};
    let md = "# Car\n\nPair it:\n\n```sh\nosom pair 123456 --gateway https://box.tail0b.ts.net:8443\n```\n\nDone.\n";
    let (mut doc, _space) = phone_page(md, "car/README.md");
    let start = md.find("```").unwrap();
    // The block's box is measured once the page is laid out.
    settle(&mut doc, Duration::from_secs(2), |doc| has(doc, &format!("code-copy-{start}")));
    doc.inner.borrow_mut().resolve_at_frame_time();
    let [_, top, _, height] = bounds(&doc, &format!("code-block-{start}"));
    let [_, copy_top, _, _] = bounds(&doc, &format!("code-copy-{start}"));
    assert!(copy_top >= top + height, "the copy button is under the block: {copy_top} < {}", top + height);
}

#[test]
fn a_new_note_written_as_the_window_changes_layout_opens_as_its_page() {
    use margin_editor::testing::{commit_text, settle};
    let (mut doc, _space) = phone_page("# Car\n", "car/README.md");
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().new_note("car"));
    render(&mut doc);
    settle_slide(&mut doc);
    commit_text(&mut doc, "Tyre pressure");
    // The window widens past a phone's: the panes take over, with a new
    // pane for the note's step, and the phone's closes, saving the note.
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().phone.set(false));
    render(&mut doc);
    settle(&mut doc, Duration::from_secs(5), |doc| matches!(route(doc).pane, Pane::Doc(_)));
    let Pane::Doc(path) = route(&doc).pane else { panic!("the note opens as its page: {:?}", route(&doc)) };
    assert!(path.starts_with("car/notes/"), "{path}");
    assert!(saved_page(&doc, &path).unwrap_or_default().contains("Tyre pressure"));
}

#[test]
fn a_new_note_saved_then_shown_in_the_other_layout_opens_as_its_page() {
    use margin_editor::testing::{commit_text, settle};
    let (mut doc, _space) = phone_page("# Car\n", "car/README.md");
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().new_note("car"));
    render(&mut doc);
    settle_slide(&mut doc);
    commit_text(&mut doc, "Tyre pressure");
    tap(&mut doc, "save-page");
    settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "doc-bar").contains("Saved"));
    assert!(matches!(route(&doc).pane, Pane::NewNote(..)), "a note saved stays in its pane");
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().phone.set(false));
    render(&mut doc);
    settle(&mut doc, Duration::from_secs(5), |doc| matches!(route(doc).pane, Pane::Doc(_)));
    let Pane::Doc(path) = route(&doc).pane else { panic!("the note opens as its page: {:?}", route(&doc)) };
    assert!(saved_page(&doc, &path).unwrap_or_default().contains("Tyre pressure"), "{path}");
}

#[test]
fn typing_at_the_end_of_a_long_page_on_a_phone_keeps_the_caret_in_view() {
    use margin_editor::testing::{commit_text, id};
    let lines: String = (1..=60).map(|i| format!("Line {i}\n\n")).collect();
    let (mut doc, _space) = phone_page(&format!("# Car\n\n{lines}## End\n\nLast line\n"), "car/README.md#end");
    commit_text(&mut doc, "x");
    let scroller = id(&doc, "note-scroll");
    let offset = doc.inner.borrow().get_node(scroller).unwrap().scroll_offset().y;
    assert!(offset > 0.0, "the page scrolled to the caret");
}

/// On a Mac the page scrolls in the window's middle pane, not the window:
/// typing at its end keeps the caret in that pane's view.
#[test]
fn typing_at_the_end_of_a_long_page_on_a_mac_keeps_the_caret_in_view() {
    use margin_editor::testing::{commit_text, id, settle};
    use osom_hub::{SpaceApi, spaces::Replica};
    let lines: String = (1..=60).map(|i| format!("Line {i}\n\n")).collect();
    let tmp = tempfile::tempdir().unwrap();
    let space = hub::Space::with(Replica::open(tmp.path(), "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
    hub::block_on(space.write("car/README.md", &format!("# Car\n\n{lines}## End\n\nLast line\n"), None)).unwrap();
    let mut doc = phone((1200, 700), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.phone.set(false);
        ui.live.set(Some(Live::of(Endpoints::new("home", "http://127.0.0.1:1", "test"), Some(space.clone()), Arc::new(hub::ZeroClaw::new("http://127.0.0.1:1", None)))));
        ui.go(Place::Topic("car".into()));
        ui.open(Pane::Doc("car/README.md#end".into()));
    });
    settle(&mut doc, Duration::from_secs(5), |doc| has(doc, "paper"));
    // Back at the top, then a key at the end of the page, where the caret is.
    let main = id(&doc, "osom-main");
    doc.inner.borrow_mut().scroll_to(main, 0.0, 0.0, blitz_dom::ScrollBehavior::Instant);
    render(&mut doc);
    commit_text(&mut doc, "x");
    let offset = doc.inner.borrow().get_node(main).unwrap().scroll_offset().y;
    assert!(offset > 0.0, "the pane scrolled to the caret");
    let field = doc.inner.borrow().get_focussed_node_id().unwrap();
    let rect = doc.inner.borrow().get_client_bounding_rect(field).unwrap();
    assert!(rect.y > 0.0 && rect.y < 700.0, "the caret's field is in the window: {}", rect.y);
}

#[test]
fn typing_in_a_table_at_the_end_of_a_long_page_on_a_mac_keeps_the_caret_in_view() {
    use margin_editor::testing::{click, commit_text, id, settle};
    use osom_hub::{SpaceApi, spaces::Replica};
    let lines: String = (1..=60).map(|i| format!("Line {i}\n\n")).collect();
    let tmp = tempfile::tempdir().unwrap();
    let space = hub::Space::with(Replica::open(tmp.path(), "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
    let page = format!("# Car\n\n{lines}## End\n\n| Part | Due |\n|---|---|\n| Tyres | May |\n| Oil | June |\n");
    hub::block_on(space.write("car/README.md", &page, None)).unwrap();
    let mut doc = phone((1200, 700), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.phone.set(false);
        ui.live.set(Some(Live::of(Endpoints::new("home", "http://127.0.0.1:1", "test"), Some(space.clone()), Arc::new(hub::ZeroClaw::new("http://127.0.0.1:1", None)))));
        ui.go(Place::Topic("car".into()));
        ui.open(Pane::Doc("car/README.md#end".into()));
    });
    settle(&mut doc, Duration::from_secs(5), |doc| has(doc, "cell-0-2-0"));
    click(&mut doc, "cell-0-2-0");
    // Back at the top, then a key in the table's last cell. The table
    // scrolls sideways, not up and down: the pane is what moves.
    let main = id(&doc, "osom-main");
    doc.inner.borrow_mut().scroll_to(main, 0.0, 0.0, blitz_dom::ScrollBehavior::Instant);
    render(&mut doc);
    commit_text(&mut doc, "x");
    let offset = doc.inner.borrow().get_node(main).unwrap().scroll_offset().y;
    assert!(offset > 0.0, "the pane scrolled to the caret");
    let rect = doc.inner.borrow().get_client_bounding_rect(id(&doc, "cell-0-2-0")).unwrap();
    assert!(rect.y > 0.0 && rect.y < 700.0, "the cell is in the window: {}", rect.y);
}

#[test]
fn a_new_note_from_today_asks_its_topic_in_a_sheet() {
    use margin_editor::testing::attribute;
    let mut doc = phone((390, 844), 1.0);
    assert!(attribute(&doc, "phone-new-note", "disabled").is_some(), "no space to write in offline");
    let tmp = tempfile::tempdir().unwrap();
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        let space = hub::Space::with(osom_hub::spaces::Replica::open(tmp.path(), "Osom (test)").unwrap(), osom_hub::SpaceApi::new("http://127.0.0.1:1", "home", None));
        ui.live.set(Some(Live::of(Endpoints::new("home", "http://127.0.0.1:1", "test"), Some(space), Arc::new(hub::ZeroClaw::new("http://127.0.0.1:1", None)))));
        ui.ws.set(Some(sample()));
    });
    render(&mut doc);
    tap(&mut doc, "phone-new-note");
    assert!(text(&doc, "phone-note-sheet").contains("Mazda"));
    tap(&mut doc, "phone-note-in-car");
    assert!(!has(&doc, "phone-note-sheet"));
    assert!(matches!(route(&doc).pane, Pane::NewNote(ref topic, _) if topic == "car"));
    assert!(text(&doc, "doc-bar").contains("New note"));
    tap(&mut doc, "doc-bar-back");
    assert_eq!(route(&doc), Route::of(Place::Today), "back on Today, the note no step");
}

#[test]
fn on_a_phone_connection_lists_its_gateway_and_tailnet_as_rows() {
    let mut doc = phone((390, 844), 1.0);
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().open_connection());
    render(&mut doc);
    assert!(has(&doc, "osom-gateway-row"), "the gateway is a row");
    assert!(has(&doc, "osom-find-gateways"), "Rescan sits in the section's header");
    let sheet = text(&doc, "osom-connection-dialog");
    assert!(sheet.contains("Available on Tailscale") && sheet.contains("Enter a gateway URL manually"), "{sheet}");
}

#[test]
fn on_a_phone_forget_says_what_it_does_before_it_forgets_a_gateway() {
    use crate::connection_settings::{ConnectionActions, UsedGateway};
    use std::cell::RefCell;
    thread_local! { static FORGOTTEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) }; }
    #[component]
    fn Rows() -> Element {
        let ignore = use_callback(|_: String| ());
        let actions = ConnectionActions {
            test: ignore,
            copy: use_callback(|_: String| false),
            unpair: use_callback(|()| ()),
            rescan: use_callback(|()| ()),
            select: ignore,
            switch: ignore,
            forget: use_callback(|url: String| FORGOTTEN.with(|f| f.borrow_mut().push(url))),
        };
        let old = UsedGateway { url: "https://old.tail0.ts.net:8444".into(), name: "old :8444".into(), paired: true, silent: true };
        rsx! { connection::UsedBefore { rows: vec![old], actions } }
    }
    let mut doc = margin_editor::testing::open(VirtualDom::new(Rows));
    assert!(text(&doc, "osom-used-before").contains("Paired · not answering"));
    tap(&mut doc, "osom-used-before-0-forget");
    let question = text(&doc, "osom-forget-question");
    assert!(question.contains("Forget old :8444? This removes its pairing from this"), "{question}");
    assert!(!has(&doc, "osom-used-before-0-forget"), "the row waits for the answer");
    assert!(FORGOTTEN.with(|f| f.borrow().is_empty()), "nothing forgotten before the answer");
    tap(&mut doc, "osom-forget-confirm");
    assert_eq!(FORGOTTEN.with(|f| f.borrow().clone()), ["https://old.tail0.ts.net:8444"]);
    assert!(!has(&doc, "osom-forget-question"));
}

/// A tool the agent asks to run waits for you while you are in another
/// space, and its answer goes on: neither leaving the conversation nor the
/// space refuses it or hangs up.
#[test]
fn a_tool_the_agent_asks_to_run_waits_while_you_are_in_another_space() {
    use crate::test_support::{Held, answered_by, healthy, in_app, live_space, serve};
    use margin_editor::testing::settle;
    let server = serve(|_, target, _| healthy(target));
    let (agent, go) = Held::answering(true);
    let tmp = tempfile::tempdir().unwrap();
    let (family, personal) = (answered_by(live_space(tmp.path(), &server.url, "family"), &agent), live_space(tmp.path(), &server.url, "personal"));
    let mut doc = phone((390, 844), 1.0);
    in_app(&doc, |mut ui| ui.live.set(Some(family.clone())));
    tap(&mut doc, "phone-tab-chat");
    // Sent from the conversation's screen, which goes as you step back.
    tap(&mut doc, "osom-chat-field");
    margin_editor::testing::commit_text(&mut doc, "Tidy the car folder");
    tap(&mut doc, "osom-chat-send");
    settle(&mut doc, Duration::from_secs(5), |doc| has(doc, "osom-chat-approval"));

    // Back to the list of chats, then another space.
    in_app(&doc, |ui| ui.back());
    render(&mut doc);
    in_app(&doc, |ui| ui.apply_live(personal.clone(), true));
    render(&mut doc);
    assert_eq!(agent.decided(), None, "nobody refused it");

    // Back in the family space, on the Chat tab, at the general
    // conversation, the agent still asks.
    in_app(&doc, |mut ui| {
        ui.apply_live(family.clone(), true);
        ui.ws.set(Some(sample()));
    });
    render(&mut doc);
    assert_eq!(route(&doc).pane, Pane::Chat(model::general_chat("family")), "a space opens on the tab you are on");
    settle(&mut doc, Duration::from_secs(5), |doc| has(doc, "osom-chat-approval"));
    assert!(text(&doc, "osom-chat-scroll").contains("Tidy the car folder"), "your message, under the answer coming in");
    tap(&mut doc, "osom-chat-approve");
    settle(&mut doc, Duration::from_secs(5), |_| agent.decided().is_some());
    assert_eq!(agent.decided(), Some(true));
    go.send(()).unwrap();
    settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "osom-chat-scroll").contains("In June."));
}

/// A space shown again comes back at once, as it was read, at the screen
/// you left it on; the space you leave is kept the same way.
#[test]
fn a_space_shown_again_comes_back_at_once_where_you_left_it() {
    use crate::test_support::{healthy, in_app, live_space, serve, space_info};
    let server = serve(|_, target, _| healthy(target));
    let tmp = tempfile::tempdir().unwrap();
    let (family, personal) = (live_space(tmp.path(), &server.url, "family"), live_space(tmp.path(), &server.url, "personal"));
    hub::block_on(family.space.as_ref().unwrap().write("car/README.md", "# Car\n", None)).unwrap();
    // Which space the window shows, the moment it switches: read before
    // anything else runs, the read that follows included.
    let switch = |doc: &mut DioxusDocument, to: &str| {
        let shown = in_app(doc, |ui| {
            ui.switch_space_inner(space_info(to, ""), true);
            ui.ws.peek().as_ref().map(|w| w.inbox_title.clone())
        });
        render(doc);
        shown
    };
    // The settings the window opens with, which a switch must leave as
    // they are (the test run's own: `test_support::isolate`).
    crate::test_support::isolate();
    let settings = std::fs::read(Endpoints::path()).ok();
    let mut doc = phone((390, 844), 1.0);
    // Personal was shown first, at Today, and set aside.
    in_app(&doc, |mut ui| {
        ui.live.set(Some(personal.clone()));
        ui.ws.set(Some(Workspace { inbox_title: "Personal's inbox".into(), ..Default::default() }));
        ui.park();
        ui.live.set(Some(family.clone()));
        ui.ws.set(Some(Workspace { inbox_title: "Family's inbox".into(), ..sample() }));
    });
    render(&mut doc);
    tap(&mut doc, "phone-tab-topics");
    tap(&mut doc, "phone-topic-car");
    let at_car = route(&doc);

    assert_eq!(switch(&mut doc, "personal").as_deref(), Some("Personal's inbox"), "shown at once, as it was read");
    assert_eq!(route(&doc), Route::of(Place::Today));
    assert!(has(&doc, "phone-today"));

    assert_eq!(switch(&mut doc, "family").as_deref(), Some("Family's inbox"));
    assert_eq!(route(&doc), at_car, "back at the car's topic");
    assert_eq!(in_app(&doc, |ui| ui.phone_tab()), PhoneTab::Topics);
    assert_eq!(in_app(&doc, |ui| ui.previous_route()), Some(Route::of(Place::Topics)), "its way back leads to Topics");
    assert_eq!(std::fs::read(Endpoints::path()).ok(), settings, "this Mac's settings are as they were");
}

/// An answer that ends in another space: its row in the sheet of spaces
/// says so while it comes, a banner once it ends, and Open goes there.
#[test]
fn an_answer_that_ends_in_another_space_says_so_and_open_goes_there() {
    use crate::test_support::{Held, KEPT, answered_by, healthy, in_app, live_space, serve, space_info};
    use margin_editor::testing::settle;
    let server = serve(|_, target, _| match target {
        "/api/sessions/gw_osom.family.general/messages" => ("200 OK", KEPT),
        _ => healthy(target),
    });
    let (agent, go) = Held::answering(false);
    let tmp = tempfile::tempdir().unwrap();
    let (family, personal) = (answered_by(live_space(tmp.path(), &server.url, "family"), &agent), live_space(tmp.path(), &server.url, "personal"));
    let spaces = || vec![space_info("family", "Family"), space_info("personal", "Personal")];
    let mut doc = phone((390, 844), 1.0);
    in_app(&doc, |mut ui| {
        ui.spaces.set(spaces());
        ui.live.set(Some(personal.clone()));
        ui.ws.set(Some(Workspace::default()));
        ui.park();
        ui.live.set(Some(family.clone()));
        ui.ws.set(Some(sample()));
    });
    tap(&mut doc, "phone-tab-chat");
    in_app(&doc, |ui| send(ui, "When is the MOT?".into()));
    settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "osom-chat-scroll").contains("Let me look."));

    in_app(&doc, |ui| ui.switch_space_inner(space_info("personal", "Personal"), true));
    // The window reads the gateway's list of spaces again; this one has none
    // to give (answering would write it among this machine's settings).
    settle(&mut doc, Duration::from_millis(600), |_| false);
    in_app(&doc, |mut ui| ui.spaces.set(spaces()));
    render(&mut doc);
    tap(&mut doc, "phone-settings");
    assert!(text(&doc, "phone-space-family").contains("Answering…"), "{}", text(&doc, "phone-space-family"));
    tap(&mut doc, "phone-spaces-done");

    go.send(()).unwrap();
    settle(&mut doc, Duration::from_secs(5), |doc| has(doc, "osom-notice-0"));
    assert_eq!(text(&doc, "osom-notice-0").trim_end_matches("OpenDismiss").trim(), "Family · General: the agent answered.");
    tap(&mut doc, "osom-notice-0-open");
    settle(&mut doc, Duration::from_secs(5), |doc| has(doc, "osom-chat-scroll") && text(doc, "osom-chat-scroll").contains("In June."));
    assert_eq!(in_app(&doc, |ui| ui.live().map(|l| l.endpoints.space)).as_deref(), Some("family"));
    assert_eq!(route(&doc).pane, Pane::Chat(model::general_chat("family")));
    settle(&mut doc, Duration::from_secs(5), |doc| !has(doc, "osom-notice-0"));
    assert!(!has(&doc, "osom-notice-0"), "seen");
}

/// A topic's conversation opens the same way from anywhere: on a phone full
/// screen over the topic (the Telegram group asked for, a banner's Open, the
/// list of chats), back leading to the topic.
#[test]
fn a_topics_chat_opens_over_the_topic() {
    use crate::test_support::in_app;
    let mut doc = phone((390, 844), 1.0);
    in_app(&doc, |ui| ui.open_topic_chat("car"));
    render(&mut doc);
    assert_eq!(route(&doc), Route { pane: Pane::Chat(model::chat_session("", "car")), ..Route::of(Place::Topic("car".into())) });
    assert!(has(&doc, "osom-chat-scroll"), "the conversation, full screen");
    in_app(&doc, |ui| ui.back());
    render(&mut doc);
    assert_eq!(route(&doc), Route::of(Place::Today), "back where it was asked from");
}

/// Tapping anywhere, in any order, on a phone with two spaces, an agent
/// answering and asking, switches between spaces and messages sent: nothing
/// panics (on an iPhone a panic in a tap aborts the app). Each run is
/// seeded, and says its steps when it fails.
#[test]
fn tapping_anywhere_on_a_phone_never_panics() {
    use crate::test_support::{Held, answered_by, healthy, in_app, live_space, serve, space_info};
    fn ids(doc: &DioxusDocument) -> Vec<String> {
        let dom = doc.inner.borrow();
        let mut out = Vec::new();
        let mut stack = vec![dom.root_element().id];
        while let Some(n) = stack.pop() {
            let Some(node) = dom.get_node(n) else { continue };
            if let Some(id) = node.attr(blitz_dom::local_name!("id"))
                && ["phone-", "osom-", "space-", "new-topic-", "topic-", "link-", "transcript-", "note-"].iter().any(|p| id.starts_with(p))
                // Nothing that opens a page outside the app (Telegram, a link).
                && !id.contains("telegram")
                && !id.contains("open-in")
            {
                out.push(id.to_string());
            }
            stack.extend(node.children.iter().copied());
        }
        out.sort();
        out
    }
    for seed in 0..10u64 {
        let mut rng = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let server = serve(|_, target, _| healthy(target));
        let tmp = tempfile::tempdir().unwrap();
        let (agent, _go) = Held::answering(seed % 2 == 0);
        let (family, personal) = (answered_by(live_space(tmp.path(), &server.url, "family"), &agent), answered_by(live_space(tmp.path(), &server.url, "personal"), &agent));
        let mut doc = phone((390, 844), 1.0);
        in_app(&doc, |mut ui| {
            ui.spaces.set(vec![space_info("family", "Family"), space_info("personal", "Personal")]);
            ui.live.set(Some(personal.clone()));
            ui.ws.set(Some(sample()));
            ui.park();
            ui.live.set(Some(family.clone()));
            ui.ws.set(Some(sample()));
        });
        for step in 1..=200 {
            let what = match next() % 20 {
                0 => {
                    in_app(&doc, |ui| ui.back());
                    "back".to_string()
                }
                1 => {
                    let to = if in_app(&doc, |ui| ui.live().map(|l| l.endpoints.space)).as_deref() == Some("family") { "personal" } else { "family" };
                    in_app(&doc, |ui| ui.switch_space_inner(space_info(to, ""), true));
                    format!("switch to {to}")
                }
                2 => {
                    in_app(&doc, |ui| send(ui, "When is the MOT?".into()));
                    "send".to_string()
                }
                _ => {
                    let all = ids(&doc);
                    let id = all[(next() as usize) % all.len()].clone();
                    margin_editor::testing::tap(&mut doc, &id);
                    id
                }
            };
            eprintln!("seed {seed} step {step}: {what}");
            settle_slide(&mut doc);
            render(&mut doc);
        }
    }
}
