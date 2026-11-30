//! Who can chat with a space's Telegram bot: each person by the name
//! Telegram gave, with Remove, then Add a person, and Show names for the
//! numeric IDs Telegram hasn't named yet. Telegram tells a name only to the
//! bot, so the gateway asks with the bot's token from ZeroClaw's config.
//! When it can't read that token, Show names asks for it to be pasted; the
//! gateway keeps the names, not the token.
use super::*;
use super::telegram::{BotToken, looks_like_bot_token};

/// When Telegram named none of the people.
pub(super) const NO_NAMES: &str =
    "Telegram didn't give these names. It does once the person has tapped Start in the bot.";

#[component]
pub(super) fn BotPeople(
    bot: TelegramChannel,
    busy: bool,
    onaddperson: EventHandler<()>,
    /// (channel, identity, the name shown)
    onremoveperson: EventHandler<(TelegramChannelId, String, String)>,
    /// (channel, the token pasted when the gateway can't read it): ask
    /// Telegram what the bot's people are called.
    onlookup: EventHandler<(TelegramChannelId, Option<String>)>,
) -> Element {
    let mut confirming = use_signal(|| None::<(String, String)>);
    let mut asking = use_signal(|| false);
    let mut token = use_signal(String::new);
    let bot_name = bot.display_name();
    let channel = bot.channel.clone();
    let lookup_channel = channel.clone();
    let look_up = use_callback(move |()| {
        let text = token.peek().trim().to_owned();
        if text.is_empty() || busy {
            return;
        }
        token.set(String::new());
        asking.set(false);
        onlookup.call((lookup_channel.clone(), Some(text)));
    });
    // The gateway reads the bot's token itself: one tap asks.
    let show_names = {
        let (channel, readable) = (channel.clone(), bot.token_readable);
        move |_| {
            if readable {
                onlookup.call((channel.clone(), None));
            } else {
                asking.set(true);
            }
        }
    };
    // A pasted token is checked straight away, as in the bot setup.
    use_effect(move || {
        let pasted = looks_like_bot_token(&token.read());
        if pasted {
            look_up.call(());
        }
    });
    let people: Vec<(String, String, Option<String>)> = bot
        .people
        .iter()
        .map(|person| {
            let (name, detail) = bot.person(person);
            (person.clone(), name, detail)
        })
        .collect();
    let unnamed = bot.has_unnamed_ids();
    rsx! {
        div { id: "telegram-people-{channel}", class: "flex flex-col gap-1.5 pl-1",
            span { class: "text-faint type-label uppercase", "Who can chat" }
            div { class: "flex flex-wrap items-center gap-1.5",
                for (person, name, detail) in people {
                    Tag { key: "{person}", label: name.clone(), tip: name.clone(), detail,
                        action: rsx! {
                            Button { id: "telegram-remove-{person}", label: format!("Remove {name}"), text: "Remove", variant: Variant::Ghost,
                                disabled: busy, onclick: move |_| confirming.set(Some((person.clone(), name.clone()))) }
                        } }
                }
                Button { label: format!("Let someone else chat with {bot_name}"), text: "Add a person", icon: Icon::Plus,
                    variant: Variant::Ghost, disabled: busy, onclick: move |_| onaddperson.call(()) }
                if unnamed && !asking() {
                    Button { id: "telegram-show-names", label: format!("Show the names of {bot_name}'s Telegram IDs"), text: "Show names",
                        variant: Variant::Ghost, disabled: busy, onclick: show_names }
                }
            }
            if asking() {
                div { id: "telegram-names", class: "ml-1 pl-3 border-0 border-l-2 border-solid border-line flex flex-col gap-2",
                    p { class: "m-0 text-small leading-relaxed text-muted",
                        "Telegram tells a person's name only to a bot they started, and Osom can't read {bot_name}'s token in ZeroClaw's config: it is in 1Password, under ZeroClaw's older encryption, or in files Osom can't open. Paste the token to ask: Osom keeps the names, not the token."
                    }
                    BotToken { token, busy, show_existing: true, onverify: look_up, onback: move |_| asking.set(false) }
                    div { class: "flex flex-wrap gap-2",
                        Button { id: "telegram-look-up-names", label: "Look up names", variant: Variant::Primary,
                            disabled: busy || token.read().trim().is_empty(), onclick: move |_| look_up.call(()) }
                        Button { label: "Cancel", variant: Variant::Ghost,
                            onclick: move |_| { token.set(String::new()); asking.set(false); } }
                    }
                }
            }
            if let Some((person, name)) = confirming() {
                Banner {
                    text: format!("Stop {name} from chatting with {bot_name}? Everyone else keeps the bot."),
                    tone: Tone::Warn,
                    actions: rsx! {
                        Button { id: "telegram-remove-confirm", label: format!("Remove {name}"), text: "Remove", danger: true, disabled: busy,
                            onclick: { let channel = channel.clone(); move |_| {
                                confirming.set(None);
                                onremoveperson.call((channel.clone(), person.clone(), name.clone()));
                            } } }
                        Button { label: "Keep", variant: Variant::Ghost, onclick: move |_| confirming.set(None) }
                    },
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use hub::TelegramName;

    fn bot() -> TelegramChannel {
        TelegramChannel {
            channel: TelegramChannelId::osom_bot(1),
            username: Some("family_osom_bot".into()),
            bot_id: None,
            enabled: true,
            unconfirmed: false,
            people: vec!["4242".into(), "777".into(), "sam_k".into()],
            names: [("4242".to_string(), TelegramName { first: "Zoë".into(), last: "Kim".into(), username: Some("zoe_k".into()) })].into(),
            token_readable: false,
            reads_groups: None,
        }
    }

    #[test]
    fn show_names_asks_at_once_when_the_gateway_reads_the_token() {
        use margin_editor::testing::{has, open, tap};
        use std::sync::Mutex;
        static LOOKED_UP: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);
        let mut doc = open(VirtualDom::new(|| {
            let bot = TelegramChannel { token_readable: true, ..bot() };
            rsx! { BotPeople { bot, busy: false, onaddperson: |_| {}, onremoveperson: |_| {},
                onlookup: |(c, t): (TelegramChannelId, Option<String>)| *LOOKED_UP.lock().unwrap() = Some((c.into(), t)) } }
        }));
        tap(&mut doc, "telegram-show-names");
        assert_eq!(LOOKED_UP.lock().unwrap().take(), Some(("telegram.osom_bot_1".into(), None)), "no token to paste");
        assert!(!has(&doc, "telegram-names"));
    }

    #[test]
    fn people_show_their_telegram_names_and_remove_acts_on_the_id() {
        use margin_editor::testing::{commit_text, has, open, tap, text};
        use std::sync::Mutex;
        static REMOVED: Mutex<Option<(String, String, String)>> = Mutex::new(None);
        static LOOKED_UP: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);
        let mut doc = open(VirtualDom::new(|| {
            rsx! { BotPeople { bot: bot(), busy: false, onaddperson: |_| {},
                onremoveperson: |(c, p, n): (TelegramChannelId, String, String)| *REMOVED.lock().unwrap() = Some((c.into(), p, n)),
                onlookup: |(c, t): (TelegramChannelId, Option<String>)| *LOOKED_UP.lock().unwrap() = Some((c.into(), t)) } }
        }));
        let shown = text(&doc, "telegram-people-telegram.osom_bot_1");
        assert!(shown.contains("Zoë Kim (@zoe_k)") && shown.contains("ID 4242"), "{shown}");
        assert!(shown.contains("Telegram ID 777"), "an ID Telegram hasn't named: {shown}");
        assert!(shown.contains("@sam_k"));

        tap(&mut doc, "telegram-remove-4242");
        assert!(text(&doc, "telegram-people-telegram.osom_bot_1").contains("Stop Zoë Kim (@zoe_k) from chatting"));
        tap(&mut doc, "telegram-remove-confirm");
        assert_eq!(
            REMOVED.lock().unwrap().take(),
            Some(("telegram.osom_bot_1".into(), "4242".into(), "Zoë Kim (@zoe_k)".into())),
            "Remove sends the stored ID, not the name"
        );

        assert!(has(&doc, "telegram-show-names"), "an unnamed ID offers Show names");
        tap(&mut doc, "telegram-show-names");
        assert!(!has(&doc, "telegram-show-names"));
        let why = text(&doc, "telegram-names");
        assert!(why.contains("can't read @family_osom_bot's token") && why.contains("Osom keeps the names, not the token"), "{why}");
        assert!(LOOKED_UP.lock().unwrap().is_none(), "a token the gateway can't read is pasted first");
        tap(&mut doc, "space-bot-token");
        commit_text(&mut doc, "1234567890:Example-Wide_and_Narrow_1234567890123456");
        assert_eq!(
            LOOKED_UP.lock().unwrap().take(),
            Some(("telegram.osom_bot_1".into(), Some("1234567890:Example-Wide_and_Narrow_1234567890123456".into()))),
            "a pasted token asks straight away"
        );
        assert!(!has(&doc, "telegram-names"), "the token field closes once asked");
    }

    #[test]
    fn named_people_need_no_show_names() {
        use margin_editor::testing::{has, open};
        let doc = open(VirtualDom::new(|| {
            let mut bot = bot();
            bot.people.retain(|p| p != "777");
            rsx! { BotPeople { bot, busy: false, onaddperson: |_| {}, onremoveperson: |_| {}, onlookup: |_| {} } }
        }));
        assert!(!has(&doc, "telegram-show-names"));
    }
}
