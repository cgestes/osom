//! External accounts belong to a space. The new-space wizard and the account editor use the same choices.
mod connect;
mod details;
mod fields;
mod google;
mod group_privacy;
mod people;
mod reminders;
mod telegram;

use super::*;
pub(crate) use connect::ConnectGoogle;
use details::SpaceDetails;
use fields::CopyLine;
use google::GoogleClientSetup;
use google::GooglePermissions;
use group_privacy::GroupPrivacy;
use hub::{
    Access, GatewayGmail, GoogleAccess, GoogleSetup, GoogleSignIn, SpaceInfo, TelegramChannel,
    TelegramChannelId,
};
use hub::GoogleService;
use people::BotPeople;
use reminders::SpaceReminders;
pub(crate) use telegram::{BotEntry, TelegramOnboarding};

/// What a finished sign-in asked Google for. An older gateway does not say,
/// and only reports what was granted.
fn asked(requested: GoogleAccess, granted: GoogleAccess) -> GoogleAccess {
    if requested.any() { requested } else { granted }
}

/// The access a sign-in under way asks Google for: on Google's consent
/// screen now, or as a finished sign-in asked it.
fn sign_in_access(flow: &GoogleSignIn) -> Option<GoogleAccess> {
    match flow {
        GoogleSignIn::Waiting { access, .. } => Some(*access),
        GoogleSignIn::Ready { requested, account, .. } => Some(asked(*requested, account.access)),
        GoogleSignIn::Checking | GoogleSignIn::Failed { .. } => None,
    }
}

/// Whether the sign-in under way is for `access`. One being checked is;
/// one that failed is not.
fn sign_in_for(flow: &GoogleSignIn, access: GoogleAccess) -> bool {
    matches!(flow, GoogleSignIn::Checking) || sign_in_access(flow) == Some(access)
}

/// Start Google sign-in for space `id` with `permissions`: through the
/// gateway's client, or the space's own (`client_json`) when `setup` asks
/// for one.
async fn start_google(live: &Live, id: &str, permissions: GoogleAccess, setup: Option<GoogleSetup>, client_json: String) -> Result<(), String> {
    let client = (setup == Some(GoogleSetup::NeedsWebClient)).then(|| client_json.trim().to_owned());
    if setup.is_some() {
        live.zc.start_google_for_gateway(id, permissions, client).await
    } else {
        live.zc.start_google(id, permissions).await
    }
}

/// Google granted `email` less than `requested`, since people can untick
/// permissions on its own screen: connect with what it `granted`, or ask
/// again.
#[component]
fn GooglePartial(email: String, requested: GoogleAccess, granted: GoogleAccess, busy: bool, onkeep: EventHandler<()>, onagain: EventHandler<()>) -> Element {
    rsx! {
        Banner { id: "space-google-partial", tone: Tone::Warn,
            text: format!("Google didn't allow {}. {email} can still be connected with {}.", summary(requested.declined(granted)), summary(granted)),
            actions: rsx! {
                Button { id: "space-google-keep-granted", label: "Connect with these permissions", text: "Connect with these",
                    variant: Variant::Primary, disabled: busy, onclick: move |_| onkeep.call(()) }
                Button { label: "Ask Google again", disabled: busy, onclick: move |_| onagain.call(()) }
            },
        }
    }
}

