use super::*;
use crate::integrations::bot_api::bot_tokens;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use osom_integrations::TelegramChat;

/// ZeroClaw's install key, `.secret_key` beside its config.
const KEY: [u8; 32] = [7; 32];
/// A bot set up in ZeroClaw by hand, its token written in plain.
const HOME: &str = "777:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A secret as ZeroClaw encrypts it in its config.
fn sealed(token: &str, key: &[u8; 32]) -> String {
    let nonce = [3u8; 12];
    let mut blob = nonce.to_vec();
    blob.extend(ChaCha20Poly1305::new_from_slice(key).unwrap().encrypt(Nonce::from_slice(&nonce), token.as_bytes()).unwrap());
    format!("enc2:{}", hex(&blob))
}

/// The fixture's family agent with two bots: the one Osom added, whose
/// token ZeroClaw encrypted, and `telegram.home`, written in plain. In
/// Telegram, the Osom bot is in -1001, the home bot in -1003, neither in
/// -1002, and Telegram is busy for the home bot's -1004.
async fn two_bots() -> Fixture {
    let f = fixture().await;
    {
        let mut cfg = f.provider.cfg.lock().unwrap();
        cfg["agents"]["family"]["channels"] = json!(["slack.main", "telegram.osom_bot_12345", "telegram.home"]);
        cfg["channels"]["telegram"]["osom_bot_12345"] = json!({"enabled":true,"bot_token":"***MASKED***"});
        cfg["channels"]["telegram"]["home"] = json!({"enabled":true,"bot_token":"***MASKED***"});
    }
    f.provider.telegram_rows.lock().unwrap().push(json!({"name":"telegram.home","enabled":true,"status":"active"}));
    std::fs::write(f.state.config.get().zeroclaw.dir().join(".secret_key"), hex(&KEY)).unwrap();
    f.zeroclaw_token("osom_bot_12345", &sealed(TOKEN, &KEY));
    f.zeroclaw_token("home", HOME);
    let telegram = &f.provider;
    let group = |chat: i64, title: &str| json!({"id":chat,"type":"supergroup","title":title});
    telegram.bot(HOME, 777, "home_bot");
    telegram.sees(TOKEN, group(-1001, "Car family"));
    telegram.sees(HOME, group(-1003, " Book club "));
    telegram.refuses(HOME, -1002, StatusCode::FORBIDDEN);
    telegram.refuses(HOME, -1004, StatusCode::TOO_MANY_REQUESTS);
    f
}

#[tokio::test]
async fn group_names_come_from_telegram_through_each_of_the_spaces_bots() {
    let f = two_bots().await;
    let path = "/api/spaces/family/connections/telegram/chats";
    let (status, body) = f.request(path, "device-a", Some(json!({"chats":["-1001","-1002","-1003","-1004","-1001"]}))).await;
    assert_eq!(status, 200, "{body}");
    let chats: Vec<TelegramChat> = serde_json::from_str(&body).unwrap();
    let chat = |id: &str, title: Option<&str>, left| TelegramChat { chat_id: id.into(), title: title.map(Into::into), left };
    assert_eq!(
        chats,
        [
            chat("-1001", Some("Car family"), false),
            chat("-1002", None, true),
            chat("-1003", Some("Book club"), false),
            chat("-1004", None, false),
        ],
        "each group once, named by the bot that is in it; one no bot is in has left; a busy Telegram decides nothing"
    );
    assert!(!body.contains(TOKEN) && !body.contains(HOME), "no token leaves the server");

    let (status, _) = f.request(path, "device-a", Some(json!({"chats":["42"]}))).await;
    assert_eq!(status, 400, "a person's private chat is not looked up");
    let (status, body) = f.request(&path.replace("family", "other"), "device-a", Some(json!({"chats":["-1001"]}))).await;
    assert_eq!(status, 409, "another space has none of these bots: {body}");
    assert!(body.contains("no Telegram bot"), "{body}");
    assert_eq!(f.request(path, "wrong", Some(json!({"chats":["-1001"]}))).await.0, 401);

    // With its bots turned off, the space says so rather than that it has none.
    for alias in ["osom_bot_12345", "home"] {
        f.provider.cfg.lock().unwrap()["channels"]["telegram"][alias]["enabled"] = json!(false);
    }
    f.provider.telegram_rows.lock().unwrap().clear();
    let (status, body) = f.request(path, "device-a", Some(json!({"chats":["-1001"]}))).await;
    assert_eq!(status, 409);
    assert!(body.contains("turned off in ZeroClaw"), "{body}");
}

#[test]
fn bot_tokens_are_read_plain_or_opened_with_zeroclaws_key() {
    let dir = tempfile::tempdir().unwrap();
    let channels = ["telegram.osom_bot_12345", "telegram.home", "telegram.legacy"];
    let config = format!(
        "[channels.telegram.osom_bot_12345]\nbot_token = \"{}\"\n[channels.telegram.home]\nbot_token = \"{HOME}\"\n[channels.telegram.legacy]\nbot_token = \"enc:0011\"\n",
        sealed(TOKEN, &KEY)
    );
    std::fs::write(dir.path().join("config.toml"), config).unwrap();
    let tokens = |channels: &[&str]| bot_tokens(dir.path(), channels).into_iter().map(|(_, token)| token).collect::<Vec<_>>();
    assert_eq!(tokens(&channels), [HOME], "without ZeroClaw's key, only the plain token");
    std::fs::write(dir.path().join(".secret_key"), hex(&[9; 32])).unwrap();
    assert_eq!(tokens(&channels), [HOME], "another key opens nothing");
    std::fs::write(dir.path().join(".secret_key"), format!("{}\n", hex(&KEY))).unwrap();
    assert_eq!(
        bot_tokens(dir.path(), &channels),
        [("telegram.osom_bot_12345".to_string(), TOKEN.to_string()), ("telegram.home".to_string(), HOME.to_string())],
        "each with its bot"
    );
    assert_eq!(tokens(&channels[1..2]), [HOME], "only the bots asked for");
}
