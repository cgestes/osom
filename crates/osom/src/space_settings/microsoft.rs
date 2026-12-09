//! Microsoft 365's account in a space: its icons and words, and the
//! Microsoft Entra app registration a space brings when the gateway has
//! none. Work and school accounts only: Outlook mail and calendar.
use super::*;
use account::{ClientSetupArgs, GuideStep, ProviderUi, open_button, scope_list};
use hub::{Connections, MicrosoftAccess, MicrosoftService, PermissionGroup, ProviderAccess, ProviderStatus};

const ENTRA: &str = "https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade";

impl ProviderUi for MicrosoftAccess {
    const TITLE: &'static str = "Microsoft 365";
    const CONSENT: &'static str = "https://login.microsoftonline.com/";
    const LIMITS: &'static str = "Outlook mail stays read-only: the agent can’t send or delete mail. It changes only events without guests, so Outlook never emails anyone.";
    const ENDED: &'static str = "Microsoft no longer lets this space in: the sign-in was revoked, the app's client secret expired, or an administrator removed Osom's access.";
    const REDIRECT_LABEL: &'static str = "Redirect URI (Web)";

    fn icon(group: PermissionGroup<MicrosoftService>) -> Icon {
        match group {
            PermissionGroup::Service(MicrosoftService::Mail) => Icon::Inbox,
            PermissionGroup::Service(MicrosoftService::Calendar) => Icon::Calendar,
            PermissionGroup::Account => Icon::Person,
            PermissionGroup::Other => Icon::Link,
        }
    }

    fn status(connections: &Connections) -> Option<ProviderStatus<Self>> {
        connections.microsoft.clone()
    }

    fn client_setup(args: ClientSetupArgs<Self>) -> Element {
        rsx! { MicrosoftClientSetup { args } }
    }
}

/// Registering the Microsoft Entra app this space signs in with: the
/// registration with Osom's redirect URI, its IDs, a client secret, and the
/// Microsoft Graph permissions for the services ticked above.
#[component]
fn EntraGuide(access: MicrosoftAccess, callback: String) -> Element {
    let scopes = access.scope_names();
    rsx! {
        ol { id: "space-microsoft-guide", class: "m-0 p-0 list-none flex flex-col gap-4",
            GuideStep { number: 1, title: "Register an app in Microsoft Entra",
                p { class: "m-0 type-ui text-muted",
                    "Sign in with your work account. Under App registrations, choose New registration. Name it Osom and keep Accounts in this organizational directory only. Under Redirect URI, pick Web, paste this address, then choose Register."
                }
                {open_button("Open App registrations", ENTRA.to_string())}
                Rows { CopyLine { label: MicrosoftAccess::REDIRECT_LABEL, value: callback } }
                p { class: "m-0 type-hint text-muted", "If Entra doesn't let you register apps, ask your IT administrator to register it for you." }
            }
            GuideStep { number: 2, title: "Copy its IDs",
                p { class: "m-0 type-ui text-muted", "On the app's Overview, copy the Application (client) ID and the Directory (tenant) ID into the fields below." }
            }
            GuideStep { number: 3, title: "Add a client secret",
                p { class: "m-0 type-ui text-muted",
                    "Under Certificates & secrets, choose New client secret, pick when it expires (24 months at most) and add it. Copy its Value at once, not its Secret ID: Entra shows it only once."
                }
            }
            GuideStep { number: 4, title: "Add the permissions Osom asks for",
                if !access.any() {
                    p { class: "m-0 type-ui text-muted", "Tick the Microsoft services above first." }
                } else {
                    p { class: "m-0 type-ui text-muted", "Under API permissions, choose Add a permission, then Microsoft Graph and Delegated permissions. Add each of these." }
                    {scope_list::<MicrosoftAccess>(scopes)}
                }
            }
            GuideStep { number: 5, title: "Give Osom the app",
                p { class: "m-0 type-ui text-muted", "Fill in the three fields below. Osom keeps them for this space only." }
            }
        }
        Banner {
            id: "space-microsoft-admin-note",
            text: "Many organizations let only an administrator allow an app to read mail. If Microsoft asks for an administrator's approval at sign-in, ask one to choose Grant admin consent under the app's API permissions. When the secret expires, add a new one and sign in again here.",
            tone: Tone::Info,
        }
    }
}

/// The app the space brings: the guide, then the three values Entra shows.
#[component]
fn MicrosoftClientSetup(args: ClientSetupArgs<MicrosoftAccess>) -> Element {
    let ClientSetupArgs { access, mut client_json, callback, busy, onescape } = args;
    let client_id = use_signal(String::new);
    let tenant = use_signal(String::new);
    let secret = use_signal(String::new);
    use_effect(move || {
        let app = hub::microsoft_app(&client_id(), &tenant(), &secret()).unwrap_or_default();
        // Set only on a change: whatever reads the client draws again.
        if *client_json.peek() != app {
            client_json.set(app);
        }
    });
    let field = |id: &'static str, label: &'static str, value: Signal<String>, secret: bool| rsx! {
        label { r#for: id, class: "type-hint text-muted", "{label}" }
        Field { id, value, mono: true, secret, disabled: busy, onescape }
    };
    rsx! {
        div { class: "type-control text-ink", "Register this space's Microsoft app" }
        p { class: "m-0 type-ui text-muted",
            "This gateway has no Microsoft app of its own, so this space brings one. It takes about five minutes in Microsoft Entra, once."
        }
        EntraGuide { access, callback }
        div { id: "space-microsoft-client", class: "flex flex-col gap-1.5",
            {field("space-microsoft-client-id", "Application (client) ID", client_id, false)}
            {field("space-microsoft-tenant", "Directory (tenant) ID", tenant, false)}
            {field("space-microsoft-secret", "Client secret Value", secret, true)}
        }
        p { class: "m-0 type-hint text-muted", "Choose your services above, then start sign-in. Osom saves this app privately for this space when you confirm the Microsoft account." }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn the_guide_names_the_graph_permissions_for_the_ticked_services() {
        use margin_editor::testing::{open, text};
        let doc = open(VirtualDom::new(|| {
            let access = MicrosoftAccess { mail: true, calendar: hub::Access::Write };
            rsx! { EntraGuide { access, callback: "https://home.example/_osom/microsoft/callback" } }
        }));
        let guide = text(&doc, "space-microsoft-guide");
        for wanted in ["User.Read", "offline_access", "Mail.Read", "Calendars.ReadWrite", "Create, edit and delete events", "https://home.example/_osom/microsoft/callback", "Secret ID"] {
            assert!(guide.contains(wanted), "{wanted} missing from the guide");
        }
        assert!(!guide.contains("Calendars.Read "), "editing asks only for ReadWrite");
        assert!(text(&doc, "space-microsoft-admin-note").contains("admin consent"));
    }
}
