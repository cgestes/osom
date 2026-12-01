//! Space settings' Reminders card: where a space's reminders go when
//! neither their topic nor any folder above it has a chat. That is the `/`
//! row of the space README's "Reminders → chat" table
//! (`osom_topics::delivery`); without one, it is the DM of the person who
//! connected the space's bot. The README is read and saved through the copy
//! of the space open in the window, so the card offers the choice for that
//! space only.
use super::*;
use crate::topic_telegram::edit_readme;
use hub::is_telegram_id;
use osom_topics::{self as model, OWNER_DM};

/// The choices for the space's default: the DM of the person who connected
/// the bot that sends (`DM`), the DM of each other person of that bot known
/// by a numeric ID, then the chats the README names. The first is what the
/// space gets with no `/` row. The server picks the same bot and person.
fn choices(readme: &str, bots: &[TelegramChannel]) -> Vec<ComboboxItem> {
    let bot = hub::sending_bot(bots);
    let owner = bot.and_then(|b| Some((b, b.owner()?)));
    let others: Vec<(String, String)> = bot
        .into_iter()
        .flat_map(|b| b.people.iter().skip(1).filter(|p| is_telegram_id(p)).map(move |p| (p.trim().to_owned(), b.person(p).0)))
        .collect();
    let item = |value: &str, label: String, hint: Option<&str>| ComboboxItem {
        value: value.into(),
        label,
        hint: hint.map(Into::into),
        keywords: Vec::new(),
        id: Some(format!("space-reminders-{value}")),
    };
    let mut out = match owner {
        Some((bot, person)) => vec![item(OWNER_DM, format!("{} · {}", model::DM, bot.person(person).0), Some("connected the bot"))],
        None => vec![item(OWNER_DM, model::DM.into(), Some("whoever connects the bot"))],
    };
    for (id, name) in &others {
        if !out.iter().any(|i| i.value == *id) {
            out.push(item(id, format!("{} · {name}", model::DM), None));
        }
    }
    for c in model::Destinations::new(readme, None).choices() {
        if !out.iter().any(|i| i.value == c.chat) {
            out.push(item(&c.chat, c.label, None));
        }
    }
    out
}

#[component]
pub(super) fn SpaceReminders(space_id: String, bots: Vec<TelegramChannel>) -> Element {
    let ui = use_context::<Ui>();
    let mut open = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut notice = use_signal(|| None::<String>);
    let id = space_id.clone();
    let mut readme = use_resource(move || {
        let space = ui.live().filter(|l| l.endpoints.space == id).and_then(|l| l.space);
        async move {
            match space {
                Some(space) => space.read_optional("README.md").await.map(|page| Some(page.map(|p| p.text).unwrap_or_default())),
                None => Ok(None),
            }
        }
    });
    let body = match readme.read().clone() {
        None => rsx! { div { role: "status", class: PAGE_META, "Reading the space README…" } },
        Some(Err(e)) => rsx! { Banner { text: format!("Could not read the space README ({e})."), tone: Tone::Alert } },
        Some(Ok(None)) => rsx! { p { class: "m-0 type-ui text-muted", "Open this space to choose where its reminders go." } },
        Some(Ok(Some(text))) => {
            let items = choices(&text, &bots);
            let selected = model::Destinations::new(&text, None).chosen("").map_or(OWNER_DM.to_owned(), |c| c.chat.clone());
            let value_label = items.iter().find(|i| i.value == selected).map(|i| i.label.clone()).unwrap_or_default();
            let labels: Vec<(String, String)> = items.iter().map(|i| (i.value.clone(), i.label.clone())).collect();
            rsx! {
                Combobox { label: "Where reminders go when their topic has no chat", value_label, selected, items, open: open(),
                    trigger_id: "space-reminders-to", menu_id: "space-reminders-menu", placeholder: "Search chats…",
                    ontoggle: move |o| if !busy() { open.set(o) },
                    onselect: move |chat: String| {
                        open.set(false);
                        let Some(space) = ui.live().and_then(|l| l.space) else { return };
                        // The DM of whoever connected the bot is what no row means.
                        let label = labels.iter().find(|(v, _)| *v == chat).map(|(_, l)| l.clone()).unwrap_or_default();
                        busy.set(true);
                        notice.set(None);
                        spawn(async move {
                            let saved = edit_readme(&space, |text| {
                                let to = (chat != OWNER_DM).then_some((label.as_str(), chat.as_str()));
                                let changed = model::set_reminder_chat(text, "", to);
                                (changed != text).then_some(changed)
                            })
                            .await;
                            busy.set(false);
                            match saved {
                                Ok(()) => readme.restart(),
                                Err(e) => notice.set(Some(format!("Could not save the space README ({e})."))),
                            }
                        });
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
            if let Some(text) = notice() { Banner { text, tone: Tone::Alert } }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn bot(people: &[&str]) -> TelegramChannel {
        bot_n(1, people)
    }

    fn bot_n(n: u64, people: &[&str]) -> TelegramChannel {
        TelegramChannel {
            channel: TelegramChannelId::osom_bot(n),
            username: Some("family_osom_bot".into()),
            bot_id: None,
            enabled: true,
            unconfirmed: false,
            people: people.iter().map(|p| p.to_string()).collect(),
            names: [("1789202166".to_string(), hub::TelegramName { first: "Cedric".into(), ..Default::default() })].into(),
            token_readable: true,
            reads_groups: Some(true),
        }
    }

    #[test]
    fn the_default_offers_each_persons_dm_then_the_spaces_chats() {
        let readme = "| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram · Car | -1001 | `car/` |\n| Telegram · Tui | -1002 | `tui/` |\n";
        let labels = |bots: &[TelegramChannel]| choices(readme, bots).into_iter().map(|i| (i.value, i.label)).collect::<Vec<_>>();
        assert_eq!(
            labels(&[bot(&["1789202166", "@nikki_k", "4242"])]),
            [
                ("DM".to_string(), "Telegram DM · Cedric".to_string()),
                ("4242".into(), "Telegram DM · Telegram ID 4242".into()),
                ("-1001".into(), "Telegram · Car".into()),
                ("-1002".into(), "Telegram · Tui".into()),
            ],
            "whoever connected the bot first; a username has no DM to send to"
        );
        assert_eq!(labels(&[])[0], ("DM".to_string(), "Telegram DM".to_string()), "no bot yet: the DM of whoever connects it");

        // Someone allowed by username connected it; another bot's people can't be reached by this one.
        let off = TelegramChannel { unconfirmed: true, ..bot_n(3, &["555"]) };
        let got = labels(&[off, bot(&["@cgestes", "4242"]), bot_n(2, &["777"])]);
        assert_eq!(got[0], ("DM".to_string(), "Telegram DM · @cgestes".to_string()), "the bot that sends, and its first person");
        assert_eq!(got[1], ("4242".to_string(), "Telegram DM · Telegram ID 4242".to_string()));
        assert!(got.iter().all(|(v, _)| v != "777" && v != "555"), "{got:?}");
    }
}
