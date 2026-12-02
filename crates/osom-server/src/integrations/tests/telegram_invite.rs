//! Add a person to a bot ZeroClaw runs with a one-time invite link.
use super::*;
use osom_integrations::{TelegramChannelId, TelegramInvite};

const INVITE: &str = "/api/spaces/family/connections/telegram/invite";
const CHANNEL: &str = "telegram.osom_bot_12345";

/// ZeroClaw's `POST /api/channels/invites`: an invite to a configured
/// Telegram bot, waiting.
pub(super) fn made(m: &Mock, bytes: &[u8]) -> Value {
    let body: Value = serde_json::from_slice(bytes).unwrap();
    let alias = body["alias"].as_str().unwrap();
    assert_eq!(body["channel_type"], "telegram");
    assert!(
        m.cfg.lock().unwrap()["channels"]["telegram"][alias].is_object(),
        "an invite to a bot ZeroClaw doesn't run: {alias}"
    );
    let mut invites = m.invites.lock().unwrap();
    let n = invites.len() + 1;
    let (id, channel, ttl) = (format!("inv{n}"), format!("telegram.{alias}"), body["ttl_secs"].clone());
    invites.insert(id.clone(), json!({"status": "waiting", "channel": channel, "expires_in_secs": ttl}));
    json!({"id": id, "code": format!("Code{n}"), "channel": channel, "expires_in_secs": ttl})
}

impl Mock {
    /// Someone opened invite `id`: ZeroClaw allowed their numeric ID, as it
    /// does, and says who they are.
    fn joins(&self, id: &str, who: Value) {
        let mut cfg = self.cfg.lock().unwrap();
        let peers = cfg["peer_groups"]["telegram_osom_bot_12345"]["external_peers"].as_array_mut().unwrap();
        peers.push(who["identity"].clone());
        let mut joined = who;
        joined["status"] = json!("joined");
        joined["channel"] = json!(CHANNEL);
        joined["already_allowed"] = json!(false);
        self.invites.lock().unwrap().insert(id.into(), joined);
    }
}

/// The fixture's bot, running in ZeroClaw with one person allowed.
async fn running_bot() -> Fixture {
    let f = fixture().await;
    let connect = "/api/spaces/family/connections/telegram";
    let (status, body) = f.request(connect, "device-a", Some(json!({"token": TOKEN, "identity": "4242"}))).await;
    assert_eq!(status, 200, "{body}");
    f
}

async fn invite(f: &Fixture) -> TelegramInvite {
    let (status, body) = f.request(INVITE, "device-a", Some(json!({"channel": CHANNEL}))).await;
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

async fn claim(f: &Fixture, space: &str, id: &str) -> TelegramClaim {
    let (status, body) = f
        .request(&format!("/api/spaces/{space}/connections/telegram/invite/{id}"), "device-a", None)
        .await;
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

#[tokio::test]
async fn an_invite_link_lets_whoever_opens_it_chat_with_a_running_bot() {
    let f = running_bot().await;
    let made = invite(&f).await;
    assert_eq!(made.link, "https://t.me/fixture_bot?start=Code1");
    assert_eq!(made.expires_in, 24 * 60 * 60, "a day, to send it on");
    let asked = f.provider.calls.lock().unwrap().iter().rev().find(|(_, path, _)| path == "/api/channels/invites").cloned();
    let asked: Value = serde_json::from_slice(&asked.expect("asked ZeroClaw for an invite").2).unwrap();
    assert_eq!(asked["alias"], "osom_bot_12345");
    assert!(asked["welcome"].as_str().unwrap().starts_with("Hi! I'm the assistant of"), "{asked}");
    assert!(asked.get("token").is_none(), "no token needed: ZeroClaw runs the bot");

    assert_eq!(
        claim(&f, "family", &made.id).await,
        TelegramClaim::Waiting { link: made.link.clone(), expires_in: 24 * 60 * 60 }
    );

    f.provider.joins(&made.id, json!({"identity": "5550001", "first_name": "Nikki", "last_name": "K", "username": "NikkiKer"}));
    assert_eq!(
        claim(&f, "family", &made.id).await,
        TelegramClaim::Connected {
            channel: TelegramChannelId::parse(CHANNEL).unwrap(),
            username: "fixture_bot".into(),
            person: "Nikki K (@NikkiKer)".into(),
        }
    );
    let bot = f.status("family", "device-a").await.telegram.into_iter().find(|b| b.channel == CHANNEL).unwrap();
    assert_eq!(bot.people, ["4242", "5550001"]);
    assert_eq!(
        bot.person("5550001"),
        ("Nikki K (@NikkiKer)".into(), Some("ID 5550001".into())),
        "the name ZeroClaw gave is kept"
    );
}

#[tokio::test]
async fn an_invite_belongs_to_the_space_that_made_it() {
    let f = running_bot().await;
    let made = invite(&f).await;
    assert_eq!(claim(&f, "other", &made.id).await, TelegramClaim::Expired, "another space can't read it");
    let cancel = format!("/api/spaces/other/connections/telegram/invite/{}/cancel", made.id);
    assert_eq!(f.request(&cancel, "device-a", Some(json!({}))).await.0, 200);
    assert!(
        matches!(claim(&f, "family", &made.id).await, TelegramClaim::Waiting { .. }),
        "nor cancel it"
    );
    let other = "/api/spaces/other/connections/telegram/invite";
    let (status, body) = f.request(other, "device-a", Some(json!({"channel": CHANNEL}))).await;
    assert_eq!(status, 404, "{body}");
    assert!(body.contains("not connected to this space"), "{body}");
}

#[tokio::test]
async fn a_cancelled_invite_stops_working() {
    let f = running_bot().await;
    let made = invite(&f).await;
    let cancel = format!("{INVITE}/{}/cancel", made.id);
    let (status, body) = f.request(&cancel, "device-a", Some(json!({}))).await;
    assert_eq!(status, 200, "{body}");
    let deleted = f.provider.calls.lock().unwrap().iter().any(|(method, path, _)| method == "DELETE" && *path == format!("/api/channels/invites/{}", made.id));
    assert!(deleted, "ZeroClaw stops the invite");
    assert!(f.provider.invites.lock().unwrap().is_empty());
    assert_eq!(claim(&f, "family", &made.id).await, TelegramClaim::Expired);
}

#[tokio::test]
async fn an_invite_zeroclaw_forgot_has_expired() {
    let f = running_bot().await;
    let made = invite(&f).await;
    // ZeroClaw restarted: its invites are gone.
    f.provider.invites.lock().unwrap().clear();
    assert_eq!(claim(&f, "family", &made.id).await, TelegramClaim::Expired);
}

#[tokio::test]
async fn a_zeroclaw_without_invites_says_to_rebuild_it() {
    let f = running_bot().await;
    *f.provider.next_error.lock().unwrap() = Some(("/api/channels/invites".into(), StatusCode::NOT_FOUND));
    let (status, body) = f.request(INVITE, "device-a", Some(json!({"channel": CHANNEL}))).await;
    assert_eq!(status, 404, "{body}");
    assert!(body.contains("can't make invite links") && body.contains("Enter a username instead"), "{body}");
}
