//! What the people who can chat with a bot are called: asked of Telegram
//! while the gateway holds the bot's token, kept beside the settings.
use super::*;
use crate::integrations::telegram_names::name_of;
use std::collections::BTreeMap;

/// Telegram's bot API for the fixture's bot. `named` are the people who
/// started the bot, so `getChat` names them; anyone else is "chat not found".
#[derive(Clone, Default)]
struct TelegramApi {
    named: Arc<Mutex<BTreeMap<u64, Value>>>,
    asked: Arc<Mutex<Vec<u64>>>,
    updates: Arc<Mutex<Vec<Value>>>,
}

async fn telegram_api(State(t): State<TelegramApi>, req: Request) -> axum::response::Response {
    let path = req.uri().path().to_owned();
    let body: Value = serde_json::from_slice(&to_bytes(req.into_body(), 1 << 20).await.unwrap())
        .unwrap_or_default();
    let Some(method) = path.strip_prefix(&format!("/bot{TOKEN}/")) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let reply = match method {
        "getMe" => {
            json!({"ok": true, "result": {"id": 12345, "is_bot": true, "username": "fixture_bot"}})
        }
        "getChat" => {
            let id = body["chat_id"].as_u64().expect("a numeric chat");
            t.asked.lock().unwrap().push(id);
            let Some(user) = t.named.lock().unwrap().get(&id).cloned() else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"ok": false, "description": "Bad Request: chat not found"})),
                )
                    .into_response();
            };
            json!({"ok": true, "result": user})
        }
        "getUpdates" => {
            let offset = body["offset"].as_i64().unwrap_or(0);
            let unread: Vec<Value> = t
                .updates
                .lock()
                .unwrap()
                .iter()
                .filter(|u| u["update_id"].as_i64().unwrap() >= offset)
                .cloned()
                .collect();
            json!({"ok": true, "result": unread})
        }
        "sendMessage" => json!({"ok": true, "result": {}}),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    Json(reply).into_response()
}

