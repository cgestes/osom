//! External accounts belong to a space. The creation form and account editor use the same choices.
use super::*;
use hub::{Access, GoogleAccess, GoogleSignIn, SpaceInfo};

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
                    class: "py-1.5 flex items-center justify-between flex-wrap gap-1 border-0 border-b border-solid border-line",
                    span { class: "text-[13px] font-medium", "{service.label()}" }
                    div {
                        role: "group",
                        aria_label: service.label(),
                        class: "flex gap-0.5 items-center",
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
                                        class: "min-h-8 px-2",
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
    AddBot(String, String),
    RemoveBot(String),
    Start(GoogleAccess),
    Confirm(String),
    Disconnect,
}

#[component]
pub(super) fn SpaceConnections(
    space: SpaceInfo,
    onback: EventHandler<()>,
) -> Element {
    let ui = use_context::<Ui>();
    let id = use_hook(|| space.id.clone());
    let resource_id = id.clone();
    let mut status = use_resource(move || {
        let live = ui.live();
        let id = resource_id.clone();
        async move {
            live.ok_or("Connect to the gateway to manage integrations.")?
                .zc
                .space_connections(&id)
                .await
        }
    });
    let mut access = use_signal(GoogleAccess::default);
    let mut bot_form = use_signal(|| false);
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
            if data.choices.telegram && data.telegram.is_empty() {
                bot_form.set(true);
            }
            initialized.set(true);
        }
    });
    let mut bot = use_signal(String::new);
    let peer = use_signal(String::new);

    let mut busy = use_signal(|| false);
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
                Action::AddBot(token, identity) => live
                    .zc
                    .connect_telegram(&id, &token, &identity)
                    .await
                    .map(|name| {
                        bot.set(String::new());
                        bot_form.set(false);
                        format!("@{name} is connected.")
                    }),
                Action::RemoveBot(channel) => live
                    .zc
                    .disconnect_telegram(&id, &channel)
                    .await
                    .map(|_| "Bot disconnected.".into()),
                Action::Start(permissions) => live
                    .zc
                    .start_google(&id, permissions)
                    .await
                    .map(|_| String::new()),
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
    rsx! {
        div { class: "flex-none flex items-center justify-between gap-3 px-5 py-4 border-0 border-b border-solid border-line bg-surface",
            div { class: "min-w-0",
                div { class: CRUMB, "{space.display_title()}" }
                h1 { class: "m-0 text-ink font-display text-[22px]/[1.2] font-normal",
                    "Space connections"
                }
            }
            Button {
                label: "Back to spaces",
                icon: Icon::Back,
                text: "Spaces",
                variant: Variant::Ghost,
                onclick: move |_| onback.call(()),
            }
        }
        div { class: "flex-auto min-h-0 overflow-y-auto p-4 flex flex-col gap-3",
            if let Some((text, tone)) = notice() {
                Banner { text, tone }
            }
            match data {
                None => rsx! {
                    div { role: "status", class: PAGE_META, "Loading connections…" }
                },
                Some(Err(e)) => rsx! {
                    Banner { text: e, tone: Tone::Alert }
                    Button {
                        label: "Retry connections",
                        text: "Retry",
                        onclick: move |_| status.restart(),
                    }
                },
                Some(Ok(data)) => rsx! {
                    Card {
                        div { class: "flex flex-wrap items-center justify-between gap-2",
                            strong { "Telegram bot" }
                            Button {
                                label: if bot_form() { "Cancel bot setup" } else { "Add Telegram bot" },
                                text: if bot_form() { "Cancel" } else { "Add bot" },
                                variant: Variant::Default,
                                disabled: busy(),
                                onclick: move |_| {
                                    bot_form.toggle();
                                    bot.set(String::new());
                                },
                            }
                        }
                        for bot in data.telegram {
                            div {
                                key: "{bot.channel}",
                                class: "pt-2 flex items-center justify-between gap-2",
                                if let Some(name) = bot.username {
                                    Button {
                                        label: format!("Open @{name} in Telegram"),
                                        text: format!("@{name}"),
                                        icon: Icon::Open,
                                        variant: Variant::Ghost,
                                        onclick: move |_| margin_editor::open_url(&format!("https://t.me/{name}")),
                                    }
                                } else {
                                    span { class: PAGE_META, "{bot.channel}" }
                                }
                                if bot.channel.starts_with("telegram.osom_bot_") {
                                    Button {
                                        label: "Disconnect Telegram bot",
                                        text: "Disconnect",
                                        variant: Variant::Ghost,
                                        disabled: busy(),
                                        onclick: move |_| action.call(Action::RemoveBot(bot.channel.clone())),
                                    }
                                }
                            }
                        }
                        if bot_form() {
                            div { class: "flex flex-col gap-2 pt-3",
                                div { class: PAGE_META, "Open BotFather, send /newbot, then copy the bot token here." }
                                Button {
                                    label: "Open BotFather",
                                    icon: Icon::Open,
                                    variant: Variant::Default,
                                    text: "Open BotFather",
                                    onclick: move |_| margin_editor::open_url("https://t.me/BotFather"),
                                }
                                label { r#for: "space-bot-token", class: "text-[13px] font-medium", "Bot token" }
                                div { class: "relative flex h-8 items-center px-2 border border-solid border-line rounded-md bg-surface",
                                    input {
                                        id: "space-bot-token",
                                        r#type: "password",
                                        autocomplete: "off",
                                        spellcheck: "false",
                                        class: "min-w-0 w-full border-0 bg-transparent text-transparent caret-ink",
                                        value: "{bot}",
                                        oninput: move |e| bot.set(e.value()),
                                    }
                                    if !bot.read().is_empty() {
                                        span {
                                            aria_hidden: "true",
                                            class: "absolute left-2 pointer-events-none text-ink",
                                            "••••••••"
                                        }
                                    }
                                }
                                label { r#for: "space-bot-peer", class: "text-[13px] font-medium",
                                    "Your Telegram username or user ID"
                                }
                                div { class: "h-8 px-2 border border-solid border-line rounded-md bg-surface flex items-center",
                                    TextField {
                                        id: "space-bot-peer",
                                        value: peer,
                                        placeholder: "@username",
                                    }
                                }
                                Button {
                                    label: "Connect bot",
                                    text: "Connect bot",
                                    variant: Variant::Primary,
                                    disabled: busy() || bot.read().trim().is_empty() || peer.read().trim().is_empty(),
                                    onclick: move |_| action.call(Action::AddBot(bot.peek().clone(), peer.peek().clone())),
                                }
                            }
                        }
                    }
                    Card {
                        div { class: "flex flex-wrap items-center justify-between gap-2",
                            strong { "Google Workspace" }
                            if let Some(account) = &data.google {
                                Badge { text: account.email.clone(), tone: if data.google_detached { Tone::Warn } else { Tone::Ok } }
                            }
                        }
                        if data.google_detached {
                            Banner {
                                text: "Google access is paused. Reconnect the account or finish disconnecting it here.",
                                tone: Tone::Warn,
                            }
                        }
                        if let Some(account) = &data.google && account.access != access() {
                            div { class: PAGE_META, "Current access · {summary(account.access)}" }
                        }
                        div { class: PAGE_META,
                            "Read includes search. Editing lets the agent create and update documents or spreadsheets."
                        }
                        GooglePermissions { access }
                        if !data.google_available {
                            div { class: "pt-2 text-[12px] text-muted",
                                "Google sign-in needs a Web OAuth client on this gateway and MCP enabled in ZeroClaw."
                            }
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
                        div { class: "pt-2 flex flex-wrap items-center gap-2",
                            Button {
                                label:
                                if data.google.is_some() {
                                    "Change Google access"
                                } else {
                                    "Set up Google sign-in"
                                },
                                text: if data.google.is_some() { "Change access" } else { "Set up Google sign-in" },
                                variant: Variant::Default,
                                disabled: busy() || !access().any() || !data.google_available,
                                onclick: move |_| action.call(Action::Start(access())),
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
                },
            }
        }
    }
}
