//! External accounts belong to a space. The new-space wizard and the account editor use the same choices.
mod connect;
mod details;
mod fields;
mod google;
mod telegram;

use super::*;
pub(crate) use connect::{ConnectGoogle, ConnectTelegram};
use details::SpaceDetails;
use fields::CopyLine;
use google::GoogleClientSetup;
use google::GooglePermissions;
use hub::{
    Access, GatewayGmail, GoogleAccess, GoogleSetup, GoogleSignIn, SpaceInfo, TelegramChannel,
    telegram_person,
};
use telegram::{BotEntry, TelegramOnboarding};

#[derive(Clone, Copy, Debug)]
enum Service {
    Drive,
    Gmail,
    Docs,
    Sheets,
}
use Service::*;

impl Service {
    fn label(self) -> &'static str {
        match self {
            Drive => "Google Drive",
            Gmail => "Gmail",
            Docs => "Google Docs",
            Sheets => "Google Sheets",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Drive => Icon::Folder,
            Gmail => Icon::Inbox,
            Docs => Icon::File,
            Sheets => Icon::Table,
        }
    }
    fn choices(self) -> &'static [(Access, &'static str)] {
        use Access::{Off, Read, Write};
        match self {
            Drive => &[(Off, "Off"), (Read, "Read"), (Write, "Read + upload")],
            Gmail => &[(Off, "Off"), (Read, "Read")],
            Docs | Sheets => &[(Off, "Off"), (Read, "Read"), (Write, "Read + edit")],
        }
    }
    fn get(self, a: GoogleAccess) -> Access {
        match self {
            Drive => a.drive,
            Gmail if a.gmail => Access::Read,
            Gmail => Access::Off,
            Docs => a.docs,
            Sheets => a.sheets,
        }
    }
    fn set(self, a: &mut GoogleAccess, level: Access) {
        match self {
            Drive => a.drive = level,
            Gmail => a.gmail = level != Access::Off,
            Docs => a.docs = level,
            Sheets => a.sheets = level,
        }
    }
}

/// What a finished sign-in asked Google for. An older gateway does not say,
/// and only reports what was granted.
fn asked(requested: GoogleAccess, granted: GoogleAccess) -> GoogleAccess {
    if requested.any() { requested } else { granted }
}

