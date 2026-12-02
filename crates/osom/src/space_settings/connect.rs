//! A new space's Google sign-in, as the new-space wizard runs it, for a
//! space with no account yet. Its Telegram bot uses the bot guide of Space
//! settings (`TelegramOnboarding`).
use super::*;
use hub::Connections;

enum Google {
    Start(GoogleAccess, Option<GoogleSetup>),
    /// Connect the account Google returned, with the access it granted.
    Confirm(String, GoogleAccess),
}

/// Google sign-in for a space with no Google account yet: what the agent
/// may use, the space's own Google Cloud client when the gateway has none,
/// then Google's consent screen and the account to confirm. Calls
/// `onconnected` with the account once the gateway reports it.
#[component]
pub(crate) fn ConnectGoogle(
    gateway: Signal<Option<Live>>,
    space: SpaceInfo,
    mut busy: Signal<bool>,
    onconnected: EventHandler<String>,
    onescape: EventHandler<()>,
) -> Element {
    let id = use_hook(|| space.id.clone());
    let resource_id = id.clone();
    let mut status = use_resource(move || {
        let live = gateway();
        let id = resource_id.clone();
        async move {
            live.ok_or("Connect to the gateway to set up Google.")?
                .zc
                .space_connections(&id)
                .await
        }
    });
    let mut access = use_signal(GoogleAccess::default);
    let client_json = use_signal(String::new);
    let mut initialized = use_signal(|| false);
    let mut reported = use_signal(|| false);
    use_effect(move || {
        let Some(Ok(data)) = status.read().as_ref().cloned() else { return };
        if !*initialized.peek() {
            let pending = data.sign_in.as_ref().and_then(sign_in_access);
            if let Some(pending) = pending.or(data.choices.google.any().then_some(data.choices.google)) {
                access.set(pending);
            }
            initialized.set(true);
        }
        if let Some(account) = data.google.filter(|_| !data.google_detached)
            && !*reported.peek()
        {
            reported.set(true);
            onconnected.call(account.email);
        }
    });
    let notice = use_signal(|| None::<String>);
    let act = use_callback(move |step: Google| {
        if *busy.peek() {
            return;
        }
        let Some(live) = gateway.peek().clone() else { return };
        let id = id.clone();
        let client = client_json.peek().clone();
        let job = async move {
            match step {
                Google::Start(permissions, setup) => start_google(&live, &id, permissions, setup, client).await,
                Google::Confirm(ticket, granted) => live.zc.confirm_google(&id, &ticket).await.map(|_| access.set(granted)),
            }
        };
        act(busy, notice, job, move || status.restart());
    });
    let data = status.read().clone();
    let content = match data {
        None => rsx! { div { role: "status", class: PAGE_META, "Checking the gateway’s Google setup…" } },
        Some(Err(e)) => rsx! {
            Banner { text: e, tone: Tone::Alert,
                actions: rsx! { Button { label: "Try again", onclick: move |_| status.restart() } } }
        },
        Some(Ok(Connections { google: Some(account), google_detached: false, .. })) => rsx! {
            Banner { id: "new-space-google-connected", tone: Tone::Info,
                text: format!("{} is connected: {}. Open a new chat with the agent to use it.", account.email, summary(account.access)) }
        },
        Some(Ok(data)) => {
            let chosen = access();
            let flow_matches = data.sign_in.as_ref().is_some_and(|flow| sign_in_for(flow, chosen));
            let can_start = chosen.any()
                && (data.google_available
                    || (data.google_setup == Some(GoogleSetup::NeedsWebClient) && !client_json.read().trim().is_empty()));
            let setup = data.google_setup;
            rsx! {
                GoogleChoices { access, services: data.known_google_services(), disabled: busy() }
                if !data.google_available && !flow_matches {
                    GoogleClientSetup { setup: data.google_setup, access: chosen, client_json,
                        callback: gateway().map(|live| live.zc.google_callback_url()).unwrap_or_default(),
                        busy: busy(), onretry: move |_| status.restart(), onescape }
                }
                match data.sign_in.clone().filter(|_| flow_matches) {
                    Some(GoogleSignIn::Waiting { url, .. }) => rsx! {
                        PendingGoogle { space: space.id.clone(), url, gateway, reload: move |_| status.restart() }
                    },
                    Some(GoogleSignIn::Checking) => rsx! {
                        PendingGoogle { space: space.id.clone(), gateway, reload: move |_| status.restart() }
                    },
                    Some(GoogleSignIn::Ready { account, ticket, requested }) => {
                        let requested = asked(requested, account.access);
                        let granted = account.access;
                        if granted != requested {
                            rsx! {
                                GooglePartial { email: account.email, requested, granted, busy: busy(),
                                    onkeep: move |_| act.call(Google::Confirm(ticket.clone(), granted)),
                                    onagain: move |_| act.call(Google::Start(requested, setup)) }
                            }
                        } else {
                            rsx! {
                                div { class: "flex flex-col gap-2",
                                    div { class: PAGE_META, "Google allowed {summary(granted)}." }
                                    div { Button { id: "new-space-google-confirm", label: format!("Connect {}", account.email), text: format!("Connect {}", account.email),
                                        class: "h-auto min-h-8 max-w-full py-1.5 [&>.tool-caption]:min-w-0 [&>.tool-caption]:whitespace-normal [&>.tool-caption]:break-all",
                                        variant: Variant::Primary, disabled: busy(),
                                        onclick: move |_| act.call(Google::Confirm(ticket.clone(), granted)) } }
                                }
                            }
                        }
                    }
                    _ => rsx! {},
                }
                if let Some(GoogleSignIn::Failed { message }) = &data.sign_in {
                    Banner { text: message.clone(), tone: Tone::Warn }
                }
                if !flow_matches {
                    div { class: "flex flex-wrap items-center gap-2",
                        Button { id: "new-space-google-start", label: "Sign in with Google", text: "Sign in with Google", icon: Icon::Open,
                            variant: Variant::Primary, disabled: busy() || !can_start,
                            onclick: move |_| act.call(Google::Start(access(), setup)) }
                        if !chosen.any() {
                            span { class: "type-hint text-muted", "Tick what the agent may use first." }
                        }
                    }
                }
            }
        }
    };
    rsx! {
        div { id: "new-space-google", class: "flex flex-col gap-3",
            {content}
            // Under the buttons that failed, where the person is looking.
            if let Some(message) = notice() { Banner { id: "new-space-google-error", text: message, tone: Tone::Alert } }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::test_support::serve;
    use margin_editor::testing::{has, open, render, settle};
    use std::sync::Arc;
    use std::time::Duration;

    #[component]
    fn Host(url: String) -> Element {
        let gateway = use_signal(|| {
            Some(Live {
                endpoints: hub::Endpoints::new("", &url, ""),
                space: None,
                zc: Arc::new(hub::ZeroClaw::new(&url, Some("test-token".into()))),
            })
        });
        let busy = use_signal(|| false);
        let space = SpaceInfo { id: "family".into(), agent: "family".into(), enabled: true, ..Default::default() };
        rsx! { ConnectGoogle { gateway, space, busy, onconnected: |_| {}, onescape: |_| {} } }
    }

    /// The services the Google step offers when the gateway's connections
    /// end with `services` (more JSON fields, or none).
    fn offered(services: &'static str) -> Vec<GoogleService> {
        let gateway = serve(move |_, _, _| {
            ("200 OK", format!(r#"{{"telegram":[],"choices":{{}},"google_available":true,"google":null,"sign_in":null{services}}}"#))
        });
        let mut doc = open(VirtualDom::new_with_props(Host, HostProps { url: gateway.url.clone() }));
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-google-choices"));
        render(&mut doc);
        GoogleService::ALL.into_iter().filter(|s| has(&doc, &format!("space-read-{s:?}"))).collect()
    }

    /// A gateway refuses access to a service it doesn't know (HTTP 422), so
    /// one from before Calendar is never asked for it.
    #[test]
    fn the_google_step_offers_only_the_services_the_gateway_knows() {
        assert_eq!(offered(""), GoogleService::UNLISTED, "a gateway that doesn't list them");
        assert_eq!(offered(r#","google_services":["drive","gmail","docs","sheets","calendar"]"#), GoogleService::ALL);
    }
}
