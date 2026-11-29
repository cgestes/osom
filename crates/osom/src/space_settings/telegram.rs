//! Telegram setup stays inside the space editor while BotFather opens in Telegram.
use super::*;
use hub::{TelegramHealth, VerifiedBot};

const BOTFATHER_CREATE: &str = "https://t.me/BotFather?text=%2Fnewbot";
const BOTFATHER_EXISTING: &str = "https://t.me/BotFather?text=%2Fmybots";

#[derive(Clone, PartialEq)]
pub(super) enum BotEntry {
    New,
    Test(VerifiedBot),
}

#[derive(Clone, PartialEq)]
enum Step {
    Create,
    Token { existing: bool },
    Access(VerifiedBot),
    Test(VerifiedBot),
}

impl Step {
    fn index(&self) -> usize {
        match self {
            Self::Create => 0,
            Self::Token { .. } => 1,
            Self::Access(_) => 2,
            Self::Test(_) => 3,
        }
    }
    fn title(&self) -> &'static str {
        match self {
            Self::Create => "Create your Telegram bot",
            Self::Token { .. } => "Verify your bot",
            Self::Access(_) => "Choose who can chat",
            Self::Test(_) => "Try your first chat",
        }
    }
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
fn CopyLine(label: String, value: String) -> Element {
    let mut copied = use_signal(|| None::<bool>);
    #[cfg(not(target_arch = "wasm32"))]
    let mut handle = use_signal(|| None::<ui::ScrollHandle>);
    let copy_value = value.clone();
    rsx! {
        div {
            class: "min-w-0",
            onmounted: move |_e| {
                #[cfg(not(target_arch = "wasm32"))]
                handle.set(ui::capture_scroll(&_e));
            },
            div { class: "text-[12px] text-muted", "{label}" }
            div { class: "flex items-center gap-2 min-w-0",
                code { class: "min-w-0 flex-auto font-mono text-[13px] break-all select-text", "{value}" }
                Button {
                    label: format!("Copy {label}"), icon: if copied() == Some(true) { Icon::Check } else { Icon::Copy },
                    text: if copied() == Some(true) { "Copied" } else { "Copy" }, class: "min-h-9",
                    variant: Variant::Ghost,
                    onclick: move |_| {
                        #[cfg(not(target_arch = "wasm32"))]
                        copied.set(Some(handle.peek().as_ref().is_some_and(|h| ui::copy_native_clipboard(h, copy_value.clone()))));
                        #[cfg(target_arch = "wasm32")]
                        {
                            let written = hub::copy_to_clipboard_confirmed(&copy_value);
                            spawn(async move { copied.set(Some(written.await)); });
                        }
                    },
                }
            }
            if copied() == Some(false) {
                div { role: "status", class: PAGE_META, "Select the text to copy it manually." }
            }
        }
    }
}

#[component]
fn CreateBot(space: SpaceInfo, onnext: EventHandler<bool>) -> Element {
    let mut opened = use_signal(|| false);
    let name = format!(
        "{} assistant",
        space.display_title().chars().take(50).collect::<String>()
    );
    rsx! {
        p { class: "m-0 text-[14px] text-muted", "BotFather is Telegram’s bot creator. Open its chat, tap Start if prompted, then send the command below." }
        div { class: "flex flex-wrap items-center gap-2",
            Button { label: "Open BotFather", text: if opened() { "Reopen BotFather" } else { "Open BotFather" }, icon: Icon::Open,
                variant: if opened() { Variant::Default } else { Variant::Primary },
                onclick: move |_| { margin_editor::open_url(BOTFATHER_CREATE); opened.set(true); } }
            Button { label: "Use an existing bot", text: "Use an existing bot", variant: Variant::Ghost,
                onclick: move |_| onnext.call(true) }
        }
        div { class: "rounded-md border border-solid border-line bg-surface p-3 flex flex-col gap-2",
            CopyLine { label: "Command for BotFather", value: "/newbot" }
            CopyLine { label: "When it asks for a name", value: name }
            CopyLine { label: "When it asks for a username", value: suggested_username(&space.id) }
        }
        p { class: PAGE_META, "You can choose your own names. If the username is taken, add a number before “bot”. BotFather’s last reply contains the token. Copy it and return here." }
        div { class: "flex", Button { id: "telegram-have-token", label: "I have a bot token", text: "I have a bot token", icon: Icon::Arrow,
            variant: if opened() { Variant::Primary } else { Variant::Default }, onclick: move |_| onnext.call(false) } }
    }
}

