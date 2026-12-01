use super::*;

const CONNECTIONS: &str = "/api/spaces/family/connections";
const PRIVACY: &str = "/api/spaces/family/connections/telegram/privacy";

impl Mock {
    /// What Telegram says of `token`'s bot: whether it reads every group
    /// message (group privacy off).
    fn reads_groups(&self, token: &str, reads: bool) {
        self.bots.lock().unwrap().get_mut(token).unwrap()["can_read_all_group_messages"] = json!(reads);
    }

    /// The settings `token`'s bot was asked to change, in order.
    fn settings_sent(&self, token: &str) -> Vec<Value> {
        let path = format!("/bot{token}/setMySettings");
        let calls = self.calls.lock().unwrap();
        calls.iter().filter(|(_, p, _)| *p == path).map(|(_, _, body)| serde_json::from_slice(body).unwrap()).collect()
    }
}

impl Fixture {
    /// Whether Space settings says the space's bot reads every group message.
    async fn bot_reads_groups(&self) -> Value {
        let (status, body) = self.request(&format!("{CONNECTIONS}?telegram_privacy=true"), "device-a", None).await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str::<Value>(&body).unwrap()["telegram"][0]["reads_groups"].clone()
    }

    /// How many times a bot was asked `getMe`.
    fn asked_me(&self) -> usize {
        self.provider.calls.lock().unwrap().iter().filter(|(_, p, _)| p.ends_with("/getMe")).count()
    }
}

#[tokio::test]
async fn a_bot_that_sees_only_mentions_in_groups_is_let_read_them() {
    let f = fixture().await;
    f.provider.reads_groups(TOKEN, false);
    let (status, body) = f.request("/api/spaces/family/connections/telegram/verify", "device-a", Some(json!({"token":TOKEN}))).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["reads_groups"], false, "verifying the token says so");

    let connect = json!({"token":TOKEN,"identity":"@test_person"});
    assert_eq!(f.request("/api/spaces/family/connections/telegram", "device-a", Some(connect)).await.0, 200);
    let bot = json!({"channel":"telegram.osom_bot_12345"});
    assert_eq!(f.bot_reads_groups().await, Value::Null, "unknown while Osom can't read the token");
    let (status, body) = f.request(PRIVACY, "device-a", Some(bot.clone())).await;
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("send /setprivacy to @BotFather, choose @fixture_bot, then Disable"), "{body}");

    f.zeroclaw_token("osom_bot_12345", TOKEN);
    let asked = f.asked_me();
    let (_, plain) = f.request(CONNECTIONS, "device-a", None).await;
    assert_eq!(serde_json::from_str::<Value>(&plain).unwrap()["telegram"][0]["reads_groups"], Value::Null);
    assert_eq!(f.asked_me(), asked, "only Space settings waits on Telegram");
    assert_eq!(f.bot_reads_groups().await, false, "Space settings asks Telegram");
    let (status, body) = f.request(PRIVACY, "device-a", Some(bot.clone())).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), json!({"reads_groups": true}));
    assert!(!body.contains(TOKEN), "no token leaves the server");
    assert_eq!(f.provider.settings_sent(TOKEN), [json!({"can_read_all_group_messages": true})], "only group privacy changes");
    assert_eq!(f.bot_reads_groups().await, true);

    // When Telegram refuses, the answer says how to do it in BotFather.
    *f.provider.next_error.lock().unwrap() = Some((format!("/bot{TOKEN}/setMySettings"), StatusCode::BAD_REQUEST));
    let (status, body) = f.request(PRIVACY, "device-a", Some(bot.clone())).await;
    assert_eq!(status, 502, "{body}");
    assert!(body.contains("Telegram didn't change the setting. In Telegram, send /setprivacy"), "{body}");

    let stranger = json!({"channel":"telegram.osom_bot_999"});
    assert_eq!(f.request(PRIVACY, "device-a", Some(stranger)).await.0, 404, "only the space's own bots");
    assert_eq!(f.request(&PRIVACY.replace("/family/", "/other/"), "device-a", Some(bot.clone())).await.0, 404);
    assert_eq!(f.request(PRIVACY, "wrong", Some(bot)).await.0, 401);
}
