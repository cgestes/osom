//! What the people who can chat with a bot are called: asked of Telegram
//! as the bot, kept beside the settings.
use super::*;
use crate::integrations::telegram_names::name_of;
use osom_integrations::TelegramChannel;
use std::collections::BTreeMap;

const NAMES: &str = "/api/spaces/family/connections/telegram/people/names";

/// Sam Kim, who started the fixture's bot, as Telegram's `getChat` gives
/// him to it.
fn sam() -> Value {
    json!({"id": 4242, "type": "private", "first_name": "Sam", "last_name": "Kim", "username": "sam_k"})
}

fn bot(c: Connections, channel: &str) -> TelegramChannel {
    c.telegram.into_iter().find(|b| b.channel == channel).expect("the space's bot")
}

fn the_bot(c: Connections) -> TelegramChannel {
    bot(c, "telegram.osom_bot_12345")
}

#[tokio::test]
async fn telegram_names_a_bots_people_as_the_bot() {
    let f = fixture().await;
    let telegram = &f.provider;
    telegram.sees(TOKEN, sam());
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
    let asked = telegram.asked(TOKEN).len();
    let bot = the_bot(f.status("family", "device-a").await);
    assert_eq!(
        telegram.asked(TOKEN).len(),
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
    assert!(telegram.asked(TOKEN).iter().all(|id| [4242, 777].contains(id)));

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

    // 777 taps Start later. Show names asks Telegram as the bot, with the
    // token in ZeroClaw's config.
    telegram.sees(TOKEN, json!({"id": 777, "type": "private", "first_name": "Ana"}));
    let ask = |channel: &str| Some(json!({"channel": channel}));
    assert_eq!(f.request(NAMES, "wrong", ask("telegram.osom_bot_12345")).await.0, 401);
    assert_eq!(f.request(NAMES, "device-a", ask("telegram.elsewhere")).await.0, 404);
    assert_eq!(
        f.request(&NAMES.replace("family", "other"), "device-a", ask("telegram.osom_bot_12345"))
            .await
            .0,
        404,
        "another space can't look up this bot's people"
    );
    assert!(!bot.token_readable);
    let (status, body) = f.request(NAMES, "device-a", ask("telegram.osom_bot_12345")).await;
    assert_eq!(status, 409, "no token in ZeroClaw's config: {body}");
    assert!(body.contains("Paste it"), "{body}");
    f.zeroclaw_token("osom_bot_12345", TOKEN);
    assert!(the_bot(f.status("family", "device-a").await).token_readable);
    let asked = telegram.asked(TOKEN).len();
    let (status, body) = f.request(NAMES, "device-a", ask("telegram.osom_bot_12345")).await;
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains(TOKEN), "no token leaves the server");
    let found: BTreeMap<String, osom_integrations::TelegramName> = serde_json::from_str(&body).unwrap();
    assert_eq!(found.keys().collect::<Vec<_>>(), ["777"]);
    assert_eq!(telegram.asked(TOKEN)[asked..], [777], "only the ID Telegram hadn't named");
    let bot = the_bot(f.status("family", "device-a").await);
    assert_eq!(bot.person("777"), ("Ana".into(), Some("ID 777".into())));
    assert_eq!(bot.person("4242").0, "Sam Kim (@sam_k)");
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

/// A bot ZeroClaw knows only by an alias it named: no bot ID in its
/// registry row, its username never seen, and its token in 1Password, which
/// Osom doesn't read. Beside it, a bot Osom added.
#[tokio::test]
async fn show_names_takes_the_token_pasted_for_a_bot_osom_cannot_read() {
    const OTHER: &str = "999:CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC";
    let f = fixture().await;
    {
        let mut cfg = f.provider.cfg.lock().unwrap();
        cfg["agents"]["family"]["channels"] = json!(["telegram.telegram", "telegram.osom_bot_999", "slack.main"]);
        cfg["channels"]["telegram"]["telegram"] = json!({"enabled":true,"bot_token":"***MASKED***"});
        cfg["channels"]["telegram"]["osom_bot_999"] = json!({"enabled":true,"bot_token":"***MASKED***"});
        cfg["peer_groups"]["telegram_telegram"] = json!({"channel":"telegram.telegram","external_peers":["4242"]});
    }
    let rows = [
        json!({"name":"telegram.telegram","owning_agent":"family","enabled":true}),
        json!({"name":"telegram.osom_bot_999","owning_agent":"family","enabled":true,"telegram_bot_id":999}),
    ];
    f.provider.telegram_rows.lock().unwrap().extend(rows);
    f.zeroclaw_token("telegram", "op://Family/Telegram bot/token");
    f.provider.bot(OTHER, 999, "other_bot");
    f.provider.sees(TOKEN, sam());
    f.provider.sees(OTHER, sam());

    let legacy = bot(f.status("family", "device-a").await, "telegram.telegram");
    assert!(!legacy.token_readable && legacy.has_unnamed_ids(), "{legacy:?}");
    let ask = |token: Option<&str>| Some(json!({"channel": "telegram.telegram", "token": token}));
    let (status, body) = f.request(NAMES, "device-a", ask(None)).await;
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("couldn't read this bot's token"), "{body}");

    let (status, body) = f.request(NAMES, "device-a", ask(Some(OTHER))).await;
    assert_eq!(status, 400, "another of the space's bots: {body}");
    assert!(body.contains("belongs to another bot"), "{body}");
    assert!(f.provider.asked(OTHER).is_empty());

    let (status, body) = f.request(NAMES, "device-a", ask(Some(TOKEN))).await;
    assert_eq!(status, 200, "its own token names its people: {body}");
    let legacy = bot(f.status("family", "device-a").await, "telegram.telegram");
    assert_eq!(legacy.person("4242").0, "Sam Kim (@sam_k)");
    assert!(!legacy.has_unnamed_ids());
}

#[tokio::test]
async fn telegram_start_tap_names_the_person_from_their_own_message() {
    let f = fixture().await;
    let telegram = &f.provider;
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
        !telegram.asked(TOKEN).contains(&6060),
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
