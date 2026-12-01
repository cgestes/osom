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
//! A `Chat ID` of `DM` is the DM of the person who connected the bot,
//! whoever that is: the app needn't know their Telegram ID to choose it.
//!
//! The table has its own columns (`Folder`, `Send reminders to`, `Chat ID`),
//! so it is never read as a channel map: it says where reminders are sent,
//! not where a chat's messages are filed. Which bot sends them is not
//! written anywhere: it is the space's own.
use crate::page::{blank, inline, md_tables, plain};
use crate::routes::{Route, folder_routes, folder_target, routes};
use margin_core::edit::Splice;
use margin_core::table;

/// The heading of the space README section that holds the table.
pub const REMINDERS_CHAT: &str = "Reminders → chat";
const FOLDER: &str = "Folder";
const LABEL: &str = "Send reminders to";
const CHAT_ID: &str = "Chat ID";
/// What a row's `Deliver to` says, and what Osom calls the DM.
pub const DM: &str = "Telegram DM";
/// The `Chat ID` that stands for the DM of the person who connected the
/// space's bot.
pub const OWNER_DM: &str = "DM";

/// One row of the "Reminders → chat" table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReminderChat {
    /// The folder whose reminders it sends (`car`), `""` for the space's
    /// default.
    pub folder: String,
    /// How the chat is called: `Telegram · Car`, `Telegram DM · Cedric`.
    pub label: String,
    /// Its Telegram chat id: a group's (`-100…`), a forum topic's
    /// (`-100…:2`), or a person's for their DM; [`OWNER_DM`] for the DM of
    /// the person who connected the bot.
    pub chat: String,
}

/// A chat reminders can be sent to, as a picker offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatChoice {
    pub label: String,
    /// A Telegram chat id, or [`OWNER_DM`].
    pub chat: String,
}

