//! A space's account with a provider (Google, Microsoft): what the agent
//! may use, the client the space brings when the gateway has none, the
//! sign-in on the provider's own page, what it granted, and the buttons
//! that change it. Space settings and the new-space wizard share these;
//! each provider brings its words, icons and client setup (`ProviderUi`).
use super::*;
use hub::{Account, ClientSetup, Connections, PermissionGroup, ProviderAccess, ProviderStatus, ScopeState, Service, SignIn, asked};

/// What a provider's account looks like in the apps.
pub(crate) trait ProviderUi: ProviderAccess + PartialEq {
    /// The card's title, "Google Workspace".
    const TITLE: &'static str;
    /// Where the provider's consent screen starts: a sign-in link elsewhere
    /// is never opened.
    const CONSENT: &'static str;
    /// What the agent never does with this account, under the choices.
    const LIMITS: &'static str;
    /// Why a connected account's permissions are all gone.
    const ENDED: &'static str;
    /// What the provider's console calls the address it sends the browser
    /// back to.
    const REDIRECT_LABEL: &'static str;

    fn icon(group: PermissionGroup<Self::Service>) -> Icon;

    /// This provider's connection of the space, `None` from a gateway too
    /// old to offer it.
    fn status(connections: &Connections) -> Option<ProviderStatus<Self>>;

    /// The guide and form for the client the space brings, when the
    /// gateway has none.
    fn client_setup(args: ClientSetupArgs<Self>) -> Element;
}

/// What a provider's client setup is given.
#[derive(Clone, PartialEq)]
pub(crate) struct ClientSetupArgs<A: 'static> {
    pub access: A,
    /// The client the space brings, as the gateway takes it: empty until
    /// it is complete.
    pub client_json: Signal<String>,
    /// Where the provider sends the browser back after sign-in.
    pub callback: String,
    pub busy: bool,
    pub onescape: EventHandler<()>,
}

/// Why the gateway can't sign in with `A`, and the client the space
/// brings when the gateway has none.
#[component]
pub(super) fn ClientSetupFrame<A: ProviderUi>(setup: Option<ClientSetup>, args: ClientSetupArgs<A>, onretry: EventHandler<()>) -> Element {
    let (key, name) = (A::KEY, A::NAME);
    let busy = args.busy;
    rsx! {
        div { class: "pt-2 flex flex-col gap-3",
            match setup {
                Some(ClientSetup::NeedsWebClient) => A::client_setup(args.clone()),
                Some(ClientSetup::InvalidGatewayClient) => rsx! {
                    p { class: "m-0 type-ui text-muted", "The gateway could not load its {name} client. Check {key}_client_file in the Osom server settings and its redirect URI." }
                    CopyLine { label: A::REDIRECT_LABEL, value: args.callback.clone() }
                },
                Some(ClientSetup::McpDisabled) => rsx! {
                    p { class: "m-0 type-ui text-muted", "MCP is disabled in ZeroClaw. Enable it in the gateway settings so this agent can use its own {name} tools." }
                },
                _ => rsx! { p { class: "m-0 type-ui text-muted", "This gateway cannot start {name} sign-in. Update osom-server to see its setup options here." } },
            }
            div { Button { label: format!("Recheck {name} setup"), text: "Recheck gateway setup", variant: Variant::Ghost, disabled: busy, onclick: move |_| onretry.call(()) } }
        }
    }
}

/// The scopes a guide asks to add, by short name, each with what it allows.
pub(super) fn scope_list<A: ProviderAccess>(names: Vec<&'static str>) -> Element {
    rsx! {
        div { class: "flex flex-col gap-0.5",
            for name in names {
                div { key: "{name}", class: "flex flex-wrap gap-x-2 type-hint",
                    span { class: "font-mono text-ink", "{name}" }
                    span { class: "text-muted", "{A::scope_purpose(name)}" }
                }
            }
        }
    }
}

