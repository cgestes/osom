//! The window, rendered headless: what each part shows and does.
use super::*;
use crate::connection::{SpaceResolution, resolve_active_space};

#[test]
fn a_cut_hint_keeps_its_date_and_ends_in_an_ellipsis() {
    assert_eq!(fit("WOF · 14 Dec", 23), "WOF · 14 Dec");
    assert_eq!(fit("Upload the SNS CDI form · 27 Nov", 23), "Upload the SN… · 27 Nov");
    assert_eq!(fit("Antalya trip: book the bungalow · 29 Dec", 23), "Antalya trip… · 29 Dec");
    assert_eq!(fit("Ex-girlfriend; main co-owner of the Mazda", 21), "Ex-girlfriend; main…");
    assert_eq!(fit("Sebag-Peyrelevade-Kergozou", 10), "Sebag-Pey…");
}

#[test]
fn a_gateway_is_named_by_its_machine_and_an_address_stays_whole() {
    assert_eq!(host("https://box.tail0b.ts.net:8443"), "box :8443");
    assert_eq!(host("https://box.tail0b.ts.net"), "box");
    assert_eq!(host("http://127.0.0.1:18845"), "127.0.0.1 :18845");
    assert_eq!(host("http://[::1]:18845"), "::1 :18845");
    assert_eq!(host("https://box.tail0b.ts.net:8443/zeroclaw"), "box :8443");
}

/// Paint the live window for each view into `target/topics-shots`.
/// `cargo test -p osom topics_shots -- --ignored --nocapture`
#[test]
#[ignore = "writes screenshots; live mode needs the tailnet"]
fn topics_shots() {
    use blitz_dom::Document;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("crates/<name> sits two levels below the workspace").join("target/topics-shots");
    let views: &[(&str, &str, &str, &str)] = &[
        ("live-today", "today", "", ""),
        ("live-car", "car", "", ""),
        ("live-wedding-questions", "wedding", "questions", ""),
        ("live-unfiled", "inbox", "", ""),
        ("live-doc", "car", "", "car/maintenance.md"),
    ];
    for (name, open, tab, doc) in views {
        let mut doc = test_support::window(Start::new(Some(open), Some(tab), Some(doc)), (1320, 860));
        let settle = Duration::from_millis(4000);
        let started = std::time::Instant::now();
        while started.elapsed() < settle {
            doc.poll(None);
            doc.inner.borrow_mut().resolve_at_frame_time();
            std::thread::sleep(Duration::from_millis(40));
        }
        margin_ui::testing::write_png(&doc, dir.join(format!("{name}.png")));
    }
}

#[test]
fn start_options_choose_where_the_window_opens() {
    let s = Start::new(None, None, None);
    assert_eq!((s.place, s.tab, s.doc, s.spaces_open), (Place::Today, Tab::Overview, None, false));
    let s = Start::new(Some("inbox"), Some("questions"), Some("car/log.md"));
    assert_eq!((s.place, s.tab, s.doc.as_deref(), s.spaces_open), (Place::Inbox, Tab::Questions, Some("car/log.md"), false));
    let s = Start::new(Some("spaces"), None, None);
    assert_eq!((s.place, s.spaces_open), (Place::Today, true));
}

#[test]
fn new_space_opens_the_wizard_in_the_spaces_dialog_and_cancel_returns_to_the_list() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{has, press, render, tap, text};

    let start = Start::new(Some("spaces"), None, None);
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
    let mut doc = DioxusDocument::new(dom, DocumentConfig {
        font_ctx: Some(margin_ui::typefaces::fonts()),
        viewport: Some(Viewport { window_size: (1320, 960), ..Default::default() }),
        ..Default::default()
    });
    doc.initial_build();
    offline(&mut doc);
    render(&mut doc);
    assert!(!has(&doc, "space-connections"), "the list no longer holds a creation form");
    tap(&mut doc, "space-new");
    assert!(has(&doc, "new-space-wizard"));
    let wizard = text(&doc, "new-space-wizard");
    assert!(wizard.contains("Step 1 of 6") && wizard.contains("What a space has"), "{wizard}");
    assert!(wizard.contains("Pair this device"), "creating needs pairing, and the wizard says so first");
    tap(&mut doc, "new-space-cancel");
    assert!(has(&doc, "space-new") && !has(&doc, "new-space-wizard"));

    // Escape leaves the wizard for the list, and then closes the dialog.
    tap(&mut doc, "space-new");
    press(&mut doc, Key::Named(NamedKey::Escape), false);
    assert!(has(&doc, "spaces-dialog") && !has(&doc, "new-space-wizard"));
    press(&mut doc, Key::Named(NamedKey::Escape), false);
    assert!(!has(&doc, "spaces-dialog"));
}

#[test]
fn spaces_page_rerenders_cleanly_when_space_count_changes() {
    use blitz_dom::Document;
    use dioxus_native::DioxusDocument;

    let start = Start::new(Some("spaces"), None, None);
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
    let mut doc = DioxusDocument::new(dom, Default::default());
    doc.initial_build();
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.spaces.set(vec![hub::SpaceInfo {
            id: "personal".into(),
            title: "Personal".into(),
            agent: "personal".into(),
            enabled: true,
            ..Default::default()
        }]);
    });
    doc.poll(None);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.spaces.set(vec![
            hub::SpaceInfo {
                id: "personal".into(),
                title: "Personal".into(),
                agent: "personal".into(),
                enabled: true,
                ..Default::default()
            },
            hub::SpaceInfo {
                id: "family".into(),
                title: "Family".into(),
                agent: "family".into(),
                enabled: true,
                ..Default::default()
            },
        ]);
    });
    doc.poll(None);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.spaces.set(vec![]);
    });
    doc.poll(None);
}

#[test]
fn archived_spaces_separate_title_and_id() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::render;

    let start = Start::new(Some("spaces"), None, None);
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
    let mut doc = DioxusDocument::new(dom, DocumentConfig {
        font_ctx: Some(margin_ui::typefaces::fonts()),
        viewport: Some(Viewport { window_size: (1320, 860), ..Default::default() }),
        ..Default::default()
    });
    doc.initial_build();
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(None);
        ui.spaces.set(vec![
            hub::SpaceInfo {
                id: "work".into(),
                title: "Work".into(),
                agent: "work".into(),
                enabled: true,
                ..Default::default()
            },
            hub::SpaceInfo {
                id: "family".into(),
                title: "Family".into(),
                agent: "family".into(),
                enabled: false,
                ..Default::default()
            },
            hub::SpaceInfo {
                id: "personal".into(),
                title: "Personal".into(),
                agent: "personal".into(),
                enabled: false,
                ..Default::default()
            },
        ]);
    });
    render(&mut doc);

    let dom = doc.inner.borrow();
    let backdrop = dom
        .query_selector("#spaces-dialog-backdrop")
        .unwrap()
        .and_then(|id| dom.get_client_bounding_rect(id))
        .expect("spaces dialog backdrop");
    assert_eq!((backdrop.width, backdrop.height), (1320.0, 860.0), "dialog backdrop covers the full window");
    let dialog = dom
        .query_selector("#spaces-dialog")
        .unwrap()
        .and_then(|id| dom.get_client_bounding_rect(id))
        .expect("spaces dialog panel");
    assert!(dialog.x > 0.0 && dialog.width <= 740.0, "dialog sits centered inside the window: {dialog:?}");

    let spans = dom.query_selector_all("#spaces-dialog span").unwrap();
    let find_rect = |needle: &str| {
        spans
            .iter()
            .copied()
            .find(|&id| dom.get_node(id).map(|n| n.text_content()).as_deref() == Some(needle))
            .and_then(|id| dom.get_client_bounding_rect(id))
            .unwrap_or_else(|| {
                let seen: Vec<_> = spans
                    .iter()
                    .filter_map(|&id| dom.get_node(id).map(|n| (n.text_content(), dom.get_client_bounding_rect(id))))
                    .collect();
                panic!("missing span for {needle:?}; seen={seen:?}")
            })
    };
    let title = find_rect("Family");
    let slug = find_rect("family");
    let gap = slug.x - (title.x + title.width);
    assert!(
        gap >= 6.0,
        "archived space title and slug should have visible horizontal separation, got gap={gap:.2} (title={title:?}, slug={slug:?})"
    );
    drop(dom);

    // Importing from Git in the new-space wizard adds its repository step.
    margin_editor::testing::tap(&mut doc, "space-new");
    margin_editor::testing::tap(&mut doc, "new-space-git");
    margin_editor::testing::tap(&mut doc, "new-space-next");
    let dialog_text = margin_editor::testing::text(&doc, "spaces-dialog");
    assert!(dialog_text.contains("Choose the repository") && dialog_text.contains("Step 2 of 7"), "{dialog_text}");
}