/// Whether `id` is a Telegram chat id: a number, with `:<topic>` for a
/// forum topic. Slack's ids hold letters.
pub fn is_telegram_chat(id: &str) -> bool {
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

/// The rows of the README's "Reminders → chat" table.
pub fn reminder_chats(readme: &str) -> Vec<ReminderChat> {
    let Some(t) = md_tables(readme).into_iter().find(is_chat_table) else { return Vec::new() };
    t.rows
        .iter()
        .filter_map(|r| {
            let chat = t.get(r, CHAT_ID).trim().to_owned();
            let chat = if chat.eq_ignore_ascii_case(OWNER_DM) { OWNER_DM.to_owned() } else { chat };
            let folder = folder_cell(t.column(FOLDER).and_then(|c| r.get(c))?)?;
            (chat == OWNER_DM || is_telegram_chat(&chat)).then(|| ReminderChat { folder, label: t.get(r, LABEL).trim().to_owned(), chat })
        })
        .collect()
}

fn is_chat_table(t: &crate::page::MdTable) -> bool {
    [FOLDER, LABEL, CHAT_ID].iter().all(|c| t.column(c).is_some())
}

/// The folder cell Osom writes: `` `car/` ``, or `` `/` `` for the space.
fn folder_label(folder: &str) -> String {
    if folder.is_empty() { "`/`".into() } else { format!("`{folder}/`") }
}

/// The README with `folder`'s reminders sent to `to` (a label and a chat
/// id), or with its row gone for `None`, so the folder falls back to its
/// linked chat or its parent's. `""` is the space's default. Adds the
/// section when the README has none.
pub fn set_reminder_chat(readme: &str, folder: &str, to: Option<(&str, &str)>) -> String {
    let eol = table::eol(readme);
    let found = table::tables(readme).into_iter().find_map(|t| {
        let texts = t.texts(readme);
        let headers = texts.first()?;
        let col = |name: &str| headers.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
        let cols = (col(FOLDER)?, col(LABEL)?, col(CHAT_ID)?);
        // A row may have fewer cells than the header; space paths match in any case.
        let names = |cells: &Vec<String>| cells.get(cols.0).and_then(|c| folder_cell(c)).is_some_and(|f| f.eq_ignore_ascii_case(folder));
        let row = texts.iter().enumerate().skip(1).find(|(_, cells)| names(cells)).map(|(i, _)| i);
        Some((t, cols, row))
    });
    let Some((t, (folder_col, label_col, chat_col), row)) = found else {
        let Some((label, chat)) = to else { return readme.to_string() };
        let mut out = readme.trim_end().to_string();
        if !out.is_empty() {
            out.push_str(eol);
            out.push_str(eol);
        }
        let row = format!("| {} | {} | {} |", folder_label(folder), table::cell_value(label), table::cell_value(chat));
        let lines = [
            &format!("## {REMINDERS_CHAT}"),
            "",
            "Where each folder's reminders are sent: its row here, else the chat the channel map links to it, else its parent folder's. `/` is the space's default.",
            "",
            "| Folder | Send reminders to | Chat ID |",
            "|--------|-------------------|---------|",
            &row,
        ];
        for line in lines {
            out.push_str(line);
            out.push_str(eol);
        }
        return out;
    };
    let splices = match (row, to) {
        (Some(row), Some((label, chat))) => vec![t.edit_cell(readme, row, label_col, label), t.edit_cell(readme, row, chat_col, chat)],
        (Some(row), None) => t.delete_rows(row..row + 1).into_iter().collect(),
        (None, Some((label, chat))) => {
            let cells: Vec<String> = (0..t.width())
                .map(|c| match c {
                    c if c == folder_col => folder_label(folder),
                    c if c == label_col => table::cell_value(label),
                    c if c == chat_col => table::cell_value(chat),
                    _ => String::new(),
                })
                .collect();
            vec![Splice::new(t.range.end..t.range.end, format!("{eol}| {} |", cells.join(" | ")))]
        }
        (None, None) => Vec::new(),
    };
    let mut out = readme.to_string();
    let mut splices = splices;
    splices.sort_by_key(|s| std::cmp::Reverse(s.range.start));
    for s in splices {
        out.replace_range(s.range, &s.text);
    }
    out
}

/// Why a reminder goes where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Its row's `Deliver to` names this chat.
    Row,
    /// Its row's `Deliver to` names a chat Osom doesn't know (in the
    /// field), so it goes to the space's default.
    Unknown(String),
    /// The folder's row in "Reminders → chat" (the folder).
    Set(String),
    /// The chat the channel map links to the folder (the folder).
    Linked(String),
    /// The space's default: the table's `/` row.
    Default,
    /// No default is set: the DM of the person who connected the bot.
    Owner,
}

/// Where a reminder's pings go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// How the chat is called: `Telegram · Car`, `Telegram DM`.
    pub label: String,
    /// Its Telegram chat id; `None` for the DM while no one is known.
    pub chat: Option<String>,
    pub why: Why,
}

