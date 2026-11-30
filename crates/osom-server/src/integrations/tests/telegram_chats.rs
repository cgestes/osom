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

/// Telegram's `getChat`: the Osom bot is in -1001, the home bot in -1003,
/// neither in -1002, and Telegram is busy for the home bot's -1004.
async fn get_chat(req: Request) -> axum::response::Response {
    let path = req.uri().path().to_owned();
    let body: Value = serde_json::from_slice(&to_bytes(req.into_body(), 4096).await.unwrap()).unwrap();
    let chat = body["chat_id"].as_i64().expect("the chat id goes as a number");
    let found = |title: &str| Json(json!({"ok":true,"result":{"id":chat,"type":"supergroup","title":title}})).into_response();
    let refused = |code: StatusCode| (code, Json(json!({"ok":false,"description":"chat not found"}))).into_response();
    match (path.as_str(), chat) {
        (p, -1001) if p == format!("/bot{TOKEN}/getChat") => found("Car family"),
        (p, -1003) if p == format!("/bot{HOME}/getChat") => found(" Book club "),
        (p, -1004) if p == format!("/bot{HOME}/getChat") => refused(StatusCode::TOO_MANY_REQUESTS),
        (p, _) if p == format!("/bot{HOME}/getChat") => refused(StatusCode::FORBIDDEN),
        (p, _) if p == format!("/bot{TOKEN}/getChat") => refused(StatusCode::BAD_REQUEST),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// The fixture's family agent with two bots: the one Osom added, whose
/// token ZeroClaw encrypted, and `telegram.home`, written in plain. Its
/// Telegram answers `getChat`.
async fn two_bots() -> Fixture {
    let Fixture { _tmp, state, provider, .. } = fixture().await;
    {
        let mut cfg = provider.cfg.lock().unwrap();
        cfg["agents"]["family"]["channels"] = json!(["slack.main", "telegram.osom_bot_12345", "telegram.home"]);
        cfg["channels"]["telegram"]["osom_bot_12345"] = json!({"enabled":true,"bot_token":"***MASKED***"});
        cfg["channels"]["telegram"]["home"] = json!({"enabled":true,"bot_token":"***MASKED***"});
    }
    provider.telegram_rows.lock().unwrap().push(json!({"name":"telegram.home","enabled":true,"status":"active"}));
    let dir = state.config.get().zeroclaw.dir();
    std::fs::write(dir.join(".secret_key"), hex(&KEY)).unwrap();
    let config = format!(
        "[channels.telegram.osom_bot_12345]\nbot_token = \"{}\"\n\n[channels.telegram.home]\nbot_token = \"{HOME}\"\n",
        sealed(TOKEN, &KEY)
    );
    std::fs::write(dir.join("config.toml"), config).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let telegram = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(any(get_chat))).await.unwrap() });
    let mut state = state.clone();
    state.integrations.telegram_api = telegram;
    Fixture { _tmp, app: crate::router(state.clone()), state, provider }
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
    assert_eq!(f.request(path, "wrong", Some(json!({"chats":["-1001"]}))).await.0, 401);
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
