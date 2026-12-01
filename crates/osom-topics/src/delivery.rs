//! Where a reminder's pings go.
//!
//! A reminder goes to the first of these:
//! 1. its row's `Deliver to`: a chat's label, a chat id, or `Telegram DM`;
//! 2. its folder's chat for reminders: the folder's row in the space README's
//!    "Reminders → chat" table, else the Telegram chat the channel map links
//!    to the folder; then the same for each parent folder;
//! 3. the space's default: the table's `/` row;
//! 4. the Telegram DM of the person who connected the space's bot.
//!
//! `Telegram DM` is that DM wherever it is written, a `Deliver to` or the
//! table's `Chat ID`: the app needn't know their Telegram ID to choose it.
//!
//! The table has its own columns (`Folder`, `Send reminders to`, `Chat ID`),
//! so it is never read as a channel map: it says where reminders are sent,
//! not where a chat's messages are filed. Which bot sends them is not
//! written anywhere: it is the space's own.
use crate::page::{blank, inline, plain};
use crate::routes::{Route, append_row, append_section, folder_routes, folder_target, routes, row_line, spliced};
use margin_core::edit::Splice;
use margin_core::table;

/// The heading of the space README section that holds the table.
const HEADING: &str = "Reminders → chat";
const INTRO: &str = "Where each folder's reminders are sent: its row here, else the chat the channel map links to it, else its parent folder's. `/` is the space's default.";
const FOLDER: &str = "Folder";
const LABEL: &str = "Send reminders to";
const CHAT_ID: &str = "Chat ID";
/// The DM of the person who connected the space's bot, as a row's `Deliver
/// to`, the table's `Chat ID` and its label say it.
pub const DM: &str = "Telegram DM";

/// One row of the "Reminders → chat" table.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ReminderChat {
    /// The folder whose reminders it sends (`car`), `""` for the space's
    /// default.
    folder: String,
    /// How the chat is called: `Telegram · Car`, `Telegram DM · Cedric`.
    label: String,
    /// Its Telegram chat id: a group's (`-100…`), a forum topic's
    /// (`-100…:2`), or a person's for their DM; [`DM`] for the DM of the
    /// person who connected the bot.
    chat: String,
}

/// A chat reminders can be sent to, as a picker offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatChoice {
    pub label: String,
    /// A Telegram chat id, or [`DM`].
    pub chat: String,
}

/// Whether `id` is a Telegram chat id: a number, with `:<topic>` for a
/// forum topic. Slack's ids hold letters.
fn is_telegram_chat(id: &str) -> bool {
    let (chat, topic) = id.split_once(':').unwrap_or((id, "1"));
    chat.parse::<i64>().is_ok_and(|n| n != 0) && topic.parse::<u32>().is_ok()
}

/// Whether `id` is a person's chat: a DM rather than a group.
pub fn is_dm(id: &str) -> bool {
    id.parse::<i64>().is_ok_and(|n| n > 0)
}

/// The folder a `Folder` cell names, `""` for `/`; `None` for an empty cell.
fn folder_cell(cell: &str) -> Option<String> {
    let text = inline(cell);
    let root = text.code.first().map(|c| c.trim() == "/").unwrap_or(text.text.trim() == "/");
    if root {
        return Some(String::new());
    }
    let folder = folder_target(cell);
    (!folder.is_empty()).then_some(folder)
}

/// The folder cell Osom writes: `` `car/` ``, or `` `/` `` for the space.
fn folder_label(folder: &str) -> String {
    if folder.is_empty() { "`/`".into() } else { format!("`{folder}/`") }
}

/// Where the README's "Reminders → chat" table is: the table, its Folder,
/// label and Chat ID columns, and its cells (a row may have fewer than the
/// header).
fn chat_table(readme: &str) -> Option<(table::Table, [usize; 3], Vec<Vec<String>>)> {
    table::tables(readme).into_iter().find_map(|t| {
        let texts = t.texts(readme);
        let headers = texts.first()?;
        let col = |name: &str| headers.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
        let cols = [col(FOLDER)?, col(LABEL)?, col(CHAT_ID)?];
        Some((t, cols, texts))
    })
}

/// The rows of the README's "Reminders → chat" table.
fn reminder_chats(readme: &str) -> Vec<ReminderChat> {
    let Some((_, [folder, label, chat], texts)) = chat_table(readme) else { return Vec::new() };
    texts
        .iter()
        .skip(1)
        .filter_map(|cells| {
            let cell = |c: usize| cells.get(c).map(|s| plain(s).trim().to_owned()).unwrap_or_default();
            let id = match cell(chat) {
                id if id.eq_ignore_ascii_case(DM) => DM.to_owned(),
                id => id,
            };
            (id == DM || is_telegram_chat(&id)).then_some(())?;
            Some(ReminderChat { folder: folder_cell(cells.get(folder)?)?, label: cell(label), chat: id })
        })
        .collect()
}