/// The fixture, with its bot API answered by a `TelegramApi`.
async fn with_telegram() -> (Fixture, TelegramApi) {
    let Fixture {
        _tmp,
        mut state,
        provider,
        ..
    } = fixture().await;
    let api = TelegramApi::default();
    api.named.lock().unwrap().insert(
        4242,
        json!({"id": 4242, "type": "private", "first_name": "Sam", "last_name": "Kim", "username": "sam_k"}),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    state.integrations.telegram_api = format!("http://{}", listener.local_addr().unwrap());
    let served = Router::new()
        .fallback(any(telegram_api))
        .with_state(api.clone());
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    (
        Fixture {
            _tmp,
            app: crate::router(state.clone()),
            state,
            provider,
        },
        api,
    )
}

fn the_bot(c: Connections) -> osom_integrations::TelegramChannel {
    c.telegram
        .into_iter()
        .find(|b| b.channel == "telegram.osom_bot_12345")
        .expect("the space's bot")
}

#[tokio::test]
async fn telegram_names_a_bots_people_while_the_gateway_holds_its_token() {
    let (f, telegram) = with_telegram().await;
    let connect = "/api/spaces/family/connections/telegram";
    let (status, body) = f
        .request(
            connect,
            "device-a",
            Some(json!({"token": TOKEN, "identity": "4242"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["name"],
        json!({"first": "Sam", "last": "Kim", "username": "sam_k"}),
        "Connect answers with the person's name"
    );
    for identity in ["777", "@zoe_k"] {
        let (status, body) = f
            .request(
                connect,
                "device-a",
                Some(json!({"token": TOKEN, "identity": identity})),
            )
            .await;
        assert_eq!(status, 200, "{body}");
        assert!(
            serde_json::from_str::<Value>(&body)
                .unwrap()
                .get("name")
                .is_none(),
            "{identity} has no name yet"
        );
    }
    let asked = telegram.asked.lock().unwrap().len();
    let bot = the_bot(f.status("family", "device-a").await);
    assert_eq!(
        telegram.asked.lock().unwrap().len(),
        asked,
        "showing the list asks Telegram nothing"
    );
    assert_eq!(bot.people, ["4242", "777", "zoe_k"]);
    assert_eq!(
        bot.person("4242"),
        ("Sam Kim (@sam_k)".into(), Some("ID 4242".into()))
    );
    assert_eq!(
        bot.person("777"),
        ("Telegram ID 777".into(), None),
        "777 never started the bot"
    );
    assert_eq!(
        bot.person("zoe_k"),
        ("@zoe_k".into(), None),
        "a username is not looked up"
    );
    assert!(
        telegram
            .asked
            .lock()
            .unwrap()
            .iter()
            .all(|id| [4242, 777].contains(id))
    );

    // The names live beside the settings, out of git, and the token nowhere.
    let kept = f
        ._tmp
        .path()
        .join("server.toml.connections-private/telegram-names.json");
    let saved = std::fs::read_to_string(&kept).unwrap();
    assert!(saved.contains("Kim") && !saved.contains(TOKEN), "{saved}");
    let settings = std::fs::read_to_string(f.state.config.path().unwrap()).unwrap();
    assert!(!settings.contains("Kim") && !settings.contains(TOKEN));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            kept.metadata().unwrap().permissions().mode() & 0o077,
            0,
            "owner-only"
        );
    }

    // 777 taps Start later; Show names asks Telegram again with the token.
    telegram.named.lock().unwrap().insert(
        777,
        json!({"id": 777, "type": "private", "first_name": "Ana"}),
    );
    let names = "/api/spaces/family/connections/telegram/people/names";
    let ask = |channel: &str| Some(json!({"channel": channel, "token": TOKEN}));
    assert_eq!(
        f.request(names, "wrong", ask("telegram.osom_bot_12345"))
            .await
            .0,
        401
    );
    assert_eq!(
        f.request(names, "device-a", ask("telegram.elsewhere"))
            .await
            .0,
        404
    );
    assert_eq!(
        f.request(
            &names.replace("family", "other"),
            "device-a",
            ask("telegram.osom_bot_12345")
        )
        .await
        .0,
        404,
        "another space can't look up this bot's people"
    );
    let (status, body) = f
        .request(names, "device-a", ask("telegram.osom_bot_12345"))
        .await;
    assert_eq!(status, 200, "{body}");
    let found: BTreeMap<String, osom_integrations::TelegramName> =
        serde_json::from_str(&body).unwrap();
    assert_eq!(found.keys().collect::<Vec<_>>(), ["4242", "777"]);
    let bot = the_bot(f.status("family", "device-a").await);
    assert_eq!(bot.person("777"), ("Ana".into(), Some("ID 777".into())));
    assert!(!bot.has_unnamed_ids());

    // Remove still acts on the ID, and the name goes with the person.
    let remove = "/api/spaces/family/connections/telegram/people/remove";
    let (status, body) = f
        .request(
            remove,
            "device-a",
            Some(json!({"channel": "telegram.osom_bot_12345", "person": "4242"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let bot = the_bot(f.status("family", "device-a").await);
    assert_eq!(bot.people, ["777", "zoe_k"]);
    assert!(!bot.names.contains_key("4242"));
    assert!(!std::fs::read_to_string(&kept).unwrap().contains("Kim"));

    let disconnect = "/api/spaces/family/connections/telegram/disconnect";
    assert_eq!(
        f.request(
            disconnect,
            "device-a",
            Some(json!({"channel": "telegram.osom_bot_12345"}))
        )
        .await
        .0,
        200
    );
    assert!(
        !std::fs::read_to_string(&kept).unwrap().contains("Ana"),
        "a disconnected bot's people are forgotten"
    );
}

#[tokio::test]
async fn telegram_start_tap_names_the_person_from_their_own_message() {
    let (f, telegram) = with_telegram().await;
    let claim = "/api/spaces/family/connections/telegram/claim";
    let (status, body) = f
        .request(claim, "device-a", Some(json!({"token": TOKEN})))
        .await;
    assert_eq!(status, 200, "{body}");
    let Ok(TelegramClaim::Waiting { link, .. }) = serde_json::from_str(&body) else {
        panic!("{body}")
    };
    let code = link.split("?start=").nth(1).unwrap().to_owned();
    telegram
        .updates
        .lock()
        .unwrap()
        .push(json!({"update_id": 1, "message": {
            "chat": {"type": "private"},
            "from": {"id": 6060, "first_name": "Léa", "last_name": "Marchand", "username": "lea_m"},
            "text": format!("/start {code}"),
        }}));
    let mut person = None;
    for _ in 0..100 {
        let (_, body) = f.request(claim, "device-a", None).await;
        if let Ok(Some(TelegramClaim::Connected { person: who, .. })) = serde_json::from_str(&body)
        {
            person = Some(who);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(
        person.as_deref(),
        Some("Léa Marchand (@lea_m)"),
        "the Connected step names who tapped Start"
    );
    let bot = the_bot(f.status("family", "device-a").await);
    assert_eq!(bot.people, ["6060"]);
    assert_eq!(
        bot.person("6060"),
        ("Léa Marchand (@lea_m)".into(), Some("ID 6060".into()))
    );
    assert!(
        !telegram.asked.lock().unwrap().contains(&6060),
        "the Start message already said who it was"
    );
}

#[test]
fn telegram_users_become_names_without_control_characters() {
    let name = |user: Value| name_of(&user).and_then(|n| n.display());
    assert_eq!(
        name(json!({"id": 1, "first_name": " Sam ", "last_name": "Kim", "username": "sam_k"}))
            .as_deref(),
        Some("Sam Kim (@sam_k)")
    );
    assert_eq!(
        name(json!({"first_name": "Sam\u{202e}\n"})).as_deref(),
        Some("Sam")
    );
    assert_eq!(
        name(json!({"first_name": "Sam", "username": "not a username"})).as_deref(),
        Some("Sam")
    );
    assert_eq!(
        name(json!({"username": "sam_k"})).as_deref(),
        Some("@sam_k")
    );
    assert_eq!(
        name(json!({"first_name": "x".repeat(200)})).map(|n| n.chars().count()),
        Some(64)
    );
    assert!(name_of(&json!({"id": 1})).is_none());
}
