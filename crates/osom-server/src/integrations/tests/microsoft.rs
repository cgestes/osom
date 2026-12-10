//! A space's Microsoft 365 account: signing in with the space's own app
//! registration, Outlook's tools, and refresh tokens that change on each
//! renewal.
use super::*;
use crate::integrations::oauth::{read_grant, renew};
use osom_integrations::{ClientSetup, MicrosoftAccess, MicrosoftAccount, MicrosoftSignIn};

const TENANT: &str = "contoso.example";
const CALLBACK: &str = "http://localhost/_osom/microsoft/callback";
const START: &str = "/api/spaces/family/connections/microsoft/start";

/// What the fake Microsoft answers: its sign-in, under `/ms/<tenant>`, and
/// Graph, under `/graph`.
pub(super) fn answer(m: &Mock, method: &Method, path: &str, uri: &str, auth: &str, prefer: &str, bytes: &[u8]) -> axum::response::Response {
    let token = format!("/ms/{TENANT}/oauth2/v2.0/token");
    if path == token {
        let form = String::from_utf8(bytes.to_vec()).unwrap();
        let fields: HashMap<String, String> = reqwest::Url::parse(&format!("http://fixture/?{form}")).unwrap().query_pairs().into_owned().collect();
        assert_eq!((fields["client_id"].as_str(), fields["client_secret"].as_str()), ("ms-app", "ms-secret"));
        assert!(fields["scope"].contains("offline_access"), "the scopes are named again: {form}");
        // Graph leaves offline_access out of the scopes it lists.
        let scope = m.microsoft_consent.lock().unwrap().clone().unwrap_or("Mail.Read Calendars.ReadWrite User.Read profile openid email".into());
        let consented = |asked: &str| {
            let asked = asked.trim_start_matches("https://graph.microsoft.com/");
            asked == "offline_access" || scope.split(' ').any(|s| s.eq_ignore_ascii_case(asked))
        };
        let refresh = if fields["grant_type"] == "refresh_token" {
            if !fields["scope"].split(' ').all(consented) {
                let refused = json!({"error":"invalid_grant","error_description":"AADSTS65001: The user or administrator has not consented to use the application."});
                return (StatusCode::BAD_REQUEST, Json(refused)).into_response();
            }
            let mut renewals = m.microsoft_renewals.lock().unwrap();
            renewals.push(fields["refresh_token"].clone());
            format!("ms-refresh-{}", renewals.len())
        } else if fields["code"] == "admin" {
            let refused = json!({"error":"invalid_grant","error_description":"AADSTS65001: The user or administrator has not consented."});
            return (StatusCode::BAD_REQUEST, Json(refused)).into_response();
        } else {
            assert!(!fields["code_verifier"].is_empty());
            "ms-refresh-0".into()
        };
        return Json(json!({"access_token":"ms-access","refresh_token":refresh,"scope":scope,"expires_in":3600})).into_response();
    }
    assert_eq!(auth, "Bearer ms-access", "{uri}");
    if path == "/graph/me" {
        return Json(json!({"mail":null,"userPrincipalName":"sam@contoso.example"})).into_response();
    }
    assert!(prefer.contains(r#"IdType="ImmutableId""#), "{uri}: {prefer}");
    let event = |id: &str| match id {
        "meeting" => json!({"@odata.etag":"x","id":"meeting","attendees":[{"emailAddress":{"address":"guest@fabrikam.example"}}]}),
        // Its own attendees are none: one of its occurrences may have some.
        "series" => json!({"@odata.etag":"x","id":"series","type":"seriesMaster","attendees":[]}),
        _ => json!({"@odata.etag":"x","id":id,"subject":"Dentist","attendees":[],"start":{"dateTime":"2026-12-03T09:00:00","timeZone":"UTC"}}),
    };
    let body = match (method.as_str(), path) {
        ("GET", "/graph/me/messages") => {
            let next = format!("https://graph.microsoft.com/v1.0/me/messages?{}&%24skiptoken=page2", uri.split_once('?').unwrap().1);
            json!({"value":[{"@odata.etag":"x","id":"AAMk=","subject":"Invoice"}],"@odata.nextLink":next})
        }
        ("GET", "/graph/me/messages/AAMk%2Fa=") => {
            assert!(prefer.contains(r#"outlook.body-content-type="text""#), "{prefer}");
            json!({"id":"AAMk/a=","subject":"Invoice","body":{"contentType":"text","content":"Hello"}})
        }
        ("GET", "/graph/me/calendars") => json!({"value":[{"id":"cal","name":"Calendar","canEdit":true}]}),
        ("GET", "/graph/me/calendarView") => {
            assert!(prefer.contains(r#"outlook.timezone="Europe/Paris""#), "{prefer}");
            json!({"value":[event("dentist"),{"id":"gym","subject":"Gym"}]})
        }
        ("POST", "/graph/me/events") => json!({"id":"new","subject":"Dentist","start":{},"end":{},"webLink":"https://outlook.example/new","body":{"content":"long"}}),
        ("GET", p) if p.starts_with("/graph/me/events/") => event(&p["/graph/me/events/".len()..]),
        ("PATCH", "/graph/me/events/solo") => event("solo"),
        ("DELETE", "/graph/me/events/solo") => return StatusCode::NO_CONTENT.into_response(),
        _ => panic!("unexpected Graph request {method} {uri}"),
    };
    Json(body).into_response()
}

impl Fixture {
    /// Start a Microsoft sign-in for family with `access`, through the
    /// space's own app registration: the consent page's parameters.
    async fn start_microsoft(&self, access: MicrosoftAccess) -> HashMap<String, String> {
        let client = json!({"client_id":"ms-app","client_secret":"ms-secret","tenant":TENANT}).to_string();
        let body = json!({"access":access,"callback_url":CALLBACK,"client_json":client});
        let (status, said) = self.request(START, "device-a", Some(body)).await;
        assert_eq!(status, 200, "{said}");
        let Some(MicrosoftSignIn::Waiting { url, .. }) = self.status("family", "device-a").await.microsoft.unwrap().sign_in else { panic!() };
        let url = reqwest::Url::parse(&url).unwrap();
        assert_eq!(url.path(), format!("/ms/{TENANT}/oauth2/v2.0/authorize"), "the account's directory");
        url.query_pairs().into_owned().collect()
    }

    /// Family connects sam's work account with `access`.
    async fn connect_microsoft(&self, access: MicrosoftAccess) {
        let params = self.start_microsoft(access).await;
        let back = format!("{}?state={}&code=ok", MicrosoftAccess::callback_path(), params["state"]);
        assert_eq!(self.request(&back, "", None).await.0, 200);
        let Some(MicrosoftSignIn::Ready { ticket, .. }) = self.status("family", "device-a").await.microsoft.unwrap().sign_in else { panic!() };
        let confirm = "/api/spaces/family/connections/microsoft/confirm";
        assert_eq!(self.request(confirm, "device-a", Some(json!({"ticket": ticket}))).await.0, 200);
    }

    /// Family's agent calls Outlook's tool `name`, with its key.
    async fn outlook(&self, name: &str, args: Value) -> Value {
        let req = json!({"method":"tools/call","params":{"name":name,"arguments":args}});
        self.mcp_with::<MicrosoftAccess>("family", &self.tool_key::<MicrosoftAccess>(), req).await.unwrap()
    }

    async fn outlook_tools(&self) -> Vec<String> {
        let list = self.mcp_with::<MicrosoftAccess>("family", &self.tool_key::<MicrosoftAccess>(), json!({"method":"tools/list"})).await.unwrap();
        names(&list)
    }
}

/// The text a tool call gave, as JSON when it is.
fn said(result: &Value) -> Value {
    let text = result["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.into()))
}

#[tokio::test]
async fn a_work_account_connects_with_the_spaces_own_app_registration() {
    let f = fixture().await;
    let before = f.status("family", "device-a").await.microsoft.expect("this gateway offers Microsoft");
    assert_eq!((before.setup, before.account), (Some(ClientSetup::NeedsWebClient), None), "the gateway has no app registration of its own");

    let access = MicrosoftAccess { mail: true, calendar: Access::Write };
    let params = f.start_microsoft(access).await;
    assert_eq!(params["scope"], "https://graph.microsoft.com/User.Read offline_access https://graph.microsoft.com/Mail.Read https://graph.microsoft.com/Calendars.ReadWrite");
    assert_eq!((params["redirect_uri"].as_str(), params["response_mode"].as_str()), (CALLBACK, "query"));
    assert_eq!(params["code_challenge_method"], "S256");

    let back = format!("{}?state={}&code=ok", MicrosoftAccess::callback_path(), params["state"]);
    assert_eq!(f.request(&back, "", None).await.0, 200);
    let Some(MicrosoftSignIn::Ready { ticket, account, .. }) = f.status("family", "device-a").await.microsoft.unwrap().sign_in else { panic!() };
    assert_eq!((account.email.as_str(), account.access), ("sam@contoso.example", access), "the sign-in name, when the account has no mail");
    assert!(account.scopes.unwrap().iter().any(|s| s == "offline_access"), "the refresh token is that grant");
    let confirm = "/api/spaces/family/connections/microsoft/confirm";
    assert_eq!(f.request(confirm, "device-b", Some(json!({"ticket": &ticket}))).await.0, 409, "only on the device that signed in");
    assert_eq!(f.request(confirm, "device-a", Some(json!({"ticket": ticket}))).await.0, 200);

    let now = f.status("family", "device-a").await;
    let microsoft = now.microsoft.unwrap();
    assert_eq!((microsoft.setup, microsoft.detached), (Some(ClientSetup::Ready), false), "the space keeps its app registration");
    assert_eq!(microsoft.account.unwrap().access, access);
    assert!(now.google.is_none(), "Google stays as it was");

    let grant = read_grant::<MicrosoftAccess>(&f.state.config, "family").unwrap().unwrap();
    assert!(grant.binding.starts_with("osom_microsoft_"));
    let cfg = f.provider.cfg.lock().unwrap().clone();
    assert_eq!(cfg["agents"]["family"]["mcp_bundles"], json!(["local", grant.binding]));
    let server = &cfg["mcp"]["servers"][0];
    assert_eq!(server["args"][2], "microsoft-tools");
    assert_eq!(server["env"]["OSOM_MICROSOFT_TOOL_KEY"], grant.tool_key);
    let private = f._tmp.path().join("server.toml.connections-private");
    assert!(private.join("family.microsoft.json").exists() && !private.join("family.json").exists(), "Google's grant has its own file");
    let wire = f.request("/api/spaces/family/connections", "device-a", None).await.1;
    for secret in ["ms-secret", "ms-refresh-0", "ms-access", grant.tool_key.as_str()] {
        assert!(!wire.contains(secret), "{secret} left the gateway");
    }
    assert_eq!(
        f.outlook_tools().await,
        ["search_outlook_mail", "read_outlook_mail", "list_outlook_calendars", "search_outlook_events", "read_outlook_event", "create_outlook_event", "update_outlook_event", "delete_outlook_event"]
    );

    let disconnect = "/api/spaces/family/connections/microsoft/disconnect";
    f.outlook("list_outlook_calendars", json!({"page_token":"x"})).await;
    assert!(private.join("family.microsoft.token.json").exists(), "the renewal's refresh token");
    assert_eq!(f.request(disconnect, "device-a", Some(json!({}))).await.0, 200);
    assert!(!private.join("family.microsoft.json").exists() && !private.join("family.microsoft.token.json").exists());
    assert!(f.status("family", "device-a").await.microsoft.unwrap().account.is_none());
}

#[tokio::test]
async fn an_organization_that_needs_an_administrator_says_so() {
    let f = fixture().await;
    let params = f.start_microsoft(MicrosoftAccess { mail: true, ..Default::default() }).await;
    let refused = format!(
        "{}?state={}&error=access_denied&error_description=AADSTS90094%3A+An+administrator+must+approve",
        MicrosoftAccess::callback_path(),
        params["state"]
    );
    let (status, page) = f.request(&refused, "", None).await;
    assert_eq!(status, 400);
    assert!(page.contains("administrator") && page.contains("Microsoft sign-in"), "{page}");
    let Some(MicrosoftSignIn::Failed { message }) = f.status("family", "device-a").await.microsoft.unwrap().sign_in else { panic!() };
    assert!(message.contains("admin consent"), "{message}");

    // Refused when the code is redeemed, too.
    let params = f.start_microsoft(MicrosoftAccess { mail: true, ..Default::default() }).await;
    let back = format!("{}?state={}&code=admin", MicrosoftAccess::callback_path(), params["state"]);
    assert!(f.request(&back, "", None).await.1.contains("administrator"));
}

#[tokio::test]
async fn outlook_reads_mail_and_changes_only_events_without_guests() {
    let f = fixture().await;
    f.connect_microsoft(MicrosoftAccess { mail: true, calendar: Access::Write }).await;

    let found = said(&f.outlook("search_outlook_mail", json!({"query":"subject:\"tax\" invoice"})).await);
    let (_, sent, _) = f.last_call();
    assert!(sent.contains("%24search=%22subject%3A%5C%22tax%5C%22%20invoice%22"), "the query is one quoted KQL string: {sent}");
    assert_eq!(found["items"][0], json!({"id":"AAMk=","subject":"Invoice"}), "without Graph's annotations");
    let next = found["next_page_token"].as_str().unwrap();
    assert!(next.ends_with("%24skiptoken=page2"), "{next}");
    f.outlook("search_outlook_mail", json!({"page_token":next})).await;
    assert_eq!(f.last_call().1, format!("/graph/me/messages?{next}"), "the next page, on Graph");
    let elsewhere = f.outlook("search_outlook_mail", json!({"page_token":"x#https://elsewhere.example"})).await;
    assert_eq!(elsewhere["isError"], true);

    let message = said(&f.outlook("read_outlook_mail", json!({"id":"AAMk/a="})).await);
    assert_eq!((message["text"].as_str(), message.get("body")), (Some("Hello"), None), "{message}");

    let week = json!({"time_min":"2026-12-01T00:00:00+01:00","time_max":"2026-12-08T00:00:00+01:00","query":"DENTIST","time_zone":"Europe/Paris"});
    let events = said(&f.outlook("search_outlook_events", week).await);
    assert_eq!(events["items"].as_array().unwrap().len(), 1, "only the events that match: {events}");
    assert!(f.last_call().1.contains("startDateTime=2026-12-01T00%3A00%3A00%2B01%3A00"), "{}", f.last_call().1);

    let guest = json!([{"emailAddress":{"address":"guest@fabrikam.example"}}]);
    for guests in [json!({"subject":"Lunch","attendees":guest}), json!({"subject":"Lunch","Attendees":guest})] {
        let refused = f.outlook("create_outlook_event", json!({"event":guests})).await;
        assert!(refused["isError"] == true && said(&refused).as_str().unwrap().contains("invitation"), "{refused}");
        assert_ne!(f.last_call().0, "POST", "nothing was created");
    }
    let created = said(&f.outlook("create_outlook_event", json!({"event":{"subject":"Dentist","attendees":[]}})).await);
    assert_eq!(created, json!({"id":"new","subject":"Dentist","start":{},"end":{},"webLink":"https://outlook.example/new"}));

    for (id, why) in [("meeting", "has guests"), ("series", "recurring series")] {
        for (tool, args) in [("update_outlook_event", json!({"id":id,"event":{"subject":"Moved"}})), ("delete_outlook_event", json!({"id":id}))] {
            let refused = f.outlook(tool, args).await;
            assert!(refused["isError"] == true && said(&refused).as_str().unwrap().contains(why), "{tool} {id}: {refused}");
            assert_eq!(f.last_call().0, "GET", "{tool} looked at {id}, and changed nothing");
        }
    }
    assert_eq!(said(&f.outlook("update_outlook_event", json!({"id":"solo","event":{"subject":"Moved"}})).await)["id"], "solo");
    assert_eq!(f.last_call().0, "PATCH");
    assert_eq!(said(&f.outlook("delete_outlook_event", json!({"id":"solo"})).await), json!({"deleted":"solo"}));
    assert_eq!(f.last_call().0, "DELETE");
}

/// Microsoft gives a new refresh token on each renewal. The tools keep it
/// apart from the grant, so a renewal never undoes access the space's
/// settings removed meanwhile.
#[tokio::test]
async fn each_renewal_keeps_microsofts_new_refresh_token_and_never_the_old_access() {
    let f = fixture().await;
    f.connect_microsoft(MicrosoftAccess { mail: true, calendar: Access::Write }).await;
    let renew = async || {
        *f.tokens.lock().await = None;
        f.outlook("list_outlook_calendars", json!({"page_token":"x"})).await
    };
    renew().await;
    let narrowed = MicrosoftAccess { calendar: Access::Read, ..Default::default() };
    assert_eq!(f.request("/api/spaces/family/connections/microsoft/access", "device-a", Some(json!(narrowed))).await.0, 200);
    renew().await;
    renew().await;
    assert_eq!(*f.provider.microsoft_renewals.lock().unwrap(), ["ms-refresh-0", "ms-refresh-1", "ms-refresh-2"], "each renewal with the last token");
    let grant = read_grant::<MicrosoftAccess>(&f.state.config, "family").unwrap().unwrap();
    assert_eq!((grant.account.access, grant.refresh_token.as_str()), (narrowed, "ms-refresh-0"), "the grant is the settings' alone");
    assert_eq!(f.outlook_tools().await, ["list_outlook_calendars", "search_outlook_events", "read_outlook_event"]);

    let check = "/api/spaces/family/connections/microsoft/check";
    let (status, account) = f.request(check, "device-a", Some(json!({}))).await;
    assert_eq!(status, 200, "{account}");
    assert_eq!(f.provider.microsoft_renewals.lock().unwrap().last().unwrap(), "ms-refresh-3", "checking renews with the last token too");

    // Signing in again starts over from that sign-in's own token.
    f.connect_microsoft(narrowed).await;
    renew().await;
    assert_eq!(f.provider.microsoft_renewals.lock().unwrap().last().unwrap(), "ms-refresh-0");
}

/// An administrator can take back consent for one scope. Microsoft then
/// refuses any renewal that names it, so renewals ask for what it still
/// grants, and Space settings offer to ask again for the rest.
#[tokio::test]
async fn a_scope_taken_back_leaves_the_space_what_microsoft_still_grants() {
    let f = fixture().await;
    let both = MicrosoftAccess { mail: true, calendar: Access::Write };
    f.connect_microsoft(both).await;
    *f.provider.microsoft_consent.lock().unwrap() = Some("Calendars.ReadWrite User.Read profile openid email".into());
    *f.tokens.lock().await = None;
    let calendars = f.outlook("list_outlook_calendars", json!({})).await;
    assert_ne!(calendars["isError"], true, "the calendar still works: {calendars}");

    let check = "/api/spaces/family/connections/microsoft/check";
    let (status, account) = f.request(check, "device-a", Some(json!({}))).await;
    assert_eq!(status, 200, "{account}");
    let account: MicrosoftAccount = serde_json::from_str(&account).unwrap();
    assert!(!account.scopes.as_ref().unwrap().iter().any(|s| s == "Mail.Read"), "{account:?}");
    assert_eq!(account.ask_again(), Some(both), "mail is offered again");

    let calendar = MicrosoftAccess { calendar: Access::Write, ..Default::default() };
    assert_eq!(f.request("/api/spaces/family/connections/microsoft/access", "device-a", Some(json!(calendar))).await.0, 200);
    *f.tokens.lock().await = None;
    let renewals = f.provider.microsoft_renewals.lock().unwrap().len();
    assert_ne!(f.outlook("list_outlook_calendars", json!({})).await["isError"], true);
    assert_eq!(f.provider.microsoft_renewals.lock().unwrap().len(), renewals + 1, "at once, with what Microsoft still grants");
}

/// A renewal that ends after the space disconnected the account, or
/// signed in again, leaves no refresh token of the old sign-in behind.
#[tokio::test]
async fn no_refresh_token_outlives_its_sign_in() {
    let f = fixture().await;
    let calendar = MicrosoftAccess { calendar: Access::Read, ..Default::default() };
    f.connect_microsoft(calendar).await;
    let renewed = f._tmp.path().join("server.toml.connections-private/family.microsoft.token.json");
    f.outlook("list_outlook_calendars", json!({})).await;
    assert!(renewed.exists());
    f.connect_microsoft(calendar).await;
    assert!(!renewed.exists(), "the previous sign-in's token went with it");

    let grant = read_grant::<MicrosoftAccess>(&f.state.config, "family").unwrap().unwrap();
    let client = grant.client(&f.state.config).unwrap();
    let disconnect = "/api/spaces/family/connections/microsoft/disconnect";
    assert_eq!(f.request(disconnect, "device-a", Some(json!({}))).await.0, 200);
    // A renewal that started before the disconnect, and ends after it.
    let (status, _) = renew(&f.state.integrations, &f.state.config, "family", &grant, &client).await.unwrap();
    assert!(status.is_success());
    assert!(!renewed.exists(), "Microsoft's new token isn't kept for a disconnected account");
}

/// A grant the gateway can't read pauses that account, and leaves the
/// space's other connections, signing in again and Disconnect to work.
#[tokio::test]
async fn an_unreadable_grant_pauses_only_its_own_account() {
    let f = fixture().await;
    f.connect_microsoft(MicrosoftAccess { calendar: Access::Read, ..Default::default() }).await;
    let grant = f._tmp.path().join("server.toml.connections-private/family.microsoft.json");
    std::fs::write(&grant, "{ written by another gateway").unwrap();

    let (status, body) = f.request("/api/spaces/family/connections", "device-a", None).await;
    assert_eq!(status, 200, "{body}");
    let now = f.status("family", "device-a").await;
    let microsoft = now.microsoft.unwrap();
    assert!(microsoft.detached && microsoft.account.is_none(), "paused, with Disconnect");
    assert_eq!(now.google_setup, Some(ClientSetup::Ready), "Google still loads");

    f.connect_microsoft(MicrosoftAccess { calendar: Access::Read, ..Default::default() }).await;
    assert!(read_grant::<MicrosoftAccess>(&f.state.config, "family").is_ok(), "signing in again replaced it");
    std::fs::write(&grant, "{ written by another gateway").unwrap();
    let disconnect = "/api/spaces/family/connections/microsoft/disconnect";
    assert_eq!(f.request(disconnect, "device-a", Some(json!({}))).await.0, 200);
    assert!(!grant.exists());
    assert!(!f.status("family", "device-a").await.microsoft.unwrap().detached);
}

/// ZeroClaw's Telegram and Slack channels get an agent's Outlook tools,
/// and lose them, as they do Google's.
#[tokio::test]
async fn a_microsoft_change_restarts_zeroclaws_channels() {
    let f = fixture().await;
    let both = MicrosoftAccess { mail: true, calendar: Access::Read };
    f.connect_microsoft(both).await;
    assert_eq!(f.channel_restarts(), 1, "connecting gives the agent its tools");
    let calendar = MicrosoftAccess { calendar: Access::Read, ..Default::default() };
    assert_eq!(f.request("/api/spaces/family/connections/microsoft/access", "device-a", Some(json!(calendar))).await.0, 200);
    assert_eq!(f.channel_restarts(), 2, "less access lists fewer tools");
    assert_eq!(f.request("/api/spaces/family/connections/microsoft/disconnect", "device-a", Some(json!({}))).await.0, 200);
    assert_eq!(f.channel_restarts(), 3, "disconnecting takes them away");
}