pub(super) fn summary(a: GoogleAccess) -> String {
    [Drive, Gmail, Docs, Sheets]
        .into_iter()
        .filter_map(|service| {
            let selected = service.get(a);
            if selected == Access::Off {
                return None;
            }
            let (_, label) = service
                .choices()
                .iter()
                .find(|(level, _)| *level == selected)?;
            Some(format!("{} · {label}", service.label()))
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

/// A space's Google access as checkboxes: what the agent may search and
/// read, then, off unless ticked, what it may change. Changing a service
/// includes reading it; Gmail stays read-only.
#[component]
pub(super) fn GoogleChoices(mut access: Signal<GoogleAccess>, #[props(default)] disabled: bool) -> Element {
    const WRITES: [(Service, &str, &str); 3] = [
        (Drive, "Upload files to Drive", "Adds files from this space. It can’t change or delete your other files."),
        (Docs, "Create and edit Docs", "Any document this Google account can edit."),
        (Sheets, "Create and edit Sheets", "Any spreadsheet this Google account can edit."),
    ];
    let current = access();
    rsx! {
        div { id: "space-google-choices", class: "flex flex-col gap-3",
            fieldset { class: "m-0 p-0 border-0 min-w-0",
                legend { class: "p-0 mb-1 text-faint type-label uppercase", "Search and read" }
                div { class: "grid grid-cols-2 max-sm:grid-cols-1 gap-x-4",
                    for service in [Drive, Gmail, Docs, Sheets] {
                        CheckOption {
                            key: "{service.label()}",
                            id: format!("space-read-{service:?}"),
                            label: service.label(),
                            checked: service.get(current) != Access::Off,
                            disabled,
                            onclick: move |_| {
                                let on = service.get(access()) != Access::Off;
                                service.set(&mut access.write(), if on { Access::Off } else { Access::Read });
                            },
                        }
                    }
                }
            }
            fieldset { class: "m-0 p-0 border-0 min-w-0",
                legend { class: "p-0 mb-1 text-faint type-label uppercase", "Make changes" }
                for (service, label, hint) in WRITES {
                    CheckOption {
                        key: "{label}",
                        id: format!("space-write-{service:?}"),
                        label,
                        hint: hint.to_string(),
                        checked: service.get(current) == Access::Write,
                        disabled,
                        onclick: move |_| {
                            let on = service.get(access()) == Access::Write;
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
fn PendingGoogle(space: String, url: Option<String>, reload: EventHandler<()>) -> Element {
    let ui = use_context::<Ui>();
    use_future(move || {
        let live = ui.live();
        let id = space.clone();
        async move {
            let Some(live) = live else { return };
            loop {
                #[cfg(target_arch = "wasm32")]
                gloo_timers::future::TimeoutFuture::new(3000).await;
                #[cfg(not(target_arch = "wasm32"))]
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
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
                    label: "Continue with Google",
                    text: "Continue with Google",
                    icon: Icon::Open,
                    variant: Variant::Primary,
                    onclick: move |_| margin_editor::open_url(&url),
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
    RemoveBot(String),
    /// Stop one person (channel, identity) from chatting with a bot.
    RemovePerson(String, String),
    Start(GoogleAccess, Option<GoogleSetup>),
    /// Confirm the account Google returned, with the access it granted.
    Confirm(String, GoogleAccess),
    /// Keep the connected account with less access, without Google.
    Narrow(GoogleAccess),
    Disconnect,
}

#[component]
fn BotRow(
    bot: TelegramChannel,
    busy: bool,
    ontest: EventHandler<TelegramChannel>,
    onremove: EventHandler<String>,
    onaddperson: EventHandler<()>,
    onremoveperson: EventHandler<(String, String)>,
) -> Element {
    let test_bot = bot.clone();
    let mut confirming = use_signal(|| None::<String>);
    let bot_name = bot.display_name();
    let channel = bot.channel.clone();
    let listed = bot.enabled && !bot.unconfirmed;
    rsx! {
        div { class: "flex flex-col gap-1.5",
        div { class: "flex flex-wrap items-center gap-1.5",
            if let Some(name) = &bot.username {
                {
                    let url = format!("https://t.me/{name}");
                    rsx! { Button { label: format!("Open @{name} in Telegram"), text: format!("@{name}"), icon: Icon::Open,
                        class: "max-w-full [&>.tool-caption]:min-w-0 [&>.tool-caption]:truncate",
                        variant: Variant::Ghost, onclick: move |_| margin_editor::open_url(&url) } }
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
            if bot.channel.starts_with("telegram.osom_bot_") {
                Button { label: "Disconnect Telegram bot", text: "Disconnect", variant: Variant::Ghost,
                    disabled: busy, onclick: move |_| onremove.call(bot.channel.clone()) }
            }
        }
        if listed {
            div { id: "telegram-people-{channel}", class: "flex flex-col gap-1.5 pl-1",
                span { class: "text-faint type-label uppercase", "Who can chat" }
                div { class: "flex flex-wrap items-center gap-1.5",
                    for person in bot.people.clone() {
                        Tag { key: "{person}", label: telegram_person(&person),
                            action: rsx! {
                                Button { label: format!("Remove {}", telegram_person(&person)), text: "Remove", variant: Variant::Ghost,
                                    disabled: busy, onclick: { let person = person.clone(); move |_| confirming.set(Some(person.clone())) } }
                            } }
                    }
                    Button { label: format!("Let someone else chat with {bot_name}"), text: "Add a person", icon: Icon::Plus,
                        variant: Variant::Ghost, disabled: busy, onclick: move |_| onaddperson.call(()) }
                }
                if let Some(person) = confirming() {
                    Banner {
                        text: format!("Stop {} from chatting with {bot_name}? Everyone else keeps the bot.", telegram_person(&person)),
                        tone: Tone::Warn,
                        actions: rsx! {
                            Button { label: format!("Remove {}", telegram_person(&person)), text: "Remove", danger: true, disabled: busy,
                                onclick: { let channel = channel.clone(); move |_| {
                                    confirming.set(None);
                                    onremoveperson.call((channel.clone(), person.clone()));
                                } } }
                            Button { label: "Keep", variant: Variant::Ghost, onclick: move |_| confirming.set(None) }
                        },
                    }
                }
            }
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
                {Gmail.icon().svg("w-4 h-4 flex-none text-muted")} "Gmail"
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
    let mut status = use_resource(move || {
        let live = ui.live();
        let id = resource_id.clone();
        async move {
            if !enabled {
                return Err("Restore this space to manage its connections.".into());
            }
            live.ok_or("Connect to the gateway to manage integrations.")?
                .zc
                .space_connections(&id)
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
            let pending = match &data.sign_in {
                Some(GoogleSignIn::Waiting { access, .. }) => Some(*access),
                Some(GoogleSignIn::Ready { requested, account, .. }) => Some(asked(*requested, account.access)),
                _ => None,
            };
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
                Action::RemovePerson(channel, person) => live
                    .zc
                    .remove_telegram_person(&id, &channel, &person)
                    .await
                    .map(|_| format!("{} can no longer chat with this bot.", telegram_person(&person))),
                Action::Start(permissions, setup) => {
                    let client = (setup == Some(GoogleSetup::NeedsWebClient))
                        .then(|| client_json.peek().trim().to_owned());
                    let result = if setup.is_some() {
                        live.zc
                            .start_google_for_gateway(&id, permissions, client)
                            .await
                    } else {
                        live.zc.start_google(&id, permissions).await
                    };
                    result.map(|_| {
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
        SpaceDialogHeader { crumb: "Edit space", title: space.display_title().to_owned(),
            Button {
                label: "Back to spaces",
                icon: Icon::Back,
                text: "Spaces",
                variant: Variant::Ghost,
                disabled: busy(), onclick: move |_| onback.call(None),
            }
        }
        div { class: SPACE_DIALOG_BODY,
            if let Some((text, tone)) = notice() {
                Banner { text, tone }
            }
            if space.enabled { match data {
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
                        for bot in data.telegram {
                            BotRow { key: "{bot.channel}", bot, busy: busy(),
                                ontest: move |bot| wizard.set(Some(BotEntry::Test(bot))),
                                onremove: move |channel| action.call(Action::RemoveBot(channel)),
                                onaddperson: move |_| wizard.set(Some(BotEntry::Person)),
                                onremoveperson: move |(channel, person)| action.call(Action::RemovePerson(channel, person)),
                            }
                        }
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
                            GoogleChoices { access, disabled: busy() }
                            if !data.google_available && data.sign_in.as_ref().is_none_or(|flow| match flow {
                                GoogleSignIn::Waiting { access: pending, .. } => *pending != access(),
                                GoogleSignIn::Ready { requested, account, .. } => asked(*requested, account.access) != access(),
                                GoogleSignIn::Checking => false,
                                GoogleSignIn::Failed { .. } => true,
                            }) {
                                GoogleClientSetup { setup: data.google_setup, access: access(), client_json, callback: ui.live().map(|live| live.zc.google_callback_url()).unwrap_or_default(),
                                    busy: busy(), onretry: move |_| status.restart(), onescape: move |_| onback.call(None) }
                            }
                            if let Some(sign_in) = data.sign_in {
                                match sign_in {
                                    GoogleSignIn::Waiting { url, access: requested } if requested == access() => rsx! {
                                        PendingGoogle { space: space.id.clone(), url, reload: move |_| status.restart() }
                                    },
                                    GoogleSignIn::Checking => rsx! {
                                        PendingGoogle { space: space.id.clone(), reload: move |_| status.restart() }
                                    },
                                    GoogleSignIn::Ready { account, ticket, requested } if asked(requested, account.access) == access() && account.access != asked(requested, account.access) => {
                                        let requested = asked(requested, account.access);
                                        // Google lets people untick permissions on its own screen.
                                        let granted = account.access;
                                        rsx! {
                                            Banner {
                                                id: "space-google-partial",
                                                text: format!(
                                                    "Google didn't allow {}. {} can still be connected with {}.",
                                                    summary(requested.declined(granted)), account.email, summary(granted)
                                                ),
                                                tone: Tone::Warn,
                                                actions: rsx! {
                                                    Button { id: "space-google-keep-granted", label: "Connect with these permissions",
                                                        text: "Connect with these", variant: Variant::Primary, disabled: busy(),
                                                        onclick: move |_| action.call(Action::Confirm(ticket.clone(), granted)) }
                                                    Button { label: "Ask Google again", disabled: busy(),
                                                        onclick: move |_| action.call(Action::Start(requested, data.google_setup)) }
                                                },
                                            }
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
