//! Google's account in a space: its icons and words, the Gmail ZeroClaw
//! already reads for the agent, and the Google Cloud Web client a space
//! brings when the gateway has none.
use super::*;
use account::{AccountCard, ClientSetupArgs, GuideStep, ProviderUi, open_button, scope_list};
use hub::{ClientSetup, Connections, GatewayGmail, GoogleAccess, GoogleService, PermissionGroup, ProviderAccess, ProviderStatus};

const CLOUD: &str = "https://console.cloud.google.com";

impl ProviderUi for GoogleAccess {
    const TITLE: &'static str = "Google Workspace";
    const CONSENT: &'static str = "https://accounts.google.com/o/oauth2/v2/auth?";
    const LIMITS: &'static str = "Gmail stays read-only: the agent can’t send or delete mail.";
    const ENDED: &'static str = "Google no longer lets this space in: the sign-in was removed from the Google account, or it ended after 7 days while the Google Cloud app is in Testing.";
    const REDIRECT_LABEL: &'static str = "Authorized redirect URI";

    fn icon(group: PermissionGroup<GoogleService>) -> Icon {
        match group {
            PermissionGroup::Service(GoogleService::Drive) => Icon::Folder,
            PermissionGroup::Service(GoogleService::Gmail) => Icon::Inbox,
            PermissionGroup::Service(GoogleService::Docs) => Icon::File,
            PermissionGroup::Service(GoogleService::Sheets) => Icon::Table,
            PermissionGroup::Service(GoogleService::Calendar) => Icon::Calendar,
            PermissionGroup::Account => Icon::Person,
            PermissionGroup::Other => Icon::Link,
        }
    }

    fn status(connections: &Connections) -> Option<ProviderStatus<Self>> {
        Some(connections.google_status())
    }

    fn client_setup(args: ClientSetupArgs<Self>) -> Element {
        rsx! { GoogleClientSetup { args } }
    }
}

/// The space's Google account in Space settings. While ZeroClaw's own
/// Gmail covers the space, Osom's sign-in shows once asked for.
#[component]
pub(super) fn GoogleCard(
    connections: Connections,
    space_id: String,
    gateway: Signal<Option<Live>>,
    busy: Signal<bool>,
    notice: Signal<Option<(String, Tone)>>,
    onchanged: EventHandler<()>,
    onescape: EventHandler<()>,
) -> Element {
    let mut another_account = use_signal(|| false);
    let google = connections.google_status();
    let gmail = connections.gateway_gmail;
    let offer = gmail.is_none() || google.available() || google.account.is_some() || google.detached || google.sign_in.is_some() || another_account();
    let label = gmail.is_some() && (google.available() || google.account.is_some());
    let another = gmail.is_some() && google.setup == Some(ClientSetup::NeedsWebClient) && !another_account() && google.sign_in.is_none();
    rsx! {
        AccountCard::<GoogleAccess> { status: google, space_id, gateway, busy, notice, offer,
            above: rsx! { if let Some(gmail) = gmail { GatewayGmailRow { gmail } } },
            between: rsx! {
                if label {
                    div { class: "type-control text-ink", "Permissions for Osom sign-in" }
                }
                if another {
                    div { Button { label: "Connect another Google account", text: "Connect another Google account", onclick: move |_| another_account.set(true) } }
                }
            },
            onchanged, onescape }
    }
}

/// How the space's Google stands: its own account, or else the Gmail
/// ZeroClaw already reads for its agent.
pub(super) fn standing(connections: &Connections) -> Standing {
    let google = connections.google_status();
    match &connections.gateway_gmail {
        Some(gmail) if google.account.is_none() && google.sign_in.is_none() && !google.detached => {
            let (email, word, status, tone) = gateway_gmail(gmail);
            Standing::new(word, tone, email.map_or(status.to_string(), |email| format!("{email} · {status}")))
        }
        _ => account::standing(&google),
    }
}

/// How the Gmail ZeroClaw reads for the agent stands: its address, a word
/// and a line for it, in a tone.
fn gateway_gmail(gmail: &GatewayGmail) -> (Option<&str>, &'static str, &'static str, Tone) {
    match gmail {
        GatewayGmail::Connected { email } => (Some(email), "Connected", "Connected through ZeroClaw", Tone::Ok),
        GatewayGmail::Configured { email } => (email.as_deref(), "Unverified", "Configured in ZeroClaw · account unverified", Tone::Warn),
        GatewayGmail::Unknown => (None, "Unknown", "Couldn’t check this agent’s Gmail access", Tone::Warn),
    }
}

#[component]
fn GatewayGmailRow(gmail: GatewayGmail) -> Element {
    let (account, _, status, tone) = gateway_gmail(&gmail);
    rsx! {
        div { id: "space-gateway-gmail", class: "flex flex-col gap-1",
            div { class: "flex flex-wrap items-center gap-1.5 type-ui text-ink",
                {Icon::Inbox.svg("w-4 h-4 flex-none text-muted")} "Gmail"
                if let Some(email) = account { span { class: "min-w-0 break-all", "{email}" } }
            }
            div { class: "min-w-0 [&>span]:whitespace-normal", Badge { text: status, tone } }
        }
    }
}