#[test]
fn resolve_active_space_clears_or_switches_away_from_missing_or_archived_spaces() {
    let archived = |id: &str| hub::SpaceInfo {
        id: id.into(),
        title: id.into(),
        agent: id.into(),
        enabled: false,
        ..Default::default()
    };
    let active = |id: &str| hub::SpaceInfo {
        id: id.into(),
        title: id.into(),
        agent: id.into(),
        enabled: true,
        ..Default::default()
    };
    let selected = |id: &str| Endpoints::new(id, "https://gateway.example", id);

    // No active spaces on server -> drop stale "personal" instead of syncing a 404.
    assert_eq!(
        resolve_active_space(&selected("personal"), true, &[archived("family"), archived("personal")]),
        SpaceResolution::Clear
    );
    assert_eq!(resolve_active_space(&selected("personal"), true, &[]), SpaceResolution::Clear);
    // Already cleared and no active spaces -> steady state (no loop).
    assert_eq!(resolve_active_space(&selected(""), false, &[archived("personal")]), SpaceResolution::Keep);
    // Active space exists while saved space is archived/missing -> switch to first active.
    let work = active("work");
    assert_eq!(
        resolve_active_space(&selected("personal"), true, &[archived("personal"), work.clone()]),
        SpaceResolution::Switch(work.clone())
    );
    assert_eq!(resolve_active_space(&selected(""), false, std::slice::from_ref(&work)), SpaceResolution::Switch(work.clone()));
    // Saved space is active -> keep it.
    assert_eq!(resolve_active_space(&selected("work"), true, &[archived("personal"), work]), SpaceResolution::Keep);
}

#[test]
fn changing_a_review_agent_keeps_the_current_space_connection() {
    let current = Endpoints::new("work", "https://gateway.example", "assistant");
    let updated = hub::SpaceInfo {
        id: "work".into(), enabled: true, agent: "assistant".into(),
        review_agent: Some("new-reviewer".into()), ..Default::default()
    };
    assert_eq!(
        resolve_active_space(&current, true, std::slice::from_ref(&updated)),
        SpaceResolution::UpdateAgents(current.with_space(&updated)),
    );
}

#[test]
fn no_configured_space_hides_stale_space_and_sync_banner() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::render;

    let start = Start::new(Some("today"), None, None);
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
    let mut doc = DioxusDocument::new(dom, DocumentConfig {
        font_ctx: Some(margin_ui::typefaces::fonts()),
        viewport: Some(Viewport { window_size: (1320, 860), ..Default::default() }),
        ..Default::default()
    });
    doc.initial_build();
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        let live = Live::new(Endpoints::new("", "https://example.ts.net", "")).unwrap();
        assert!(live.space.is_none());
        ui.live.set(Some(live));
        ui.ws.set(None);
        ui.sync.set(hub::Status {
            offline: Some(r#"HTTP 404: {"error":"no space 'personal'"}"#.into()),
            ..Default::default()
        });
        ui.spaces.set(vec![hub::SpaceInfo {
            id: "personal".into(),
            title: "Personal".into(),
            agent: "personal".into(),
            enabled: false,
            ..Default::default()
        }]);
    });
    render(&mut doc);

    let dom = doc.inner.borrow();
    let body_text = dom
        .query_selector("#osom-shell")
        .unwrap()
        .and_then(|id| dom.get_node(id))
        .map(|n| n.text_content())
        .unwrap_or_default();
    assert!(body_text.contains("No space"), "switcher should show 'No space': {body_text}");
    assert!(body_text.contains("No space configured yet."), "center should prompt to configure a space: {body_text}");
    assert!(!body_text.contains("no space 'personal'"), "must not show stale 404 sync warning: {body_text}");
}

/// Detach a test window from this machine's Osom setup, which `Shell`
/// boots from: a load or sync of the real space would change the page
/// under the test. The refresh drops a load already under way.
fn offline(doc: &mut dioxus_native::DioxusDocument) {
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(None);
        ui.error.set(None);
        ui.refresh.call(());
    });
}

#[test]
fn phone_navigation_gives_each_pane_the_screen() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{render, tap};

    let viewport = |width| Viewport { window_size: (width, 812), ..Default::default() };
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) });
    let mut doc = DioxusDocument::new(dom, DocumentConfig {
        viewport: Some(viewport(375)),
        ..Default::default()
    });
    doc.initial_build();
    offline(&mut doc);
    render(&mut doc);
    let width = |doc: &DioxusDocument, selector: &str| {
        let dom = doc.inner.borrow();
        let id = dom.query_selector(selector).unwrap().unwrap();
        dom.get_client_bounding_rect(id).map_or(0.0, |rect| rect.width)
    };
    assert_eq!(width(&doc, "#osom-panes > main"), 375.0, "Today fills the mini at launch");
    tap(&mut doc, "osom-show-chat");
    assert_eq!(width(&doc, "#osom-panes > section"), 375.0);
    tap(&mut doc, "osom-show-topics");
    assert_eq!(width(&doc, "aside"), 375.0);
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().go(Place::Today));
    render(&mut doc);
    assert_eq!(width(&doc, "#osom-panes > main"), 375.0, "reselecting Today opens the page");

    doc.inner.borrow_mut().set_viewport(viewport(1320));
    render(&mut doc);
    assert_eq!(width(&doc, "aside"), 220.0);
    assert_eq!(width(&doc, "#osom-panes > section"), 300.0);
    assert_eq!(width(&doc, "#osom-panes > main"), 800.0);
}

#[test]
fn titlebar_toggles_and_resizing_adjust_left_and_chat_panes() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{render, tap};

    let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) });
    let mut doc = DioxusDocument::new(dom, DocumentConfig {
        viewport: Some(viewport),
        ..Default::default()
    });
    doc.initial_build();
    offline(&mut doc);
    render(&mut doc);
    let width = |doc: &DioxusDocument, selector: &str| {
        let dom = doc.inner.borrow();
        let id = dom.query_selector(selector).unwrap().unwrap();
        dom.get_client_bounding_rect(id).map_or(0.0, |rect| rect.width)
    };

    // Default three-pane widths.
    assert_eq!(width(&doc, "#osom-sidebar"), 220.0);
    assert_eq!(width(&doc, "#osom-chat"), 300.0);
    assert_eq!(width(&doc, "#osom-panes > main"), 800.0);

    // Toggle left sidebar closed from the titlebar.
    tap(&mut doc, "osom-toggle-sidebar");
    assert_eq!(width(&doc, "#osom-sidebar"), 0.0);
    assert_eq!(width(&doc, "#osom-panes > main"), 1020.0);

    // Toggle chat panel closed from the titlebar.
    tap(&mut doc, "osom-toggle-chat");
    assert_eq!(width(&doc, "#osom-chat"), 0.0);
    assert_eq!(width(&doc, "#osom-panes > main"), 1320.0);

    // Reopen both and adjust their widths.
    tap(&mut doc, "osom-toggle-sidebar");
    tap(&mut doc, "osom-toggle-chat");
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.left_width.set(280.0);
        ui.chat_width.set(380.0);
    });
    render(&mut doc);
    assert_eq!(width(&doc, "#osom-sidebar"), 280.0);
    assert_eq!(width(&doc, "#osom-chat"), 380.0);
    assert_eq!(width(&doc, "#osom-panes > main"), 660.0);

    // Open the titlebar status & settings menu and open the Connection dialog.
    tap(&mut doc, "osom-status-trigger");
    assert!(doc.inner.borrow().query_selector("#osom-status-menu").unwrap().is_some());
    assert!(doc.inner.borrow().query_selector("#osom-menu-refresh").unwrap().is_some());
    tap(&mut doc, "osom-menu-settings");
    assert!(doc.inner.borrow().query_selector("#osom-status-menu").unwrap().is_none());
    assert!(doc.inner.borrow().query_selector("#osom-connection-dialog").unwrap().is_some());
    assert!(doc.inner.borrow().query_selector("#osom-settings-save").unwrap().is_some());
    {
        let dom = doc.inner.borrow();
        let inputs = dom.query_selector_all("#osom-connection-dialog input").unwrap();
        assert_eq!(inputs.len(), 1, "unconfigured connection settings only edit the gateway");
        assert!(dom.query_selector("#osom-gateway-url").unwrap().is_some());
        assert!(dom.query_selector("#osom-find-gateways").unwrap().is_some());
    }
    // Close button dismisses the connection dialog.
    tap(&mut doc, "osom-connection-close");
    assert!(doc.inner.borrow().query_selector("#osom-connection-dialog").unwrap().is_none());
}