pub(super) fn summary(a: GoogleAccess) -> String {
    GoogleService::ALL
        .into_iter()
        .filter(|service| service.level(a) != Access::Off)
        .map(|service| format!("{} · {}", service.label(), service.level_label(service.level(a))))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// A space's Google access as checkboxes: what the agent may search and
/// read, then, off unless ticked, what it may change. Changing a service
/// includes reading it; Gmail stays read-only. Only `services` are offered:
/// the ones the gateway knows (`Connections::known_google_services`), as it
/// refuses any other.
#[component]
pub(super) fn GoogleChoices(mut access: Signal<GoogleAccess>, services: Vec<GoogleService>, #[props(default)] disabled: bool) -> Element {
    let current = access();
    rsx! {
        div { id: "space-google-choices", class: "flex flex-col gap-3",
            fieldset { class: "m-0 p-0 border-0 min-w-0",
                legend { class: "p-0 mb-1 text-faint type-label uppercase", "Search and read" }
                div { class: "grid grid-cols-2 phone:grid-cols-1 gap-x-4",
                    for service in services.clone() {
                        CheckOption {
                            key: "{service.label()}",
                            id: format!("space-read-{service:?}"),
                            label: service.label(),
                            checked: service.level(current) != Access::Off,
                            disabled,
                            onclick: move |_| {
                                let on = service.level(access()) != Access::Off;
                                service.set(&mut access.write(), if on { Access::Off } else { Access::Read });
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
                        id: format!("space-write-{service:?}"),
                        label,
                        hint: hint.to_string(),
                        checked: service.level(current) == Access::Write,
                        disabled,
                        onclick: move |_| {
                            let on = service.level(access()) == Access::Write;
                            service.set(&mut access.write(), if on { Access::Read } else { Access::Write });
                        },
                    }
                }
            }
            div { class: "type-hint text-faint", "Gmail stays read-only: the agent can’t send or delete mail." }
        }
    }
}

#[component]
fn PendingGoogle(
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
                match live.zc.google_sign_in(&id).await {
                    Ok(Some(GoogleSignIn::Waiting { .. } | GoogleSignIn::Checking)) => {}
                    _ => {
                        reload.call(());
                        break;
                    }
                }
            }
        }
    });
    rsx! {
        div { class: "pt-2 flex flex-wrap gap-2",
            if let Some(url) = url.filter(|link| link.starts_with("https://accounts.google.com/o/oauth2/v2/auth?")) {
                Button {
                    id: "space-google-continue",
                    label: "Continue with Google",
                    text: "Continue with Google",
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

enum Action {
    RemoveBot(TelegramChannelId),
    /// Stop one person (channel, identity, their name as shown) from
    /// chatting with a bot.
    RemovePerson(TelegramChannelId, String, String),
    /// Ask Telegram what the bot's people are called (channel, and the
    /// bot's token when the gateway can't read it).
    LookUpNames(TelegramChannelId, Option<String>),
    Start(GoogleAccess, Option<GoogleSetup>),
    /// Confirm the account Google returned, with the access it granted.
    Confirm(String, GoogleAccess),
    /// Keep the connected account with less access, without Google.
    Narrow(GoogleAccess),
    Disconnect,
    /// Restart ZeroClaw's channels, which the gateway couldn't after a change.
    RestartChannels,
}

#[component]
fn BotRow(
    bot: TelegramChannel,
    busy: bool,
    gateway: Signal<Option<Live>>,
    space_id: String,
    ontest: EventHandler<TelegramChannel>,
    onremove: EventHandler<TelegramChannelId>,
    onaddperson: EventHandler<telegram::InviteTarget>,
    onremoveperson: EventHandler<(TelegramChannelId, String, String)>,
    onlookup: EventHandler<(TelegramChannelId, Option<String>)>,
    /// The bot reads every message in its groups now.
    onprivacy: EventHandler<()>,
) -> Element {
    let test_bot = bot.clone();
    let people = bot.clone();
    let listed = bot.runs();
    let (privacy, name) = (bot.channel.clone(), bot.display_name());
    rsx! {
        div { class: "flex flex-col gap-1.5",
        div { class: "flex flex-wrap items-center gap-1.5",
            if let Some(name) = &bot.username {
                {
                    let url = model::bot_link(name);
                    rsx! { Button { label: format!("Open @{name} in Telegram"), text: format!("@{name}"), icon: Icon::Open,
                        class: "max-w-full [&>.tool-caption]:min-w-0 [&>.tool-caption]:truncate",
                        variant: Variant::Ghost, onclick: move |_| margin_runtime::open_url(&url) } }
                }
            } else {
                span { class: "min-w-0 type-ui text-ink break-all", "Gateway channel · {bot.channel}" }
                if let Some(id) = bot.bot_id {
                    span { class: PAGE_META, "Bot ID {id}" }
                }
            }
            if bot.unconfirmed {
                Badge { text: "Assigned · status unavailable", tone: Tone::Warn }
            } else if !bot.enabled {
                Badge { text: "Disabled on gateway", tone: Tone::Warn }
            } else {
                Button { label: format!("Test {}", bot.display_name()),
                    text: "Test chat", disabled: busy, onclick: move |_| ontest.call(test_bot.clone()) }
            }
            // Only a bot added here can be disconnected here.
            if bot.channel.is_osom_bot() {
                Button { label: "Disconnect Telegram bot", text: "Disconnect", variant: Variant::Ghost,
                    disabled: busy, onclick: move |_| onremove.call(bot.channel.clone()) }
            }
        }
        GroupPrivacy { gateway, space_id, channel: privacy, name, reads_groups: bot.reads_groups.filter(|_| listed), ondone: onprivacy }
        if listed {
            BotPeople { bot: people, busy, onaddperson, onremoveperson, onlookup }
        }
        }
    }
}

#[component]
fn GatewayGmailRow(gmail: GatewayGmail) -> Element {
    let (account, status, tone) = match gmail {
        GatewayGmail::Connected { email } => (Some(email), "Connected through ZeroClaw", Tone::Ok),
        GatewayGmail::Configured { email } => (
            email,
            "Configured in ZeroClaw · account unverified",
            Tone::Warn,
        ),
        GatewayGmail::Unknown => (None, "Couldn’t check this agent’s Gmail access", Tone::Warn),
    };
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

#[component]
pub(super) fn SpaceSettings(
    space: SpaceInfo,
    mut busy: Signal<bool>,
    start_bot: bool,
    onupdated: EventHandler<SpaceInfo>,
    onback: EventHandler<Option<String>>,
) -> Element {
    let ui = use_context::<Ui>();
    let id = use_hook(|| space.id.clone());
    let resource_id = id.clone();
    let enabled = space.enabled;
    // The connections are read again once the gateway answers again.
    let down = use_memo(move || ui.gateway_down());
    let mut status = use_resource(move || {
        let live = ui.live();
        let id = resource_id.clone();
        let _ = down();
        async move {
            if !enabled {
                return Err("Restore this space to manage its connections.".into());
            }
            live.ok_or("Connect to the gateway to manage integrations.")?
                .zc
                .space_connections_checked(&id)
                .await
        }
    });
    let mut access = use_signal(GoogleAccess::default);
    let mut client_json = use_signal(String::new);
    let mut add_google_account = use_signal(|| false);
    let mut wizard = use_signal(|| start_bot.then_some(BotEntry::New));
    let mut initialized = use_signal(|| false);
    use_effect(move || {
        if !*initialized.peek()
            && let Some(Ok(data)) = status.read().as_ref()
        {
            let pending = data.sign_in.as_ref().and_then(sign_in_access);
            access.set(
                pending
                    .or_else(|| data.google.as_ref().map(|a| a.access))
                    .unwrap_or(data.choices.google),
            );
            initialized.set(true);
        }
    });

    let mut notice = use_signal(|| None::<(String, Tone)>);
    let action = use_callback(move |action: Action| {
        if *busy.peek() {
            return;
        }
        let Some(live) = ui.live() else {
            return;
        };
        let id = id.clone();
        busy.set(true);
        notice.set(None);
        spawn(async move {
            let res = match action {
                Action::RemoveBot(channel) => live
                    .zc
                    .disconnect_telegram(&id, &channel)
                    .await
                    .map(|_| "Bot disconnected.".into()),
                Action::RemovePerson(channel, person, name) => live
                    .zc
                    .remove_telegram_person(&id, &channel, &person)
                    .await
                    .map(|_| format!("{name} can no longer chat with this bot.")),
                Action::LookUpNames(channel, token) => live
                    .zc
                    .look_up_telegram_names(&id, &channel, token.as_deref())
                    .await
                    .map(|found| {
                        if found.is_empty() {
                            notice.set(Some((people::NO_NAMES.into(), Tone::Info)));
                            String::new()
                        } else {
                            "Names updated from Telegram.".into()
                        }
                    }),
                Action::Start(permissions, setup) => {
                    let client = client_json.peek().clone();
                    start_google(&live, &id, permissions, setup, client).await.map(|()| {
                        client_json.set(String::new());
                        String::new()
                    })
                }
                Action::Confirm(ticket, granted) => live
                    .zc
                    .confirm_google(&id, &ticket)
                    .await
                    .map(|_| {
                        access.set(granted);
                        "Google connected. Open a new agent chat to use its tools.".into()
                    }),
                Action::Narrow(less) => live
                    .zc
                    .narrow_google(&id, less)
                    .await
                    .map(|_| "Google access saved. It applies to the agent's next request.".into()),
                Action::Disconnect => live.zc.disconnect_google(&id).await.map(|_| {
                    access.set(Default::default());
                    "Google disconnected.".into()
                }),
                Action::RestartChannels => live
                    .zc
                    .restart_channels(&id)
                    .await
                    .map(|_| "Telegram and Slack are restarting with the agent’s current tools.".into()),
            };
            match res {
                Ok(msg) => {
                    if !msg.is_empty() {
                        notice.set(Some((msg, Tone::Ok)));
                    }
                    status.restart();
                }
                Err(e) => notice.set(Some((e, Tone::Alert))),
            }
            busy.set(false);
        });
    });
    let data = status.read().clone();
    if let Some(entry) = wizard() {
        return rsx! { TelegramOnboarding {
            space: space.clone(), entry, busy, gateway: ui.live,
            onconnected: move |_| status.restart(),
            onclose: move |message: Option<String>| {
                wizard.set(None);
                if let Some(message) = message { notice.set(Some((message, Tone::Ok))); }
            },
        } };
    }
    rsx! {
        ui::DialogHeader { crumb: "Edit space", title: space.display_title().to_owned(),
            title_id: SPACE_DIALOG_TITLE.to_string(), focus: true,
            action: rsx! {
                Button {
                    label: "Back to spaces",
                    icon: Icon::Back,
                    text: "Spaces",
                    variant: Variant::Ghost,
                    disabled: busy(), onclick: move |_| onback.call(None),
                }
            },
        }
        // Pinned under the header, so what an action at the bottom says stays in view.
        if let Some((text, tone)) = notice().filter(|_| !down()) {
            div { id: "space-settings-notice", class: "shrink-0 px-3 pt-3 sm:px-5 sm:pt-4",
                Banner { text, tone,
                    actions: rsx! { Button { id: "space-settings-notice-dismiss", label: "Dismiss", text: "Dismiss", variant: Variant::Ghost,
                        onclick: move |_| notice.set(None) } } }
            }
        }
        div { id: "space-settings-body", class: SPACE_DIALOG_BODY,
            if space.enabled && down() {
                NeedsGateway { id: "space-needs-gateway", what: "This space's Telegram and Google settings show" }
            } else if space.enabled { match data {
                None => rsx! {
                    div { role: "status", class: PAGE_META, "Loading connections…" }
                },
                Some(Err(e)) => rsx! {
                    div { class: "flex flex-col gap-2",
                        Banner { text: e, tone: Tone::Alert }
                        div { class: "flex flex-wrap gap-2",
                            Button { label: "Retry connections", text: "Retry connections", onclick: move |_| status.restart() }
                            Button { id: "space-add-bot", label: "Add Telegram bot", text: "Add bot", icon: Icon::Telegram,
                                disabled: busy(), onclick: move |_| wizard.set(Some(BotEntry::New)) }
                        }
                    }
                },
                Some(Ok(data)) => rsx! {
                    Card { class: "flex flex-col gap-2",
                        div { class: "flex flex-wrap items-center justify-between gap-2 [&>h3]:mb-0",
                            CardTitle { text: "Telegram bot", icon: Icon::Telegram }
                            Button {
                                id: "space-add-bot", label: "Add Telegram bot", text: "Add bot", icon: Icon::Plus,
                                disabled: busy(), onclick: move |_| wizard.set(Some(BotEntry::New)),
                            }
                        }
                        if data.telegram.is_empty() {
                            p { class: "m-0 type-ui text-muted", "Chat with this space’s agent in Telegram." }
                        }
                        for bot in data.telegram.clone() {
                            BotRow { key: "{bot.channel}", bot, busy: busy(), gateway: ui.live, space_id: space.id.clone(),
                                ontest: move |bot| wizard.set(Some(BotEntry::Test(bot))),
                                onremove: move |channel| action.call(Action::RemoveBot(channel)),
                                onaddperson: move |bot| wizard.set(Some(BotEntry::Person(bot))),
                                onremoveperson: move |(channel, person, name)| action.call(Action::RemovePerson(channel, person, name)),
                                onlookup: move |(channel, token)| action.call(Action::LookUpNames(channel, token)),
                                // The bot's own banner says so: only its bots are read again.
                                onprivacy: move |_| status.restart(),
                            }
                        }
                    }
                    if !data.telegram.is_empty() {
                        SpaceReminders { space_id: space.id.clone(), bots: data.telegram.clone() }
                    }
                    Card { class: "flex flex-col gap-2",
                        div { class: "flex flex-wrap items-center justify-between gap-2 [&>h3]:mb-0",
                            CardTitle { text: "Google Workspace", icon: Icon::Link }
                            if let Some(account) = &data.google {
                                span { class: "min-w-0 [&>span]:whitespace-normal [&>span]:break-all",
                                    Badge { text: account.email.clone(), tone: if data.google_detached { Tone::Warn } else { Tone::Ok } }
                                }
                            }
                        }
                        if data.google_detached {
                            Banner {
                                text: "Google access is paused. Reconnect the account or finish disconnecting it here.",
                                tone: Tone::Warn,
                            }
                        }
                        if let Some(why) = &data.channels_outdated {
                            Banner {
                                text: format!("Telegram and Slack may still use the agent’s earlier tools: {why}"),
                                tone: Tone::Warn,
                                actions: rsx! { Button { label: "Restart channels", disabled: busy(),
                                    onclick: move |_| action.call(Action::RestartChannels) } },
                            }
                        }
                        if let Some(gmail) = &data.gateway_gmail {
                            GatewayGmailRow { gmail: gmail.clone() }
                        }
                        if let Some(account) = &data.google {
                            GooglePermissions { gateway: ui.live, space_id: space.id.clone(), account: account.clone(),
                                paused: data.google_detached, can_sign_in: data.google_available, busy: busy(),
                                onchecked: move |_| status.restart(),
                                onsignin: move |again: GoogleAccess| {
                                    access.set(again);
                                    action.call(Action::Start(again, data.google_setup));
                                } }
                        }
                        if data.gateway_gmail.is_some() && (data.google_available || data.google.is_some()) {
                            div { class: "type-control text-ink", "Permissions for Osom sign-in" }
                        }
                        if data.gateway_gmail.is_some() && data.google_setup == Some(GoogleSetup::NeedsWebClient) && !add_google_account() && data.sign_in.is_none() {
                            div { Button { label: "Connect another Google account", text: "Connect another Google account", onclick: move |_| add_google_account.set(true) } }
                        }
                        if data.gateway_gmail.is_none() || data.google_available || data.google.is_some() || data.google_detached || data.sign_in.is_some() || add_google_account() {
                            GoogleChoices { access, services: data.known_google_services(), disabled: busy() }
                            if !data.google_available && !data.sign_in.as_ref().is_some_and(|flow| sign_in_for(flow, access())) {
                                GoogleClientSetup { setup: data.google_setup, access: access(), client_json, callback: ui.live().map(|live| live.zc.google_callback_url()).unwrap_or_default(),
                                    busy: busy(), onretry: move |_| status.restart(), onescape: move |_| onback.call(None) }
                            }
                            if let Some(sign_in) = data.sign_in {
                                match sign_in {
                                    GoogleSignIn::Waiting { url, access: requested } if requested == access() => rsx! {
                                        PendingGoogle { space: space.id.clone(), url, gateway: ui.live, reload: move |_| status.restart() }
                                    },
                                    GoogleSignIn::Checking => rsx! {
                                        PendingGoogle { space: space.id.clone(), gateway: ui.live, reload: move |_| status.restart() }
                                    },
                                    GoogleSignIn::Ready { account, ticket, requested } if asked(requested, account.access) == access() && account.access != asked(requested, account.access) => {
                                        let requested = asked(requested, account.access);
                                        let granted = account.access;
                                        let setup = data.google_setup;
                                        rsx! {
                                            GooglePartial { email: account.email, requested, granted, busy: busy(),
                                                onkeep: move |_| action.call(Action::Confirm(ticket.clone(), granted)),
                                                onagain: move |_| action.call(Action::Start(requested, setup)) }
                                        }
                                    }
                                    GoogleSignIn::Ready { account, ticket, requested } if asked(requested, account.access) == access() => {
                                        rsx! {
                                            div { class: "pt-2 flex flex-col gap-2",
                                                div { class: PAGE_META, "{summary(account.access)}" }
                                                Button {
                                                    label: format!("Connect {}", account.email),
                                                    text: format!("Connect {}", account.email),
                                                    class: "h-auto min-h-8 max-w-full py-1.5 [&>.tool-caption]:min-w-0 [&>.tool-caption]:whitespace-normal [&>.tool-caption]:break-all",
                                                    variant: Variant::Primary,
                                                    disabled: busy(),
                                                    onclick: move |_| action.call(Action::Confirm(ticket.clone(), account.access)),
                                                }
                                            }
                                        }
                                    }
                                    GoogleSignIn::Failed { message } => rsx! {
                                        Banner { text: message, tone: Tone::Warn }
                                    },
                                    _ => rsx! {
                                        div { class: PAGE_META, "Start sign-in again to use the selected permissions." }
                                    },
                                }
                            }
                            if let Some(current) = data.google.as_ref().filter(|_| !data.google_detached).map(|a| a.access) {
                                div { class: PAGE_META, "Removing access applies at once. Adding access asks Google again." }
                                if access() != current && access().any() && access().within(current) {
                                    div { class: "flex",
                                        Button {
                                            id: "space-google-save-access",
                                            label: "Save Google access",
                                            text: "Save access",
                                            variant: Variant::Primary,
                                            disabled: busy(),
                                            onclick: move |_| action.call(Action::Narrow(access())),
                                        }
                                    }
                                }
                            }
                            div { class: "flex flex-wrap items-center gap-2",
                                Button {
                                    id: "space-google-start",
                                    label:
                                    if data.google.is_some() {
                                        "Change Google access"
                                    } else {
                                        "Set up Google sign-in"
                                    },
                                    text: if data.google.is_some() { "Change access" } else { "Set up Google sign-in" },
                                    variant: Variant::Default,
                                    disabled: busy() || !access().any() || !(data.google_available || (data.google_setup == Some(GoogleSetup::NeedsWebClient) && !client_json.read().trim().is_empty()))
                                        || data.google.as_ref().is_some_and(|a| !data.google_detached && access().within(a.access)),
                                    onclick: move |_| action.call(Action::Start(access(), data.google_setup)),
                                }
                                if data.google.is_some() || data.google_detached {
                                    Button {
                                        label: "Disconnect Google",
                                        text: "Disconnect",
                                        variant: Variant::Ghost,
                                        disabled: busy(),
                                        onclick: move |_| action.call(Action::Disconnect),
                                    }
                                }
                            }
                        }
                    }
                },
            } }
            SpaceDetails { space, busy, onupdated, onback }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// The window runs no Tokio runtime of its own: a Google sign-in left
    /// open in a browser waits on the hub's timer, not one that panics here.
    #[test]
    fn a_pending_google_sign_in_waits_without_its_own_runtime() {
        use margin_editor::testing::{open, render, text};
        let mut doc = open(VirtualDom::new(|| {
            let gateway = use_signal(|| Live::new(Endpoints::new("", "http://127.0.0.1:9", "")).ok());
            rsx! { div { id: "pending-google", PendingGoogle { space: "family", gateway, reload: |_| {} } } }
        }));
        render(&mut doc);
        assert!(text(&doc, "pending-google").contains("Check sign-in"));
    }

    /// What an action says shows above the settings, which scroll: a
    /// sign-in started at the bottom of a long page fails in view.
    #[test]
    fn what_an_action_says_stays_in_view_above_the_settings_that_scroll() {
        use crate::test_support::{serve, window_showing};
        use margin_editor::testing::{has, render, settle, tap, text};
        use std::time::Duration;
        let server = serve(|_, target, _| match target {
            "/_osom/health" => ("200 OK", "ok"),
            t if t.starts_with("/api/spaces/family/connections/google/start") => ("422 Unprocessable Entity", "Failed to deserialize the JSON body"),
            t if t.starts_with("/api/spaces/family/connections") => {
                ("200 OK", r#"{"telegram":[],"choices":{},"google_available":true,"google":null,"sign_in":null}"#)
            }
            t if t.starts_with("/api/spaces") => ("200 OK", r#"[{"id":"family","title":"Family","agent":"family","enabled":true}]"#),
            _ => ("200 OK", "{}"),
        });
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        let family = vec![SpaceInfo { id: "family".into(), title: "Family".into(), agent: "family".into(), enabled: true, ..Default::default() }];
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            // The window booted from this machine's setup: stop its sync.
            ui.start_sync.call(None);
            ui.sync.set(hub::Status::default());
            let zc = Arc::new(hub::ZeroClaw::new(&server.url, Some("tok".into())));
            ui.live.set(Some(Live::of(Endpoints::new("", &server.url, ""), None, zc)));
            ui.spaces.set(family.clone());
            ui.spaces_modal.set(true);
        });
        render(&mut doc);
        // The dialog reads the list of spaces as it opens, from this device's
        // cache, which has none for this gateway: give it the space again.
        settle(&mut doc, Duration::from_secs(10), |doc| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().spaces.peek().is_empty()));
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().spaces.set(family));
        render(&mut doc);
        tap(&mut doc, "space-edit-family");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-google-choices"));
        tap(&mut doc, "space-read-Drive");
        tap(&mut doc, "space-google-start");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-settings-notice"));
        render(&mut doc);
        assert!(text(&doc, "space-settings-notice").contains("Failed to deserialize"), "{}", text(&doc, "space-settings-notice"));
        let inside = |id: &str| doc.inner.borrow().query_selector(&format!("#space-settings-body #{id}")).unwrap().is_some();
        assert!(inside("space-google-choices") && !inside("space-settings-notice"), "the notice is pinned, out of what scrolls");
        tap(&mut doc, "space-settings-notice-dismiss");
        assert!(!has(&doc, "space-settings-notice"));
    }

    /// Sign-in started at the bottom of the long setup guide, which then
    /// goes: what comes next shows where the dialog was scrolled to, not
    /// blank space past the end of what is left.
    #[test]
    fn google_sign_in_started_below_its_setup_guide_shows_what_comes_next() {
        use crate::test_support::{serve, window_showing};
        use margin_editor::testing::{commit_text, has, render, settle, tap};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;
        let started = Arc::new(AtomicBool::new(false));
        let server = serve({
            let started = started.clone();
            move |_, target, _| match target {
                "/_osom/health" => ("200 OK", "ok".to_string()),
                "/health" => ("200 OK", "{}".to_string()),
                t if t.starts_with("/api/spaces/family/connections/google/start") => {
                    started.store(true, Ordering::Relaxed);
                    ("200 OK", "{}".to_string())
                }
                t if t.starts_with("/api/spaces/family/connections") => {
                    let sign_in = if started.load(Ordering::Relaxed) {
                        r#"{"stage":"waiting","url":"https://accounts.google.com/o/oauth2/v2/auth?x","access":{"drive":"read"}}"#
                    } else {
                        "null"
                    };
                    ("200 OK", format!(r#"{{"telegram":[],"choices":{{}},"google_available":false,"google_setup":"needs_web_client","google":null,"sign_in":{sign_in}}}"#))
                }
                t if t.starts_with("/api/spaces") => ("200 OK", r#"[{"id":"family","title":"Family","agent":"family","enabled":true}]"#.to_string()),
                _ => ("200 OK", "{}".to_string()),
            }
        });
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        let family = vec![SpaceInfo { id: "family".into(), title: "Family".into(), agent: "family".into(), enabled: true, ..Default::default() }];
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.start_sync.call(None);
            ui.sync.set(hub::Status::default());
            let zc = Arc::new(hub::ZeroClaw::new(&server.url, Some("tok".into())));
            ui.live.set(Some(Live::of(Endpoints::new("", &server.url, ""), None, zc)));
            ui.spaces.set(family.clone());
            ui.spaces_modal.set(true);
        });
        render(&mut doc);
        settle(&mut doc, Duration::from_secs(10), |doc| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().spaces.peek().is_empty()));
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().spaces.set(family));
        render(&mut doc);
        tap(&mut doc, "space-edit-family");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-google-client"));
        tap(&mut doc, "space-read-Drive");
        tap(&mut doc, "space-google-client");
        commit_text(&mut doc, r#"{"web":{"client_id":"x","client_secret":"y","redirect_uris":["http://127.0.0.1/_osom/google/callback"]}}"#);
        // Scrolled to the bottom of the guide, where the JSON goes.
        let body = margin_editor::testing::id(&doc, "space-settings-body");
        doc.inner.borrow_mut().scroll_by(body, 0.0, 10_000.0, blitz_dom::ScrollBehavior::Instant);
        render(&mut doc);
        tap(&mut doc, "space-google-start");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-google-continue"));
        render(&mut doc);
        let (offset, end) = {
            let dom = doc.inner.borrow();
            let node = dom.get_node(body).unwrap();
            (node.scroll_offset().y, f64::from(node.final_layout().scroll_height()))
        };
        assert!(offset <= end, "scrolled to {offset}, past the end of what is left ({end})");
    }
}

/// A bot for the tests: `telegram.osom_bot_<n>`, named `family_osom_bot`,
/// with `people`.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn test_bot(n: u64, people: &[&str]) -> TelegramChannel {
    TelegramChannel {
        username: Some("family_osom_bot".into()),
        people: people.iter().map(|p| p.to_string()).collect(),
        ..TelegramChannel::new(TelegramChannelId::osom_bot(n))
    }
}