/// What a space's README says about where reminders go, with the DM that
/// stands in when it says nothing.
#[derive(Clone, Debug, Default)]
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
        Self {
            routes: routes(readme).into_iter().filter(|r| is_telegram_chat(&r.channel)).collect(),
            folders: folder_routes(readme).into_iter().filter(|r| is_telegram_chat(&r.channel)).collect(),
            chats: reminder_chats(readme),
            owner: owner.map(str::trim).filter(|o| is_dm(o)).map(str::to_owned),
        }
    }

    /// The folder's row in the table. Space paths match in any case.
    fn set(&self, folder: &str) -> Option<&ReminderChat> {
        self.chats.iter().find(|c| c.folder.eq_ignore_ascii_case(folder))
    }

    /// The chat id `chat` (a table's or a map's) stands for: [`OWNER_DM`]
    /// is the owner's, while known.
    fn chat_of(&self, chat: &str) -> Option<String> {
        if chat == OWNER_DM { self.owner.clone() } else { Some(chat.to_owned()) }
    }

    fn sent_to(&self, label: &str, chat: &str, why: Why) -> Delivery {
        Delivery { label: label.to_owned(), chat: self.chat_of(chat), why }
    }

    fn owners_dm(&self, why: Why) -> Delivery {
        Delivery { label: DM.into(), chat: self.owner.clone(), why }
    }

    /// The space's default: the `/` row, else the owner's DM.
    pub fn default(&self) -> Delivery {
        match self.set("") {
            Some(c) => self.sent_to(&c.label, &c.chat, Why::Default),
            None => self.owners_dm(Why::Owner),
        }
    }

    /// The DM a row's `Telegram DM` means: the default's when it is a DM,
    /// else the owner's.
    fn dm(&self) -> Delivery {
        match self.set("") {
            Some(c) if c.chat == OWNER_DM || is_dm(&c.chat) => self.sent_to(&c.label, &c.chat, Why::Row),
            _ => self.owners_dm(Why::Row),
        }
    }

    /// Where the reminders of `folder` (`car/mazda-3`, `""` for the space)
    /// go when their row doesn't say.
    pub fn folder(&self, folder: &str) -> Delivery {
        self.walk(folder, true)
    }

    /// Where `folder`'s reminders would go without its own row in the
    /// table: its linked chat, a parent's, or the default. For the space
    /// itself (`""`), the owner's DM.
    pub fn automatic(&self, folder: &str) -> Delivery {
        match folder.trim_matches('/') {
            "" => self.owners_dm(Why::Owner),
            folder => self.walk(folder, false),
        }
    }

    /// The chat `folder`'s own row in the table names, if it has one.
    pub fn chosen(&self, folder: &str) -> Option<&ReminderChat> {
        self.set(folder.trim_matches('/'))
    }

    fn walk(&self, folder: &str, own_row: bool) -> Delivery {
        let mut at = folder.trim_matches('/');
        let mut own = true;
        while !at.is_empty() {
            if let Some(c) = self.set(at).filter(|_| own_row || !own) {
                return self.sent_to(&c.label, &c.chat, Why::Set(at.into()));
            }
            if let Some(r) = self.folders.iter().find(|r| r.target.eq_ignore_ascii_case(at)) {
                return self.sent_to(&r.label, &r.channel, Why::Linked(at.into()));
            }
            own = false;
            at = at.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
        self.default()
    }

    /// The chats a picker offers: the DM of the person who connected the
    /// bot, then the chats the table names, then the Telegram chats the
    /// channel map links, each once.
    pub fn choices(&self) -> Vec<ChatChoice> {
        let mut out = vec![ChatChoice { label: DM.into(), chat: OWNER_DM.into() }];
        let table = self.chats.iter().map(|c| (&c.label, &c.chat));
        for (label, chat) in table.chain(self.routes.iter().map(|r| (&r.label, &r.channel))) {
            if !out.iter().any(|c| c.chat == *chat) {
                out.push(ChatChoice { label: label.clone(), chat: chat.clone() });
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
            return self.dm();
        }
        let named = |label: &str| label.trim().eq_ignore_ascii_case(&asked);
        if let Some(c) = self.chats.iter().find(|c| named(&c.label)) {
            return self.sent_to(&c.label, &c.chat, Why::Row);
        }
        if let Some(r) = self.routes.iter().find(|r| named(&r.label)) {
            return Delivery { label: r.label.clone(), chat: Some(r.channel.clone()), why: Why::Row };
        }
        if is_telegram_chat(&asked) {
            let label = self.label_of(&asked).unwrap_or_else(|| asked.clone());
            return Delivery { label, chat: Some(asked), why: Why::Row };
        }
        Delivery { why: Why::Unknown(asked), ..self.default() }
    }

    /// What the README calls the chat `id`.
    fn label_of(&self, id: &str) -> Option<String> {
        let known = self.chats.iter().find(|c| c.chat == id).map(|c| &c.label);
        known.or_else(|| self.routes.iter().find(|r| r.channel == id).map(|r| &r.label)).cloned()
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

    fn to(d: &Delivery) -> (&str, Option<&str>) {
        (d.label.as_str(), d.chat.as_deref())
    }

    #[test]
    fn a_reminder_goes_to_its_folders_chat_else_a_parents_else_the_dm() {
        let at = Destinations::new(README, Some(CEDRIC));
        let car = at.folder("car/mazda-3");
        assert_eq!(to(&car), ("Telegram car / Mazda group", Some("-1005801346517")), "the parent's chat, the first row of two");
        assert_eq!(car.why, Why::Linked("car".into()));
        assert_eq!(to(&at.folder("trips/antalya-2026")), ("Telegram trips topic", Some("-1005750174301:2")), "a forum topic keeps its thread");
        assert_eq!(at.folder("wedding").why, Why::Linked("wedding".into()));
        assert_eq!(to(&at.folder("house")), (DM, Some(CEDRIC)), "a Slack channel isn't a Telegram chat to send to");
        assert_eq!(at.folder("people").why, Why::Owner, "a row with no chat id links nothing");
        assert_eq!(to(&Destinations::new(README, None).folder("people")), (DM, None), "no one known yet");

        // A person's page is never the folder: their reminders don't go to a chat with them in it.
        assert_eq!(reminder_folder("people/nikki-kergozou.md"), "people");
        assert_eq!(at.folder(reminder_folder("people/nikki-kergozou.md")).why, Why::Owner);
        assert_eq!(reminder_folder("car/mazda-3/reminders.md"), "car/mazda-3");
        assert_eq!(reminder_folder("reminders.md"), "");
    }

    #[test]
    fn the_table_sets_the_default_and_a_folders_own_chat() {
        let dm = ("Telegram DM · Cedric", CEDRIC);
        let set = set_reminder_chat(README, "wedding", Some(dm));
        let set = set_reminder_chat(&set, "", Some(("Telegram · Pregnancy", "-5562609658")));
        assert!(set.contains("## Reminders → chat"), "{set}");
        assert!(set.contains("| `wedding/` | Telegram DM · Cedric | 1789202166 |"), "{set}");
        assert!(set.contains("| `/` | Telegram · Pregnancy | -5562609658 |"), "{set}");
        assert_eq!(routes(&set), routes(README), "the table isn't a channel map: no chat gets filed by it");
        assert_eq!(reminder_chats(&set).len(), 2);

        let at = Destinations::new(&set, Some(CEDRIC));
        let wedding = at.folder("wedding");
        assert_eq!((to(&wedding), wedding.why.clone()), ((dm.0, Some(CEDRIC)), Why::Set("wedding".into())), "set beats linked");
        let people = at.folder("people");
        assert_eq!((to(&people), people.why.clone()), (("Telegram · Pregnancy", Some("-5562609658")), Why::Default));
        assert_eq!(at.folder("car").why, Why::Linked("car".into()), "a linked chat beats the default");

        // Changing a row edits it in place; None takes it out again.
        let moved = set_reminder_chat(&set, "wedding", Some(("Telegram Nikki group", "-5358038143")));
        assert_eq!(moved.matches("`wedding/`").count(), 2, "one map row, one reminders row: {moved}");
        assert_eq!(to(&Destinations::new(&moved, None).folder("wedding")), ("Telegram Nikki group", Some("-5358038143")));
        let cleared = set_reminder_chat(&moved, "wedding", None);
        assert_eq!(Destinations::new(&cleared, None).folder("wedding").why, Why::Linked("wedding".into()));
        assert_eq!(set_reminder_chat(README, "car", None), README, "nothing to take out");
    }

    #[test]
    fn a_rows_deliver_to_names_a_chat_by_its_label_or_id() {
        let at = Destinations::new(README, Some(CEDRIC));
        assert_eq!(at.deliver("car", "—").why, Why::Linked("car".into()), "a dash says nothing");
        let named = at.deliver("people", "telegram CAR / mazda group");
        assert_eq!((to(&named), named.why.clone()), (("Telegram car / Mazda group", Some("-1005801346517")), Why::Row));
        assert_eq!(to(&at.deliver("car", "-1005709073161")), ("Telegram \"Tui\" group", Some("-1005709073161")));
        assert_eq!(to(&at.deliver("car", "Telegram DM")), (DM, Some(CEDRIC)));
        let lost = at.deliver("car", "Telegram moon group");
        assert_eq!((to(&lost), lost.why.clone()), ((DM, Some(CEDRIC)), Why::Unknown("Telegram moon group".into())), "an unknown chat goes to the default");

        // `Telegram DM` is the default's DM when the default is one.
        let nikki = set_reminder_chat(README, "", Some(("Telegram DM · Nikki", "4242")));
        assert_eq!(to(&Destinations::new(&nikki, Some(CEDRIC)).deliver("car", "telegram dm")), ("Telegram DM · Nikki", Some("4242")));
        let group = set_reminder_chat(README, "", Some(("Telegram · Pregnancy", "-5562609658")));
        assert_eq!(to(&Destinations::new(&group, Some(CEDRIC)).deliver("car", "Telegram DM")), (DM, Some(CEDRIC)));
    }

    #[test]
    fn dm_in_the_table_is_whoever_connected_the_bot() {
        let set = set_reminder_chat(README, "wedding", Some((DM, OWNER_DM)));
        assert!(set.contains("| `wedding/` | Telegram DM | DM |"), "{set}");
        assert_eq!(reminder_chats(&set)[0].chat, OWNER_DM);
        let wedding = Destinations::new(&set, Some(CEDRIC)).folder("wedding");
        assert_eq!((to(&wedding), wedding.why.clone()), ((DM, Some(CEDRIC)), Why::Set("wedding".into())));
        assert_eq!(to(&Destinations::new(&set, None).folder("wedding")), (DM, None), "known once the gateway says who");
        let lower = set.replace("| DM |", "| dm |");
        assert_eq!(reminder_chats(&lower)[0].chat, OWNER_DM, "any case");
    }

    #[test]
    fn a_picker_offers_automatic_and_each_chat_once() {
        let set = set_reminder_chat(README, "trips/antalya-2026", Some(("Telegram \"Tui\" group", "-1005709073161")));
        let at = Destinations::new(&set, Some(CEDRIC));
        assert_eq!(at.chosen("trips/antalya-2026").map(|c| c.chat.as_str()), Some("-1005709073161"));
        assert_eq!(at.chosen("trips"), None);
        let auto = at.automatic("trips/antalya-2026");
        assert_eq!((to(&auto), auto.why.clone()), (("Telegram trips topic", Some("-1005750174301:2")), Why::Linked("trips/antalya-2026".into())), "without its own row");
        assert_eq!(at.automatic("").why, Why::Owner, "the space's own automatic is the DM");

        let choices: Vec<(String, String)> = at.choices().into_iter().map(|c| (c.label, c.chat)).collect();
        let labels: Vec<&str> = choices.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(
            labels,
            [DM, "Telegram \"Tui\" group", "Telegram car / Mazda group", "Telegram car group (old)", "Telegram Nikki group", "Telegram trips topic"],
            "the DM first, a chat linked twice once, and no Slack channel"
        );
        assert_eq!(choices[0].1, OWNER_DM);
    }

    #[test]
    fn a_persons_page_route_is_not_the_chat_of_their_folder() {
        let at = Destinations::new(README, Some(CEDRIC));
        assert_eq!(at.folder("people/nikki-kergozou").why, Why::Owner, "the Nikki group is linked to her page, not to a folder of that name");
        assert_eq!(to(&at.deliver("people/nikki-kergozou", "Telegram Nikki group")).1, Some("-5358038143"), "naming the chat still works");
    }

    #[test]
    fn folders_match_in_any_case() {
        let at = Destinations::new(&README.replace("`car/` (current)", "`Car/` (current)"), None);
        assert_eq!(at.folder("car/mazda-3").why, Why::Linked("car".into()));
        let set = set_reminder_chat(README, "Wedding", Some((DM, OWNER_DM)));
        assert_eq!(Destinations::new(&set, None).folder("wedding").why, Why::Set("wedding".into()));
        let again = set_reminder_chat(&set, "wedding", Some(("Telegram · Car", "-1005801346517")));
        assert_eq!(reminder_chats(&again).len(), 1, "the row is edited, not added again: {again}");
    }

    #[test]
    fn a_short_row_in_the_table_is_read_without_panicking() {
        let readme = "| Send reminders to | Chat ID | Folder |\n|---|---|---|\n| Telegram · Car | -1001 |\n";
        assert!(reminder_chats(readme).is_empty());
        let set = set_reminder_chat(readme, "car", Some(("Telegram DM", "DM")));
        assert!(set.contains("| Telegram DM | DM | `car/` |"), "{set}");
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