#[cfg(all(debug_assertions, not(target_os = "ios")))]
#[test]
fn saving_a_gateway_loads_its_cached_spaces_and_shows_inline_pairing() {
    use margin_editor::testing::{commit_text, open, select, tap};
    use std::process::Command;

    // Isolate the device settings and pairing store from other tests and the user's profile.
    if std::env::var_os("OSOM_TEST_SETTINGS_SAVE").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::saving_a_gateway_loads_its_cached_spaces_and_shows_inline_pairing"])
            .env("OSOM_TEST_SETTINGS_SAVE", "1")
            .env("OSOM_CONFIG", dir.path().join("config.json"))
            .env("HOME", dir.path())
            .env_remove("ZEROCLAW_TOKEN")
            .env_remove("OSOM_ZEROCLAW_URL")
            .env_remove("MARGIN_ZEROCLAW_URL")
            .env_remove("OSOM_SPACE")
            .env_remove("MARGIN_SPACE")
            .output().unwrap();
        assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        return;
    }

    let previous = Endpoints::new("", "https://previous.invalid", "");
    let next = Endpoints::new("", "https://next.invalid", "");
    previous.save().unwrap();
    let cached = hub::SpaceInfo { id: "family".into(), enabled: true, ..Default::default() };
    hub::SpaceRegistry::for_endpoints(&next).unwrap().save_cache(std::slice::from_ref(&cached)).unwrap();

    let mut doc = open(VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) }));
    tap(&mut doc, "osom-status-trigger");
    tap(&mut doc, "osom-menu-settings");
    tap(&mut doc, "osom-gateway-url");
    select(&doc, "osom-gateway-url", [0, previous.zeroclaw.len()]);
    commit_text(&mut doc, &next.zeroclaw);
    tap(&mut doc, "osom-settings-save");

    assert!(doc.inner.borrow().query_selector("#osom-status-menu").unwrap().is_none());
    assert!(doc.inner.borrow().query_selector("#osom-connection-dialog").unwrap().is_some());
    assert!(doc.inner.borrow().query_selector("#osom-inline-pairing").unwrap().is_some());
    assert!(doc.inner.borrow().query_selector("#osom-pair-code").unwrap().is_some());
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        assert_eq!(ui.live().unwrap().endpoints.zeroclaw, next.zeroclaw);
        assert_eq!(&*ui.spaces.read(), &[cached]);
    });

    // Pairing a gateway and then signing out clears the token and restores inline pairing.
    hub::token::store(&next.account().unwrap(), "test-token").unwrap();
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        ui.apply_live(Live::new(next.clone()).unwrap(), false);
    });
    margin_editor::testing::render(&mut doc);
    assert!(doc.inner.borrow().query_selector("#osom-connection-signout").unwrap().is_some());
    assert!(doc.inner.borrow().query_selector("#osom-inline-pairing").unwrap().is_none());
    tap(&mut doc, "osom-connection-signout");
    assert!(Endpoints::has_token_for(&next.zeroclaw), "unpairing waits for its confirmation");
    tap(&mut doc, "osom-connection-signout-confirm");
    assert!(doc.inner.borrow().query_selector("#osom-inline-pairing").unwrap().is_some());
    assert!(!Endpoints::has_token_for(&next.zeroclaw));

    // From a paired gateway, a new one is paired before the switch: the
    // current one stays until then, and Cancel keeps it.
    hub::token::store(&previous.account().unwrap(), "previous-token").unwrap();
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        ui.apply_live(Live::new(previous.clone()).unwrap(), false);
    });
    margin_editor::testing::render(&mut doc);
    tap(&mut doc, "osom-settings-save");
    assert!(doc.inner.borrow().query_selector("#osom-pair-cancel").unwrap().is_some());
    assert_eq!(margin_editor::testing::attribute(&doc, "osom-pair-submit", "aria-label").as_deref(), Some("Pair and switch"));
    doc.vdom.in_scope(ScopeId::APP, || {
        assert_eq!(consume_context::<Ui>().live().unwrap().endpoints.zeroclaw, previous.zeroclaw);
    });
    tap(&mut doc, "osom-pair-cancel");
    assert!(doc.inner.borrow().query_selector("#osom-inline-pairing").unwrap().is_none());
    doc.vdom.in_scope(ScopeId::APP, || {
        assert_eq!(consume_context::<Ui>().live().unwrap().endpoints.zeroclaw, previous.zeroclaw);
    });
}

#[test]
fn a_link_switches_to_its_space_and_opens_its_page() {
    use margin_editor::testing::{open, render, settle};
    use std::process::Command;

    // Isolate the device settings and pairing store from other tests and the user's profile.
    if std::env::var_os("OSOM_TEST_LINK").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::a_link_switches_to_its_space_and_opens_its_page"])
            .env("OSOM_TEST_LINK", "1")
            .env("OSOM_CONFIG", dir.path().join("config.json"))
            .env("HOME", dir.path())
            .env_remove("ZEROCLAW_TOKEN")
            .env_remove("OSOM_ZEROCLAW_URL")
            .env_remove("MARGIN_ZEROCLAW_URL")
            .env_remove("OSOM_SPACE")
            .env_remove("MARGIN_SPACE")
            .output().unwrap();
        assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        return;
    }

    let endpoints = Endpoints::new("personal", "https://links.invalid", "");
    endpoints.save().unwrap();
    let space = |id: &str| hub::SpaceInfo { id: id.into(), enabled: true, ..Default::default() };
    hub::SpaceRegistry::for_endpoints(&endpoints).unwrap().save_cache(&[space("personal"), space("family")]).unwrap();

    let link = Link::parse("https://links.invalid/go/family/reminders.md#june");
    let start = Start::new(None, None, None).with_link(link);
    let mut doc = open(VirtualDom::new_with_props(Shell, ShellProps { start }));
    let space_of = |doc: &dioxus_native::DioxusDocument| {
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().live().map(|l| l.endpoints.space))
    };
    settle(&mut doc, Duration::from_secs(10), |doc| space_of(doc).as_deref() == Some("family"));

    // The page opens once the space is read.
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        if ui.ws.peek().is_none() {
            ui.ws.set(Some(Workspace::default()));
        }
    });
    render(&mut doc);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        assert_eq!(*ui.link.peek(), None);
        assert_eq!(*ui.place.peek(), Place::Today);
        assert_eq!(*ui.pane.peek(), Pane::Doc("reminders.md#june".into()));
        // A link to the space shown opens at once, over any dialog.
        ui.connection_modal.set(true);
        ui.link.set(Link::parse("osom://go/family"));
    });
    render(&mut doc);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        assert_eq!(*ui.pane.peek(), Pane::Tab, "back to Today");
        assert!(!*ui.connection_modal.peek(), "the page shows, not the Connection dialog");
        ui.link.set(Link::parse("osom://go/elsewhere/car"));
    });
    render(&mut doc);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        assert_eq!(*ui.link.peek(), None);
        assert_eq!(ui.live().map(|l| l.endpoints.space).as_deref(), Some("family"));
        // The space's load finishing (as it may now) leaves the link's message.
        ui.error.set(None);
    });
    render(&mut doc);
    doc.vdom.in_scope(ScopeId::APP, || {
        let error = consume_context::<Ui>().link_error.peek().clone().unwrap_or_default();
        assert!(error.contains("“elsewhere”"), "{error}");
    });
}

#[test]
fn a_space_switched_to_behind_the_spaces_dialog_opens_at_its_today() {
    use margin_editor::testing::{open, render};
    use std::process::Command;

    // Isolate the device settings from other tests and the user's profile.
    if std::env::var_os("OSOM_TEST_SWITCH").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::a_space_switched_to_behind_the_spaces_dialog_opens_at_its_today"])
            .env("OSOM_TEST_SWITCH", "1")
            .env("OSOM_CONFIG", dir.path().join("config.json"))
            .env("HOME", dir.path())
            .env_remove("ZEROCLAW_TOKEN")
            .env_remove("OSOM_ZEROCLAW_URL")
            .env_remove("MARGIN_ZEROCLAW_URL")
            .env_remove("OSOM_SPACE")
            .env_remove("MARGIN_SPACE")
            .output().unwrap();
        assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        return;
    }

    Endpoints::new("personal", "https://spaces.invalid", "").save().unwrap();
    let start = Start::new(None, None, None);
    let mut doc = open(VirtualDom::new_with_props(Shell, ShellProps { start }));
    // A topic of `personal` is open when the new-space wizard creates
    // `family`, which the window shows while the wizard goes on.
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        ui.go(Place::Topic("car".into()));
        ui.open_spaces();
        ui.switch_space_inner(hub::SpaceInfo { id: "family".into(), enabled: true, ..Default::default() }, false);
    });
    render(&mut doc);
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        assert_eq!(ui.live().map(|l| l.endpoints.space).as_deref(), Some("family"));
        assert_eq!(*ui.place.peek(), Place::Today, "`car` is a topic of the space before");
        assert!(!ui.can_go_back(), "the steps of the space before lead nowhere");
        assert!(*ui.spaces_modal.peek(), "the wizard stays open on its next step");
    });
}

#[test]
fn a_browser_opened_by_a_link_offers_the_app_until_set_aside() {
    use margin_editor::testing::{has, open, render, tap, text};

    let mut doc = open(VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) }));
    assert!(!has(&doc, "osom-open-in-app"), "a window the system opened has no app to offer");
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(None);
        ui.error.set(None);
        ui.ws.set(Some(Workspace::default()));
        ui.app_link.set(Some("osom://go/personal/car".into()));
    });
    render(&mut doc);
    let bar = text(&doc, "osom-open-in-app");
    assert!(bar.contains("Open in Osom") && bar.contains("Always on this device"), "{bar}");
    tap(&mut doc, "osom-open-in-app-dismiss");
    assert!(!has(&doc, "osom-open-in-app"));
}