/// The README with `folder`'s reminders sent to `to` (a label and a chat
/// id), or with its row gone for `None`, so the folder falls back to its
/// linked chat or its parent's. `""` is the space's default. Adds the
/// section when the README has none. `None` when nothing changes.
pub fn set_reminder_chat(readme: &str, folder: &str, to: Option<(&str, &str)>) -> Option<String> {
    let Some((t, [folder_col, label_col, chat_col], texts)) = chat_table(readme) else {
        let (label, chat) = to?;
        let cells = [folder_label(folder), table::cell_value(label), table::cell_value(chat)];
        return Some(append_section(readme, HEADING, Some(INTRO), &[FOLDER, LABEL, CHAT_ID], &cells));
    };
    // Space paths match in any case.
    let names = |cells: &Vec<String>| cells.get(folder_col).and_then(|c| folder_cell(c)).is_some_and(|f| f.eq_ignore_ascii_case(folder));
    let row = texts.iter().skip(1).position(names).map(|i| i + 1);
    let cells = |old: &[String], label: &str, chat: &str| -> Vec<String> {
        (0..t.width())
            .map(|c| match c {
                c if c == label_col => table::cell_value(label),
                c if c == chat_col => table::cell_value(chat),
                c if c == folder_col && old.is_empty() => folder_label(folder),
                c => old.get(c).map(|s| table::cell_value(s)).unwrap_or_default(),
            })
            .collect()
    };
    let splice = match (row, to) {
        (Some(row), Some((label, chat))) => {
            let old = &texts[row];
            let same = |c: usize, value: &str| old.get(c).is_some_and(|s| s.trim() == value);
            if same(label_col, label) && same(chat_col, chat) {
                return None;
            }
            // The whole line, so a row with fewer cells than the header gets them all.
            let line = &t.rows[row];
            Splice::new(line.start..line.end, row_line(&cells(old, label, chat)))
        }
        (Some(row), None) => t.delete_rows(row..row + 1)?,
        (None, Some((label, chat))) => append_row(readme, &t, &cells(&[], label, chat)),
        (None, None) => return None,
    };
    Some(spliced(readme, vec![splice]))
}

/// Where a reminder's pings go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// How the chat is called: `Telegram · Car`, `Telegram DM`.
    pub label: String,
    /// Its Telegram chat id; `None` for the DM while no one is known.
    pub chat: Option<String>,
    /// The chat its row's `Deliver to` names, when no table knows it: the
    /// reminder goes to the space's default instead.
    pub unknown: Option<String>,
}

/// What a space's README says about where reminders go, with the DM that
/// stands in when it says nothing.
#[derive(Clone, Debug)]
pub struct Destinations {
    /// The channel map's Telegram chats, to name a chat by its label.
    routes: Vec<Route>,
    /// Those of them linked to a folder, not a page.
    folders: Vec<Route>,
    chats: Vec<ReminderChat>,
    /// The person who connected the space's bot: their chat id.
    owner: Option<String>,
}

impl Destinations {
    /// From the space README, and the chat id of the person who connected
    /// the space's bot when it is known.
    pub fn new(readme: &str, owner: Option<&str>) -> Self {
        let telegram = |routes: Vec<Route>| routes.into_iter().filter(|r| is_telegram_chat(&r.channel)).collect();
        Self {
            routes: telegram(routes(readme)),
            folders: telegram(folder_routes(readme)),
            chats: reminder_chats(readme),
            owner: owner.map(str::trim).filter(|o| is_dm(o)).map(str::to_owned),
        }
    }

    /// The folder's row in the table. Space paths match in any case.
    fn set(&self, folder: &str) -> Option<&ReminderChat> {
        self.chats.iter().find(|c| c.folder.eq_ignore_ascii_case(folder))
    }

    /// Every chat the README names, as (label, chat id or [`DM`]): the
    /// table's first, then the channel map's.
    fn known(&self) -> impl Iterator<Item = (&str, &str)> {
        let table = self.chats.iter().map(|c| (c.label.as_str(), c.chat.as_str()));
        table.chain(self.routes.iter().map(|r| (r.label.as_str(), r.channel.as_str())))
    }

