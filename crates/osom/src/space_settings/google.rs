use super::*;
use hub::{GoogleAccess, GoogleAccount, GoogleService, PermissionGroup, ScopeState, google_scope_purpose};

const CLOUD: &str = "https://console.cloud.google.com";

fn service_icon(group: PermissionGroup) -> Icon {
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

fn state_badge(state: ScopeState) -> (&'static str, Tone) {
    match state {
        ScopeState::Granted => ("Granted", Tone::Ok),
        ScopeState::Unused => ("Turned off", Tone::Neutral),
        ScopeState::Declined => ("Not granted", Tone::Warn),
    }
}

/// What Google granted the space's connected account, by service, in plain
/// words with each scope's name (its full name on hover). The gateway keeps
/// Google's answer from the sign-in; an account connected before it did is
/// checked with Google once, on opening.
#[component]
pub(super) fn GooglePermissions(
    gateway: Signal<Option<Live>>,
    space_id: String,
    account: GoogleAccount,
    /// Google access is paused: list what was saved, without asking Google.
    paused: bool,
    /// The gateway has a client to sign in with.
    can_sign_in: bool,
    busy: bool,
    onchecked: EventHandler<()>,
    /// Sign in again with this access.
    onsignin: EventHandler<GoogleAccess>,
) -> Element {
    let checking = use_signal(|| false);
    let failed = use_signal(|| None::<String>);
    let check = use_callback(move |()| {
        let Some(live) = gateway.peek().clone() else { return };
        let id = space_id.clone();
        act(checking, failed, async move { live.zc.check_google(&id).await.map(|_| ()) }, move || onchecked.call(()));
    });
    let unknown = account.scopes.is_none() && !paused;
    use_effect(move || {
        if unknown {
            check.call(());
        }
    });
    let ended = account.scopes.as_ref().is_some_and(Vec::is_empty);
    let missing = account.ask_again().filter(|_| !paused);
    let busy = busy || checking();
    rsx! {
        div { id: "space-google-permissions", class: "flex flex-col gap-1",
            div { class: "flex flex-wrap items-center justify-between gap-x-2",
                span { class: "text-faint type-label uppercase", "Permissions" }
                if !paused {
                    Button { id: "space-google-check", label: "Check permissions with Google",
                        text: if checking() { "Checking…" } else { "Check with Google" }, icon: Icon::Refresh,
                        variant: Variant::Ghost, disabled: busy || gateway().is_none(), onclick: move |_| check.call(()) }
                }
            }
            Rows {
                for (service, items) in account.permissions() {
                    Row { key: "{service:?}", title: service.label(), leading: service_icon(service).svg("w-4 h-4 mt-0.5 flex-none text-muted"),
                        for permission in items {
                            {
                                let (badge, tone) = state_badge(permission.state);
                                rsx! {
                                    div { key: "{permission.scope}", title: "{permission.scope}", class: "flex items-start gap-2 min-w-0",
                                        div { class: "flex-1 min-w-0 flex flex-wrap items-baseline gap-x-2",
                                            span { class: "min-w-0 type-ui text-ink", "{permission.purpose()}" }
                                            span { class: "min-w-0 type-mono-ui text-faint break-all", "{permission.name()}" }
                                        }
                                        span { class: "flex-none pt-px", Badge { text: badge, tone } }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if checking() {
                div { role: "status", class: PAGE_META, "Asking Google which permissions it granted…" }
            } else if let Some(error) = failed() {
                Banner { text: format!("Couldn't check with Google. {error}"), tone: Tone::Warn }
            } else if unknown {
                div { class: PAGE_META, "Osom didn't keep Google's answer for this sign-in, so this lists only what the space uses." }
            }
            if let Some(again) = missing {
                Banner {
                    id: "space-google-missing",
                    text: if ended {
                        "Google no longer lets this space in: the sign-in was removed from the Google account, or it ended after 7 days while the Google Cloud app is in Testing."
                    } else {
                        "Google hasn't granted what's marked Not granted. To add it, ask Google again and leave it ticked on Google's screen."
                    },
                    tone: Tone::Warn,
                    actions: can_sign_in.then(|| rsx! {
                        Button { id: "space-google-ask-again", label: if ended { "Sign in to Google again" } else { "Ask Google again" },
                            text: if ended { "Sign in again" } else { "Ask Google again" }, disabled: busy, onclick: move |_| onsignin.call(again) }
                    }),
                }
            }
        }
    }
}

/// One numbered step of a guide: its number, what to do, and the links and
/// values it needs.
#[component]
fn GuideStep(number: usize, title: String, children: Element) -> Element {
    rsx! {
        li { class: "flex gap-3 min-w-0",
            span { class: "flex-none pt-px", Badge { text: number.to_string(), tone: Tone::Accent } }
            div { class: "min-w-0 flex-1 flex flex-col gap-1.5",
                div { class: "type-control text-ink", "{title}" }
                {children}
            }
        }
    }
}

fn open_button(label: &'static str, url: String) -> Element {
    rsx! { div { Button { label, text: label, icon: Icon::Open, onclick: move |_| margin_runtime::open_url(&url) } } }
}

/// Creating the Google Cloud Web client this space signs in with: the
/// project, the APIs and the permissions (scopes) for the services ticked
/// above, the consent screen, and the client with Osom's redirect URI.
#[component]
fn GoogleCloudGuide(access: GoogleAccess, callback: String) -> Element {
    let apis = access.apis();
    let scopes = access.scope_names();
    let scope_list = access.scopes().join(",");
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
                    Rows { CopyLine { label: "Scopes for the services ticked above", value: scope_list } }
                    div { class: "flex flex-col gap-0.5",
                        for name in scopes {
                            div { key: "{name}", class: "flex flex-wrap gap-x-2 type-hint",
                                span { class: "font-mono text-ink", "{name}" }
                                span { class: "text-muted", "{google_scope_purpose(name)}" }
                            }
                        }
                    }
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

#[component]
pub(super) fn GoogleClientSetup(
    setup: Option<GoogleSetup>,
    access: GoogleAccess,
    mut client_json: Signal<String>,
    callback: String,
    busy: bool,
    onretry: EventHandler<()>,
    onescape: EventHandler<()>,
) -> Element {
    let mut paste = use_signal(|| !cfg!(target_arch = "wasm32"));
    rsx! {
        div { class: "pt-2 flex flex-col gap-3",
            match setup {
                Some(GoogleSetup::NeedsWebClient) => rsx! {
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
                },
                Some(GoogleSetup::InvalidGatewayClient) => rsx! {
                    p { class: "m-0 type-ui text-muted", "The gateway could not load its configured Web OAuth client. Check google_client_file in the Osom server settings and its registered redirect URI." }
                    CopyLine { label: "Authorized redirect URI", value: callback }
                },
                Some(GoogleSetup::McpDisabled) => rsx! {
                    p { class: "m-0 type-ui text-muted", "MCP is disabled in ZeroClaw. Enable it in the gateway settings so this agent can use its own Google tools." }
                },
                _ => rsx! { p { class: "m-0 type-ui text-muted", "This gateway cannot start Google sign-in. Update osom-server to see its setup options here." } },
            }
            div { Button { label: "Recheck Google setup", text: "Recheck gateway setup", variant: Variant::Ghost, disabled: busy, onclick: move |_| onretry.call(()) } }
        }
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
                rsx! { GooglePermissions { gateway, space_id: "family", account, paused: false, can_sign_in: true, busy: false,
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
