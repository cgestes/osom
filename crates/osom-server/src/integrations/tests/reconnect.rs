use super::*;

#[tokio::test]
async fn reconnecting_a_migrated_bot_uses_its_owned_alias_and_preserves_other_routes() {
    let f = fixture().await;
    let path = "/api/spaces/family/connections/telegram";
    let channels = json!(["telegram.telegram", "slack.main"]);
    {
        let mut cfg = f.provider.cfg.lock().unwrap();
        cfg["agents"]["family"]["channels"] = channels.clone();
        cfg["channels"]["telegram"]["telegram"] =
            json!({"enabled":true,"bot_token":"***MASKED***"});
        cfg["peer_groups"]["telegram_telegram"] =
            json!({"channel":"telegram.telegram","external_peers":["first_user","second_user"]});
    }
    let row = json!({"name":"telegram.telegram","owning_agent":"family","enabled":true,"telegram_bot_id":12345});
    f.provider.telegram_rows.lock().unwrap().push(row.clone());
    assert_eq!(
        f.status("family", "device-a").await.telegram[0].channel,
        "telegram.telegram"
    );
    assert!(f.status("other", "device-a").await.telegram.is_empty());
    let (status, result) = f
        .request(
            &format!("{path}/verify"),
            "device-a",
            Some(json!({"token": TOKEN})),
        )
        .await;
    assert_eq!(status, 200, "{result}");
    assert_eq!(
        serde_json::from_str::<Value>(&result).unwrap()["channel"],
        "telegram.telegram"
    );
    let setup = json!({"identity":"new_user","token":TOKEN});
    assert_eq!(
        f.request(
            &path.replace("family", "other"),
            "device-a",
            Some(setup.clone())
        )
        .await
        .0,
        409
    );
    let (status, result) = f.request(path, "device-a", Some(setup.clone())).await;
    assert_eq!(status, 200, "{result}");
    let bots = f.status("family", "device-a").await.telegram;
    assert_eq!(bots.len(), 1);
    assert_eq!(bots[0].bot_id, Some(12345));
    assert_eq!(bots[0].display_name(), "@fixture_bot");
    {
        let cfg = f.provider.cfg.lock().unwrap();
        assert_eq!(cfg["agents"]["family"]["channels"], channels);
        assert!(cfg["channels"]["telegram"]["osom_bot_12345"].is_null());
        assert_eq!(
            cfg["peer_groups"]["telegram_telegram"]["external_peers"],
            json!(["first_user", "second_user", "new_user"])
        );
    }
    f.provider.telegram_rows.lock().unwrap()[0]["telegram_bot_id"] = json!(98765);
    assert!(
        f.status("family", "device-a").await.telegram[0]
            .username
            .is_none()
    );
    f.provider.telegram_rows.lock().unwrap()[0]
        .as_object_mut()
        .unwrap()
        .remove("telegram_bot_id");
    let (status, reason) = f.request(path, "device-a", Some(setup.clone())).await;
    assert_eq!(status, 409);
    assert!(reason.contains("rebuild ZeroClaw") && !reason.contains(TOKEN));
    f.provider.telegram_rows.lock().unwrap().extend([
        row,
        json!({"name":"telegram.duplicate","enabled":true,"telegram_bot_id":12345}),
    ]);
    assert_eq!(f.request(path, "device-a", Some(setup)).await.0, 409);
    let calls = f.provider.calls.lock().unwrap();
    assert!(
        !calls
            .iter()
            .any(|(method, path, _)| method == "PATCH" && path == "/api/config")
    );
    assert_eq!(
        calls
            .iter()
            .filter(|(_, path, _)| path == "/api/channels/bind")
            .count(),
        1
    );
}