#[test]
fn new_topic_dialog_names_the_folder_and_explains_the_telegram_group() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{commit_text, has, press, render, tap, text};

    let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) });
    let mut doc = DioxusDocument::new(dom, DocumentConfig { viewport: Some(viewport), ..Default::default() });
    doc.initial_build();
    render(&mut doc);
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(None);
        ui.error.set(None);
        ui.ws.set(Some(Workspace {
            topics: vec![TopicView { id: "car".into(), title: "Car".into(), vault_path: "car/".into(), ..Default::default() }],
            telegram: Some(model::TelegramDm { channel: "telegram.home".into(), user: "1000000001".into() }),
            ..Default::default()
        }));
    });
    render(&mut doc);

    // The dialog takes the focus, so Escape closes it before any field is touched.
    tap(&mut doc, "new-topic");
    assert!(has(&doc, "new-topic-dialog"));
    press(&mut doc, Key::Named(NamedKey::Escape), false);
    assert!(!has(&doc, "new-topic-dialog"));

    tap(&mut doc, "new-topic");
    let dialog = text(&doc, "new-topic-dialog");
    assert!(dialog.contains("Create a Telegram group for it"), "{dialog}");
    tap(&mut doc, "new-topic-title");
    commit_text(&mut doc, "Mariage à Lyon");
    assert!(text(&doc, "new-topic-dialog").contains("mariage-a-lyon/README.md"));

    press(&mut doc, Key::Named(NamedKey::Escape), false);
    assert!(!has(&doc, "new-topic-dialog"));
}

#[test]
fn a_topic_lists_its_telegram_chats_and_links_a_group_the_bot_is_in() {
    use margin_editor::testing::{attribute, bounds, click_at, has, press, tap, text};

    let workspace = || Workspace {
        topics: vec![TopicView {
            id: "car".into(),
            title: "Car".into(),
            vault_path: "car/".into(),
            telegram: vec![
                TelegramLink { chat_id: "-1009000000001".into(), label: "Telegram · Car".into() },
                TelegramLink { chat_id: "-1001".into(), label: "Old car group".into() },
            ],
            ..Default::default()
        }],
        telegram_groups: vec![
            TelegramGroupRow { chat_id: "-1009000000001".into(), label: "Telegram · Car".into(), topics: vec!["car".into()], ..Default::default() },
            TelegramGroupRow { chat_id: "-1002".into(), label: "Telegram group".into(), snippet: "Tyres on Friday?".into(), ..Default::default() },
        ],
        ..Default::default()
    };
    let show = |width| test_support::window_showing(Start::new(Some("car"), None, None), (width, 860), workspace());
    let mut doc = show(1320);

    // The header has a button with the count, not a row of its own.
    let button = text(&doc, "topic-telegram");
    assert!(button.contains("Telegram") && button.contains('2'), "{button}");
    assert!(!has(&doc, "topic-telegram-menu"));
    let [_, header_y, _, _] = bounds(&doc, "topic-telegram");
    let [_, tabs_y, _, _] = bounds(&doc, "topic-tabs");
    assert!(header_y < tabs_y, "the button sits in the header, above the tabs");

    tap(&mut doc, "topic-telegram");
    let menu = text(&doc, "topic-telegram-menu");
    assert!(menu.contains("Telegram · Car") && menu.contains("-1009000000001") && menu.contains("Unlink"), "{menu}");
    assert_eq!(attribute(&doc, "topic-telegram-open--1009000000001", "title").as_deref(), Some("https://t.me/c/9000000001/1"), "at its General topic");
    assert!(!has(&doc, "topic-telegram-open--1001"), "a basic group has no link");
    assert!(menu.contains("basic group: no link to open"), "{menu}");

    // A test says why it couldn't go.
    tap(&mut doc, "topic-telegram-test--1009000000001");
    let tested = text(&doc, "topic-telegram-tested--1009000000001");
    assert!(tested.contains("Connect Osom to the gateway"), "{tested}");
    assert!(has(&doc, "topic-telegram-menu"), "the menu stays open for the answer");
    press(&mut doc, Key::Named(NamedKey::Escape), false);
    assert!(!has(&doc, "topic-telegram-menu"), "Escape closes the menu");

    // Link Telegram… opens the dialog in place of the menu.
    tap(&mut doc, "topic-telegram");
    tap(&mut doc, "topic-telegram-link");
    assert!(!has(&doc, "topic-telegram-menu"));
    assert!(has(&doc, "link-telegram-dialog"));
    tap(&mut doc, "link-telegram-close");
    assert!(!has(&doc, "link-telegram-dialog"));

    // A press outside closes the menu, and so does its button.
    tap(&mut doc, "topic-telegram");
    assert!(has(&doc, "topic-telegram-menu"));
    // The tabs' start: the menu hangs over their middle.
    click_at(&mut doc, "topic-tabs", Some((20.0, 17.0)));
    assert!(!has(&doc, "topic-telegram-menu"));
    tap(&mut doc, "topic-telegram");
    tap(&mut doc, "topic-telegram");
    assert!(!has(&doc, "topic-telegram-menu"));

    // On a phone, the menu fits the screen and takes taps.
    let mut doc = show(390);
    tap(&mut doc, "topic-telegram");
    let [x, _, w, _] = bounds(&doc, "topic-telegram-menu");
    assert!(x >= 0.0 && x + w <= 390.0, "menu at {x} wide {w}");
    tap(&mut doc, "topic-telegram-test--1009000000001");
    assert!(has(&doc, "topic-telegram-tested--1009000000001"), "a tap reaches the menu's buttons");
}

#[test]
fn a_topics_telegram_menu_picks_where_its_reminders_go() {
    use margin_editor::testing::{attribute, bounds, has, tap, text};

    let workspace = |chosen: Option<&str>| Workspace {
        topics: vec![TopicView {
            id: "wedding".into(),
            title: "Wedding".into(),
            vault_path: "wedding/".into(),
            telegram: vec![TelegramLink { chat_id: "-5358038143".into(), label: "Telegram Nikki group".into() }],
            reminders_to: Some(ReminderChats { automatic: "Telegram Nikki group".into(), chosen: chosen.map(Into::into) }),
            ..Default::default()
        }],
        reminder_choices: vec![
            osom_topics::ChatChoice { label: "Telegram DM".into(), chat: "Telegram DM".into() },
            osom_topics::ChatChoice { label: "Telegram Nikki group".into(), chat: "-5358038143".into() },
            osom_topics::ChatChoice { label: "Telegram · Car".into(), chat: "-1001".into() },
        ],
        ..Default::default()
    };
    let show = |width, chosen| test_support::window_showing(Start::new(Some("wedding"), None, None), (width, 860), workspace(chosen));
    let mut doc = show(1320, None);
    tap(&mut doc, "topic-telegram");
    let picker = text(&doc, "topic-reminders-to");
    assert!(picker.contains("Automatic · Telegram Nikki group") && picker.contains("Telegram DM") && picker.contains("Telegram · Car"), "{picker}");
    assert_eq!(attribute(&doc, "topic-reminders-automatic", "aria-selected").as_deref(), Some("true"), "no row of its own: Automatic");
    assert_eq!(attribute(&doc, "topic-reminders-dm", "aria-selected").as_deref(), Some("false"));
    tap(&mut doc, "topic-reminders-dm");
    assert!(has(&doc, "topic-telegram-menu"), "choosing keeps the menu open while the README is saved");

    let mut doc = show(390, Some("Telegram DM"));
    tap(&mut doc, "topic-telegram");
    assert_eq!(attribute(&doc, "topic-reminders-dm", "aria-selected").as_deref(), Some("true"), "its row names the DM");
    assert_eq!(attribute(&doc, "topic-reminders-automatic", "aria-selected").as_deref(), Some("false"));
    let [x, _, w, _] = bounds(&doc, "topic-telegram-menu");
    assert!(x >= 0.0 && x + w <= 390.0, "menu at {x} wide {w}");

    // A page topic's reminders go with its folder: no picker.
    let mut page = workspace(None);
    page.topics[0].reminders_to = None;
    let mut doc = test_support::window_showing(Start::new(Some("wedding"), None, None), (1320, 860), page);
    tap(&mut doc, "topic-telegram");
    assert!(!has(&doc, "topic-reminders-to"));
}

#[test]
fn the_status_menu_hangs_on_screen_and_closes_itself() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{bounds, has, press, render, tap};

    let viewport = Viewport { window_size: (390, 844), ..Default::default() };
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) });
    let mut doc = DioxusDocument::new(dom, DocumentConfig { viewport: Some(viewport), ..Default::default() });
    doc.initial_build();
    offline(&mut doc);
    render(&mut doc);

    tap(&mut doc, "osom-status-trigger");
    let [x, y, w, _] = bounds(&doc, "osom-status-menu");
    let [_, trigger_y, _, trigger_h] = bounds(&doc, "osom-status-trigger");
    assert!(x >= 0.0 && x + w <= 390.0 && y >= trigger_y + trigger_h, "menu at {x},{y} wide {w}");
    press(&mut doc, Key::Named(NamedKey::Escape), false);
    assert!(!has(&doc, "osom-status-menu"), "Escape closes it");

    tap(&mut doc, "osom-status-trigger");
    tap(&mut doc, "osom-show-chat");
    assert!(!has(&doc, "osom-status-menu"), "a press outside closes it");
    tap(&mut doc, "osom-status-trigger");
    tap(&mut doc, "osom-status-trigger");
    assert!(!has(&doc, "osom-status-menu"), "and so does its button");
}

