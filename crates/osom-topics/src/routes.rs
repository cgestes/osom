//! Which conversations belong to which folder: the channel map in the space
//! README, read and edited here. A map is any table with `Channel ID` and
//! `Folder` columns; another column, the first one left, names the chat.
//!
//! A topic waiting for a Telegram group has a request row, whose channel id
//! says `requested <time> via <bot>, request <id>`. It routes nothing until
//! the group it asked for fills it in (`link_group`).
use crate::page::{blank, inline, plain};
use margin_core::edit::Splice;
use margin_core::{dates, table};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    Telegram,
    Slack,
    Chat,
    #[default]
    Other,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::Telegram => "Telegram",
            Self::Slack => "Slack",
            Self::Chat => "Chat",
            Self::Other => "Channel",
        }
    }
}

/// One row of the space README's "Channel → folder" table.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub label: String,
    pub channel: String,
    /// Folder or page id: `car`, `people/nikki-sample`.
    pub target: String,
}

impl Route {
    /// Whether a session key belongs to this route's chat. Keys are
    /// `_`-separated, so the chat id must be a whole part of the key.
    pub fn matches(&self, key: &str) -> bool {
        key.split('_').any(|part| part == self.channel)
    }

    /// A Telegram chat: its id is a number (Slack's are letters and digits).
    pub fn telegram(&self) -> bool {
        self.channel.parse::<i64>().is_ok()
    }
}

/// A topic waiting for the Telegram group Osom asked the bot for.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupRequest {
    /// Topic id: `car`.
    pub topic: String,
    /// The bot asked (`telegram.home`).
    pub bot: String,
    /// The id the shared chat comes back with.
    pub id: i32,
}

/// The space README section Osom adds when the README has no channel map.
pub const CHANNEL_MAP: &str = "Channel → folder map";
/// How a request row's channel id starts.
const REQUESTED: &str = "requested ";

/// Where a map's columns are.
#[derive(Clone, Copy)]
struct Cols {
    label: Option<usize>,
    id: usize,
    folder: usize,
}

/// A data row of a channel map: its table, its index there (the header is
/// 0), where the map's columns are, and its cells' text.
struct Row<'t> {
    table: &'t table::Table,
    index: usize,
    cols: Cols,
    cells: Vec<String>,
}

impl Row<'_> {
    fn cell(&self, c: usize) -> &str {
        self.cells.get(c).map_or("", String::as_str)
    }

    fn route(&self) -> Option<Route> {
        let channel = plain(self.cell(self.cols.id));
        let target = folder_target(self.cell(self.cols.folder));
        (!blank(&channel) && !channel.starts_with(REQUESTED) && !target.is_empty()).then(|| Route {
            label: self.cols.label.map(|c| plain(self.cell(c))).unwrap_or_default(),
            channel,
            target,
        })
    }

    fn request(&self) -> Option<GroupRequest> {
        let asked = plain(self.cell(self.cols.id));
        let (_, asked) = asked.strip_prefix(REQUESTED)?.split_once(" via ")?;
        let (bot, id) = asked.split_once(", request ")?;
        let topic = folder_target(self.cell(self.cols.folder));
        (!topic.is_empty()).then_some(GroupRequest { topic, bot: bot.trim().into(), id: id.trim().parse().ok()? })
    }
}

/// The tables of `md` that map channels to folders, with their columns.
fn maps(md: &str) -> Vec<(table::Table, Cols, Vec<Vec<String>>)> {
    table::tables(md)
        .into_iter()
        .filter_map(|t| {
            let texts = t.texts(md);
            let headers = texts.first()?;
            let col = |name: &str| headers.iter().position(|h| h.eq_ignore_ascii_case(name));
            let (id, folder) = (col("Channel ID")?, col("Folder")?);
            let label = (0..t.width()).find(|c| *c != id && *c != folder);
            Some((t, Cols { label, id, folder }, texts))
        })
        .collect()
}

/// Every data row of every channel map.
fn rows(maps: &[(table::Table, Cols, Vec<Vec<String>>)]) -> impl Iterator<Item = Row<'_>> {
    maps.iter().flat_map(|(table, cols, texts)| {
        texts.iter().enumerate().skip(1).map(move |(index, cells)| Row { table, index, cols: *cols, cells: cells.clone() })
    })
}

pub fn routes(readme: &str) -> Vec<Route> {
    rows(&maps(readme)).filter_map(|r| r.route()).collect()
}

/// The topics of a space README waiting for a Telegram group.
pub fn group_requests(readme: &str) -> Vec<GroupRequest> {
    rows(&maps(readme)).filter_map(|r| r.request()).collect()
}

/// The topic a `Folder` cell names: its first code span, else its first
/// word, without a trailing `/` or `.md` (`` `car/` `` → `car`).
pub(crate) fn folder_target(cell: &str) -> String {
    cell_target(cell).0
}

/// What `folder_target` gives, and whether the cell names a page
/// (`people/nikki-sample.md`) rather than a folder.
fn cell_target(cell: &str) -> (String, bool) {
    let cell = inline(cell);
    let target = cell
        .code
        .into_iter()
        .next()
        .unwrap_or_else(|| cell.text.split_whitespace().next().unwrap_or_default().into());
    let target = target.trim_end_matches('/');
    (target.trim_end_matches(".md").to_string(), target.ends_with(".md"))
}

/// The routes of the README's channel map to a folder, leaving out those to
/// a page: a page's chat isn't the chat of a folder that has its name.
pub fn folder_routes(readme: &str) -> Vec<Route> {
    rows(&maps(readme)).filter(|r| !cell_target(r.cell(r.cols.folder)).1).filter_map(|r| r.route()).collect()
}