    /// The delivery to `chat` (an id, or [`DM`] for the owner's, while known).
    fn sent_to(&self, label: &str, chat: &str) -> Delivery {
        let chat = if chat == DM { self.owner.clone() } else { Some(chat.to_owned()) };
        Delivery { label: label.to_owned(), chat, unknown: None }
    }

    /// The space's default: the `/` row, else the owner's DM.
    fn space_default(&self) -> Delivery {
        match self.set("") {
            Some(c) => self.sent_to(&c.label, &c.chat),
            None => self.sent_to(DM, DM),
        }
    }

    /// Where the reminders of `folder` (`car/mazda-3`, `""` for the space)
    /// go when their row doesn't say.
    fn folder(&self, folder: &str) -> Delivery {
        self.walk(folder, true)
    }

    /// Where `folder`'s reminders would go without its own row in the
    /// table: its linked chat, a parent's, or the default. For the space
    /// itself (`""`), the owner's DM.
    pub fn automatic(&self, folder: &str) -> Delivery {
        match folder.trim_matches('/') {
            "" => self.sent_to(DM, DM),
            folder => self.walk(folder, false),
        }
    }

    /// The chat (an id, or [`DM`]) `folder`'s own row in the table names,
    /// if it has one.
    pub fn chosen(&self, folder: &str) -> Option<&str> {
        self.set(folder.trim_matches('/')).map(|c| c.chat.as_str())
    }

