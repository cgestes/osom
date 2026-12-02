//! Telegram setup stays inside the space editor while BotFather opens in Telegram.
use super::*;
use super::group_privacy::GroupPrivacy;
use hub::{TelegramChannel, TelegramClaim, TelegramHealth, TelegramInvite, VerifiedBot, is_telegram_id};

const BOTFATHER_CREATE: &str = "https://t.me/BotFather?text=%2Fnewbot";
const BOTFATHER_EXISTING: &str = "https://t.me/BotFather?text=%2Fmybots";
const TOKEN_INSTRUCTIONS_ID: &str = "telegram-token-instructions";
const STEP_FOOTER: &str = "flex flex-wrap items-center justify-between gap-2 border-0 border-t border-solid border-line pt-3";
const GUIDE_TEXT: &str = "m-0 text-muted type-ui leading-relaxed";

/// The bot someone is invited to chat with: what the invite step uses of it.
#[derive(Clone, PartialEq)]
pub(crate) struct InviteTarget {
    pub(crate) channel: hub::TelegramChannelId,
    /// How the guide names the bot (`@family_osom_bot`).
    pub(crate) name: String,
    pub(crate) reads_groups: Option<bool>,
}

impl From<&TelegramChannel> for InviteTarget {
    fn from(bot: &TelegramChannel) -> Self {
        Self { channel: bot.channel.clone(), name: bot.display_name(), reads_groups: bot.reads_groups }
    }
}

/// Where the Telegram bot guide starts.
#[derive(Clone, PartialEq)]
pub(crate) enum BotEntry {
    /// A space with no bot yet: from BotFather to the first Start (Space
    /// settings' Add bot, the new-space wizard).
    New,
    /// Let someone else chat with a bot the space has: a one-time invite
    /// link to send them, or else the bot's token again, then their username.
    Person(InviteTarget),
    Test(TelegramChannel),
}

#[derive(Clone, PartialEq)]
enum Step {
    Create,
    Token { existing: bool },
    /// Waiting for someone to tap Start on the bot's one-time link.
    Start { bot: VerifiedBot, link: String },
    /// Allow a person by username or ID: for a bot ZeroClaw already runs,
    /// or when the Start link can't be used.
    Access(VerifiedBot),
    /// A one-time invite link to a bot ZeroClaw already runs, for someone
    /// else to open.
    Invite(InviteTarget),
    /// The Start tap connected `person`, and the bot greeted them.
    Connected { person: String, bot: VerifiedBot },
    Test(TelegramChannel),
}

impl Step {
    fn index(&self) -> usize {
        match self {
            Self::Create => 0,
            Self::Token { .. } => 1,
            Self::Start { .. } | Self::Access(_) | Self::Invite(_) => 2,
            Self::Connected { .. } | Self::Test(_) => 3,
        }
    }
    fn title(&self) -> &'static str {
        match self {
            Self::Create => "Create your Telegram bot",
            Self::Token { .. } => "Verify your bot",
            Self::Start { .. } => "Tap Start in Telegram",
            Self::Access(_) => "Choose who can chat",
            Self::Invite(_) => "Invite someone",
            Self::Connected { .. } => "Telegram is connected",
            Self::Test(_) => "Try your first chat",
        }
    }
}

#[component]
fn StepActions(
    busy: bool,
    error: Option<String>,
    onback: EventHandler<()>,
    children: Element,
) -> Element {
    rsx! {
        footer { class: "flex-none px-4 pb-[14px] flex flex-col gap-2",
            if let Some(message) = error {
                div { id: "telegram-step-error", class: "max-h-[25vh] overflow-y-auto break-words",
                    Banner { text: message, tone: Tone::Alert }
                }
            }
            div { class: STEP_FOOTER,
                Button { label: "Previous step", text: "Back", icon: Icon::Back, variant: Variant::Ghost,
                    disabled: busy, onclick: move |_| onback.call(()) }
                {children}
            }
        }
    }
}