/// `md` with `splices` applied; they must not overlap.
pub(crate) fn spliced(md: &str, mut splices: Vec<Splice>) -> String {
    splices.sort_by_key(|s| std::cmp::Reverse(s.range.start));
    let mut out = md.to_string();
    for s in splices {
        out.replace_range(s.range, &s.text);
    }
    out
}

/// A table row's line: `| a | b |`.
pub(crate) fn row_line(cells: &[String]) -> String {
    format!("| {} |", cells.join(" | "))
}

/// The splice that adds `cells` as a row at the end of `table`.
pub(crate) fn append_row(md: &str, table: &table::Table, cells: &[String]) -> Splice {
    Splice::new(table.range.end..table.range.end, format!("{}{}", table::eol(md), row_line(cells)))
}

/// `md` with a `## heading` section at its end: `intro` when given, then a
/// table with `header` and one row of `cells`.
pub(crate) fn append_section(md: &str, heading: &str, intro: Option<&str>, header: &[&str], cells: &[String]) -> String {
    let eol = table::eol(md);
    let mut out = md.trim_end().to_string();
    if !out.is_empty() {
        out.push_str(eol);
        out.push_str(eol);
    }
    let mut lines = vec![format!("## {heading}"), String::new()];
    if let Some(intro) = intro {
        lines.extend([intro.to_owned(), String::new()]);
    }
    lines.push(row_line(&header.iter().map(|h| h.to_string()).collect::<Vec<_>>()));
    lines.push(format!("|{}|", header.iter().map(|h| "-".repeat(h.len() + 2)).collect::<Vec<_>>().join("|")));
    lines.push(row_line(cells));
    for line in lines {
        out.push_str(&line);
        out.push_str(eol);
    }
    out
}

/// The README with a row routing `channel` to `topic`: at the end of the
/// first channel map, or in a new `Channel → folder map` section.
pub fn add_route(readme: &str, label: &str, channel: &str, topic: &str) -> String {
    let folder = format!("`{topic}/`");
    if let Some((table, cols, _)) = maps(readme).into_iter().next() {
        let cells: Vec<String> = (0..table.width())
            .map(|c| match c {
                c if c == cols.id => table::cell_value(channel),
                c if c == cols.folder => table::cell_value(&folder),
                c if Some(c) == cols.label => table::cell_value(label),
                _ => String::new(),
            })
            .collect();
        return spliced(readme, vec![append_row(readme, &table, &cells)]);
    }
    let cells = [table::cell_value(label), table::cell_value(channel), folder];
    append_section(readme, CHANNEL_MAP, None, &["Chat", "Channel ID", "Folder"], &cells)
}

/// The Chat label Osom writes for a Telegram group it knows no name of.
pub const UNNAMED_GROUP: &str = "Telegram group";

/// The Chat label Osom writes for the Telegram group named `title`.
pub fn group_label(title: &str) -> String {
    match title.trim() {
        "" => UNNAMED_GROUP.to_string(),
        title => format!("Telegram · {title}"),
    }
}

/// The group's name in a Chat label: `Telegram · Car` is `Car`, and the
/// label for a group with no name says nothing. The inverse of `group_label`.
pub fn group_label_name(label: &str) -> Option<String> {
    let label = label.trim();
    let name = label.strip_prefix("Telegram · ").unwrap_or(label).trim();
    (!name.is_empty() && name != UNNAMED_GROUP).then(|| name.to_string())
}

/// The README with a request row for `topic`'s Telegram group, asked of
/// `bot` at `at` (Unix seconds) as request `id`.
pub fn request_group(readme: &str, topic: &str, at: i64, bot: &str, id: i32) -> String {
    add_route(readme, UNNAMED_GROUP, &format!("{REQUESTED}{} via {bot}, request {id}", dates::rfc3339(at)), topic)
}

/// The README without the rows `drop` picks; `None` when it picks none.
fn without(readme: &str, drop: impl Fn(&Row) -> bool) -> Option<String> {
    let maps = maps(readme);
    let splices: Vec<Splice> = rows(&maps)
        .filter(|r| drop(r))
        .filter_map(|r| r.table.delete_rows(r.index..r.index + 1))
        .collect();
    (!splices.is_empty()).then(|| spliced(readme, splices))
}

/// The README with `request`'s row filled in with the group the user made,
/// or dropped when a row routes that group to the topic already; `None`
/// when that request is gone. Another request for the same topic keeps its
/// own row until its own group comes back.
pub fn link_group(readme: &str, request: &GroupRequest, chat_id: &str, title: &str) -> Option<String> {
    let maps = maps(readme);
    let asked = |r: &Row| r.request().as_ref() == Some(request);
    if rows(&maps).filter_map(|r| r.route()).any(|r| r.channel == chat_id && r.target == request.topic) {
        return without(readme, asked);
    }
    let row = rows(&maps).find(|r| asked(r))?;
    let mut splices = vec![row.table.edit_cell(readme, row.index, row.cols.id, chat_id)];
    if let Some(label) = row.cols.label {
        splices.push(row.table.edit_cell(readme, row.index, label, &group_label(title)));
    }
    Some(spliced(readme, splices))
}

/// The README without the rows routing `channel` to `topic`.
pub fn unlink(readme: &str, topic: &str, channel: &str) -> Option<String> {
    without(readme, |r| r.route().is_some_and(|x| x.channel == channel && x.target == topic))
}

/// The README without `topic`'s request for a Telegram group.
pub fn cancel_request(readme: &str, topic: &str) -> Option<String> {
    without(readme, |r| r.request().is_some_and(|q| q.topic == topic))
}
