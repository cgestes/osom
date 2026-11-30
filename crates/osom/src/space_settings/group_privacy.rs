//! A bot that sees only the messages that mention it in its groups:
//! Telegram's group privacy, on for every bot BotFather makes. The space's
//! agent then misses most of what is said in a topic's group. Space settings
//! and the end of the bot setup say so, and **Let it read groups** has the
//! gateway turn it off. Telegram applies that to the groups the bot joins
//! afterwards, so the bot goes back into the groups it is already in.
use super::*;

/// BotFather, with the command that changes group privacy typed in.
const BOTFATHER_PRIVACY: &str = "https://t.me/BotFather?text=%2Fsetprivacy";

#[derive(Clone, PartialEq)]
enum Change {
    NotAsked,
    Asking,
    Done,
    Failed(String),
}

/// Shown while `channel`'s bot (`name`, such as `@family_osom_bot`) doesn't
/// read every message in its groups.
#[component]
pub(super) fn GroupPrivacy(gateway: Signal<Option<Live>>, space_id: String, channel: TelegramChannelId, name: String) -> Element {
    let mut change = use_signal(|| Change::NotAsked);
    let let_read = move |_| {
        if *change.peek() == Change::Asking {
            return;
        }
        let Some(live) = gateway() else {
            change.set(Change::Failed("Connect to the gateway, then try again.".into()));
            return;
        };
        let (id, channel) = (space_id.clone(), channel.clone());
        change.set(Change::Asking);
        spawn(async move {
            change.set(match live.zc.let_telegram_read_groups(&id, &channel).await {
                Ok(()) => Change::Done,
                Err(why) => Change::Failed(why),
            });
        });
    };
    let id = "telegram-group-privacy".to_string();
    match change() {
        Change::Done => rsx! {
            Banner { id, tone: Tone::Ok,
                text: format!("{name} now reads every message in the groups it joins. In groups it is already in, remove it and add it back, or make it an admin there.") }
        },
        Change::Failed(why) => rsx! {
            Banner { id, tone: Tone::Alert, text: why,
                actions: rsx! {
                    Button { label: "Open BotFather to change group privacy", text: "Open BotFather", icon: Icon::Open,
                        onclick: move |_| margin_runtime::open_url(BOTFATHER_PRIVACY) }
                    Button { label: "Try again to let the bot read groups", text: "Try again", onclick: let_read }
                } }
        },
        state => rsx! {
            Banner { id, tone: Tone::Warn,
                text: format!("In groups, {name} sees only the messages that mention it or reply to it, so the agent misses the rest of the conversation."),
                actions: rsx! {
                    Button { id: "telegram-read-groups", label: format!("Let {name} read every message in its groups"),
                        text: if state == Change::Asking { "Changing…" } else { "Let it read groups" },
                        disabled: state == Change::Asking, onclick: let_read }
                } }
        },
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use margin_editor::testing::{has, open, render, tap, text};

    fn bot(reads_groups: Option<bool>) -> TelegramChannel {
        TelegramChannel {
            channel: TelegramChannelId::osom_bot(1),
            username: Some("family_osom_bot".into()),
            bot_id: None,
            enabled: true,
            unconfirmed: false,
            people: vec!["4242".into()],
            names: Default::default(),
            token_readable: true,
            reads_groups,
        }
    }

    #[test]
    fn a_bot_that_sees_only_mentions_in_groups_says_so_in_space_settings() {
        fn row(reads_groups: Option<bool>) -> VirtualDom {
            VirtualDom::new_with_props(
                |reads_groups: Option<bool>| {
                    let gateway = use_signal(|| None::<Live>);
                    rsx! { div { id: "bot-row",
                        BotRow { bot: bot(reads_groups), busy: false, gateway, space_id: "family",
                            ontest: |_| {}, onremove: |_| {}, onaddperson: |_| {}, onremoveperson: |_| {}, onlookup: |_| {} }
                    } }
                },
                reads_groups,
            )
        }
        let mut doc = open(row(Some(false)));
        render(&mut doc);
        let warning = text(&doc, "telegram-group-privacy");
        assert!(warning.contains("@family_osom_bot sees only the messages that mention it"), "{warning}");
        assert!(has(&doc, "telegram-read-groups"));

        // Without a gateway, the warning says what to do instead.
        tap(&mut doc, "telegram-read-groups");
        let failed = text(&doc, "telegram-group-privacy");
        assert!(failed.contains("Connect to the gateway") && failed.contains("Open BotFather"), "{failed}");

        for quiet in [Some(true), None] {
            let mut doc = open(row(quiet));
            render(&mut doc);
            assert!(!has(&doc, "telegram-group-privacy"), "{quiet:?}: a bot that reads groups, or one Telegram wasn't asked about");
        }
    }
}