#[tokio::test]
async fn family_can_consent_with_its_own_web_client_and_refresh_without_a_shared_client() {
    let f = fixture().await;
    f.state
        .config
        .update(|cfg| {
            cfg.google_client_file = None;
            Ok(())
        })
        .await
        .unwrap();
    let endpoint = "/api/spaces/family/connections/google";
    let start = format!("{endpoint}/start");
    let callback = "https://family.example.test:8444/_osom/google/callback";
    let client = json!({"web":{"client_id":"fixture-client","client_secret":"fixture-secret","redirect_uris":["http://localhost/_osom/google/callback", callback]}});
    let request = |uri, client: &Value| json!({"access": ACCESS, "callback_url":uri, "client_json":client.to_string()});
    assert_eq!(
        f.status("family", "device-a").await.google_setup,
        Some(GoogleSetup::NeedsWebClient)
    );
    assert_eq!(
        f.request(
            &start,
            "device-a",
            Some(request(callback, &json!({"installed": client["web"]})))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        f.request(
            &start,
            "device-a",
            Some(request(
                "https://somewhere.example/_osom/google/callback",
                &client
            ))
        )
        .await
        .0,
        400
    );
    f.provider.cfg.lock().unwrap()["mcp"]["enabled"] = json!(false);
    assert_eq!(
        f.status("family", "device-a").await.google_setup,
        Some(GoogleSetup::McpDisabled)
    );
    assert_eq!(
        f.request(&start, "device-a", Some(request(callback, &client)))
            .await
            .0,
        409
    );
    f.provider.cfg.lock().unwrap()["mcp"]["enabled"] = json!(true);
    let (status, result) = f
        .request(&start, "device-a", Some(request(callback, &client)))
        .await;
    assert_eq!(status, 200, "{result}");
    let waiting = f.status("family", "device-a").await;
    assert!(
        !serde_json::to_string(&waiting)
            .unwrap()
            .contains("fixture-secret")
    );
    let Some(GoogleSignIn::Waiting { url, .. }) = waiting.sign_in else {
        panic!("expected Google consent");
    };
    let params = reqwest::Url::parse(&url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect::<HashMap<_, _>>();
    assert_eq!(params["redirect_uri"], callback);
    assert!(
        google::read_grant(&f.state.config, "family")
            .unwrap()
            .is_none()
    );
    let ticket = &params["state"];
    assert_eq!(
        f.request(
            &format!("/_osom/google/callback?state={ticket}&code=ok"),
            "",
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(
        f.request(
            &format!("{endpoint}/confirm"),
            "device-b",
            Some(json!({"ticket":ticket}))
        )
        .await
        .0,
        409
    );
    assert_eq!(
        f.request(
            &format!("{endpoint}/confirm"),
            "device-a",
            Some(json!({"ticket":ticket}))
        )
        .await
        .0,
        200
    );
    let family = f.status("family", "device-a").await;
    assert_eq!(family.google_setup, Some(GoogleSetup::Ready));
    assert!(!family.google_detached);
    assert_eq!(family.google.unwrap().email, "family@example.test");
    let sibling = f.status("other", "device-a").await;
    assert!(sibling.google.is_none() && sibling.sign_in.is_none());
    assert_eq!(sibling.google_setup, Some(GoogleSetup::NeedsWebClient));
    let grant = google::read_grant(&f.state.config, "family")
        .unwrap()
        .unwrap();
    tools::dispatch(
        &json!({"method":"tools/call", "params":{"name":"read_gmail","arguments":{"id":"abc"}}}),
        &f.state.config,
        "family",
        "family",
        &f.state.integrations,
        &grant.tool_key,
        &mut None,
    )
    .await
    .unwrap();
    assert!(
        f.provider
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(_, p, b)| p == "/token"
                && String::from_utf8_lossy(b).contains("grant_type=refresh_token"))
    );
    assert_eq!(
        f.request(&start, "device-a", Some(json!(ACCESS))).await.0,
        200
    );
    let Some(GoogleSignIn::Waiting { url, .. }) = f.status("family", "device-a").await.sign_in
    else {
        panic!();
    };
    assert!(
        reqwest::Url::parse(&url)
            .unwrap()
            .query_pairs()
            .any(|(k, v)| k == "redirect_uri" && v == callback)
    );
    assert_eq!(
        f.request(
            &format!("{endpoint}/disconnect"),
            "device-a",
            Some(json!({}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        f.status("family", "device-a").await.google_setup,
        Some(GoogleSetup::NeedsWebClient)
    );
}