#[test]
fn a_telegram_transcript_offers_to_open_it_in_telegram() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{attribute, has, render, text};

    let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(None, None, None) });
    let mut doc = DioxusDocument::new(dom, DocumentConfig { viewport: Some(viewport), ..Default::default() });
    doc.initial_build();
    let show = |doc: &mut DioxusDocument, key: &str, ws: Workspace| {
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.live.set(None);
            ui.error.set(None);
            ui.ws.set(Some(ws));
            ui.turns.write().entry(String::new()).or_default().insert(key.into(), vec![ChatLine { from_user: true, text: "Tyres on Friday?".into(), ..Default::default() }]);
            ui.open(Pane::Thread(key.into(), "Telegram · Car".into()));
        });
        render(doc);
    };

    show(&mut doc, "telegram_osom_bot_8123456789_-1009000000001_14_14_cgestes", Workspace::default());
    assert!(text(&doc, "transcript-open-telegram").contains("Open in Telegram"));
    assert_eq!(attribute(&doc, "transcript-open-telegram", "title").as_deref(), Some("https://t.me/c/9000000001/14"), "at its forum topic");
    show(&mut doc, "gw_topic-car", Workspace::default());
    assert!(!has(&doc, "transcript-open-telegram"), "a Margin chat is not in Telegram");

    // A bot whose alias has a number in it: the chat comes after the
    // alias of the channel ZeroClaw names.
    let key = "telegram_team_2_-1009000000001_14_14_cgestes";
    let item = InboxItem {
        key: key.into(),
        source: Source::Telegram,
        place: "Team".into(),
        text: String::new(),
        when: String::new(),
        suggestions: Vec::new(),
        channel: Some("telegram.team_2".into()),
    };
    show(&mut doc, key, Workspace { inbox: vec![item], ..Default::default() });
    assert_eq!(attribute(&doc, "transcript-open-telegram", "title").as_deref(), Some("https://t.me/c/9000000001/14"));
}

#[test]
fn a_conversation_that_cant_be_read_waits_for_the_gateway_and_shows_once_it_answers() {
    use crate::test_support::{serve, window};
    use margin_editor::testing::{has, render, settle, text};
    use osom_hub::{SpaceApi, spaces::Replica};
    use std::sync::atomic::{AtomicBool, Ordering};
    let up = Arc::new(AtomicBool::new(false));
    // While down, `tailscale serve` answers for the stopped osom-server.
    let server = serve({
        let up = up.clone();
        move |_, target, _| match target {
            _ if !up.load(Ordering::Relaxed) => ("502 Bad Gateway", ""),
            "/_osom/health" => ("200 OK", "ok"),
            "/health" => ("200 OK", "{}"),
            "/api/spaces" => ("200 OK", "[]"),
            "/api/sessions/gw_x/messages" => ("200 OK", r#"{"messages":[{"role":"user","content":"Tyres on Friday?"},{"role":"assistant","content":"Booked for 9am."}]}"#),
            _ => ("404 Not Found", r#"{"error":"no such thing"}"#),
        }
    });
    // A copy of the space kept here, so the page shows while the gateway can't be used.
    let tmp = tempfile::tempdir().unwrap();
    let space = hub::Space::with(Replica::open(tmp.path(), "Osom (test)").unwrap(), SpaceApi::new(&server.url, "home", Some("tok".into())));
    let mut doc = window(Start::new(Some("today"), None, None), (1320, 860));
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.start_sync.call(None);
        ui.sync.set(hub::Status::default());
        ui.error.set(None);
        ui.live.set(Some(Live::of(Endpoints::new("home", &server.url, "family"), Some(space.clone()), Arc::new(hub::ZeroClaw::new(&server.url, Some("tok".into()))))));
        ui.ws.set(Some(Workspace::default()));
        ui.open(Pane::Thread("gw_x".into(), "Car".into()));
    });
    let reach = |doc: &dioxus_native::DioxusDocument| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().reach.peek().clone());
    settle(&mut doc, Duration::from_secs(10), |doc| reach(doc).trouble().is_some());
    render(&mut doc);
    let page = text(&doc, "osom-main");
    assert!(!page.contains("HTTP 502"), "the raw error stays out of the page: {page}");
    let waits = text(&doc, "transcript-needs-gateway");
    assert!(waits.contains("This conversation shows once the gateway answers."), "{waits}");

    // osom-server is back: the window finds it, and reads the conversation.
    up.store(true, Ordering::Relaxed);
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().check_reach());
    settle(&mut doc, Duration::from_secs(10), |doc| {
        reach(doc) == Reach::Up && doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().ws.peek().is_some())
    });
    for _ in 0..200 {
        render(&mut doc);
        if text(&doc, "osom-main").contains("Booked for 9am.") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(text(&doc, "osom-main").contains("Booked for 9am."), "{}", text(&doc, "osom-main"));
    assert!(!has(&doc, "transcript-needs-gateway"));
}

#[test]
fn spaces_dialog_closes_on_escape_and_a_new_topic_shows_before_the_reload() {
    use dioxus_native::DioxusDocument;
    use margin_editor::testing::{has, press, render};

    let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(Some("spaces"), None, None) });
    let mut doc = DioxusDocument::new(dom, Default::default());
    doc.initial_build();
    offline(&mut doc);
    render(&mut doc);
    assert!(has(&doc, "spaces-dialog"));
    press(&mut doc, Key::Named(NamedKey::Escape), false);
    assert!(!has(&doc, "spaces-dialog"), "the dialog took the focus when it opened");

    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.ws.set(Some(Workspace {
            topics: vec![TopicView { id: "boat".into(), title: "Boat".into(), ..Default::default() }],
            ..Default::default()
        }));
        ui.show_topic(new_topic_view("boat/crew", "Crew"));
        ui.show_topic(new_topic_view("ant", "Ant"));
        ui.show_topic(new_topic_view("ant", "Ant"));
        let ws = ui.ws.peek();
        let w = ws.as_ref().unwrap();
        let ids: Vec<&str> = w.topics.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["ant", "boat"]);
        assert_eq!(w.find("boat/crew").map(|t| t.chat_context.as_str()), Some("Crew · space path boat/crew/ · 0 reminders · 0 open questions"));
    });
}

#[test]
fn chat_scope_switcher_tool_pills_and_copy_work_on_topics() {
    use blitz_traits::shell::{ClipboardError, ShellProvider, Viewport};
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{render, tap};
    use std::sync::Mutex;

    #[derive(Default)]
    struct TestClipboard(Mutex<String>);
    impl ShellProvider for TestClipboard {
        fn set_clipboard_text(&self, text: String) -> Result<(), ClipboardError> {
            *self.0.lock().unwrap() = text;
            Ok(())
        }
    }

    let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(Some("car"), None, None) });
    let mut doc = DioxusDocument::new(dom, DocumentConfig {
        viewport: Some(viewport),
        ..Default::default()
    });
    let clipboard = Arc::new(TestClipboard::default());
    doc.inner.borrow_mut().shell_provider = clipboard.clone();
    doc.initial_build();
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(None);
        ui.error.set(None);
        ui.ws.set(Some(Workspace {
            today: "2026-11-29".into(),
            agent: "luc".into(),
            topics: vec![TopicView {
                id: "car".into(),
                title: "Mazda".into(),
                chat_context: "Mazda · space path car/".into(),
                ..Default::default()
            }],
            ..Default::default()
        }));
        ui.chat.set(ChatState {
            session: ui.topic_session("car"),
            lines: vec![ChatLine {
                from_user: false,
                text: "Updated the maintenance log.".into(),
                at: "2026-11-29 03:11".into(),
                tools: vec!["file_edit".into()],
                tool_calls: vec![model::ToolUse {
                    name: "file_edit".into(),
                    path: Some("car/maintenance.md".into()),
                    summary: Some("car/maintenance.md".into()),
                }],
                ..Default::default()
            }],
            error: Some("The agent closed the connection".into()),
            failed_prompt: Some("Check WOF date".into()),
            ..Default::default()
        });
    });
    render(&mut doc);
    // As if ZeroClaw answered `GET /api/status?agent=luc`.
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().agent_model.set(Some(("luc".into(), "claude-opus-5-5".into()))));
    render(&mut doc);

    // The header names the model the agent answers with, not its provider.
    let chat_text = {
        let dom = doc.inner.borrow();
        dom.query_selector("#osom-chat").unwrap().and_then(|id| dom.get_node(id)).map(|n| n.text_content()).unwrap_or_default()
    };
    assert!(chat_text.contains("@luc · claude-opus-5-5 · "), "{chat_text}");

    // Retry button is present on a failed turn.
    assert!(doc.inner.borrow().query_selector("#osom-chat-retry").unwrap().is_some());

    // Tool strip toggles open and reveals the detailed call list.
    assert!(doc.inner.borrow().query_selector("#osom-chat-tools-detail-0").unwrap().is_none());
    tap(&mut doc, "osom-chat-tools-0");
    assert!(doc.inner.borrow().query_selector("#osom-chat-tools-detail-0").unwrap().is_some());

    // Copy button writes the reply text to the native clipboard.
    tap(&mut doc, "osom-chat-copy-0");
    assert_eq!(clipboard.0.lock().unwrap().as_str(), "Updated the maintenance log.");

    // Scope switcher flips between Topic and General without leaving
    // `Place::Topic("car")`. An answer on its way stays its conversation's
    // (`answers::tests`).
    tap(&mut doc, "osom-chat-scope-general");
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        assert_eq!((ui.place)(), Place::Topic("car".into()));
        assert_eq!(ui.session(), ui.general_session());
    });
    tap(&mut doc, "osom-chat-scope-topic");
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        assert_eq!(ui.session(), ui.topic_session("car"));
    });
}

