//! A new space's first connections, as the new-space wizard runs them: the
//! Telegram bot guide, and Google sign-in for a space with no account yet.
use super::*;
use hub::Connections;

/// The Telegram bot guide for a space that has no bot yet, from BotFather
/// to the first Start.
#[component]
pub(crate) fn ConnectTelegram(
    gateway: Signal<Option<Live>>,
    space: SpaceInfo,
    busy: Signal<bool>,
    onconnected: EventHandler<()>,
    onclose: EventHandler<Option<String>>,
) -> Element {
    rsx! { TelegramOnboarding { gateway, space, busy, entry: BotEntry::New, onconnected, onclose } }
}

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
            let pending = match &data.sign_in {
                Some(GoogleSignIn::Waiting { access, .. }) => Some(*access),
                Some(GoogleSignIn::Ready { requested, account, .. }) => Some(asked(*requested, account.access)),
                _ => None,
            };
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
    let mut notice = use_signal(|| None::<String>);
    let act = use_callback(move |step: Google| {
        if *busy.peek() {
            return;
        }
        let Some(live) = gateway.peek().clone() else { return };
        let id = id.clone();
        busy.set(true);
        notice.set(None);
        spawn(async move {
            let result = match step {
                Google::Start(permissions, setup) => {
                    let client = (setup == Some(GoogleSetup::NeedsWebClient))
                        .then(|| client_json.peek().trim().to_owned());
                    if setup.is_some() {
                        live.zc.start_google_for_gateway(&id, permissions, client).await
                    } else {
                        live.zc.start_google(&id, permissions).await
                    }
                }
                Google::Confirm(ticket, granted) => live.zc.confirm_google(&id, &ticket).await.map(|_| access.set(granted)),
            };
            busy.set(false);
            match result {
                Ok(()) => status.restart(),
                Err(e) => notice.set(Some(e)),
            }
        });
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
            let flow_matches = data.sign_in.as_ref().is_some_and(|flow| match flow {
                GoogleSignIn::Waiting { access: pending, .. } => *pending == chosen,
                GoogleSignIn::Ready { requested, account, .. } => asked(*requested, account.access) == chosen,
                GoogleSignIn::Checking => true,
                GoogleSignIn::Failed { .. } => false,
            });
            let can_start = chosen.any()
                && (data.google_available
                    || (data.google_setup == Some(GoogleSetup::NeedsWebClient) && !client_json.read().trim().is_empty()));
            let setup = data.google_setup;
            rsx! {
                GoogleChoices { access, disabled: busy() }
                if !data.google_available && !flow_matches {
                    GoogleClientSetup { setup: data.google_setup, access: chosen, client_json,
                        callback: gateway().map(|live| live.zc.google_callback_url()).unwrap_or_default(),
                        busy: busy(), onretry: move |_| status.restart(), onescape }
                }
                match data.sign_in.clone().filter(|_| flow_matches) {
                    Some(GoogleSignIn::Waiting { url, .. }) => rsx! {
                        PendingGoogle { space: space.id.clone(), url, reload: move |_| status.restart() }
                    },
                    Some(GoogleSignIn::Checking) => rsx! {
                        PendingGoogle { space: space.id.clone(), reload: move |_| status.restart() }
                    },
                    Some(GoogleSignIn::Ready { account, ticket, requested }) => {
                        let requested = asked(requested, account.access);
                        let granted = account.access;
                        if granted != requested {
                            rsx! {
                                Banner { id: "space-google-partial", tone: Tone::Warn,
                                    text: format!("Google didn't allow {}. {} can still be connected with {}.",
                                        summary(requested.declined(granted)), account.email, summary(granted)),
                                    actions: rsx! {
                                        Button { label: "Connect with these permissions", text: "Connect with these", variant: Variant::Primary,
                                            disabled: busy(), onclick: move |_| act.call(Google::Confirm(ticket.clone(), granted)) }
                                        Button { label: "Ask Google again", disabled: busy(),
                                            onclick: move |_| act.call(Google::Start(requested, setup)) }
                                    },
                                }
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
            if let Some(message) = notice() { Banner { text: message, tone: Tone::Alert } }
            {content}
        }
    }
}
