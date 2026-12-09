//! A new space's account, as the new-space wizard connects it, for a space
//! with none yet: Google, or Microsoft 365 when the gateway offers it. Its
//! Telegram bot uses the bot guide of Space settings (`TelegramOnboarding`).
use super::*;
use account::{Choices, ClientSetupArgs, ClientSetupFrame, Partial, Pending, can_start, initial, start};
use hub::{Connections, ProviderStatus, SignIn, asked};

/// The provider the wizard connects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Provider {
    Google,
    Microsoft,
}

/// The account the wizard connected: its provider's key, and its email.
pub(crate) type Connected = (&'static str, String);

/// The accounts step of the new-space wizard: Google, or Microsoft 365 when
/// the gateway offers it, then that provider's sign-in. Calls `onconnected`
/// once the gateway reports an account.
#[component]
pub(crate) fn ConnectAccount(
    gateway: Signal<Option<Live>>,
    space: SpaceInfo,
    busy: Signal<bool>,
    onconnected: EventHandler<Connected>,
    onescape: EventHandler<()>,
) -> Element {
    let id = use_hook(|| space.id.clone());
    // One read of the space's connections for both providers: choosing
    // the other asks the gateway nothing.
    let connections = use_resource(move || {
        let live = gateway();
        let id = id.clone();
        async move { live.ok_or("Connect to the gateway to set up an account.")?.zc.space_connections(&id).await }
    });
    let mut provider = use_signal(|| Provider::Google);
    let microsoft = matches!(&*connections.read(), Some(Ok(c)) if c.microsoft.is_some());
    rsx! {
        if microsoft {
            div { role: "radiogroup", aria_label: "Which account", class: "flex flex-col gap-2",
                ui::Choice { id: "new-space-google-account", label: "Google", icon: Icon::Link, selected: provider() == Provider::Google,
                    hint: "Drive, Gmail, Docs, Sheets and Calendar.".to_string(),
                    onclick: move |_| provider.set(Provider::Google) }
                ui::Choice { id: "new-space-microsoft-account", label: "Microsoft 365", icon: Icon::Inbox, selected: provider() == Provider::Microsoft,
                    hint: "Outlook mail and calendar, with a work or school account.".to_string(),
                    onclick: move |_| provider.set(Provider::Microsoft) }
            }
        }
        match provider() {
            Provider::Google => rsx! { Connect::<GoogleAccess> { connections, gateway, space: space.clone(), busy, onconnected, onescape } },
            Provider::Microsoft => rsx! { Connect::<MicrosoftAccess> { connections, gateway, space: space.clone(), busy, onconnected, onescape } },
        }
    }
}

enum Job<A> {
    Start(A),
    /// Connect the account the provider returned, with the access it granted.
    Confirm(String, A),
}

/// `A`'s part of the space's `connections`.
fn provider_status<A: ProviderUi>(connections: &Result<Connections, String>) -> Result<ProviderStatus<A>, String> {
    let connections = connections.as_ref().map_err(Clone::clone)?;
    A::status(connections).ok_or_else(|| format!("This gateway can't connect {}. Update osom-server.", A::TITLE))
}

/// Sign-in for a space with no account with `A` yet: what the agent may
/// use, the space's own client when the gateway has none, then the
/// provider's consent screen and the account to confirm.
#[component]
fn Connect<A: ProviderUi>(
    #[props(default)] provider: std::marker::PhantomData<A>,
    /// The space's connections, read again after each change.
    mut connections: Resource<Result<Connections, String>>,
    gateway: Signal<Option<Live>>,
    space: SpaceInfo,
    mut busy: Signal<bool>,
    onconnected: EventHandler<Connected>,
    onescape: EventHandler<()>,
) -> Element {
    let id = use_hook(|| space.id.clone());
    let mut access = use_signal(A::default);
    let client_json = use_signal(String::new);
    let mut initialized = use_signal(|| false);
    let mut reported = use_signal(|| false);
    use_effect(move || {
        let Some(Ok(data)) = connections.read().as_ref().map(provider_status::<A>) else { return };
        if !*initialized.peek() {
            access.set(initial(&data));
            initialized.set(true);
        }
        if let Some(account) = data.connected()
            && !*reported.peek()
        {
            reported.set(true);
            onconnected.call((A::KEY, account.email.clone()));
        }
    });
    let notice = use_signal(|| None::<String>);
    let run = use_callback(move |job: Job<A>| {
        if *busy.peek() {
            return;
        }
        let Some(live) = gateway.peek().clone() else { return };
        let Some(Ok(status)) = connections.peek().as_ref().map(provider_status::<A>) else { return };
        let id = id.clone();
        let client = client_json.peek().clone();
        let job = async move {
            match job {
                Job::Start(permissions) => start(&live, &id, permissions, &status, client).await,
                Job::Confirm(ticket, granted) => live.zc.confirm_sign_in::<A>(&id, &ticket).await.map(|_| access.set(granted)),
            }
        };
        act(busy, notice, job, move || connections.restart());
    });
    let (key, name) = (A::KEY, A::NAME);
    let data = connections.read().as_ref().map(provider_status::<A>);
    let content = match data {
        None => rsx! { div { role: "status", class: PAGE_META, "Checking the gateway’s {name} setup…" } },
        Some(Err(e)) => rsx! {
            Banner { text: e, tone: Tone::Alert,
                actions: rsx! { Button { label: "Try again", onclick: move |_| connections.restart() } } }
        },
        Some(Ok(ProviderStatus { account: Some(account), detached: false, .. })) => rsx! {
            Banner { id: "new-space-{key}-connected", tone: Tone::Info,
                text: format!("{} is connected: {}. Open a new chat with the agent to use it.", account.email, summary(account.access)) }
        },
        Some(Ok(data)) => {
            let chosen = access();
            let flow_matches = data.sign_in.as_ref().is_some_and(|flow| flow.is_for(chosen));
            rsx! {
                Choices::<A> { access, services: data.known_services(), disabled: busy() }
                if !data.available() && !flow_matches {
                    ClientSetupFrame::<A> { setup: data.setup,
                        args: ClientSetupArgs { access: chosen, client_json, busy: busy(), onescape,
                            callback: gateway().map(|live| live.zc.callback_url::<A>()).unwrap_or_default() },
                        onretry: move |_| connections.restart() }
                }
                match data.sign_in.clone().filter(|_| flow_matches) {
                    Some(SignIn::Waiting { url, .. }) => rsx! {
                        Pending::<A> { space: space.id.clone(), url, gateway, reload: move |_| connections.restart() }
                    },
                    Some(SignIn::Checking) => rsx! {
                        Pending::<A> { space: space.id.clone(), gateway, reload: move |_| connections.restart() }
                    },
                    Some(SignIn::Ready { account, ticket, requested }) => {
                        let requested = asked(requested, account.access);
                        let granted = account.access;
                        if granted != requested {
                            rsx! {
                                Partial::<A> { email: account.email, requested, granted, busy: busy(),
                                    onkeep: move |_| run.call(Job::Confirm(ticket.clone(), granted)),
                                    onagain: move |_| run.call(Job::Start(requested)) }
                            }
                        } else {
                            rsx! {
                                div { class: "flex flex-col gap-2",
                                    div { class: PAGE_META, "{name} allowed {summary(granted)}." }
                                    div { Button { id: "new-space-{key}-confirm", label: format!("Connect {}", account.email), text: format!("Connect {}", account.email),
                                        class: "h-auto min-h-8 max-w-full py-1.5 [&>.tool-caption]:min-w-0 [&>.tool-caption]:whitespace-normal [&>.tool-caption]:break-all",
                                        variant: Variant::Primary, disabled: busy(),
                                        onclick: move |_| run.call(Job::Confirm(ticket.clone(), granted)) } }
                                }
                            }
                        }
                    }
                    _ => rsx! {},
                }
                if let Some(SignIn::Failed { message }) = &data.sign_in {
                    Banner { text: message.clone(), tone: Tone::Warn }
                }
                if !flow_matches {
                    div { class: "flex flex-wrap items-center gap-2",
                        Button { id: "new-space-{key}-start", label: format!("Sign in with {name}"), text: format!("Sign in with {name}"), icon: Icon::Open,
                            variant: Variant::Primary, disabled: busy() || !can_start(&data, chosen, &client_json.read()),
                            onclick: move |_| run.call(Job::Start(access())) }
                        if !chosen.any() {
                            span { class: "type-hint text-muted", "Tick what the agent may use first." }
                        }
                    }
                }
            }
        }
    };
    rsx! {
        div { id: "new-space-{key}", class: "flex flex-col gap-3",
            {content}
            // Under the buttons that failed, where the person is looking.
            if let Some(message) = notice() { Banner { id: "new-space-{key}-error", text: message, tone: Tone::Alert } }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::test_support::{Server, serve};
    use hub::{GoogleService, MicrosoftService};
    use margin_editor::testing::{has, open, render, settle, tap};
    use std::sync::Arc;
    use std::time::Duration;

    #[component]
    fn Host(url: String) -> Element {
        let gateway = use_signal(|| {
            Some(Live::of(hub::Endpoints::new("", &url, ""), None, Arc::new(hub::ZeroClaw::new(&url, Some("test-token".into())))))
        });
        let busy = use_signal(|| false);
        let space = SpaceInfo { id: "family".into(), agent: "family".into(), enabled: true, ..Default::default() };
        rsx! { ConnectAccount { gateway, space, busy, onconnected: |_| {}, onescape: |_| {} } }
    }

    /// The step, with the gateway that answers `connections`.
    fn wizard(connections: String) -> (Server, dioxus_native::DioxusDocument) {
        let gateway = serve(move |_, _, _| ("200 OK", connections.clone()));
        let mut doc = open(VirtualDom::new_with_props(Host, HostProps { url: gateway.url.clone() }));
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-google-choices"));
        render(&mut doc);
        (gateway, doc)
    }

    /// The services the Google step offers when the gateway's connections
    /// end with `services` (more JSON fields, or none).
    fn offered(services: &'static str) -> Vec<GoogleService> {
        let (_gateway, doc) = wizard(format!(r#"{{"telegram":[],"choices":{{}},"google_available":true,"google":null,"sign_in":null{services}}}"#));
        GoogleService::ALL.into_iter().filter(|s| has(&doc, &format!("space-google-read-{s:?}"))).collect()
    }

    /// A gateway refuses access to a service it doesn't know (HTTP 422), so
    /// one from before Calendar is never asked for it.
    #[test]
    fn the_google_step_offers_only_the_services_the_gateway_knows() {
        assert_eq!(offered(""), GoogleService::UNLISTED, "a gateway that doesn't list them");
        assert_eq!(offered(r#","google_services":["drive","gmail","docs","sheets","calendar"]"#), GoogleService::ALL);
    }

    /// Microsoft 365 is a choice only when the gateway offers it, and then
    /// asks for the three fields of the space's own app registration.
    #[test]
    fn microsoft_365_is_offered_when_the_gateway_has_it() {
        let (_older, older) = wizard(r#"{"telegram":[],"choices":{},"google_available":true,"google":null,"sign_in":null}"#.into());
        assert!(!has(&older, "new-space-microsoft-account"), "a gateway from before Microsoft");

        let (_gateway, mut doc) = wizard(
            r#"{"telegram":[],"choices":{},"google_available":true,"google":null,"sign_in":null,
                "microsoft":{"setup":"needs_web_client","services":["mail","calendar"]}}"#
                .into(),
        );
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "new-space-microsoft-account"));
        tap(&mut doc, "new-space-microsoft-account");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-microsoft-choices"));
        render(&mut doc);
        for service in [MicrosoftService::Mail, MicrosoftService::Calendar] {
            assert!(has(&doc, &format!("space-microsoft-read-{service:?}")), "{service:?}");
        }
        assert!(has(&doc, "space-microsoft-write-Calendar") && !has(&doc, "space-microsoft-write-Mail"), "mail stays read-only");
        for field in ["space-microsoft-client-id", "space-microsoft-tenant", "space-microsoft-secret"] {
            assert!(has(&doc, field), "{field}");
        }
        assert!(!has(&doc, "space-google-choices"));
    }
}