/// Whether `text` has the shape of a token from BotFather: the bot's
/// number, a colon, then about 35 letters, digits, `_` and `-`.
pub(super) fn looks_like_bot_token(text: &str) -> bool {
    let Some((number, secret)) = text.trim().split_once(':') else { return false };
    (5..=12).contains(&number.len())
        && number.bytes().all(|b| b.is_ascii_digit())
        && (30..=50).contains(&secret.len())
        && secret.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn suggested_username(id: &str) -> String {
    let stem = id.replace('-', "_");
    let prefix = if stem.starts_with(|c: char| c.is_ascii_digit()) {
        "s_"
    } else {
        ""
    };
    let suffix = "_osom_bot";
    let stem: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(32 - prefix.len() - suffix.len())
        .collect();
    format!("{prefix}{}{suffix}", stem.trim_matches('_'))
}

#[component]
fn CreateBot(space: SpaceInfo, onnext: EventHandler<bool>) -> Element {
    let mut opened = use_signal(|| false);
    let name = format!(
        "{} assistant",
        space.display_title().chars().take(50).collect::<String>()
    );
    rsx! {
        p { class: GUIDE_TEXT, "Open @BotFather in Telegram. Tap Start if prompted, then send these three messages in order." }
        div { class: "flex flex-wrap items-center gap-2",
            Button { label: "Open BotFather", text: if opened() { "Reopen BotFather" } else { "Open BotFather" }, icon: Icon::Open,
                variant: if opened() { Variant::Default } else { Variant::Primary },
                onclick: move |_| { margin_runtime::open_url(BOTFATHER_CREATE); opened.set(true); } }
            Button { label: "Use an existing bot", text: "Use an existing bot", variant: Variant::Ghost,
                onclick: move |_| onnext.call(true) }
        }
        Rows {
            CopyLine { label: "Command for BotFather", value: "/newbot" }
            CopyLine { label: "When it asks for a name", value: name }
            CopyLine { label: "When it asks for a username", value: suggested_username(&space.id) }
        }
        if !cfg!(target_os = "ios") {
            div { class: "flex items-center gap-3",
                QrCode { text: BOTFATHER_CREATE, label: "QR code that opens BotFather", size: 112 }
                span { class: "type-hint text-muted", "Telegram on your phone? Scan this to open BotFather there." }
            }
        }
        p { class: "m-0 text-small leading-relaxed text-muted", "You can change the suggested names. If the username is taken, add a number before “bot”. Copy the token from BotFather’s last reply." }
        div { class: STEP_FOOTER, Button { id: "telegram-have-token", label: "I have a bot token", text: "I have a bot token", icon: Icon::Arrow, class: "ml-auto flex-row-reverse",
            variant: if opened() { Variant::Primary } else { Variant::Default }, onclick: move |_| onnext.call(false) } }
    }
}

#[component]
pub(super) fn BotToken(
    token: Signal<String>,
    busy: bool,
    #[props(default)] show_existing: bool,
    onverify: EventHandler<()>,
    onback: EventHandler<()>,
) -> Element {
    let mut instructions_open = use_signal(|| show_existing);
    let mut clipboard = use_signal(|| None::<ui::ScrollHandle>);
    let mut paste_note = use_signal(|| None::<&'static str>);
    let mut token = token;
    let expanded = instructions_open();
    let help_label = if expanded {
        "Hide token instructions"
    } else {
        "Show how to find a bot token"
    };
    rsx! {
        p { class: GUIDE_TEXT, "Paste the token from BotFather’s message. Osom checks it with Telegram as soon as it’s pasted." }
        div { class: "flex flex-col gap-1.5",
            onmounted: move |e| clipboard.set(ui::capture_scroll(&e)),
            label { r#for: "space-bot-token", class: "type-control text-ink", "Bot token" }
            div { class: "flex items-center gap-2",
                Field { id: "space-bot-token", value: token, secret: true, disabled: busy, class: "flex-auto", onenter: onverify, onescape: onback }
                if !cfg!(target_arch = "wasm32") {
                    Button { id: "telegram-paste-token", label: "Paste the bot token", text: "Paste", icon: Icon::Copy, disabled: busy,
                        onclick: move |_| {
                            match clipboard.peek().as_ref().and_then(ui::read_native_clipboard) {
                                Some(text) if looks_like_bot_token(&text) => {
                                    paste_note.set(None);
                                    token.set(text.trim().to_owned());
                                }
                                Some(_) => paste_note.set(Some("The clipboard doesn’t hold a bot token. Copy the whole token from BotFather’s last message.")),
                                None => paste_note.set(Some("Osom couldn’t read the clipboard. Paste into the field instead.")),
                            }
                        } }
                }
            }
            if let Some(note) = paste_note() {
                div { role: "status", class: "type-hint text-alert", "{note}" }
            } else {
                div { class: "type-hint text-muted", "Include the colon in the middle of the token." }
            }
        }
        div { class: "flex flex-col",
            Disclosure { id: "telegram-find-token", label: help_label, expanded,
                controls: TOKEN_INSTRUCTIONS_ID, ontoggle: move |_| instructions_open.toggle() }
            div { id: TOKEN_INSTRUCTIONS_ID, class: if expanded { "ml-4 mt-1 pl-3 border-0 border-l-2 border-solid border-line flex flex-col gap-2" },
                if expanded {
                    Rows { CopyLine { label: "Command for BotFather", value: "/mybots" } }
                    div { class: "text-small text-muted", "Send it to BotFather, choose your bot, then open API Token." }
                    div { class: "flex", Button { label: "Open my bots in BotFather", text: "Open BotFather", icon: Icon::Open,
                        onclick: move |_| margin_runtime::open_url(BOTFATHER_EXISTING) } }
                }
            }
        }
    }
}

fn health_message(status: TelegramHealth) -> &'static str {
    match status {
        TelegramHealth::Listening => {
            "The gateway is listening. Check that you started the bot from the Telegram account you authorized."
        }
        TelegramHealth::Inactive => {
            "The gateway reports this channel is inactive. Check that the channel and its space agent are enabled."
        }
        TelegramHealth::Error => {
            "The gateway reports a Telegram connection error. Check its network connection and verify the bot token again."
        }
        TelegramHealth::Unsupported => "This ZeroClaw build needs Telegram channel support.",
        TelegramHealth::Unknown => {
            "The gateway has not confirmed a listener yet. Wait a moment and check again."
        }
    }
}

/// The one-time Start link: open it in Telegram, tap Start, and the gateway
/// gives the bot to that account. Polls the gateway until it says so.
#[component]
fn StartTap(
    gateway: Signal<Option<Live>>,
    space_id: String,
    bot: VerifiedBot,
    link: String,
    /// Who tapped Start, as Telegram names them.
    onconnected: EventHandler<String>,
    onrenew: EventHandler<()>,
) -> Element {
    let mut state = use_signal(|| None::<TelegramClaim>);
    let id = space_id.clone();
    use_future(move || {
        let id = id.clone();
        async move {
            loop {
                hub::pause(std::time::Duration::from_secs(2)).await;
                let Some(live) = gateway() else { continue };
                match live.zc.telegram_claim(&id).await {
                    Ok(Some(TelegramClaim::Connected { person, .. })) => {
                        onconnected.call(person);
                        break;
                    }
                    Ok(Some(other)) => state.set(Some(other)),
                    Ok(None) => state.set(Some(TelegramClaim::Expired)),
                    Err(_) => {}
                }
            }
        }
    });
    let open = link.clone();
    let status = match state() {
        Some(TelegramClaim::Expired) => Err("This Start link expired.".to_string()),
        Some(TelegramClaim::Failed { message }) => Err(message),
        Some(TelegramClaim::Waiting { expires_in, .. }) => Ok(format!("Waiting for Start · the link works for {}", works_for(expires_in))),
        _ => Ok("Waiting for Start…".to_string()),
    };
    rsx! {
        p { class: GUIDE_TEXT, "Open @{bot.username} in Telegram and tap Start. Osom connects the account that taps it, so there is no username to type." }
        div { class: "flex",
            Button { id: "telegram-open-start", label: format!("Open @{} in Telegram", bot.username), text: "Open the bot and tap Start", icon: Icon::Open,
                variant: Variant::Primary, onclick: move |_| margin_runtime::open_url(&open) }
        }
        if !cfg!(target_os = "ios") {
            div { class: "flex items-center gap-3",
                QrCode { text: link.clone(), label: "QR code with the bot's one-time Start link", size: 128 }
                span { class: "type-hint text-muted", "Telegram on your phone? Scan this with it, then tap Start." }
            }
        }
        Rows { CopyLine { label: "Or copy the link to another device", value: link.clone() } }
        LinkStatus { id: "telegram-start-status", status, renew: "Get a new Start link", onrenew }
        Banner { text: "Whoever taps Start first with this link can chat with the space. Open it yourself; don't forward it.", tone: Tone::Neutral }
    }
}

/// How long a link still works, in words.
fn works_for(seconds: u64) -> String {
    match seconds {
        s if s >= 2 * 3600 => format!("about {} more hours", s / 3600),
        s => format!("about {} more min", s.div_ceil(60)),
    }
}

/// Where a one-time link stands: a status line while it waits, or what went
/// wrong, with a button for a new link.
#[component]
fn LinkStatus(id: &'static str, status: Result<String, String>, renew: &'static str, onrenew: EventHandler<()>) -> Element {
    match status {
        Ok(waiting) => rsx! { div { id, role: "status", class: "type-hint text-muted", "{waiting}" } },
        Err(problem) => rsx! {
            Banner { id, text: problem, tone: Tone::Warn,
                actions: rsx! { Button { label: renew, text: "New link", onclick: move |_| onrenew.call(()) } } }
        },
    }
}

/// A one-time invite link to `bot`, which ZeroClaw already runs, to send to
/// the person to add. The gateway makes it when this opens, then says when
/// someone used it: every 2 s for a minute, then every 15 s. Closing this
/// leaves the link working.
#[component]
fn InviteLink(
    gateway: Signal<Option<Live>>,
    space_id: String,
    space_title: String,
    target: InviteTarget,
    /// (who opened it, as Telegram names them; the bot's @username)
    onjoined: EventHandler<(String, String)>,
    onrenew: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let mut made = use_signal(|| None::<Result<TelegramInvite, String>>);
    let mut state = use_signal(|| None::<TelegramClaim>);
    let (id, channel) = (space_id.clone(), target.channel.clone());
    use_future(move || {
        let (id, channel) = (id.clone(), channel.clone());
        async move {
            let Some(live) = gateway.peek().clone() else {
                made.set(Some(Err("Connect to the gateway, then try again.".into())));
                return;
            };
            let invite = match live.zc.start_telegram_invite(&id, &channel).await {
                Ok(invite) => invite,
                Err(e) => {
                    made.set(Some(Err(e)));
                    return;
                }
            };
            state.set(Some(TelegramClaim::Waiting { link: invite.link.clone(), expires_in: invite.expires_in }));
            made.set(Some(Ok(invite.clone())));
            for polls in 0u32.. {
                hub::pause(std::time::Duration::from_secs(if polls < 30 { 2 } else { 15 })).await;
                let Some(live) = gateway.peek().clone() else { continue };
                match live.zc.telegram_invite(&id, &invite.id).await {
                    Ok(TelegramClaim::Connected { person, username, .. }) => {
                        onjoined.call((person, username));
                        break;
                    }
                    Ok(claim) => {
                        let expired = claim == TelegramClaim::Expired;
                        state.set(Some(claim));
                        if expired {
                            break;
                        }
                    }
                    Err(_) => {}
                }
            }
        }
    });
    let invite = match made() {
        None => return rsx! { div { id: "telegram-invite-status", role: "status", class: "type-hint text-muted", "Making a link…" } },
        Some(Err(problem)) => return rsx! {
            Banner { id: "telegram-invite-status", text: problem, tone: Tone::Alert,
                actions: rsx! { Button { label: "Try making the invite link again", text: "Try again", onclick: move |_| onrenew.call(()) } } }
        },
        Some(Ok(invite)) => invite,
    };
    let status = match state() {
        Some(TelegramClaim::Waiting { expires_in, .. }) => Ok(format!("Waiting for them to open it · the link works for {}", works_for(expires_in))),
        _ => Err("This link expired or was cancelled.".to_string()),
    };
    let cancel = {
        let (id, invite) = (space_id.clone(), invite.id.clone());
        move |_| {
            if let Some(live) = gateway() {
                let (id, invite) = (id.clone(), invite.clone());
                spawn(async move { let _ = live.zc.cancel_telegram_invite(&id, &invite).await; });
            }
            onclose.call(());
        }
    };
    let name = target.name;
    rsx! {
        p { class: GUIDE_TEXT, "Send this link to the person you want to add, in a message or an email. When they open it in Telegram and tap Start, they can chat with {space_title}’s agent through {name}, and the bot says hello." }
        Rows { CopyLine { label: "Invite link", value: invite.link.clone() } }
        div { class: "flex items-center gap-3",
            QrCode { text: invite.link.clone(), label: "QR code with the invite link", size: 128 }
            span { class: "type-hint text-muted", "With them? They can scan this with their phone’s camera." }
        }
        LinkStatus { id: "telegram-invite-status", status, renew: "Make a new invite link", onrenew }
        Banner { text: "The link works once: whoever opens it first can chat with the space. Send it only to the person you are adding. It keeps working after you close this, for a day.", tone: Tone::Neutral,
            actions: rsx! { Button { id: "telegram-cancel-invite", label: "Cancel the invite link", text: "Cancel link", variant: Variant::Ghost, onclick: cancel } } }
    }
}

/// Who tries the first chat: the person just let in (`sender`), or else the
/// bot's only person, by the name Telegram gave when it gave one.
fn test_account(bot: &TelegramChannel, sender: &str) -> String {
    let who = match (sender.trim().trim_start_matches('@'), bot.people.as_slice()) {
        ("", [only]) => only.as_str(),
        (who, _) => who,
    };
    if who.is_empty() {
        return "the account you authorized".into();
    }
    match bot.person(who) {
        (_, None) if is_telegram_id(who) => format!("the account with Telegram ID {who}"),
        (name, _) => name,
    }
}

#[component]
fn TestChat(
    gateway: Signal<Option<Live>>,
    space_id: String,
    bot: TelegramChannel,
    sender: String,
    onfinish: EventHandler<()>,
    /// The bot changed (it reads its groups now): read the space's bots again.
    onchanged: EventHandler<()>,
) -> Element {
    let mut checking = use_signal(|| false);
    let mut result = use_signal(|| None::<(String, Tone)>);
    let account = test_account(&bot, &sender);
    let (privacy, name, reads_groups) = (bot.channel.clone(), bot.display_name(), bot.reads_groups);
    let privacy_space = space_id.clone();
    rsx! {
        if let Some(name) = &bot.username {
            p { class: GUIDE_TEXT, "@{name} is connected. Open its private chat from {account}." }
            {
                let url = model::bot_link(name);
                rsx! { div { class: "flex",
                    Button { label: format!("Open @{name} in Telegram"), text: "Open bot in Telegram", icon: Icon::Open,
                        variant: Variant::Primary, onclick: move |_| margin_runtime::open_url(&url) }
                } }
            }
        } else {
            p { class: GUIDE_TEXT, "On {account}, open the existing Telegram chat for the gateway channel {bot.channel}." }
        }
        Rows {
            CopyLine { label: "Tap Start, or send this command in an existing chat", value: "/start" }
        }
        p { class: "m-0 text-small leading-relaxed text-muted", "When your space’s agent replies, return to Osom." }
        div { class: STEP_FOOTER,
            Button { label: "Check Telegram gateway", text: if checking() { "Checking…" } else { "No reply? Check gateway" },
                variant: Variant::Ghost, disabled: checking(), onclick: move |_| {
                    if *checking.peek() { return; }
                    let Some(live) = gateway() else { result.set(Some(("Connect to the gateway, then try again.".into(), Tone::Warn))); return };
                    let id = space_id.clone();
                    let channel = bot.channel.clone();
                    checking.set(true);
                    result.set(None);
                    spawn(async move {
                        result.set(Some(match live.zc.telegram_health(&id, &channel).await {
                            Ok(health) => (health_message(health).into(), if health == TelegramHealth::Listening {Tone::Ok} else {Tone::Warn}),
                            Err(e) => (e, Tone::Alert),
                        }));
                        checking.set(false);
                    });
                } }
            Button { label: "I received a reply", text: "I received a reply", icon: Icon::Check, onclick: move |_| onfinish.call(()) }
        }
        if let Some((text, tone)) = result() { Banner { text, tone } }
        GroupPrivacy { gateway, space_id: privacy_space, channel: privacy, name, reads_groups, ondone: move |_| onchanged.call(()) }
    }
}

/// The Telegram bot guide for `space`, in four steps from `entry`.
#[component]
pub(crate) fn TelegramOnboarding(
    gateway: Signal<Option<Live>>,
    space: SpaceInfo,
    mut busy: Signal<bool>,
    entry: BotEntry,
    onconnected: EventHandler<()>,
    onclose: EventHandler<Option<String>>,
) -> Element {
    let mut step = use_signal(|| match entry {
        BotEntry::New => Step::Create,
        BotEntry::Person(bot) => Step::Invite(bot),
        BotEntry::Test(bot) => Step::Test(bot),
    });
    let mut token = use_signal(String::new);
    let cancel_id = space.id.clone();
    let mut peer = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut access_note = use_signal(|| None::<String>);
    let mut invites = use_signal(|| 0u32);
    let id = space.id.clone();
    let advance = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        let stage = step.peek().clone();
        if !matches!(stage, Step::Token { .. } | Step::Access(_)) {
            return;
        }
        access_note.set(None);
        let Some(live) = gateway() else {
            error.set(Some("Connect to the gateway, then try again.".into()));
            return;
        };
        let raw = token.peek().trim().to_owned();
        if raw.is_empty() {
            return;
        }
        let identity = peer.peek().trim().to_owned();
        if let Step::Access(bot) = &stage {
            if identity.is_empty() {
                return;
            }
            if bot.is_bot_identity(&identity) {
                error.set(Some("That identity belongs to the bot. Enter your personal Telegram username or numeric ID.".into()));
                return;
            }
        }
        let id = id.clone();
        busy.set(true);
        error.set(None);
        spawn(async move {
            let next = match stage {
                Step::Token { .. } => match live.zc.verify_telegram(&id, &raw).await {
                    Ok(bot) => Ok(match live.zc.start_telegram_claim(&id, &raw).await {
                        Ok(TelegramClaim::Waiting { link, .. }) => Step::Start { bot, link },
                        Ok(_) => Step::Access(bot),
                        Err(why) => {
                            // A bot ZeroClaw already runs takes a username instead.
                            access_note.set(Some(why));
                            Step::Access(bot)
                        }
                    }),
                    Err(e) => Err(e),
                },
                Step::Access(bot) => live
                    .zc
                    .connect_verified_telegram(&id, &raw, &identity, &bot)
                    .await
                    .map(|connected| {
                        token.set(String::new());
                        peer.set(identity.clone());
                        onconnected.call(());
                        Step::Test(connected)
                    }),
                _ => unreachable!(),
            };
            match next {
                Ok(next) => step.set(next),
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    });
    // A pasted token is checked straight away, once per value.
    let mut checked_token = use_signal(String::new);
    use_effect(move || {
        let value = token.read().trim().to_owned();
        if matches!(*step.read(), Step::Token { .. })
            && looks_like_bot_token(&value)
            && *checked_token.peek() != value
            && !*busy.peek()
        {
            checked_token.set(value);
            advance.call(());
        }
    });
    let back = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        error.set(None);
        let previous = match &*step.peek() {
            Step::Create | Step::Test(_) | Step::Connected { .. } | Step::Invite(_) => None,
            Step::Token { .. } => Some(Step::Create),
            Step::Start { .. } | Step::Access(_) => Some(Step::Token { existing: false }),
        };
        if matches!(*step.peek(), Step::Start { .. })
            && let Some(live) = gateway()
        {
            let id = cancel_id.clone();
            spawn(async move { let _ = live.zc.cancel_telegram_claim(&id).await; });
        }
        if let Some(previous) = previous {
            step.set(previous);
        } else {
            onclose.call(None);
        }
    });
    let current = step();
    let index = current.index();
    let (location, icon) = match &current {
        Step::Create | Step::Start { .. } | Step::Connected { .. } | Step::Test(_) => ("In Telegram", Icon::Telegram),
        Step::Token { .. } | Step::Access(_) | Step::Invite(_) => ("In Osom", Icon::Sliders),
    };
    let title = current.title();
    let crumb = format!("{} · Telegram", space.display_title());
    let (content, submit) = match current {
        Step::Create => (
            rsx! { CreateBot { space, onnext: move |existing| step.set(Step::Token { existing }) } },
            None,
        ),
        Step::Token { existing } => (
            rsx! { BotToken { token, show_existing: existing, busy: busy(), onverify: advance, onback: back } },
            Some(rsx! {
                Button { id: "telegram-verify", label: "Verify bot", text: if busy() { "Checking Telegram…" } else { "Verify bot" },
                    variant: Variant::Primary, disabled: busy() || token.read().trim().is_empty(), onclick: move |_| advance.call(()) }
            }),
        ),
        Step::Start { bot, link } => {
            let fallback = bot.clone();
            let verified = bot.clone();
            let space_id = space.id.clone();
            (
                rsx! { StartTap { key: "{link}", gateway, space_id: space.id.clone(), bot, link,
                    onconnected: move |person: String| {
                        token.set(String::new());
                        onconnected.call(());
                        step.set(Step::Connected { person, bot: verified.clone() });
                    },
                    onrenew: move |_| { step.set(Step::Token { existing: false }); advance.call(()); },
                } },
                Some(rsx! {
                    Button { id: "telegram-use-username", label: "Enter a username instead", variant: Variant::Ghost,
                        onclick: move |_| {
                            if let Some(live) = gateway() {
                                let id = space_id.clone();
                                spawn(async move { let _ = live.zc.cancel_telegram_claim(&id).await; });
                            }
                            step.set(Step::Access(fallback.clone()));
                        } }
                }),
            )
        }
        Step::Connected { person, bot } => {
            let username = bot.username.clone();
            let url = model::bot_link(&username);
            let title = space.display_title().to_owned();
            let name = format!("@{username}");
            (
                rsx! {
                    p { class: GUIDE_TEXT, "{person} can now chat with {title}’s agent. The bot just said hello in Telegram." }
                    div { class: "flex flex-wrap gap-2",
                        Button { label: format!("Open @{username} in Telegram"), text: "Open the chat", icon: Icon::Open,
                            onclick: move |_| margin_runtime::open_url(&url) }
                        Button { id: "telegram-done", label: "Done", variant: Variant::Primary,
                            onclick: move |_| onclose.call(Some(format!("@{username} is connected."))) }
                    }
                    GroupPrivacy { gateway, space_id: space.id.clone(), channel: bot.channel, name, reads_groups: bot.reads_groups,
                        ondone: move |_| onconnected.call(()) }
                    p { class: "m-0 text-small leading-relaxed text-muted", "To let someone else chat with the bot, choose Add a person under Who can chat." }
                },
                None,
            )
        }
        Step::Access(bot) => (
            rsx! {
                div { class: "flex items-center gap-2 type-control text-telegram",
                    {Icon::Check.draw()} "Verified bot · @{bot.username}"
                }
                if let Some(note) = access_note() {
                    Banner { text: note, tone: Tone::Info }
                }
                p { class: GUIDE_TEXT, "In Telegram, find your personal username under Settings → Edit Profile. If it’s empty, set one there or use your numeric Telegram ID." }
                div { class: "flex flex-col gap-1.5",
                    label { r#for: "space-bot-peer", class: "type-control text-ink", "Your Telegram username or numeric user ID" }
                    Field { id: "space-bot-peer", value: peer, placeholder: "@yourname", disabled: busy(), onenter: advance, onescape: back }
                }
            },
            Some(rsx! {
                Button { id: "telegram-connect", label: "Connect bot", text: if busy() { "Connecting…" } else { "Connect bot" },
                    variant: Variant::Primary, disabled: busy() || peer.read().trim().is_empty(), onclick: move |_| advance.call(()) }
            }),
        ),
        Step::Invite(target) => {
            let (channel, reads_groups) = (target.channel.clone(), target.reads_groups);
            (
                rsx! { InviteLink { key: "{invites}", gateway, space_id: space.id.clone(), space_title: space.display_title().to_owned(), target,
                    onjoined: move |(person, username): (String, String)| {
                        onconnected.call(());
                        step.set(Step::Connected { person, bot: VerifiedBot { channel: channel.clone(), username, reads_groups } });
                    },
                    onrenew: move |_| invites += 1,
                    onclose: move |_| onclose.call(None),
                } },
                Some(rsx! {
                    Button { id: "telegram-use-username", label: "Enter a username instead", variant: Variant::Ghost,
                        onclick: move |_| step.set(Step::Token { existing: true }) }
                }),
            )
        }
        Step::Test(bot) => {
            let name = bot.display_name();
            (
                rsx! { TestChat { gateway, space_id: space.id, bot, sender: peer(),
                onfinish: move |_| onclose.call(Some(format!("You confirmed a reply from {name}."))),
                onchanged: move |_| onconnected.call(()) } },
                None,
            )
        }
    };
    rsx! {
        div {
            id: "telegram-onboarding", class: "min-h-0 flex flex-col",
            onkeydown: move |e| if e.key() == Key::Named(NamedKey::Escape) { e.stop_propagation(); back.call(()); },
            ui::DialogHeader { key: "{index}", crumb, title, title_id: SPACE_DIALOG_TITLE.to_string(), focus: true,
                action: rsx! {
                    Button { label: if index == 3 { "Back to space settings" } else { "Cancel bot setup" },
                        text: if index == 3 { "Back to space" } else { "Cancel" }, variant: Variant::Ghost,
                        disabled: busy(), onclick: move |_| onclose.call(None) }
                },
            }
            div { class: SPACE_DIALOG_BODY,
                Card { class: "min-h-0 flex flex-col overflow-hidden !p-0",
                    div { id: "telegram-step-content", class: "min-h-0 overflow-y-auto px-4 py-[14px]",
                        CardTitle { text: location, icon, note: format!("Step {} of 4", index + 1) }
                        div { class: "flex flex-col gap-3", {content} }
                    }
                    if let Some(button) = submit {
                        StepActions { busy: busy(), error: error(), onback: back, {button} }
                    }
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn telegram_name_suggestions_fit_botfathers_username_rules() {
        for id in ["family", "123", "a", "a-b", &"a".repeat(64)] {
            let name = suggested_username(id);
            assert!((5..=32).contains(&name.len()));
            assert!(name.as_bytes()[0].is_ascii_alphabetic());
            assert!(name.ends_with("bot"));
            assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
        }
        assert_eq!(suggested_username("family"), "family_osom_bot");
    }

    #[test]
    fn only_a_token_shaped_text_counts_as_a_bot_token() {
        assert!(looks_like_bot_token("123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"));
        assert!(looks_like_bot_token("  12345:Example-Wide_and_Narrow_1234567890123456\n"));
        for text in ["", "123456789", "abc:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw", "123456789:short", "123456789:has space in the middle of it 12345", "@family_osom_bot"] {
            assert!(!looks_like_bot_token(text), "{text}");
        }
    }

    #[test]
    fn the_chat_test_names_who_writes_first() {
        let mut bot = super::super::test_bot(1, &["4242"]);
        assert_eq!(test_account(&bot, "4242"), "the account with Telegram ID 4242");
        assert_eq!(test_account(&bot, ""), "the account with Telegram ID 4242", "the bot's only person");
        bot.names.insert("4242".into(), hub::TelegramName { first: "Sam".into(), last: "Kim".into(), username: None });
        assert_eq!(test_account(&bot, "4242"), "Sam Kim");
        assert_eq!(test_account(&bot, "@zoe_k"), "@zoe_k");
        bot.people.push("zoe_k".into());
        assert_eq!(test_account(&bot, ""), "the account you authorized");
    }

    #[test]
    fn the_start_step_shows_its_one_time_link() {
        use margin_editor::testing::{has, open, text};
        let mut doc = open(VirtualDom::new(|| {
            let gateway = use_signal(|| None::<Live>);
            let bot = VerifiedBot { channel: hub::TelegramChannelId::osom_bot(1), username: "family_osom_bot".into(), reads_groups: None };
            rsx! { div { id: "start-step",
                StartTap { gateway, space_id: "family", bot, link: "https://t.me/family_osom_bot?start=abc", onconnected: |_| {}, onrenew: |_| {} }
            } }
        }));
        margin_editor::testing::render(&mut doc);
        let shown = text(&doc, "start-step");
        assert!(shown.contains("https://t.me/family_osom_bot?start=abc"), "the link can be opened on another device");
        assert!(shown.contains("don't forward it"));
        assert!(has(&doc, "telegram-open-start") && has(&doc, "telegram-start-status"));
    }

    #[test]
    fn add_a_person_sends_an_invite_link_and_shows_who_opened_it() {
        use margin_editor::testing::{has, open, settle, text};
        use std::sync::atomic::{AtomicUsize, Ordering};
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        const LINK: &str = "https://t.me/family_osom_bot?start=Code1";
        let gateway = crate::test_support::serve(|method, target, body| match (method, target) {
            ("POST", "/api/spaces/family/connections/telegram/invite") => {
                assert!(body.contains("telegram.osom_bot_1"), "{body}");
                ("200 OK", format!(r#"{{"id":"inv1","link":"{LINK}","expires_in":86400}}"#))
            }
            ("GET", "/api/spaces/family/connections/telegram/invite/inv1") => match ASKED.fetch_add(1, Ordering::SeqCst) {
                0 => ("200 OK", format!(r#"{{"stage":"waiting","link":"{LINK}","expires_in":86398}}"#)),
                _ => ("200 OK", r#"{"stage":"connected","channel":"telegram.osom_bot_1","username":"family_osom_bot","person":"Nikki K (@NikkiKer)"}"#.to_string()),
            },
            _ => panic!("unexpected {method} {target}"),
        });
        let url = gateway.url.clone();
        let mut doc = open(VirtualDom::new_with_props(
            move |url: String| {
                let gateway = use_signal(|| Some(Live {
                    endpoints: Endpoints::new("family", &url, "family"),
                    space: None,
                    zc: Arc::new(hub::ZeroClaw::new(&url, Some("device-a".into()))),
                }));
                let busy = use_signal(|| false);
                let space = SpaceInfo { id: "family".into(), title: "Family".into(), enabled: true, ..Default::default() };
                let bot = super::super::test_bot(1, &["4242"]);
                rsx! { TelegramOnboarding { gateway, space, busy, entry: BotEntry::Person((&bot).into()), onconnected: |_| {}, onclose: |_| {} } }
            },
            url,
        ));
        settle(&mut doc, std::time::Duration::from_secs(5), |doc| text(doc, "telegram-onboarding").contains(LINK));
        let shown = text(&doc, "telegram-onboarding");
        assert!(shown.contains("Invite someone") && shown.contains(LINK), "{shown}");
        assert!(shown.contains("works for about 24 more hours"), "{shown}");
        assert!(has(&doc, "telegram-cancel-invite") && has(&doc, "telegram-use-username"));
        assert!(!has(&doc, "space-bot-token"), "no token to paste: ZeroClaw runs the bot");

        settle(&mut doc, std::time::Duration::from_secs(10), |doc| text(doc, "telegram-onboarding").contains("can now chat"));
        let shown = text(&doc, "telegram-onboarding");
        assert!(shown.contains("Nikki K (@NikkiKer) can now chat with Family’s agent"), "{shown}");
        assert!(shown.contains("Telegram is connected"), "{shown}");
    }

    #[test]
    fn an_invite_link_that_cant_be_made_leaves_the_username_way() {
        use margin_editor::testing::{has, open, render, tap, text};
        let mut doc = open(VirtualDom::new(|| {
            let gateway = use_signal(|| None::<Live>);
            let busy = use_signal(|| false);
            let space = SpaceInfo { id: "family".into(), enabled: true, ..Default::default() };
            let bot = super::super::test_bot(1, &["4242"]);
            rsx! { TelegramOnboarding { gateway, space, busy, entry: BotEntry::Person((&bot).into()), onconnected: |_| {}, onclose: |_| {} } }
        }));
        render(&mut doc);
        assert!(text(&doc, "telegram-invite-status").contains("Connect to the gateway"));
        tap(&mut doc, "telegram-use-username");
        assert!(has(&doc, "space-bot-token"), "the bot's token, then their username, as before");
    }

    #[test]
    fn a_pasted_token_is_checked_without_pressing_verify() {
        use margin_editor::testing::{commit_text, open, tap, text};
        let mut doc = open(VirtualDom::new(|| {
            let gateway = use_signal(|| None::<Live>);
            let busy = use_signal(|| false);
            let space = SpaceInfo { id: "family".into(), enabled: true, ..Default::default() };
            rsx! { TelegramOnboarding { gateway, space, busy, entry: BotEntry::New, onconnected: |_| {}, onclose: |_| {} } }
        }));
        tap(&mut doc, "telegram-have-token");
        tap(&mut doc, "space-bot-token");
        commit_text(&mut doc, "1234567890:Example-Wide_and_Narrow_1234567890123456");
        // No gateway here: the check that started on its own reports that.
        assert!(text(&doc, "telegram-step-error").contains("Connect to the gateway"));
    }

    #[test]
    fn telegram_onboarding_native_token_help_is_reachable_and_the_field_is_masked() {
        use margin_editor::testing::{attribute, has, open, tap, text};
        const TOGGLE: &str = "telegram-find-token";
        let mut doc = open(VirtualDom::new(|| {
            let token = use_signal(String::new);
            rsx! { div { id: "native-telegram", BotToken { token, busy: false, onverify: |_| {}, onback: |_| {} } } }
        }));
        assert_eq!(
            attribute(&doc, "space-bot-token", "type").as_deref(),
            Some("password")
        );
        assert_eq!(
            attribute(&doc, TOGGLE, "aria-controls").as_deref(),
            Some(TOKEN_INSTRUCTIONS_ID)
        );
        assert_eq!(
            attribute(&doc, TOGGLE, "aria-expanded").as_deref(),
            Some("false")
        );
        assert!(text(&doc, TOGGLE).contains("Show how to find a bot token"));
        assert!(has(&doc, TOKEN_INSTRUCTIONS_ID));
        assert!(!text(&doc, "native-telegram").contains("/mybots"));
        tap(&mut doc, TOGGLE);
        assert_eq!(
            attribute(&doc, TOGGLE, "aria-expanded").as_deref(),
            Some("true")
        );
        assert!(text(&doc, TOGGLE).contains("Hide token instructions"));
        assert!(text(&doc, TOKEN_INSTRUCTIONS_ID).contains("/mybots"));
        tap(&mut doc, TOGGLE);
        assert_eq!(
            attribute(&doc, TOGGLE, "aria-expanded").as_deref(),
            Some("false")
        );
        assert!(!text(&doc, TOKEN_INSTRUCTIONS_ID).contains("/mybots"));
    }

    #[test]
    fn pasted_token_mask_follows_the_native_caret_and_selection() {
        use blitz_traits::shell::Viewport;
        use margin_editor::testing::{
            assert_focus, bounds, commit_text, id, open, render, select, tap, text, value,
        };
        const INPUT: &str = "space-bot-token";
        const MASK: &str = "space-bot-token-mask";
        const SAMPLE: &str = "1234567890:Example-Wide_and_Narrow_1234567890123456";
        let mut doc = open(VirtualDom::new(|| {
            let token = use_signal(String::new);
            rsx! {
                style { {ui::CSS} }
                BotToken { token, busy: false, onverify: |_| {}, onback: |_| {} }
            }
        }));
        tap(&mut doc, INPUT);
        commit_text(&mut doc, SAMPLE);
        assert_eq!(text(&doc, MASK), "•".repeat(SAMPLE.len()));
        assert_eq!(value(&doc, INPUT), SAMPLE);
        assert_focus(&doc, INPUT, [SAMPLE.len(); 2]);
        let dom = doc.inner.borrow();
        let input = dom
            .get_node(id(&doc, INPUT))
            .unwrap()
            .element_data()
            .unwrap()
            .text_input_data()
            .unwrap();
        let scale = input.editor.try_layout().unwrap().scale() as f64;
        let caret = input.editor.cursor_geometry(1.5).unwrap().x0 / scale;
        let [field_x, ..] = bounds(&doc, INPUT);
        let [mask_x, _, mask_width, _] = bounds(&doc, MASK);
        assert!(
            (mask_x + mask_width - field_x - caret).abs() <= 2.0,
            "mask ends at {} but caret is at {}",
            mask_x + mask_width,
            field_x + caret
        );
        drop(dom);
        select(&doc, INPUT, [2, 8]);
        commit_text(&mut doc, "00");
        let expected = format!("{}00{}", &SAMPLE[..2], &SAMPLE[8..]);
        assert_eq!(value(&doc, INPUT), expected);
        assert_eq!(text(&doc, MASK), "•".repeat(expected.len()));
        assert_focus(&doc, INPUT, [4; 2]);

        doc.inner.borrow_mut().set_viewport(Viewport {
            window_size: (280, 240),
            ..Default::default()
        });
        render(&mut doc);
        select(&doc, INPUT, [0, expected.len()]);
        let long = SAMPLE.repeat(2);
        commit_text(&mut doc, &long);
        assert_eq!(value(&doc, INPUT), long);
        let inner = doc.inner.borrow();
        let field = inner
            .get_node(id(&doc, INPUT))
            .unwrap()
            .element_data()
            .unwrap()
            .text_input_data()
            .unwrap();
        assert!(field.scroll_offset > 0.0);
        let [mask_x, _, _, _] = bounds(&doc, MASK);
        let [input_x, _, _, _] = bounds(&doc, INPUT);
        assert!((input_x - mask_x - f64::from(field.scroll_offset)).abs() <= 1.0);
    }

    #[test]
    fn telegram_validation_stays_visible_beside_verify_in_landscape() {
        use blitz_traits::shell::Viewport;
        use margin_editor::testing::{bounds, commit_text, has, open, press, render, tap, text};

        let mut doc = open(VirtualDom::new(|| {
            let gateway = use_signal(|| None);
            let busy = use_signal(|| false);
            let space = SpaceInfo {
                id: "example".into(),
                enabled: true,
                ..Default::default()
            };
            rsx! {
                style { {ui::CSS} }
                div { class: "h-screen flex flex-col",
                    TelegramOnboarding { gateway, space, busy, entry: BotEntry::New, onconnected: |_| {}, onclose: |_| {} }
                }
            }
        }));
        tap(&mut doc, "telegram-have-token");
        tap(&mut doc, "space-bot-token");
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(has(&doc, "telegram-have-token"));
        assert!(!has(&doc, "telegram-verify"));
        tap(&mut doc, "telegram-have-token");
        assert!(has(&doc, "telegram-verify"));
        tap(&mut doc, "space-bot-token");
        commit_text(&mut doc, "example-token");
        tap(&mut doc, "telegram-find-token");

        doc.inner.borrow_mut().set_viewport(Viewport {
            window_size: (800, 350),
            ..Default::default()
        });
        render(&mut doc);
        tap(&mut doc, "telegram-verify");
        assert!(text(&doc, "telegram-step-error").contains("Connect to the gateway"));
        let [_, content_y, _, content_h] = bounds(&doc, "telegram-step-content");
        let [_, error_y, _, error_h] = bounds(&doc, "telegram-step-error");
        let [_, verify_y, _, verify_h] = bounds(&doc, "telegram-verify");
        assert!(content_h > 0.0 && content_y + content_h <= error_y + 1.0);
        assert!(error_h > 0.0 && error_y >= 0.0 && error_y + error_h <= verify_y + 1.0);
        assert!(verify_h > 0.0 && verify_y + verify_h <= 350.0);
    }
}