#[component]
fn BotToken(
    mut token: Signal<String>,
    busy: bool,
    #[props(default)] show_existing: bool,
    onverify: EventHandler<()>,
) -> Element {
    let mut existing = use_signal(|| show_existing);
    rsx! {
        p { class: "m-0 text-[14px] text-muted", "Paste the token from BotFather’s message. Osom will ask Telegram which bot it belongs to." }
        div { class: "flex flex-col gap-1.5",
            label { r#for: "space-bot-token", class: "text-[13px] font-medium", "Bot token" }
            div { class: "relative flex h-10 items-center px-3 border border-solid border-line-strong rounded-md bg-surface focus-within:border-accent",
                input {
                    id: "space-bot-token", r#type: "password", autocomplete: "off", spellcheck: "false",
                    class: "min-w-0 w-full border-0 bg-transparent text-transparent caret-ink",
                    disabled: busy, value: "{token}",
                    oninput: move |e| token.set(e.value()),
                    onkeydown: move |e| if e.key() == Key::Named(NamedKey::Enter) { e.prevent_default(); onverify.call(()); },
                }
                if !token.read().is_empty() { span { aria_hidden: "true", class: "absolute left-3 pointer-events-none text-ink", "••••••••" } }
            }
            div { class: PAGE_META, "Copy only the token, including the colon in the middle." }
        }
        div { class: "flex",
            Button { id: "telegram-verify", label: "Verify bot", text: if busy { "Checking Telegram…" } else { "Verify bot" }, variant: Variant::Primary,
                disabled: busy || token.read().trim().is_empty(), onclick: move |_| onverify.call(()) }
        }
        div { class: "pt-2 border-0 border-t border-solid border-line",
            Button { id: "telegram-find-token", label: "Find an existing bot token", text: "Find an existing bot token", variant: Variant::Ghost,
                expanded: Some(existing()), onclick: move |_| existing.toggle() }
            if existing() {
                div { class: "pt-1 flex flex-col gap-2",
                    CopyLine { label: "Command for BotFather", value: "/mybots" }
                    div { class: PAGE_META, "Send it to BotFather, choose your bot, then open API Token." }
                    div { class: "flex", Button { label: "Open my bots in BotFather", text: "Open BotFather", icon: Icon::Open,
                        onclick: move |_| margin_editor::open_url(BOTFATHER_EXISTING) } }
                }
            }
        }
    }
}

fn health_message(status: TelegramHealth) -> &'static str {
    match status {
        TelegramHealth::Listening => {
            "The gateway is listening. Send the test message from the Telegram account you authorized."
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

#[component]
fn TestChat(
    space_id: String,
    bot: VerifiedBot,
    sender: String,
    onfinish: EventHandler<()>,
) -> Element {
    let ui = use_context::<Ui>();
    let mut checking = use_signal(|| false);
    let mut result = use_signal(|| None::<(String, Tone)>);
    let account = match sender.trim().trim_start_matches('@') {
        "" => "the account you authorized".to_string(),
        id if id.bytes().all(|b| b.is_ascii_digit()) => {
            format!("the account with Telegram ID {id}")
        }
        username => format!("@{username}"),
    };
    let url = format!("https://t.me/{}", bot.username);
    rsx! {
        p { class: "m-0 text-[14px] text-muted", "@{bot.username} is connected. Open its private chat from {account}." }
        div { class: "flex",
            Button { label: format!("Open @{} in Telegram", bot.username), text: "Open bot in Telegram", icon: Icon::Open,
                variant: Variant::Primary, onclick: move |_| margin_editor::open_url(&url) }
        }
        div { class: "rounded-md border border-solid border-line bg-surface p-3 flex flex-col gap-2",
            CopyLine { label: "Tap Start or send this command", value: "/start" }
            CopyLine { label: "Then send this message", value: "Reply with the word pong." }
        }
        p { class: PAGE_META, "A reply containing “pong” checks that your message reached the space’s agent and its answer came back to Telegram." }
        div { class: "flex flex-wrap items-center gap-2",
            Button { label: "I received a reply", text: "I received a reply", icon: Icon::Check, onclick: move |_| onfinish.call(()) }
            Button { label: "Check Telegram gateway", text: if checking() { "Checking…" } else { "No reply? Check gateway" },
                variant: Variant::Ghost, disabled: checking(), onclick: move |_| {
                    if *checking.peek() { return; }
                    let Some(live) = ui.live() else { result.set(Some(("Connect to the gateway, then try again.".into(), Tone::Warn))); return };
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
        }
        if let Some((text, tone)) = result() { Banner { text, tone } }
    }
}

#[component]
pub(super) fn TelegramOnboarding(
    space: SpaceInfo,
    mut busy: Signal<bool>,
    entry: BotEntry,
    onconnected: EventHandler<()>,
    onclose: EventHandler<Option<String>>,
) -> Element {
    let ui = use_context::<Ui>();
    let mut step = use_signal(|| match entry {
        BotEntry::New => Step::Create,
        BotEntry::Test(bot) => Step::Test(bot),
    });
    let mut token = use_signal(String::new);
    let mut peer = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let id = space.id.clone();
    let advance = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        let stage = step.peek().clone();
        if !matches!(stage, Step::Token { .. } | Step::Access(_)) {
            return;
        }
        let Some(live) = ui.live() else {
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
                Step::Token { .. } => live.zc.verify_telegram(&id, &raw).await.map(Step::Access),
                Step::Access(bot) => {
                    live.zc
                        .connect_telegram(&id, &raw, &identity)
                        .await
                        .map(|username| {
                            token.set(String::new());
                            peer.set(identity.clone());
                            onconnected.call(());
                            Step::Test(VerifiedBot { username, ..bot })
                        })
                }
                _ => unreachable!(),
            };
            match next {
                Ok(next) => step.set(next),
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    });
    let back = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        error.set(None);
        let previous = match &*step.peek() {
            Step::Create | Step::Test(_) => None,
            Step::Token { .. } => Some(Step::Create),
            Step::Access(_) => Some(Step::Token { existing: false }),
        };
        if let Some(previous) = previous {
            step.set(previous);
        } else {
            onclose.call(None);
        }
    });
    let current = step();
    let index = current.index();
    let title = current.title();
    rsx! {
        div {
            id: "telegram-onboarding", class: "min-h-0 flex flex-col",
            onkeydown: move |e| if e.key() == Key::Named(NamedKey::Escape) { e.stop_propagation(); back.call(()); },
            div { class: "flex items-center justify-between gap-2 px-5 py-3 border-0 border-b border-solid border-line bg-surface",
                div { class: "min-w-0 flex items-center gap-2 text-[13px] text-muted", {Icon::Telegram.draw()} span { class: "min-w-0 truncate", "{space.display_title()} · Telegram" } }
                Button { label: if index == 3 { "Back to space settings" } else { "Cancel bot setup" },
                    text: if index == 3 { "Back to space" } else { "Cancel" }, variant: Variant::Ghost,
                    disabled: busy(), onclick: move |_| onclose.call(None) }
            }
            div { class: "min-h-0 overflow-y-auto p-4 sm:p-6",
                div { class: "mx-auto w-full max-w-[480px] flex flex-col gap-4",
                    ol { aria_label: "Telegram setup progress", class: "flex items-start gap-2 list-none m-0 p-0",
                        for (i, label) in ["Create", "Verify", "Access", "Test"].into_iter().enumerate() {
                            li { key: "{label}", aria_current: (i == index).then_some("step"), class: "min-w-0 flex-1",
                                div { aria_hidden: "true", class: if i <= index { "h-1 rounded-full bg-accent" } else { "h-1 rounded-full bg-line" } }
                                span { class: if i == index { "text-[11.5px] font-semibold text-ink" } else { "text-[11.5px] text-muted" }, "{label}" }
                            }
                        }
                    }
                    div { key: "{index}", class: "flex flex-col items-start gap-1",
                        div { class: CRUMB, "Step {index + 1} of 4" }
                        h1 { id: "telegram-step-title", tabindex: "-1", class: "m-0 text-ink font-display text-[25px]/[1.2] font-normal",
                            onmounted: move |e| { spawn(async move { let _ = e.set_focus(true).await; }); }, "{title}" }
                    }
                    match current {
                        Step::Create => rsx! { CreateBot { space, onnext: move |existing| step.set(Step::Token {existing}) } },
                        Step::Token {existing} => rsx! { BotToken { token, show_existing: existing, busy: busy(), onverify: advance } },
                        Step::Access(bot) => rsx! {
                            div { class: "flex flex-col gap-3",
                                div { class: "text-[13px] font-medium", "Verified bot · @{bot.username}" }
                                p { class: "m-0 text-[14px] text-muted", "In Telegram, open Settings → Edit Profile → Username. Enter your personal username here. If it’s empty, set one in Telegram or use your numeric Telegram ID." }
                                label { r#for: "space-bot-peer", class: "text-[13px] font-medium", "Your Telegram username or numeric user ID" }
                                div { class: "h-10 px-3 border border-solid border-line-strong rounded-md bg-surface flex items-center focus-within:border-accent",
                                    TextField { id: "space-bot-peer", value: peer, placeholder: "@yourname", onenter: advance }
                                }
                                div { class: "flex", Button { label: "Connect bot", text: if busy() { "Connecting…" } else { "Connect bot" },
                                    variant: Variant::Primary, disabled: busy() || peer.read().trim().is_empty(), onclick: move |_| advance.call(()) } }
                            }
                        },
                        Step::Test(bot) => {
                            let name = bot.username.clone();
                            rsx! { TestChat { space_id: space.id, bot, sender: peer(), onfinish: move |_| onclose.call(Some(format!("You confirmed a reply from @{name}."))) } }
                        }
                    }
                    if let Some(message) = error() { div { role: "alert", Banner { text: message, tone: Tone::Alert } } }
                    if index == 1 || index == 2 {
                        div { class: "flex pt-1 border-0 border-t border-solid border-line",
                            Button { label: "Previous step", text: "Back", icon: Icon::Back, variant: Variant::Ghost, disabled: busy(), onclick: move |_| back.call(()) }
                        }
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
    fn telegram_onboarding_native_token_help_is_reachable_and_the_field_is_masked() {
        use margin_editor::testing::{attribute, has, open, tap, text};
        let mut doc = open(VirtualDom::new(|| {
            let token = use_signal(String::new);
            rsx! { div { id: "native-telegram", BotToken { token, busy: false, onverify: |_| {} } } }
        }));
        assert!(has(&doc, "telegram-verify"));
        assert_eq!(
            attribute(&doc, "space-bot-token", "type").as_deref(),
            Some("password")
        );
        assert!(!text(&doc, "native-telegram").contains("/mybots"));
        tap(&mut doc, "telegram-find-token");
        assert!(text(&doc, "native-telegram").contains("/mybots"));
    }
}
