use super::*;

#[tokio::test]
async fn calendar_lists_and_changes_events_without_emailing_guests() {
    let f = fixture().await;
    assert_eq!(f.status("family", "device-a").await.google_status().known_services(), GoogleService::ALL, "the apps may offer Calendar");
    let access = GoogleAccess { calendar: Access::Write, ..Default::default() };
    f.connect_google("calendar", access).await;
    assert_eq!(f.status("family", "device-a").await.google.unwrap().access, access);
    assert_eq!(
        f.tool_names().await,
        ["list_calendars", "search_events", "read_event", "create_event", "update_event", "delete_event"],
        "Calendar alone gives no Drive or Gmail tools"
    );

    let shared = "family@group.calendar.google.com";
    let shared_events = format!("/calendar/calendars/{shared}/events?");
    let event = json!({"summary":"Dentist","start":{"dateTime":"2026-12-03T09:00:00+01:00"},"end":{"dateTime":"2026-12-03T09:30:00+01:00"}});
    for (name, args, method, path) in [
        ("list_calendars", json!({}), "GET", "/calendar/users/me/calendarList?"),
        (
            "search_events",
            json!({"calendar_id":shared,"time_min":"2026-12-02T00:00:00+01:00","time_max":"2026-12-03T00:00:00+01:00","query":"dentist"}),
            "GET",
            &shared_events,
        ),
        ("read_event", json!({"id":"abc123"}), "GET", "/calendar/calendars/primary/events/abc123?"),
        ("create_event", json!({"event":event}), "POST", "/calendar/calendars/primary/events?sendUpdates=none"),
        ("update_event", json!({"id":"abc123","event":{"location":"Lyon"}}), "PATCH", "/calendar/calendars/primary/events/abc123?sendUpdates=none"),
        ("delete_event", json!({"id":"abc123"}), "DELETE", "/calendar/calendars/primary/events/abc123?sendUpdates=none"),
    ] {
        let result = f.call(name, args).await;
        assert_eq!(result["isError"], false, "{name}: {result}");
        let (sent, uri, _) = f.last_call();
        assert_eq!(sent, method, "{name}");
        assert!(uri.starts_with(path), "{name}: {uri}");
    }
    assert_eq!(f.call("delete_event", json!({"id":"abc123"})).await["content"][0]["text"], "{}", "Google's empty answer reads as {{}}");

    f.call("search_events", json!({"time_min":"2026-12-02T00:00:00Z","query":"dentist"})).await;
    let (_, uri, _) = f.last_call();
    let query: HashMap<_, _> = reqwest::Url::parse(&format!("http://fixture{uri}")).unwrap().query_pairs().into_owned().collect();
    assert_eq!(
        (query["timeMin"].as_str(), query["singleEvents"].as_str(), query["orderBy"].as_str(), query["q"].as_str()),
        ("2026-12-02T00:00:00Z", "true", "startTime", "dentist"),
        "occurrences of recurring events, soonest first"
    );
    assert!(!query.contains_key("timeMax"));
    assert!(!query["fields"].contains("description") && !query["fields"].contains("attendees"), "read_event gives those");

    f.call("create_event", json!({"event":event, "calendar_id":shared})).await;
    assert_eq!(serde_json::from_slice::<Value>(&f.last_call().2).unwrap(), event, "the event goes to Google as given");

    // The agent can't step out of the calendar's events.
    let calendar_calls = || f.provider.calls.lock().unwrap().iter().filter(|(_, uri, _)| uri.starts_with("/calendar/")).count();
    let calls = calendar_calls();
    for (name, args) in [
        ("search_events", json!({})),
        ("read_event", json!({"id":".."})),
        ("read_event", json!({"id":"abc","calendar_id":".."})),
        ("create_event", json!({"event":{}})),
        ("update_event", json!({"id":"abc"})),
    ] {
        assert_eq!(f.call(name, args.clone()).await["isError"], true, "{name} {args}");
    }
    assert_eq!(calendar_calls(), calls, "nothing reached Calendar");
    f.call("read_event", json!({"id":"abc","calendar_id":"../../users/me/calendarList"})).await;
    assert!(f.last_call().1.starts_with("/calendar/calendars/..%2F..%2Fusers%2Fme%2FcalendarList/events/abc"), "{}", f.last_call().1);

    // Reading only: the agent keeps the calendars and loses the changes.
    let read = GoogleAccess { calendar: Access::Read, ..Default::default() };
    assert_eq!(f.request("/api/spaces/family/connections/google/access", "device-a", Some(json!(read))).await.0, 200);
    assert_eq!(f.tool_names().await, ["list_calendars", "search_events", "read_event"]);
    assert!(f.try_call("delete_event", json!({"id":"abc123"})).await.is_err(), "a tool the space lost is refused");
}