/// The access, service by service: `Gmail · Read / Google Drive · Edit`.
pub(crate) fn summary<A: ProviderAccess>(access: A) -> String {
    access
        .on()
        .map(|service| format!("{} · {}", service.label(), service.level_label(access.level(service))))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// How a space's account with `A` stands, as its settings overview shows
/// it: connected, with what the agent may use; paused; signing in; or not
/// connected, with what it could reach.
pub(super) fn standing<A: ProviderAccess>(status: &ProviderStatus<A>) -> Standing {
    let services = || status.known_services().iter().map(|s| s.label()).collect::<Vec<_>>().join(", ");
    match (&status.account, &status.sign_in) {
        (Some(account), _) if status.detached => Standing::new("Paused", Tone::Warn, account.email.clone()),
        (Some(account), _) => Standing::new("Connected", Tone::Ok, format!("{} · {}", account.email, summary(account.access))),
        (None, _) if status.detached => Standing::new("Paused", Tone::Warn, "Disconnect it to start again."),
        (None, Some(SignIn::Failed { .. })) => Standing::new("Sign-in failed", Tone::Alert, services()),
        (None, Some(_)) => Standing::new("Signing in", Tone::Info, services()),
        (None, None) => Standing::new("Not connected", Tone::Neutral, services()),
    }
}

/// The access a space starts with: what a sign-in under way asks for, the
/// connected account's, or what the space chose before.
pub(super) fn initial<A: ProviderAccess>(status: &ProviderStatus<A>) -> A {
    status.sign_in.as_ref().and_then(SignIn::access).or(status.account.as_ref().map(|a| a.access)).unwrap_or(status.choice)
}

/// Whether a sign-in can start: something is ticked, and the gateway has a
/// client, or the space brings one.
pub(super) fn can_start<A: ProviderAccess>(status: &ProviderStatus<A>, access: A, client_json: &str) -> bool {
    access.any() && (status.available() || (status.setup == Some(ClientSetup::NeedsWebClient) && !client_json.trim().is_empty()))
}

/// Start signing in space `id` with `access`: through the gateway's client,
/// or the space's own (`client_json`) when the gateway has none.
pub(super) async fn start<A: ProviderAccess>(live: &Live, id: &str, access: A, status: &ProviderStatus<A>, client_json: String) -> Result<(), String> {
    let client = (status.setup == Some(ClientSetup::NeedsWebClient)).then(|| client_json.trim().to_owned());
    if status.legacy {
        live.zc.start_sign_in(id, access).await
    } else {
        live.zc.start_sign_in_for_gateway(id, access, client).await
    }
}

/// The provider granted `email` less than `requested`, since people can
/// untick permissions on its own screen: connect with what it `granted`, or
/// ask again.
#[component]
pub(super) fn Partial<A: ProviderUi>(email: String, requested: A, granted: A, busy: bool, onkeep: EventHandler<()>, onagain: EventHandler<()>) -> Element {
    let name = A::NAME;
    rsx! {
        Banner { id: format!("space-{}-partial", A::KEY), tone: Tone::Warn,
            text: format!("{name} didn't allow {}. {email} can still be connected with {}.", summary(requested.declined(granted)), summary(granted)),
            actions: rsx! {
                Button { id: format!("space-{}-keep-granted", A::KEY), label: "Connect with these permissions", text: "Connect with these",
                    variant: Variant::Primary, disabled: busy, onclick: move |_| onkeep.call(()) }
                Button { label: format!("Ask {name} again"), disabled: busy, onclick: move |_| onagain.call(()) }
            },
        }
    }
}

/// A space's access as checkboxes: what the agent may search and read,
/// then, off unless ticked, what it may change. Changing a service includes
/// reading it. Only `services` are offered: the ones the gateway knows
/// (`ProviderStatus::known_services`), as it refuses any other.
#[component]
pub(super) fn Choices<A: ProviderUi>(mut access: Signal<A>, services: Vec<A::Service>, #[props(default)] disabled: bool) -> Element {
    let current = access();
    let key = A::KEY;
    rsx! {
        div { id: "space-{key}-choices", class: "flex flex-col gap-3",
            fieldset { class: "m-0 p-0 border-0 min-w-0",
                legend { class: "p-0 mb-1 text-faint type-label uppercase", "Search and read" }
                div { class: "grid grid-cols-2 phone:grid-cols-1 gap-x-4",
                    for service in services.clone() {
                        CheckOption {
                            key: "{service.label()}",
                            id: format!("space-{key}-read-{service:?}"),
                            label: service.label(),
                            checked: current.level(service) != Access::Off,
                            disabled,
                            onclick: move |_| {
                                let on = access().level(service) != Access::Off;
                                access.write().set(service, if on { Access::Off } else { Access::Read });
                            },
                        }
                    }
                }
            }
            fieldset { class: "m-0 p-0 border-0 min-w-0",
                legend { class: "p-0 mb-1 text-faint type-label uppercase", "Make changes" }
                for (service, (label, hint)) in services.iter().filter_map(|&s| Some((s, s.change()?))) {
                    CheckOption {
                        key: "{label}",
                        id: format!("space-{key}-write-{service:?}"),
                        label,
                        hint: hint.to_string(),
                        checked: current.level(service) == Access::Write,
                        disabled,
                        onclick: move |_| {
                            let on = access().level(service) == Access::Write;
                            access.write().set(service, if on { Access::Read } else { Access::Write });
                        },
                    }
                }
            }
            div { class: "type-hint text-faint", "{A::LIMITS}" }
        }
    }
}

/// A sign-in on the provider's page: the link to it, and a check every few
/// seconds until it ends.
#[component]
pub(super) fn Pending<A: ProviderUi>(
    #[props(default)] provider: std::marker::PhantomData<A>,
    space: String,
    url: Option<String>,
    gateway: Signal<Option<Live>>,
    reload: EventHandler<()>,
) -> Element {
    use_future(move || {
        let id = space.clone();
        async move {
            loop {
                hub::pause(std::time::Duration::from_secs(3)).await;
                let Some(live) = gateway() else { continue };
                match live.zc.sign_in::<A>(&id).await {
                    Ok(Some(SignIn::Waiting { .. } | SignIn::Checking)) => {}
                    _ => {
                        reload.call(());
                        break;
                    }
                }
            }
        }
    });
    let name = A::NAME;
    rsx! {
        div { class: "pt-2 flex flex-wrap gap-2",
            if let Some(url) = url.filter(|link| link.starts_with(A::CONSENT)) {
                Button {
                    id: format!("space-{}-continue", A::KEY),
                    label: format!("Continue with {name}"),
                    text: format!("Continue with {name}"),
                    icon: Icon::Open,
                    variant: Variant::Primary,
                    onclick: move |_| margin_runtime::open_url(&url),
                }
            }
            Button {
                label: "Check sign-in",
                text: "Check sign-in",
                onclick: move |_| reload.call(()),
            }
        }
    }
}

fn state_badge(state: ScopeState) -> (&'static str, Tone) {
    match state {
        ScopeState::Granted => ("Granted", Tone::Ok),
        ScopeState::Unused => ("Turned off", Tone::Neutral),
        ScopeState::Declined => ("Not granted", Tone::Warn),
    }
}

/// What the provider granted the space's connected account, by service, in
/// plain words with each scope's name (its full name on hover). The gateway
/// keeps the provider's answer from the sign-in; an account connected
/// before it did is checked once, on opening.
#[component]
pub(super) fn Permissions<A: ProviderUi>(
    gateway: Signal<Option<Live>>,
    space_id: String,
    account: Account<A>,
    /// Access is paused: list what was saved, without asking the provider.
    paused: bool,
    /// The gateway has a client to sign in with.
    can_sign_in: bool,
    busy: bool,
    onchecked: EventHandler<()>,
    /// Sign in again with this access.
    onsignin: EventHandler<A>,
) -> Element {
    let checking = use_signal(|| false);
    let failed = use_signal(|| None::<String>);
    let check = use_callback(move |()| {
        let Some(live) = gateway.peek().clone() else { return };
        let id = space_id.clone();
        act(checking, failed, async move { live.zc.check_account::<A>(&id).await.map(|_| ()) }, move || onchecked.call(()));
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
    let (key, name) = (A::KEY, A::NAME);
    rsx! {
        div { id: "space-{key}-permissions", class: "flex flex-col gap-1",
            div { class: "flex flex-wrap items-center justify-between gap-x-2",
                span { class: "text-faint type-label uppercase", "Permissions" }
                if !paused {
                    Button { id: format!("space-{key}-check"), label: format!("Check permissions with {name}"),
                        text: if checking() { "Checking…".to_string() } else { format!("Check with {name}") }, icon: Icon::Refresh,
                        variant: Variant::Ghost, disabled: busy || gateway().is_none(), onclick: move |_| check.call(()) }
                }
            }
            Rows {
                for (service, items) in account.permissions() {
                    Row { key: "{service:?}", title: service.label(), leading: A::icon(service).svg("w-4 h-4 mt-0.5 flex-none text-muted"),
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
                div { role: "status", class: PAGE_META, "Asking {name} which permissions it granted…" }
            } else if let Some(error) = failed() {
                Banner { text: format!("Couldn't check with {name}. {error}"), tone: Tone::Warn }
            } else if unknown {
                div { class: PAGE_META, "Osom didn't keep {name}'s answer for this sign-in, so this lists only what the space uses." }
            }
            if let Some(again) = missing {
                Banner {
                    id: format!("space-{key}-missing"),
                    text: if ended {
                        A::ENDED.to_string()
                    } else {
                        format!("{name} hasn't granted what's marked Not granted. To add it, ask {name} again and leave it ticked on {name}'s screen.")
                    },
                    tone: Tone::Warn,
                    actions: can_sign_in.then(|| rsx! {
                        Button { id: format!("space-{key}-ask-again"), label: if ended { format!("Sign in to {name} again") } else { format!("Ask {name} again") },
                            text: if ended { "Sign in again".to_string() } else { format!("Ask {name} again") }, disabled: busy, onclick: move |_| onsignin.call(again) }
                    }),
                }
            }
        }
    }
}

/// One numbered step of a guide: its number, what to do, and the links and
/// values it needs.
#[component]
pub(super) fn GuideStep(number: usize, title: String, children: Element) -> Element {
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

pub(super) fn open_button(label: &'static str, url: String) -> Element {
    rsx! { div { Button { label, text: label, icon: Icon::Open, onclick: move |_| margin_runtime::open_url(&url) } } }
}

/// What a card's buttons ask the gateway.
enum Job<A> {
    Start(A),
    /// Connect the account the provider returned, with the access it granted.
    Confirm(String, A),
    /// Keep the connected account with less access, without the provider.
    Narrow(A),
    Disconnect,
}

/// A space's account with one provider in Space settings: who is
/// connected and what it was granted, the services to use, and the
/// sign-in that changes them. `above` and `between` hold what only one
/// provider shows (the Gmail ZeroClaw reads for Google).
#[component]
pub(super) fn AccountCard<A: ProviderUi>(
    status: ProviderStatus<A>,
    space_id: String,
    gateway: Signal<Option<Live>>,
    mut busy: Signal<bool>,
    mut notice: Signal<Option<(String, Tone)>>,
    /// Show the services and sign-in. Google hides them while ZeroClaw's
    /// own Gmail covers the space and no other account is asked for.
    #[props(default = true)]
    offer: bool,
    above: Option<Element>,
    between: Option<Element>,
    onchanged: EventHandler<()>,
    onescape: EventHandler<()>,
) -> Element {
    let mut access = use_signal(|| initial(&status));
    let mut client_json = use_signal(String::new);
    let space = space_id.clone();
    let current = status.clone();
    let run = use_callback(move |job: Job<A>| {
        if *busy.peek() {
            return;
        }
        let Some(live) = gateway.peek().clone() else { return };
        let (id, current) = (space.clone(), current.clone());
        busy.set(true);
        notice.set(None);
        spawn(async move {
            let name = A::NAME;
            let res = match job {
                Job::Start(permissions) => {
                    let client = client_json.peek().clone();
                    start(&live, &id, permissions, &current, client).await.map(|()| {
                        client_json.set(String::new());
                        String::new()
                    })
                }
                Job::Confirm(ticket, granted) => live.zc.confirm_sign_in::<A>(&id, &ticket).await.map(|_| {
                    access.set(granted);
                    format!("{name} connected. Open a new agent chat to use its tools.")
                }),
                Job::Narrow(less) => live
                    .zc
                    .narrow_access(&id, less)
                    .await
                    .map(|_| format!("{name} access saved. It applies to the agent's next request.")),
                Job::Disconnect => live.zc.disconnect_account::<A>(&id).await.map(|_| {
                    access.set(A::default());
                    format!("{name} disconnected.")
                }),
            };
            match res {
                Ok(msg) => {
                    if !msg.is_empty() {
                        notice.set(Some((msg, Tone::Ok)));
                    }
                    onchanged.call(());
                }
                Err(e) => notice.set(Some((e, Tone::Alert))),
            }
            busy.set(false);
        });
    });
    let (key, name) = (A::KEY, A::NAME);
    let detached = status.detached;
    let chosen = access();
    let callback = gateway().map(|live| live.zc.callback_url::<A>()).unwrap_or_default();
    rsx! {
        Card { id: "space-{key}", class: "flex flex-col gap-2",
            div { class: "flex flex-wrap items-center justify-between gap-2 [&>h3]:mb-0",
                CardTitle { text: A::TITLE, icon: Icon::Link }
                if let Some(account) = &status.account {
                    span { class: "min-w-0 [&>span]:whitespace-normal [&>span]:break-all",
                        Badge { text: account.email.clone(), tone: if detached { Tone::Warn } else { Tone::Ok } }
                    }
                }
            }
            if detached {
                Banner {
                    text: format!("{name} access is paused. Reconnect the account or finish disconnecting it here."),
                    tone: Tone::Warn,
                }
            }
            if let Some(above) = above { {above} }
            if let Some(account) = &status.account {
                Permissions::<A> { gateway, space_id: space_id.clone(), account: account.clone(),
                    paused: detached, can_sign_in: status.available(), busy: busy(),
                    onchecked: move |_| onchanged.call(()),
                    onsignin: move |again: A| {
                        access.set(again);
                        run.call(Job::Start(again));
                    } }
            }
            if let Some(between) = between { {between} }
            if offer {
                Choices::<A> { access, services: status.known_services(), disabled: busy() }
                if !status.available() && !status.sign_in.as_ref().is_some_and(|flow| flow.is_for(chosen)) {
                    ClientSetupFrame::<A> { setup: status.setup, args: ClientSetupArgs { access: chosen, client_json, callback, busy: busy(), onescape },
                        onretry: move |_| onchanged.call(()) }
                }
                if let Some(sign_in) = status.sign_in.clone() {
                    match sign_in {
                        SignIn::Waiting { url, access: requested } if requested == chosen => rsx! {
                            Pending::<A> { space: space_id.clone(), url, gateway, reload: move |_| onchanged.call(()) }
                        },
                        SignIn::Checking => rsx! {
                            Pending::<A> { space: space_id.clone(), gateway, reload: move |_| onchanged.call(()) }
                        },
                        SignIn::Ready { account, ticket, requested } if asked(requested, account.access) == chosen && account.access != chosen => {
                            let granted = account.access;
                            rsx! {
                                Partial::<A> { email: account.email, requested: chosen, granted, busy: busy(),
                                    onkeep: move |_| run.call(Job::Confirm(ticket.clone(), granted)),
                                    onagain: move |_| run.call(Job::Start(chosen)) }
                            }
                        }
                        SignIn::Ready { account, ticket, requested } if asked(requested, account.access) == chosen => rsx! {
                            div { class: "pt-2 flex flex-col gap-2",
                                div { class: PAGE_META, "{summary(account.access)}" }
                                Button {
                                    id: "space-{key}-confirm",
                                    label: format!("Connect {}", account.email),
                                    text: format!("Connect {}", account.email),
                                    class: "h-auto min-h-8 max-w-full py-1.5 [&>.tool-caption]:min-w-0 [&>.tool-caption]:whitespace-normal [&>.tool-caption]:break-all",
                                    variant: Variant::Primary,
                                    disabled: busy(),
                                    onclick: move |_| run.call(Job::Confirm(ticket.clone(), account.access)),
                                }
                            }
                        },
                        SignIn::Failed { message } => rsx! {
                            Banner { text: message, tone: Tone::Warn }
                        },
                        _ => rsx! {
                            div { class: PAGE_META, "Start sign-in again to use the selected permissions." }
                        },
                    }
                }
                if let Some(current) = status.connected().map(|a| a.access) {
                    div { class: PAGE_META, "Removing access applies at once. Adding access asks {name} again." }
                    if chosen != current && chosen.any() && chosen.within(current) {
                        div { class: "flex",
                            Button {
                                id: "space-{key}-save-access",
                                label: format!("Save {name} access"),
                                text: "Save access",
                                variant: Variant::Primary,
                                disabled: busy(),
                                onclick: move |_| run.call(Job::Narrow(access())),
                            }
                        }
                    }
                }
                div { class: "flex flex-wrap items-center gap-2",
                    Button {
                        id: "space-{key}-start",
                        label: if status.account.is_some() { format!("Change {name} access") } else { format!("Set up {name} sign-in") },
                        text: if status.account.is_some() { "Change access".to_string() } else { format!("Set up {name} sign-in") },
                        variant: Variant::Default,
                        disabled: busy() || !can_start(&status, chosen, &client_json.read())
                            || status.connected().is_some_and(|a| chosen.within(a.access)),
                        onclick: move |_| run.call(Job::Start(access())),
                    }
                    if status.account.is_some() || detached {
                        Button {
                            label: format!("Disconnect {name}"),
                            text: "Disconnect",
                            variant: Variant::Ghost,
                            disabled: busy(),
                            onclick: move |_| run.call(Job::Disconnect),
                        }
                    }
                }
            }
        }
    }
}