/// Render deterministic fixture screenshots of the reworked shell & status menu into `target/ux-preview/`.
/// `cargo test -p osom ux_rework_preview_shots -- --ignored --nocapture`
#[test]
#[ignore = "writes screenshots"]
fn ux_rework_preview_shots() {
    use dioxus_native::DioxusDocument;
    use margin_editor::testing::{render, tap};

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .join("target/ux-preview");

    let mut doc = test_support::window(Start::new(Some("today"), None, None), (1320, 860));
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(None);
        ui.error.set(None);
        ui.spaces.set(vec![
            hub::SpaceInfo { id: "personal".into(), title: "Personal".into(), agent: "personal".into(), enabled: true, ..Default::default() },
            hub::SpaceInfo { id: "family".into(), title: "Family".into(), agent: "family".into(), enabled: true, ..Default::default() },
        ]);
        ui.ws.set(Some(Workspace {
            today: "2026-11-29".into(),
            agent: "personal".into(),
            inbox_title: "Inbox".into(),
            inbox_note: "Unfiled conversations".into(),
            topics: vec![
                TopicView {
                    id: "car".into(),
                    title: "Mazda".into(),
                    icon: Icon::Car,
                    hue: Hue::Slate,
                    next: "WOF · 14 Dec".into(),
                    unread: true,
                    agenda: vec![Agenda { title: "Book contrôle technique".into(), sort: "2026-12-03".into(), primary: true, deliver_to: "Telegram · Car".into(), ..Default::default() }],
                    ..Default::default()
                },
                TopicView {
                    id: "house".into(),
                    title: "House".into(),
                    icon: Icon::Home,
                    hue: Hue::Clay,
                    next: "Plumber · Thu".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }));
        let transcript = model::transcript(&[
            model::Message {
                role: "user".into(),
                content: "[2026-11-28 19:40:10 +01:00] Remind me about the WOF next week".into(),
                created_at: None,
            },
            model::Message {
                role: "assistant".into(),
                content: r#"{"content":null,"tool_calls":[{"id":"1","name":"file_edit","arguments":"{\"path\":\"car/maintenance.md\"}"},{"id":"2","name":"memory_recall","arguments":"{\"query\":\"wof schedule\"}"}]}"#.into(),
                created_at: None,
            },
            model::Message {
                role: "assistant".into(),
                content: "Added a reminder for **14 Dec** under `car/maintenance.md`.".into(),
                created_at: Some("2026-11-28T18:40:25+00:00".into()),
            },
            model::Message {
                role: "user".into(),
                content: "[CURRENT DATE & TIME: 2026-11-29 03:11:14 +01:00] what spaces and topics do we have?".into(),
                created_at: None,
            },
            model::Message {
                role: "assistant".into(),
                content: "You have **2 spaces** (`Personal`, `Family`) and **2 active topics** here: **Mazda** and **House**.".into(),
                created_at: Some("2026-11-29T02:11:22+00:00".into()),
            },
        ]);
        ui.go(Place::Topic("car".into()));
        ui.chat.set(ChatState {
            session: ui.topic_session("car"),
            lines: transcript,
            ..Default::default()
        });
    });

    let snap = |doc: &mut DioxusDocument, name: &str| {
        render(doc);
        margin_ui::testing::write_png(doc, dir.join(format!("{name}.png")));
    };

    snap(&mut doc, "01-default-shell");
    tap(&mut doc, "osom-chat-tools-1");
    snap(&mut doc, "04-topic-chat-tools");
    tap(&mut doc, "osom-status-trigger");
    snap(&mut doc, "02-status-menu");
    tap(&mut doc, "osom-menu-settings");
    snap(&mut doc, "03-settings-menu");
}

#[test]
fn returning_to_today_requests_a_refresh_once_per_navigation() {
    use dioxus_native::DioxusDocument;

    let start = Start::new(Some("today"), None, None);
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
    let mut doc = DioxusDocument::new(dom, Default::default());
    doc.initial_build();
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        let mut requests = Signal::new(0);
        ui.refresh = Callback::new(move |()| *requests.write() += 1);

        ui.go(Place::Today);
        ui.go(Place::Inbox);
        assert_eq!(*requests.peek(), 0);
        ui.go(Place::Today);
        ui.go(Place::Today);
        assert_eq!(*requests.peek(), 1);
        ui.open(Pane::Doc(model::PLANNING_PAGE.into()));
        ui.open(Pane::Tab);
        assert_eq!(*requests.peek(), 2);
    });
}

#[test]
fn today_shows_planning_dates_even_without_a_deadline_reminder() {
    let md = "## Key dates\n- 2031-04-07 Old\n- 2031-04-08 Appointment\n- 2031-04-14 Visit\n- 2031-04-28 Concert\n- 2031-04-29 Later";
    let w = Workspace {
        today: "2031-04-08".into(),
        key_dates: model::key_dates(md),
        ..Default::default()
    };
    let today = today_data(&w);
    assert!(today.agenda.is_empty());
    assert_eq!(today.key_dates.iter().map(|d| d.markdown.as_str()).collect::<Vec<_>>(),
        ["2031-04-08 Appointment", "2031-04-14 Visit", "2031-04-28 Concert"]);
    assert_eq!(upcoming_key_dates(&w, 7).count(), 2);
}

#[test]
fn workspace_flattens_nested_topics_and_deduplicates_primary_agenda() {
    let w = Workspace {
        today: "2026-11-26".into(),
        topics: vec![
            TopicView {
                id: "house".into(),
                title: "House".into(),
                agenda: vec![Agenda { title: "Plumber".into(), sort: "2026-11-28".into(), primary: true, ..Default::default() }],
                children: vec![TopicView {
                    id: "house/hot-water".into(),
                    title: "Hot water".into(),
                    agenda: vec![
                        Agenda { title: "Plumber".into(), sort: "2026-11-28".into(), primary: false, ..Default::default() },
                        Agenda { title: "Cylinder check".into(), sort: "2026-11-30".into(), primary: true, ..Default::default() },
                    ],
                    ..Default::default()
                }],
                ..Default::default()
            },
            TopicView {
                id: "car".into(),
                title: "Car".into(),
                agenda: vec![Agenda { title: "WOF".into(), sort: "2026-12-20".into(), primary: true, ..Default::default() }],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let ids: Vec<_> = w.all().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["house", "house/hot-water", "car"]);
    let soon: Vec<_> = upcoming(&w, 7).into_iter().map(|(a, _)| a.title).collect();
    assert_eq!(soon, ["Plumber", "Cylinder check"]);
}

#[test]
fn topics_fold_in_the_sidebar_and_unfold_when_navigating_to_a_descendant() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{commit_text, has, render, tap, text};

    let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(Some("today"), None, None) });
    let mut doc = DioxusDocument::new(dom, DocumentConfig { viewport: Some(viewport), ..Default::default() });
    doc.initial_build();
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(None);
        ui.error.set(None);
        ui.ws.set(Some(Workspace {
            topics: vec![
                TopicView {
                    id: "car".into(),
                    title: "Car".into(),
                    ..Default::default()
                },
                TopicView {
                    id: "house".into(),
                    title: "House".into(),
                    children: vec![TopicView {
                        id: "house/hot-water".into(),
                        title: "Hot water".into(),
                        children: vec![TopicView {
                            id: "house/hot-water/quotes".into(),
                            title: "Quotes".into(),
                            unread: true,
                            ..Default::default()
                        }],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }));
    });
    render(&mut doc);

    // Leaf topic has no fold toggle; nested parent and child both render and have toggles.
    assert!(!has(&doc, "osom-topic-fold-car"));
    assert!(has(&doc, "osom-topic-fold-house"));
    assert!(has(&doc, "osom-topic-house--hot-water"));
    assert!(has(&doc, "osom-topic-fold-house--hot-water"));
    assert!(has(&doc, "osom-topic-house--hot-water--quotes"));

    // Folding the sub-topic hides only its grandchild and keeps the current place on Today.
    tap(&mut doc, "osom-topic-fold-house--hot-water");
    assert!(has(&doc, "osom-topic-house--hot-water"));
    assert!(!has(&doc, "osom-topic-house--hot-water--quotes"));
    doc.vdom.in_scope(ScopeId::APP, || assert_eq!((consume_context::<Ui>().place)(), Place::Today));

    // Folding the top-level topic hides both descendants and shows the hidden descendant count.
    tap(&mut doc, "osom-topic-fold-house");
    assert!(!has(&doc, "osom-topic-house--hot-water"));
    assert!(!has(&doc, "osom-topic-house--hot-water--quotes"));
    let house_row = text(&doc, "osom-topic-house");
    assert!(house_row.contains("2"), "folded parent shows its hidden descendant count: {house_row}");

    // Clicking the folded topic opens it without unfolding its children.
    tap(&mut doc, "osom-topic-house");
    doc.vdom.in_scope(ScopeId::APP, || assert_eq!((consume_context::<Ui>().place)(), Place::Topic("house".into())));
    assert!(!has(&doc, "osom-topic-house--hot-water"));

    // Searching finds folded descendants, and selecting one unfolds its ancestors.
    tap(&mut doc, "osom-topic-search");
    commit_text(&mut doc, "quotes");
    assert!(has(&doc, "osom-topic-house--hot-water--quotes"));
    tap(&mut doc, "osom-topic-house--hot-water--quotes");
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        assert_eq!((ui.place)(), Place::Topic("house/hot-water/quotes".into()));
        assert!(!ui.is_topic_folded("house"));
        assert!(!ui.is_topic_folded("House"));
        assert!(!ui.is_topic_folded("house/hot-water"));
    });
}

