//! External accounts belong to a space. The creation form and account editor use the same choices.
mod details;
mod fields;
mod google;
mod telegram;

use super::*;
use details::SpaceDetails;
use fields::{CopyLine, SecretInput};
use google::GoogleClientSetup;
use hub::{
    Access, GatewayGmail, GoogleAccess, GoogleSetup, GoogleSignIn, SpaceInfo, TelegramChannel,
};
use telegram::{BotEntry, TelegramOnboarding};

const SETTINGS_FIELD: &str = "relative min-w-0 h-9 max-sm:h-11 px-2.5 flex items-center rounded-md border border-solid border-line-strong bg-surface focus-within:border-accent focus-within:outline-2 focus-within:outline-accent";
const DISCLOSURE_BUTTON: &str =
    "w-full justify-start [&[aria-expanded=false]_.tool-icon]:-rotate-90";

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
    fn choices(self) -> &'static [&'static str] {
        match self {
            Drive => &["Off", "Read", "Read + upload"],
            Gmail => &["Off", "Read"],
            Docs | Sheets => &["Off", "Read", "Read + edit"],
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

fn summary(a: GoogleAccess) -> String {
    [Drive, Gmail, Docs, Sheets]
        .into_iter()
        .filter_map(|s| {
            let idx = match s.get(a) {
                Access::Off => return None,
                Access::Read => 1,
                Access::Write => 2,
            };
            Some(format!("{} · {}", s.label(), s.choices()[idx]))
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

#[component]
pub(super) fn GooglePermissions(mut access: Signal<GoogleAccess>) -> Element {
    rsx! {
        div { class: "flex flex-col",
            for service in [Drive, Gmail, Docs, Sheets] {
                div {
                    key: "{service.label()}",
                    class: "min-w-0 flex flex-col min-[360px]:flex-row min-[360px]:items-center justify-between gap-x-3 gap-y-1 py-2 border-0 border-b border-solid border-line last:border-b-0",
                    span { class: "flex items-center gap-2 type-ui text-ink",
                        {service.icon().svg("w-4 h-4 flex-none text-muted")}
                        "{service.label()}"
                    }
                    div {
                        role: "group",
                        aria_label: service.label(),
                        class: "flex items-center self-start min-[360px]:self-auto gap-0.5 p-0.5 border border-solid border-line rounded-md bg-rail",
                        for (i, label) in service.choices().iter().enumerate() {
                            {
                                let level = [Access::Off, Access::Read, Access::Write][i];
                                rsx! {
                                    Button {
                                        key: "{label}",
                                        id: format!("space-permission-{service:?}-{i}"),
                                        label: format!("{} · {label}", service.label()),
                                        text: (*label).to_owned(),
                                        variant: Variant::Segment,
                                        class: "min-h-8 px-2 whitespace-nowrap",
                                        selected: Some(service.get(access()) == level),
                                        onclick: move |_| service.set(&mut access.write(), level),
                                    }
                                }
                            }
                        }
                    }
                }
            }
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
    Start(GoogleAccess, Option<GoogleSetup>),
    Confirm(String),
    Disconnect,
}

#[component]
fn BotRow(
    bot: TelegramChannel,
    busy: bool,
    ontest: EventHandler<TelegramChannel>,
    onremove: EventHandler<String>,
) -> Element {
    let test_bot = bot.clone();
    rsx! {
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
                Some(GoogleSignIn::Ready { account, .. }) => Some(account.access),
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
                Action::Confirm(ticket) => live
                    .zc
                    .confirm_google(&id, &ticket)
                    .await
                    .map(|_| "Google connected. Open a new agent chat to use its tools.".into()),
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
                            div { class: PAGE_META,
                                if data.google_detached { "Saved permissions" } else { "Current access" }
                                " · {summary(account.access)}"
                            }
                        }
                        if data.gateway_gmail.is_some() && (data.google_available || data.google.is_some()) {
                            div { class: "type-control text-ink", "Permissions for Osom sign-in" }
                        }
                        if data.gateway_gmail.is_some() && data.google_setup == Some(GoogleSetup::NeedsWebClient) && !add_google_account() && data.sign_in.is_none() {
                            div { Button { label: "Connect another Google account", text: "Connect another Google account", onclick: move |_| add_google_account.set(true) } }
                        }
                        if data.gateway_gmail.is_none() || data.google_available || data.google.is_some() || data.google_detached || data.sign_in.is_some() || add_google_account() {
                            p { class: "m-0 type-ui text-muted", "Read includes search. Edit access lets the agent create and update documents and spreadsheets." }
                            GooglePermissions { access }
                            if !data.google_available && data.sign_in.as_ref().is_none_or(|flow| match flow {
                                GoogleSignIn::Waiting { access: pending, .. } => *pending != access(),
                                GoogleSignIn::Ready { account, .. } => account.access != access(),
                                GoogleSignIn::Checking => false,
                                GoogleSignIn::Failed { .. } => true,
                            }) {
                                GoogleClientSetup { setup: data.google_setup, client_json, callback: ui.live().map(|live| live.zc.google_callback_url()).unwrap_or_default(),
                                    busy: busy(), onretry: move |_| status.restart() }
                            }
                            if let Some(sign_in) = data.sign_in {
                                match sign_in {
                                    GoogleSignIn::Waiting { url, access: requested } if requested == access() => rsx! {
                                        PendingGoogle { space: space.id.clone(), url, reload: move |_| status.restart() }
                                    },
                                    GoogleSignIn::Checking => rsx! {
                                        PendingGoogle { space: space.id.clone(), reload: move |_| status.restart() }
                                    },
                                    GoogleSignIn::Ready { account, ticket } if account.access == access() => {
                                        rsx! {
                                            div { class: "pt-2 flex flex-col gap-2",
                                                div { class: PAGE_META, "{summary(account.access)}" }
                                                Button {
                                                    label: format!("Connect {}", account.email),
                                                    text: format!("Connect {}", account.email),
                                                    class: "h-auto min-h-8 max-w-full py-1.5 [&>.tool-caption]:min-w-0 [&>.tool-caption]:whitespace-normal [&>.tool-caption]:break-all",
                                                    variant: Variant::Primary,
                                                    disabled: busy(),
                                                    onclick: move |_| action.call(Action::Confirm(ticket.clone())),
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
                                    disabled: busy() || !access().any() || !(data.google_available || (data.google_setup == Some(GoogleSetup::NeedsWebClient) && !client_json.read().trim().is_empty())),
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