/// Creating the Google Cloud Web client this space signs in with: the
/// project, the APIs and the permissions (scopes) for the services ticked
/// above, the consent screen, and the client with Osom's redirect URI.
#[component]
fn GoogleCloudGuide(access: GoogleAccess, callback: String) -> Element {
    let apis = access.apis();
    let scopes = access.scope_names();
    let full_names = access.scopes().join(",");
    rsx! {
        ol { id: "space-google-guide", class: "m-0 p-0 list-none flex flex-col gap-4",
            GuideStep { number: 1, title: "Pick a Google Cloud project",
                p { class: "m-0 type-ui text-muted", "Create one for Osom, or use one you have. Later pages act on the project selected at the top of the console." }
                {open_button("Create a project", format!("{CLOUD}/projectcreate"))}
            }
            GuideStep { number: 2, title: "Turn on the APIs",
                if apis.is_empty() {
                    p { class: "m-0 type-ui text-muted", "Tick the Google services above first." }
                } else {
                    p { class: "m-0 type-ui text-muted", "Open each one and choose Enable." }
                    div { class: "flex flex-wrap gap-2",
                        for (name, id) in apis {
                            {
                                let url = format!("{CLOUD}/apis/library/{id}");
                                rsx! { Button { key: "{id}", label: format!("Enable the {name}"), text: name, icon: Icon::Open,
                                    onclick: move |_| margin_runtime::open_url(&url) } }
                            }
                        }
                    }
                }
            }
            GuideStep { number: 3, title: "Set up the consent screen",
                p { class: "m-0 type-ui text-muted",
                    "In Google Auth Platform, choose Get started. Name the app Osom, give your email, and pick External as the audience (Internal if your Google Workspace organization owns the account)."
                }
                {open_button("Open Google Auth Platform", format!("{CLOUD}/auth/overview"))}
                p { class: "m-0 type-ui text-muted", "Then, under Audience, add the Google account you will sign in with as a test user." }
                {open_button("Open Audience", format!("{CLOUD}/auth/audience"))}
            }
            GuideStep { number: 4, title: "Add the permissions Osom asks for",
                if !access.any() {
                    p { class: "m-0 type-ui text-muted", "Tick the Google services above first." }
                } else {
                    p { class: "m-0 type-ui text-muted", "Under Data Access, choose Add or remove scopes. Paste this list under Manually add scopes, add it, and save." }
                    {open_button("Open Data Access", format!("{CLOUD}/auth/scopes"))}
                    Rows { CopyLine { label: "Scopes for the services ticked above", value: full_names } }
                    {scope_list::<GoogleAccess>(scopes)}
                }
            }
            GuideStep { number: 5, title: "Create the Web client",
                p { class: "m-0 type-ui text-muted", "Under Clients, choose Create client and Web application. Add this address under Authorized redirect URIs, create the client, then download its JSON." }
                {open_button("Open Clients", format!("{CLOUD}/auth/clients"))}
                Rows { CopyLine { label: "Authorized redirect URI", value: callback } }
            }
            GuideStep { number: 6, title: "Give Osom the client",
                p { class: "m-0 type-ui text-muted", "Paste the downloaded JSON below. Osom keeps it for this space only." }
            }
        }
        Banner {
            id: "space-google-testing-note",
            text: "While the app's audience is in Testing, Google ends the sign-in after 7 days, and you sign in again. To keep it, choose Publish app under Audience. Google then shows an “unverified app” warning at sign-in: choose Advanced, then go on to Osom. It is your own app.",
            tone: Tone::Info,
        }
    }
}

