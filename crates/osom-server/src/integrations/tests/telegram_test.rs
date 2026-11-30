use super::*;

/// The mock Bot API's answer to `sendMessage`: a group the bot isn't in, one
/// where it can't post, and every other chat gets the message.
pub(super) fn telegram_reply(body: &[u8]) -> axum::response::Response {
    let body: Value = serde_json::from_slice(body).unwrap();
    let refuse = |status: StatusCode, description: &str| {
        (status, Json(json!({"ok":false,"error_code":status.as_u16(),"description":description}))).into_response()
    };
    match body["chat_id"].as_i64() {
        Some(-1009000000002) => refuse(StatusCode::FORBIDDEN, "Forbidden: bot is not a member of the supergroup chat"),
        Some(-1009000000003) => refuse(StatusCode::BAD_REQUEST, "Bad Request: not enough rights to send text messages to the chat"),
        _ => Json(json!({"ok":true,"result":{"message_id":1}})).into_response(),
    }
}

impl Fixture {
    /// What the bot was last asked to send.
    fn last_sent(&self) -> Option<Value> {
        let calls = self.provider.calls.lock().unwrap();
        let (_, _, body) = calls.iter().rev().find(|(_, path, _)| path.ends_with("/sendMessage"))?;
        serde_json::from_slice(body).ok()
    }

    /// Write `bot_token` for `alias` into ZeroClaw's `config.toml`, as
    /// ZeroClaw keeps it.
    pub(super) fn zeroclaw_token(&self, alias: &str, token: &str) {
        let path = self.state.config.get().zeroclaw.dir().join("config.toml");
        let mut cfg: Value = std::fs::read_to_string(&path).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or(json!({}));
        cfg["channels"]["telegram"][alias] = json!({"bot_token": token});
        std::fs::write(path, toml::to_string(&cfg).unwrap()).unwrap();
    }
}

const TEST: &str = "/api/spaces/family/connections/telegram/test";

#[tokio::test]
async fn a_linked_chat_gets_a_test_message_from_the_spaces_bot() {
    let f = fixture().await;
    let car = |chat: &str| json!({"chat_id":chat,"topic":"Car"});
    let (status, body) = f.request(TEST, "device-a", Some(car("-1009000000001"))).await;
    assert_eq!(status, 404, "no bot yet: {body}");
    assert!(body.contains("no Telegram bot"), "{body}");

    let connect = json!({"token":TOKEN,"identity":"@test_person"});
    assert_eq!(f.request("/api/spaces/family/connections/telegram", "device-a", Some(connect)).await.0, 200);
    f.zeroclaw_token("osom_bot_12345", TOKEN);
    let (status, body) = f.request(TEST, "device-a", Some(car("-1009000000001"))).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), json!({"bot":"@fixture_bot"}));
    let sent = f.last_sent().unwrap();
    assert_eq!(sent["chat_id"], -1009000000001_i64);
    assert_eq!(sent["text"], "✅ Osom test: this chat is linked to “Car” in family.");
    assert!(sent.get("message_thread_id").is_none(), "a group with Topics on gets it in General");

    // Telegram's refusals say what to fix.
    let (status, body) = f.request(TEST, "device-a", Some(car("-1009000000002"))).await;
    assert_eq!(status, 409);
    assert!(body.contains("@fixture_bot isn't in this chat. Add it to the group"), "{body}");
    let (status, body) = f.request(TEST, "device-a", Some(car("-1009000000003"))).await;
    assert_eq!(status, 409);
    assert!(body.contains("can't post there"), "{body}");
    assert!(!body.contains(TOKEN), "no token leaves the server");
    assert_eq!(f.request(TEST, "device-a", Some(car("C0CAR000001"))).await.0, 400);
    assert_eq!(f.request(TEST, "wrong", Some(car("-1009000000001"))).await.0, 401);
    assert_eq!(
        f.request(&TEST.replace("/family/", "/other/"), "device-a", Some(car("-1009000000001"))).await.0,
        404,
        "another space's agent has no bot"
    );

    let gone = json!({"channel":"telegram.osom_bot_12345"});
    assert_eq!(f.request("/api/spaces/family/connections/telegram/disconnect", "device-a", Some(gone)).await.0, 200);
    assert_eq!(f.request(TEST, "device-a", Some(car("-1009000000001"))).await.0, 404, "a bot disconnected posts nothing");
}

#[tokio::test]
async fn a_bot_whose_token_osom_cannot_read_says_so() {
    let f = fixture().await;
    {
        let mut cfg = f.provider.cfg.lock().unwrap();
        cfg["agents"]["family"]["channels"] = json!(["telegram.telegram", "slack.main"]);
        cfg["channels"]["telegram"]["telegram"] = json!({"enabled":true,"bot_token":"***MASKED***"});
    }
    let row = json!({"name":"telegram.telegram","owning_agent":"family","enabled":true,"telegram_bot_id":12345});
    f.provider.telegram_rows.lock().unwrap().push(row);
    // ZeroClaw's older cipher, which Osom doesn't open.
    f.zeroclaw_token("telegram", "enc:0011");
    let car = json!({"chat_id":"-1009000000001","topic":"Car"});
    let (status, body) = f.request(TEST, "device-a", Some(car.clone())).await;
    assert_eq!(status, 409);
    assert!(body.contains("couldn't read the bot's token"), "{body}");
    assert!(f.last_sent().is_none());

    f.zeroclaw_token("telegram", TOKEN);
    let (status, body) = f.request(TEST, "device-a", Some(car)).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), json!({"bot":"telegram.telegram"}), "named by its channel until Osom knows its username");
}

#[tokio::test]
async fn a_bot_turned_off_says_so_and_where_to_turn_it_on() {
    let f = fixture().await;
    {
        let mut cfg = f.provider.cfg.lock().unwrap();
        cfg["agents"]["family"]["channels"] = json!(["telegram.home", "slack.main"]);
        cfg["channels"]["telegram"]["home"] = json!({"enabled":false,"bot_token":"***MASKED***"});
    }
    f.zeroclaw_token("home", TOKEN);
    let car = json!({"chat_id":"-1009000000001","topic":"Car"});
    let (status, body) = f.request(TEST, "device-a", Some(car.clone())).await;
    assert_eq!(status, 409);
    assert!(body.contains("telegram.home is turned off in ZeroClaw") && body.contains("[channels.telegram.home]"), "{body}");
    assert!(!body.contains("token"), "its token is readable: {body}");
    assert!(f.last_sent().is_none());

    {
        let mut cfg = f.provider.cfg.lock().unwrap();
        cfg["agents"]["family"]["channels"] = json!(["telegram.home", "telegram.away", "slack.main"]);
        cfg["channels"]["telegram"]["away"] = json!({"enabled":false});
    }
    let (status, body) = f.request(TEST, "device-a", Some(car)).await;
    assert_eq!(status, 409);
    assert!(body.contains("bots are all turned off"), "{body}");
}
