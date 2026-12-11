//! Space settings' Reminders card: where a space's reminders go when
//! neither their topic nor any folder above it has a chat. That is the `/`
//! row of the space README's "Reminders → chat" table
//! (`osom_topics::delivery`); without one, it is the DM of the person who
//! connected the space's bot. The README is read and saved through the copy
//! of the space open in the window, so the card offers the choice for that
//! space only.
use super::*;
use crate::topic_telegram::change_readme;
use hub::is_telegram_id;
use osom_topics::{self as model, Destinations};

/// The choices for the space's default: the DM of the person who connected
/// the bot that sends (`Telegram DM`), the DM of each other person of that
/// bot known by a numeric ID, then the chats the README names (`at`). The
/// first is what the space gets with no `/` row. The server picks the same
/// bot and person.
fn choices(at: &Destinations, bots: &[TelegramChannel]) -> Vec<ComboboxItem> {
    let bot = hub::sending_bot(bots);
    let item = |value: &str, label: String, hint: Option<&str>| ComboboxItem {
        // An id has no space: the DM's is `dm`.
        id: Some(format!("space-reminders-{}", if value == model::DM { "dm" } else { value })),
        value: value.into(),
        label,
        hint: hint.map(Into::into),
        keywords: Vec::new(),
    };
    let owner = bot.and_then(TelegramChannel::owner);
    let mut out = vec![match bot.zip(owner) {
        Some((bot, owner)) => item(model::DM, format!("{} · {}", model::DM, bot.person(owner).0), Some("connected the bot")),
        None => item(model::DM, model::DM.into(), Some("whoever connects the bot")),
    }];
    // Everyone else the bot can DM: known by a numeric ID, and not the owner, who is the first choice.
    let others = bot.into_iter().flat_map(|b| b.people.iter().map(move |p| (b, p.trim()))).filter(|(_, p)| is_telegram_id(p) && Some(*p) != owner);
    let people = others.map(|(b, p)| (p.to_owned(), format!("{} · {}", model::DM, b.person(p).0)));
    let chats = at.choices().into_iter().map(|c| (c.chat, c.label));
    for (value, label) in people.chain(chats) {
        if !out.iter().any(|i| i.value == value) {
            out.push(item(&value, label, None));
        }
    }
    out
}

/// The space's README, where its default reminder chat is written: `None`
/// while this window shows another space. Read once for the space's
/// settings, so their Telegram page shows it at once each time it opens.
pub(super) fn use_readme(space_id: String) -> Resource<Result<Option<String>, String>> {
    let ui = use_context::<Ui>();
    use_resource(move || {
        let space = ui.live().filter(|l| l.endpoints.space == space_id).and_then(|l| l.space);
        async move {
            match space {
                Some(space) => space.read_optional("README.md").await.map(|page| Some(page.map(|p| p.text).unwrap_or_default())),
                None => Ok(None),
            }
        }
    })
}