/// The Web client the space brings: the guide, then its JSON, pasted or,
/// in a browser, chosen as a file.
#[component]
fn GoogleClientSetup(args: ClientSetupArgs<GoogleAccess>) -> Element {
    let ClientSetupArgs { access, mut client_json, callback, busy, onescape } = args;
    let mut paste = use_signal(|| !cfg!(target_arch = "wasm32"));
    rsx! {
        div { class: "type-control text-ink", "Create this space's Google client" }
        p { class: "m-0 type-ui text-muted",
            "This gateway has no Google client of its own, so this space brings one. It takes about five minutes in Google Cloud, once."
        }
        GoogleCloudGuide { access, callback }
        if paste() {
            label { r#for: "space-google-client", class: "type-hint text-muted", "Paste Web client JSON" }
            Field { id: "space-google-client", value: client_json, secret: true, disabled: busy, onescape }
            if cfg!(target_arch = "wasm32") {
                div { Button { label: "Choose a file instead", text: "Choose a file instead", variant: Variant::Ghost,
                    disabled: busy, onclick: move |_| { client_json.set(String::new()); paste.set(false); } } }
            }
        } else {
            {
                #[cfg(target_arch = "wasm32")]
                let picker = rsx! { GoogleClientFile { client_json, busy } };
                #[cfg(not(target_arch = "wasm32"))]
                let picker = rsx! {};
                picker
            }
            div { Button { label: "Paste JSON instead", text: "Paste JSON instead", variant: Variant::Ghost,
                disabled: busy, onclick: move |_| { client_json.set(String::new()); paste.set(true); } } }
        }
        p { class: "m-0 type-hint text-muted", "Choose your services above, then start sign-in. Osom saves this client privately for this space when you confirm the Google account." }
    }
}

#[cfg(target_arch = "wasm32")]
#[component]
fn GoogleClientFile(mut client_json: Signal<String>, busy: bool) -> Element {
    let mut error = use_signal(|| None::<String>);
    rsx! {
        label { class: "flex flex-col gap-1 type-hint text-muted", "Downloaded Web client"
            input {
                r#type: "file", accept: ".json,application/json", disabled: busy,
                class: "min-w-0 w-full text-ink file:mr-2 file:rounded-md file:border file:border-solid file:border-line file:bg-surface file:px-2.5 file:py-1.5 file:text-ink file:cursor-pointer",
                onchange: move |event| async move {
                    client_json.set(String::new());
                    error.set(None);
                    let Some(file) = event.files().into_iter().next() else { return };
                    if file.size() > 6144 {
                        error.set(Some("Choose a Google Web client JSON file of up to 6 KiB.".into()));
                        return;
                    }
                    match file.read_string().await {
                        Ok(text) => client_json.set(text),
                        Err(_) => error.set(Some("Could not read the file. Choose Paste JSON instead to enter its contents.".into())),
                    }
                }
            }
        }
        if let Some(message) = error() { Banner { text: message, tone: Tone::Warn } }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use hub::GoogleAccount;

    #[test]
    fn the_guide_names_the_apis_and_scopes_for_the_ticked_services() {
        use margin_editor::testing::{has, open, text};
        let doc = open(VirtualDom::new(|| {
            let access = GoogleAccess { docs: hub::Access::Write, gmail: true, ..Default::default() };
            rsx! { GoogleCloudGuide { access, callback: "https://home.example/_osom/google/callback" } }
        }));
        let guide = text(&doc, "space-google-guide");
        for wanted in ["Google Drive API", "Gmail API", "Google Docs API", "drive.metadata.readonly", "gmail.readonly", "documents", "Create and edit Docs", "https://home.example/_osom/google/callback"] {
            assert!(guide.contains(wanted), "{wanted} missing from the guide");
        }
        assert!(!guide.contains("Google Sheets API") && !guide.contains("spreadsheets"), "only what was ticked");
        assert!(text(&doc, "space-google-testing-note").contains("7 days"));
        assert!(has(&doc, "space-google-guide"));
    }

    fn permissions(account: GoogleAccount) -> dioxus_native::DioxusDocument {
        margin_editor::testing::open(VirtualDom::new_with_props(
            |account: GoogleAccount| {
                let gateway = use_signal(|| None::<Live>);
                rsx! { account::Permissions::<GoogleAccess> { gateway, space_id: "family", account, paused: false, can_sign_in: true, busy: false,
                    onchecked: |_| {}, onsignin: |_| {} } }
            },
            account,
        ))
    }

    #[test]
    fn the_permissions_say_what_google_granted_and_what_it_did_not() {
        use hub::Access::{Read, Write};
        use margin_editor::testing::{has, text};
        let doc = permissions(GoogleAccount {
            email: "family@example.test".into(),
            // Drive narrowed to reading in Osom after Google declined Docs.
            access: GoogleAccess { drive: Read, gmail: true, ..Default::default() },
            scopes: Some(GoogleAccess { drive: Write, gmail: true, ..Default::default() }.scopes()),
            requested: Some(GoogleAccess { drive: Write, gmail: true, docs: Write, ..Default::default() }),
        });
        let shown = text(&doc, "space-google-permissions");
        for wanted in [
            "Gmail", "Search and read Gmail, without sending", "gmail.readonly", "Granted",
            "Google Drive", "drive.file", "Turned off",
            "Google Docs", "Create and edit Docs", "Not granted", "ask Google again",
        ] {
            assert!(shown.contains(wanted), "{wanted} missing from {shown}");
        }
        assert!(has(&doc, "space-google-ask-again") && has(&doc, "space-google-check"));

        let older = permissions(GoogleAccount {
            email: "family@example.test".into(),
            access: GoogleAccess { gmail: true, ..Default::default() },
            scopes: None,
            requested: None,
        });
        let shown = text(&older, "space-google-permissions");
        assert!(shown.contains("gmail.readonly") && shown.contains("didn't keep Google's answer"), "{shown}");
        assert!(!shown.contains("Not granted") && !has(&older, "space-google-ask-again"));
    }
}