#[test]
fn appearance_switch_in_settings_supports_dark_light_and_live_system_changes() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{attribute, has, render, tap};
    use margin_runtime::theme::{Theme, notify_system_theme, system_theme};

    struct RestoreSystemTheme(Theme);
    impl Drop for RestoreSystemTheme {
        fn drop(&mut self) {
            notify_system_theme(self.0);
        }
    }

    let _restore = RestoreSystemTheme(system_theme());
    notify_system_theme(Theme::Light);

    let viewport = Viewport { window_size: (1320, 860), ..Default::default() };
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(Some("today"), None, None) });
    let mut doc = DioxusDocument::new(dom, DocumentConfig { viewport: Some(viewport), ..Default::default() });
    doc.initial_build();
    render(&mut doc);

    // Starts in System mode following the current light system appearance.
    assert_eq!(attribute(&doc, "osom-shell", "data-theme").as_deref(), Some("light"));

    // Open the status & settings menu and verify the Appearance switch is present.
    tap(&mut doc, "osom-status-trigger");
    assert!(has(&doc, "osom-appearance"));
    assert_eq!(attribute(&doc, "osom-theme-system", "aria-pressed").as_deref(), Some("true"));
    assert_eq!(attribute(&doc, "osom-theme-light", "aria-pressed").as_deref(), Some("false"));
    assert_eq!(attribute(&doc, "osom-theme-dark", "aria-pressed").as_deref(), Some("false"));

    // In System mode, an automatic OS switch to dark mode updates the shell live.
    notify_system_theme(Theme::Dark);
    render(&mut doc);
    assert_eq!(attribute(&doc, "osom-shell", "data-theme").as_deref(), Some("dark"));

    // Selecting Light pins light mode even while the system stays dark.
    tap(&mut doc, "osom-theme-light");
    assert_eq!(attribute(&doc, "osom-shell", "data-theme").as_deref(), Some("light"));
    assert_eq!(attribute(&doc, "osom-theme-light", "aria-pressed").as_deref(), Some("true"));
    assert!(has(&doc, "osom-status-menu"), "switching theme keeps the menu open for immediate preview");

    // Selecting Dark pins dark mode even when the system switches back to light.
    tap(&mut doc, "osom-theme-dark");
    assert_eq!(attribute(&doc, "osom-shell", "data-theme").as_deref(), Some("dark"));
    assert_eq!(attribute(&doc, "osom-theme-dark", "aria-pressed").as_deref(), Some("true"));
    notify_system_theme(Theme::Light);
    render(&mut doc);
    assert_eq!(attribute(&doc, "osom-shell", "data-theme").as_deref(), Some("dark"));

    // Returning to System immediately picks up the current light system theme,
    // and continues following subsequent OS changes automatically.
    tap(&mut doc, "osom-theme-system");
    assert_eq!(attribute(&doc, "osom-shell", "data-theme").as_deref(), Some("light"));
    notify_system_theme(Theme::Dark);
    render(&mut doc);
    assert_eq!(attribute(&doc, "osom-shell", "data-theme").as_deref(), Some("dark"));
}

/// Paint Osom's main window with the status & settings menu open in light and dark mode
/// for visual inspection: `cargo test -p osom dark_mode_shot -- --ignored --nocapture`
#[test]
#[ignore = "writes screenshots"]
fn dark_mode_shot() {
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{render, tap};

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .join("target/topics-shots");
    std::fs::create_dir_all(&dir).unwrap();

    let (w, h) = (1320u32, 860u32);
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(Some("today"), None, None) });
    let mut doc = DioxusDocument::new(dom, DocumentConfig {
        font_ctx: Some(margin_ui::typefaces::fonts()),
        viewport: Some(Viewport { window_size: (w, h), ..Default::default() }),
        ..Default::default()
    });
    doc.initial_build();
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(None);
        ui.error.set(None);
        ui.ws.set(Some(Workspace {
            today: "2026-11-30".into(),
            inbox_title: "Inbox".into(),
            topics: vec![
                TopicView {
                    id: "car".into(),
                    title: "Car".into(),
                    next: "WOF · 14 Dec".into(),
                    icon: Icon::Car,
                    hue: ui::Hue::Slate,
                    unread: true,
                    agenda: vec![Agenda {
                        title: "Book the contrôle technique".into(),
                        sort: "2026-12-03".into(),
                        repeats: true,
                        deliver_to: "Telegram car group".into(),
                        primary: true,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                TopicView {
                    id: "house".into(),
                    title: "House".into(),
                    next: "Plumber · Thu".into(),
                    icon: Icon::Home,
                    hue: ui::Hue::Clay,
                    agenda: vec![Agenda {
                        title: "Hot water cylinder check".into(),
                        sort: "2026-12-04".into(),
                        deliver_to: "House notes".into(),
                        primary: true,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                TopicView {
                    id: "people".into(),
                    title: "People".into(),
                    icon: Icon::Users,
                    hue: ui::Hue::Plum,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }));
    });
    render(&mut doc);
    tap(&mut doc, "osom-status-trigger");

    let write_png = |doc: &mut DioxusDocument, name: &str| margin_ui::testing::write_png(doc, dir.join(name));

    tap(&mut doc, "osom-theme-light");
    render(&mut doc);
    write_png(&mut doc, "osom-settings-light.png");

    tap(&mut doc, "osom-theme-dark");
    render(&mut doc);
    write_png(&mut doc, "osom-settings-dark.png");
}

fn two_topics() -> Workspace {
    let topic = |id: &str| TopicView { id: id.into(), title: id.into(), vault_path: format!("{id}/"), ..Default::default() };
    Workspace { topics: vec![topic("car"), topic("house")], ..Default::default() }
}

#[test]
fn back_and_forward_retrace_the_window_steps() {
    use margin_editor::testing::{attribute, render, tap};
    use test_support::command;

    let mut doc = test_support::window_showing(Start::new(None, None, None), (1320, 860), two_topics());
    let route = |doc: &dioxus_native::DioxusDocument| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().route());
    let act = |doc: &mut dioxus_native::DioxusDocument, f: &dyn Fn(Ui)| {
        doc.vdom.in_scope(ScopeId::APP, || f(consume_context::<Ui>()));
        render(doc);
    };
    let disabled = |doc: &dioxus_native::DioxusDocument, id: &str| attribute(doc, id, "disabled").is_some();
    assert!(disabled(&doc, "osom-back") && disabled(&doc, "osom-forward"), "nowhere to go at launch");

    tap(&mut doc, "osom-topic-car");
    act(&mut doc, &|ui| ui.set_tab(Tab::Discussions));
    act(&mut doc, &|ui| ui.open(Pane::Doc("car/log.md".into())));
    let log = Route { tab: Tab::Discussions, pane: Pane::Doc("car/log.md".into()), ..Route::of(Place::Topic("car".into())) };
    assert_eq!(route(&doc), log);

    // The page's own Back returns to the tab it opened over, a step back.
    act(&mut doc, &|ui| ui.close_pane());
    assert_eq!(route(&doc), Route { tab: Tab::Discussions, ..Route::of(Place::Topic("car".into())) });
    assert!(!disabled(&doc, "osom-forward"), "the page is ahead again");

    tap(&mut doc, "osom-back");
    assert_eq!(route(&doc), Route::of(Place::Topic("car".into())));
    test_support::focus_window(&mut doc);
    command(&mut doc, "[");
    assert_eq!(route(&doc), Route::of(Place::Today));
    assert!(disabled(&doc, "osom-back"));

    tap(&mut doc, "osom-forward");
    test_support::focus_window(&mut doc);
    command(&mut doc, "]");
    command(&mut doc, "]");
    assert_eq!(route(&doc), log);
    assert!(disabled(&doc, "osom-forward"));

    // A new step forgets the steps ahead.
    tap(&mut doc, "osom-back");
    tap(&mut doc, "osom-topic-house");
    assert!(disabled(&doc, "osom-forward"));
    tap(&mut doc, "osom-back");
    assert_eq!(route(&doc).place, Place::Topic("car".into()));
}

#[test]
fn back_passes_over_a_topic_gone_from_the_space() {
    use margin_editor::testing::{render, tap};

    let mut doc = test_support::window_showing(Start::new(None, None, None), (1320, 860), two_topics());
    tap(&mut doc, "osom-topic-car");
    tap(&mut doc, "osom-topic-house");
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.ws.write().as_mut().unwrap().topics.retain(|t| t.id != "car");
    });
    render(&mut doc);
    tap(&mut doc, "osom-back");
    doc.vdom.in_scope(ScopeId::APP, || assert_eq!(consume_context::<Ui>().route(), Route::of(Place::Today)));
}

#[test]
fn a_new_note_is_one_step_and_not_one_to_return_to() {
    use margin_editor::testing::render;

    let mut doc = test_support::window_showing(Start::new(None, None, None), (1320, 860), two_topics());
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        ui.new_note("car");
        assert!(matches!(ui.route().pane, Pane::NewNote(ref topic, _) if topic == "car"));
        // Its Back shows the topic; back again is Today, not the note.
        ui.close_pane();
        assert_eq!(ui.route(), Route::of(Place::Topic("car".into())));
        ui.back();
        assert_eq!(ui.route(), Route::of(Place::Today));
        ui.forward();
        assert_eq!(ui.route(), Route::of(Place::Topic("car".into())));
        assert!(!ui.can_go_forward());
    });
    render(&mut doc);
}