#[component]
pub(super) fn SpaceReminders(mut readme: Resource<Result<Option<String>, String>>, bots: Vec<TelegramChannel>) -> Element {
    let ui = use_context::<Ui>();
    let mut open = use_signal(|| false);
    let busy = use_signal(|| false);
    let notice = use_signal(|| None::<String>);
    let body = match readme.read().clone() {
        None => rsx! { div { role: "status", class: PAGE_META, "Reading the space README…" } },
        Some(Err(e)) => rsx! { Banner { text: format!("Could not read the space README ({e})."), tone: Tone::Alert } },
        Some(Ok(None)) => rsx! { p { class: "m-0 type-ui text-muted", "Open this space to choose where its reminders go." } },
        Some(Ok(Some(text))) => {
            let at = Destinations::new(&text, None);
            let items = choices(&at, &bots);
            let selected = at.chosen("").unwrap_or(model::DM).to_owned();
            let value_label = items.iter().find(|i| i.value == selected).map(|i| i.label.clone()).unwrap_or_default();
            let labels = items.clone();
            rsx! {
                Combobox { label: "Where reminders go when their topic has no chat", value_label, selected, items, open: open(),
                    trigger_id: "space-reminders-to", menu_id: "space-reminders-menu", placeholder: "Search chats…",
                    ontoggle: move |o| if !busy() { open.set(o) },
                    onselect: move |chat: String| {
                        open.set(false);
                        let label = labels.iter().find(|i| i.value == chat).map(|i| i.label.clone()).unwrap_or_default();
                        change_readme(ui, busy, notice, move |text| {
                            // The DM of whoever connected the bot is what no row means.
                            model::set_reminder_chat(text, "", (chat != model::DM).then_some((label.as_str(), chat.as_str())))
                        }, move || readme.restart());
                    },
                }
            }
        }
    };
    rsx! {
        Card { id: "space-reminders", class: "flex flex-col gap-2",
            CardTitle { text: "Reminders", icon: Icon::Clock }
            p { class: "m-0 type-ui text-muted",
                "Each topic's reminders go to its own Telegram chat, or its parent's. Those with neither go here. A topic's Telegram menu can send its reminders elsewhere." }
            {body}
            if let Some(text) = notice() { Banner { text: format!("Could not save the space README ({text})."), tone: Tone::Alert } }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use super::super::test_bot as bot;

    #[test]
    fn the_default_offers_each_persons_dm_then_the_spaces_chats() {
        let readme = "| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram · Car | -1001 | `car/` |\n| Telegram · Tui | -1002 | `tui/` |\n";
        let labels = |bots: &[TelegramChannel]| choices(&Destinations::new(readme, None), bots).into_iter().map(|i| (i.value, i.label)).collect::<Vec<_>>();
        let mut cedric = bot(1, &["1789202166", "@nikki_k", "4242"]);
        cedric.names.insert("1789202166".into(), hub::TelegramName { first: "Cedric".into(), ..Default::default() });
        assert_eq!(
            labels(&[cedric]),
            [
                ("Telegram DM".to_string(), "Telegram DM · Cedric".to_string()),
                ("4242".into(), "Telegram DM · Telegram ID 4242".into()),
                ("-1001".into(), "Telegram · Car".into()),
                ("-1002".into(), "Telegram · Tui".into()),
            ],
            "whoever connected the bot first; a username has no DM to send to"
        );
        assert_eq!(labels(&[])[0], ("Telegram DM".to_string(), "Telegram DM".to_string()), "no bot yet: the DM of whoever connects it");

        // The bot that sends, and who connected it, as the gateway noted; another bot's people can't be reached by it.
        let off = TelegramChannel { unconfirmed: true, ..bot(3, &["555"]) };
        let noted = TelegramChannel { connected_by: Some("cgestes".into()), ..bot(1, &["4242", "cgestes"]) };
        let got = labels(&[off, noted, bot(2, &["777"])]);
        assert_eq!(got[0], ("Telegram DM".to_string(), "Telegram DM · @cgestes".to_string()), "not whoever sorts first");
        assert_eq!(got[1], ("4242".to_string(), "Telegram DM · Telegram ID 4242".to_string()), "the one who sorts first is offered too");
        assert!(got.iter().all(|(v, _)| v != "777" && v != "555"), "{got:?}");

        // The owner, known by ID but not first, is offered once.
        let second = TelegramChannel { connected_by: Some("4242".into()), ..bot(1, &["1789", "4242"]) };
        let values: Vec<String> = labels(&[second]).into_iter().map(|(v, _)| v).collect();
        assert_eq!(values[..2], ["Telegram DM".to_string(), "1789".into()]);
        assert_eq!(values.iter().filter(|v| *v == "4242").count(), 0, "already the first choice");
        assert_eq!(choices(&Destinations::new(readme, None), &[]).first().and_then(|i| i.id.clone()).as_deref(), Some("space-reminders-dm"));
    }
}