    fn walk(&self, folder: &str, own_row: bool) -> Delivery {
        let mut at = folder.trim_matches('/');
        let mut own = true;
        while !at.is_empty() {
            if let Some(c) = self.set(at).filter(|_| own_row || !own) {
                return self.sent_to(&c.label, &c.chat);
            }
            if let Some(r) = self.folders.iter().find(|r| r.target.eq_ignore_ascii_case(at)) {
                return self.sent_to(&r.label, &r.channel);
            }
            own = false;
            at = at.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
        self.space_default()
    }

    /// The chats a picker offers: the DM of the person who connected the
    /// bot, then every chat the README names, each once.
    pub fn choices(&self) -> Vec<ChatChoice> {
        let mut out = vec![ChatChoice { label: DM.into(), chat: DM.into() }];
        for (label, chat) in self.known() {
            if !out.iter().any(|c| c.chat == chat) {
                out.push(ChatChoice { label: label.to_owned(), chat: chat.to_owned() });
            }
        }
        out
    }

    /// Where a reminder written in `folder`, whose row's `Deliver to` says
    /// `deliver_to`, goes.
    pub fn deliver(&self, folder: &str, deliver_to: &str) -> Delivery {
        let asked = plain(deliver_to).trim().to_owned();
        if blank(&asked) {
            return self.folder(folder);
        }
        if asked.eq_ignore_ascii_case(DM) {
            return self.sent_to(DM, DM);
        }
        if let Some((label, chat)) = self.known().find(|(label, _)| label.trim().eq_ignore_ascii_case(&asked)) {
            return self.sent_to(label, chat);
        }
        if is_telegram_chat(&asked) {
            let label = self.known().find(|(_, chat)| *chat == asked).map_or(asked.as_str(), |(label, _)| label);
            return self.sent_to(label, &asked);
        }
        Delivery { unknown: Some(asked), ..self.space_default() }
    }
}

/// The folder a reminder is written in, from its source: the folder of its
/// reminders page, or of the page its `Source file` names. A page itself is
/// never a folder, so a reminder about a person goes with `people/`, not to
/// a chat linked to that person's page.
pub fn reminder_folder(source: &str) -> &str {
    source.trim().trim_start_matches('/').rsplit_once('/').map_or("", |(folder, _)| folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    const README: &str = "# Family\n\n## Channel → folder map\n\n| Chat | Channel ID | Folder |\n|---|---|---|\n| Telegram car / Mazda group | -1005801346517 | `car/` (current) |\n| Telegram car group (old) | -5318909829 | `car/` |\n| Telegram Nikki group | -5358038143 | `people/nikki-kergozou.md` |\n| Telegram Nikki group (wedding topics) | -5358038143 | `wedding/` |\n| Telegram trips topic | -1005750174301:2 | `trips/antalya-2026/` |\n| Telegram \"Tui\" group | -1005709073161 | `tui/` |\n| #house | C0HOUSE0001 | `house/` |\n| _(all channels)_ | — | `people/` |\n";
    const CEDRIC: &str = "1789202166";
    const OWNER: (&str, Option<&str>) = (DM, Some(CEDRIC));

    fn to(d: &Delivery) -> (&str, Option<&str>) {
        (d.label.as_str(), d.chat.as_deref())
    }

    fn set(readme: &str, folder: &str, to: Option<(&str, &str)>) -> String {
        set_reminder_chat(readme, folder, to).unwrap_or_else(|| readme.to_owned())
    }

    #[test]
    fn a_reminder_goes_to_its_folders_chat_else_a_parents_else_the_dm() {
        let at = Destinations::new(README, Some(CEDRIC));
        assert_eq!(to(&at.folder("car/mazda-3")), ("Telegram car / Mazda group", Some("-1005801346517")), "the parent's chat, the first row of two");
        assert_eq!(to(&at.folder("trips/antalya-2026")), ("Telegram trips topic", Some("-1005750174301:2")), "a forum topic keeps its thread");
        assert_eq!(to(&at.folder("wedding")).1, Some("-5358038143"));
        assert_eq!(to(&at.folder("house")), OWNER, "a Slack channel isn't a Telegram chat to send to");
        assert_eq!(to(&at.folder("people")), OWNER, "a row with no chat id links nothing");
        assert_eq!(to(&Destinations::new(README, None).folder("people")), (DM, None), "no one known yet");

        // A person's page is never the folder: their reminders don't go to a chat with them in it.
        assert_eq!(reminder_folder("people/nikki-kergozou.md"), "people");
        assert_eq!(to(&at.folder(reminder_folder("people/nikki-kergozou.md"))), OWNER);
        assert_eq!(reminder_folder("car/mazda-3/reminders.md"), "car/mazda-3");
        assert_eq!(reminder_folder("reminders.md"), "");
    }

    #[test]
    fn the_table_sets_the_default_and_a_folders_own_chat() {
        let dm = ("Telegram DM · Cedric", CEDRIC);
        let table = set(README, "wedding", Some(dm));
        let table = set(&table, "", Some(("Telegram · Pregnancy", "-5562609658")));
        assert!(table.contains("## Reminders → chat"), "{table}");
        assert!(table.contains("| Folder | Send reminders to | Chat ID |\n|--------|-------------------|---------|"), "{table}");
        assert!(table.contains("| `wedding/` | Telegram DM · Cedric | 1789202166 |"), "{table}");
        assert!(table.contains("| `/` | Telegram · Pregnancy | -5562609658 |"), "{table}");
        assert_eq!(routes(&table), routes(README), "the table isn't a channel map: no chat gets filed by it");
        assert_eq!(reminder_chats(&table).len(), 2);

        let at = Destinations::new(&table, Some(CEDRIC));
        assert_eq!(to(&at.folder("wedding")), (dm.0, Some(CEDRIC)), "set beats linked");
        assert_eq!(to(&at.folder("people")), ("Telegram · Pregnancy", Some("-5562609658")), "the default");
        assert_eq!(to(&at.folder("car")).1, Some("-1005801346517"), "a linked chat beats the default");

        // Changing a row edits it in place; None takes it out again; the same chat changes nothing.
        let moved = set(&table, "wedding", Some(("Telegram Nikki group", "-5358038143")));
        assert_eq!(moved.matches("`wedding/`").count(), 2, "one map row, one reminders row: {moved}");
        assert_eq!(to(&Destinations::new(&moved, None).folder("wedding")), ("Telegram Nikki group", Some("-5358038143")));
        assert_eq!(set_reminder_chat(&moved, "wedding", Some(("Telegram Nikki group", "-5358038143"))), None);
        let cleared = set(&moved, "wedding", None);
        assert_eq!(Destinations::new(&cleared, None).chosen("wedding"), None, "back to the linked chat");
        assert_eq!(set_reminder_chat(README, "car", None), None, "nothing to take out");
    }

    #[test]
    fn a_rows_deliver_to_names_a_chat_by_its_label_or_id() {
        let at = Destinations::new(README, Some(CEDRIC));
        assert_eq!(to(&at.deliver("car", "—")).1, Some("-1005801346517"), "a dash says nothing");
        assert_eq!(to(&at.deliver("people", "telegram CAR / mazda group")), ("Telegram car / Mazda group", Some("-1005801346517")));
        assert_eq!(to(&at.deliver("car", "-1005709073161")), ("Telegram \"Tui\" group", Some("-1005709073161")));
        assert_eq!(to(&at.deliver("car", "Telegram DM")), OWNER);
        let lost = at.deliver("car", "Telegram moon group");
        assert_eq!((to(&lost), lost.unknown.as_deref()), (OWNER, Some("Telegram moon group")), "an unknown chat goes to the default");

        // `Telegram DM` is whoever connected the bot, whatever the default.
        let nikki = set(README, "", Some(("Telegram DM · Nikki", "4242")));
        assert_eq!(to(&Destinations::new(&nikki, Some(CEDRIC)).deliver("car", "telegram dm")), OWNER);
        assert_eq!(to(&Destinations::new(&nikki, Some(CEDRIC)).folder("people")), ("Telegram DM · Nikki", Some("4242")));
    }

    #[test]
    fn telegram_dm_in_the_table_is_whoever_connected_the_bot() {
        let table = set(README, "wedding", Some((DM, DM)));
        assert!(table.contains("| `wedding/` | Telegram DM | Telegram DM |"), "{table}");
        assert_eq!(Destinations::new(&table, None).chosen("wedding"), Some(DM));
        assert_eq!(to(&Destinations::new(&table, Some(CEDRIC)).folder("wedding")), OWNER);
        assert_eq!(to(&Destinations::new(&table, None).folder("wedding")), (DM, None), "known once the gateway says who");
        let lower = table.replace("| Telegram DM | Telegram DM |", "| Telegram DM | telegram dm |");
        assert_eq!(reminder_chats(&lower)[0].chat, DM, "any case");
    }

    #[test]
    fn a_picker_offers_automatic_and_each_chat_once() {
        let table = set(README, "trips/antalya-2026", Some(("Telegram \"Tui\" group", "-1005709073161")));
        let at = Destinations::new(&table, Some(CEDRIC));
        assert_eq!(at.chosen("trips/antalya-2026"), Some("-1005709073161"));
        assert_eq!(at.chosen("trips"), None);
        assert_eq!(to(&at.automatic("trips/antalya-2026")), ("Telegram trips topic", Some("-1005750174301:2")), "without its own row");
        assert_eq!(to(&at.automatic("")), OWNER, "the space's own automatic is the DM");

        let choices: Vec<(String, String)> = at.choices().into_iter().map(|c| (c.label, c.chat)).collect();
        let labels: Vec<&str> = choices.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(
            labels,
            [DM, "Telegram \"Tui\" group", "Telegram car / Mazda group", "Telegram car group (old)", "Telegram Nikki group", "Telegram trips topic"],
            "the DM first, a chat linked twice once, and no Slack channel"
        );
        assert_eq!(choices[0].1, DM);
    }

    #[test]
    fn a_persons_page_route_is_not_the_chat_of_their_folder() {
        let at = Destinations::new(README, Some(CEDRIC));
        assert_eq!(to(&at.folder("people/nikki-kergozou")), OWNER, "the Nikki group is linked to her page, not to a folder of that name");
        assert_eq!(to(&at.deliver("people/nikki-kergozou", "Telegram Nikki group")).1, Some("-5358038143"), "naming the chat still works");
    }

    #[test]
    fn folders_match_in_any_case() {
        let at = Destinations::new(&README.replace("`car/` (current)", "`Car/` (current)"), None);
        assert_eq!(to(&at.folder("car/mazda-3")).1, Some("-1005801346517"));
        let table = set(README, "Wedding", Some((DM, DM)));
        assert_eq!(Destinations::new(&table, None).chosen("wedding"), Some(DM));
        let again = set(&table, "wedding", Some(("Telegram · Car", "-1005801346517")));
        assert_eq!(reminder_chats(&again).len(), 1, "the row is edited, not added again: {again}");
    }

    #[test]
    fn a_short_row_in_the_table_is_read_and_written_whole() {
        let readme = "| Send reminders to | Chat ID | Folder |\n|---|---|---|\n| Telegram · Car | -1001 |\n| Telegram · Tui | | `tui/` |\n";
        assert!(reminder_chats(readme).is_empty());
        let added = set(readme, "car", Some((DM, DM)));
        assert!(added.contains("| Telegram DM | Telegram DM | `car/` |"), "{added}");
        let filled = set(readme, "tui", Some(("Telegram · Tui", "-1002")));
        assert!(filled.contains("| Telegram · Tui | -1002 | `tui/` |"), "{filled}");
    }

    #[test]
    fn only_telegram_chat_ids_count() {
        for id in ["-1005801346517", "1789202166", "-1005750174301:2"] {
            assert!(is_telegram_chat(id), "{id}");
        }
        for id in ["", "0", "C0HOUSE0001", "-100:", "-100:x", "requested 2026-11-30"] {
            assert!(!is_telegram_chat(id), "{id}");
        }
        assert!(is_dm(CEDRIC) && !is_dm("-5562609658") && !is_dm("-1005750174301:2"));
    }
}