#[test]
fn a_page_a_link_opens_is_one_step_and_closes_to_its_topic() {
    use margin_editor::testing::render;

    let mut doc = test_support::window_showing(Start::new(None, None, None), (1320, 860), two_topics());
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        // What `follow_link` shows for `osom://go/<space>/car/log.md`.
        let link = Link::parse("osom://go/home/car/log.md").unwrap();
        let page = { let (place, tab, pane) = link.destination(ui.ws.peek().as_ref().unwrap()); Route { place, tab, pane } };
        assert_eq!(page, Route { pane: Pane::Doc("car/log.md".into()), ..Route::of(Place::Topic("car".into())) });
        ui.go_to(page.clone());
        ui.close_pane();
        assert_eq!(ui.route(), Route::of(Place::Topic("car".into())));
        ui.back();
        assert_eq!(ui.route(), page, "back returns to the page");
        ui.back();
        assert_eq!(ui.route(), Route::of(Place::Today), "the page and its topic were one step");
    });
    render(&mut doc);
}

#[test]
fn history_keys_follow_the_layout_and_stay_behind_a_dialog() {
    use margin_editor::testing::{has, render, tap};
    use test_support::{focus_window, key_down};

    let mut doc = test_support::window_showing(Start::new(None, None, None), (1320, 860), two_topics());
    let place = |doc: &dioxus_native::DioxusDocument| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().route().place);
    tap(&mut doc, "osom-topic-car");

    // ⌥⇧5 types [ on a French Mac.
    focus_window(&mut doc);
    key_down(&mut doc, "[", Code::Digit5, Modifiers::META | Modifiers::ALT | Modifiers::SHIFT);
    assert_eq!(place(&doc), Place::Today);
    // Where a US layout has ], whatever this layout types there.
    key_down(&mut doc, "+", Code::BracketRight, Modifiers::META);
    assert_eq!(place(&doc), Place::Topic("car".into()));
    // ⌘⇧[ is another shortcut.
    key_down(&mut doc, "{", Code::BracketLeft, Modifiers::META | Modifiers::SHIFT);
    assert_eq!(place(&doc), Place::Topic("car".into()));

    // A dialog keeps the window's shortcuts: they would act behind it.
    doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().open_new_topic());
    render(&mut doc);
    assert!(has(&doc, "new-topic-dialog"));
    test_support::command(&mut doc, "[");
    assert_eq!(place(&doc), Place::Topic("car".into()));
}

#[test]
fn a_step_within_a_topic_leaves_the_sidebar_as_folded() {
    use margin_editor::testing::render;

    let garden = TopicView { id: "house/garden".into(), title: "Garden".into(), ..Default::default() };
    let ws = Workspace { topics: vec![TopicView { id: "house".into(), title: "House".into(), children: vec![garden], ..Default::default() }], ..Default::default() };
    let mut doc = test_support::window_showing(Start::new(None, None, None), (1320, 860), ws);
    doc.vdom.in_scope(ScopeId::APP, || {
        let ui = consume_context::<Ui>();
        ui.go(Place::Topic("house/garden".into()));
        ui.toggle_topic_folded("house");
        ui.set_tab(Tab::Notes);
        ui.open(Pane::Doc("house/garden/plan.md".into()));
        assert!(ui.is_topic_folded("house"), "folded by hand, it stays folded");
    });
    render(&mut doc);
}

#[test]
fn back_to_a_topic_makes_the_chat_follow_it() {
    use margin_editor::testing::render;

    let mut doc = test_support::window_showing(Start::new(None, None, None), (1320, 860), two_topics());
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.go(Place::Topic("car".into()));
        ui.chat_scope.set(ChatScope::General);
        ui.go(Place::Today);
        ui.back();
        assert_eq!(*ui.chat_scope.peek(), ChatScope::Context);
    });
    render(&mut doc);
}

#[test]
fn back_is_off_when_every_step_behind_is_a_topic_gone() {
    use margin_editor::testing::{attribute, render, tap};

    let mut doc = test_support::window_showing(Start::new(Some("car"), None, None), (1320, 860), two_topics());
    tap(&mut doc, "osom-topic-house");
    assert!(attribute(&doc, "osom-back", "disabled").is_none());
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.ws.write().as_mut().unwrap().topics.retain(|t| t.id != "car");
    });
    render(&mut doc);
    assert!(attribute(&doc, "osom-back", "disabled").is_some());
}

#[test]
fn today_opened_on_a_tab_is_the_today_the_sidebar_opens() {
    let start = Start::new(Some("today"), Some("notes"), None);
    let dom = VirtualDom::new_with_props(Shell, ShellProps { start });
    let mut doc = dioxus_native::DioxusDocument::new(dom, Default::default());
    doc.initial_build();
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        let mut requests = Signal::new(0);
        ui.refresh = Callback::new(move |()| *requests.write() += 1);
        ui.go(Place::Today);
        assert!(!ui.can_go_back(), "no step");
        assert_eq!(*requests.peek(), 0, "no reload");
    });
}

#[test]
fn a_space_named_in_another_case_keeps_the_steps() {
    use margin_editor::testing::render;

    let mut doc = test_support::window_showing(Start::new(None, None, None), (1320, 860), two_topics());
    let live = |space: &str| Live::of(Endpoints::new(space, "http://127.0.0.1:1", "test"), None, Arc::new(hub::ZeroClaw::new("http://127.0.0.1:1", None)));
    doc.vdom.in_scope(ScopeId::APP, || {
        let mut ui = consume_context::<Ui>();
        ui.live.set(Some(live("family")));
        ui.go(Place::Inbox);
        ui.apply_live(live("Family"), false);
        assert!(ui.can_go_back(), "the same space");
        ui.apply_live(live("work"), false);
        assert!(!ui.can_go_back(), "another space");
    });
    render(&mut doc);
}

#[test]
fn a_topic_named_like_a_place_opens_with_the_topic_prefix() {
    assert_eq!(Start::new(Some("dashboard"), None, None).place, Place::Dashboard);
    assert_eq!(Start::new(Some("topic:dashboard"), None, None).place, Place::Topic("dashboard".into()));
    assert_eq!(Start::new(Some("topic:topics"), None, None).place, Place::Topic("topics".into()));
    assert_eq!(Start::new(Some("topic:today"), None, None).place, Place::Topic("today".into()));
    assert_eq!(Start::new(Some("car"), None, None).place, Place::Topic("car".into()));
}

/// A test's window keeps its settings apart from this Mac's: it neither
/// reads the gateway, token and spaces the Mac uses (it would sync them,
/// over the network) nor writes over them.
#[test]
fn a_test_window_keeps_its_settings_apart_from_this_macs() {
    let _doc = crate::test_support::window(Start::new(None, None, None), (400, 300));
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    assert!(!hub::config_dir().starts_with(home.join(".config")), "{}", hub::config_dir().display());
    assert!(!Endpoints::path().starts_with(home.join(".config")), "{}", Endpoints::path().display());
}

/// On a Mac a topic's conversation opens in the chat panel beside the
/// topic, which stays on the tab it shows.
#[test]
fn a_topics_chat_opens_beside_the_topic_on_its_tab() {
    use crate::test_support::{in_app, window_showing};
    let ws = Workspace { topics: vec![TopicView { id: "car".into(), title: "Mazda".into(), ..Default::default() }], ..Default::default() };
    let doc = window_showing(Start::new(Some("car"), Some("notes"), None), (1320, 860), ws);
    in_app(&doc, |mut ui| {
        ui.chat_open.set(false);
        ui.chat_scope.set(ChatScope::General);
        ui.open_topic_chat("car");
        assert!(*ui.chat_open.peek());
        assert_eq!(*ui.chat_scope.peek(), ChatScope::Context);
        assert_eq!(ui.route(), Route { tab: Tab::Notes, ..Route::of(Place::Topic("car".into())) }, "still on its Notes");
        assert_eq!(ui.session(), ui.topic_session("car"));
    });
}
