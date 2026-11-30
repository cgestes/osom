//! A topic's notes: what someone wrote down, one page each, in the topic's
//! `notes/` folder: `car/notes/2026-11-30-1432-call-the-garage.md`. The name
//! starts with the day and time it was written, so the newest sorts first.
//! The note's first line is its title, and the line under it shows in the
//! list. Notes are not docs, and a `notes/` folder is no sub-topic, unless
//! it has a topic's own page (a README, reminders or questions) or the
//! channel map routes to it: a space may have had such a folder before notes.
use crate::calendar;
use crate::page::{plain, shorten};
use crate::space::{SpaceFile, basename, slug};

/// The folder of a topic that holds its notes: `car/notes/`.
pub const NOTES_FOLDER: &str = "notes";

/// Characters of a note's title kept in its file name.
const NAME_CHARS: usize = 40;
/// Characters of the line shown under a note's title.
const SNIPPET_CHARS: usize = 200;

/// The pages that make a folder a topic.
const TOPIC_PAGES: [&str; 3] = ["readme.md", "reminders.md", "questions.md"];

/// The `notes` folders `path` is inside, outermost first, each with the
/// topic it would belong to: (`car`, `car/notes`) for
/// `car/notes/2026-11-30-1432-tyres.md`. Case is ignored: the Mac's disk does.
fn notes_folders(path: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut at = 0;
    let mut segments = path.split('/').enumerate().peekable();
    std::iter::from_fn(move || {
        while let Some((i, segment)) = segments.next() {
            let start = at;
            at += segment.len() + 1;
            if i > 0 && segments.peek().is_some() && segment.eq_ignore_ascii_case(NOTES_FOLDER) {
                return Some((&path[..start - 1], &path[..start + segment.len()]));
            }
        }
        None
    })
}

/// The `notes` folders that are sub-topics instead, lowercased: those with
/// a topic's own page, and those `targets` (the channel map's) route to.
pub(crate) fn topic_notes_folders<'a>(files: impl Iterator<Item = &'a str>, targets: impl Iterator<Item = &'a str>) -> std::collections::HashSet<String> {
    let mut out: std::collections::HashSet<String> = targets
        .filter(|t| t.rsplit('/').next().is_some_and(|last| last.eq_ignore_ascii_case(NOTES_FOLDER)))
        .map(str::to_lowercase)
        .collect();
    for path in files {
        let page = basename(path).to_ascii_lowercase();
        if let Some((_, folder)) = notes_folders(path).last()
            && path.len() == folder.len() + 1 + page.len()
            && TOPIC_PAGES.contains(&page.as_str())
        {
            out.insert(folder.to_lowercase());
        }
    }
    out
}

/// The topic whose notes folder holds `path`: `car` for
/// `car/notes/2026-11-30-1432-tyres.md`, `people/nikki` for a person's
/// `people/nikki/notes/…`, past the `notes` folders that are sub-topics
/// (`topics`, from `topic_notes_folders`).
pub(crate) fn notes_owner<'a>(path: &'a str, topics: &std::collections::HashSet<String>) -> Option<&'a str> {
    notes_folders(path).find(|(_, folder)| !topics.contains(&folder.to_lowercase())).map(|(owner, _)| owner)
}

/// Whether a file of a notes folder is a note: a Markdown page whose name
/// does not start with `_` (a template) or `.`. Anything else there is
/// what a note embeds.
pub(crate) fn is_note(path: &str) -> bool {
    let name = basename(path);
    name.to_ascii_lowercase().ends_with(".md") && !name.starts_with(['_', '.'])
}

/// What a note's file name says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteName {
    /// `2026-11-30`; empty for a name that does not start with a date.
    pub date: String,
    /// `14:32`; empty when the name has no time.
    pub time: String,
    /// The rest of the name: `call-the-garage`.
    pub slug: String,
}

impl NoteName {
    /// When the note was written, as the list shows it: `30 Nov · 14:32`,
    /// with the year when it is not `today`'s.
    pub fn when(&self, today: &str) -> String {
        if self.date.is_empty() {
            return String::new();
        }
        let mut out = calendar::day_month(&self.date);
        if today.get(..4) != self.date.get(..4) {
            out = format!("{out} {}", &self.date[..4]);
        }
        if !self.time.is_empty() {
            out = format!("{out} · {}", self.time);
        }
        out
    }

    /// A title for a note that could not be read: its name, as words.
    pub fn title(&self) -> String {
        let words = self.slug.replace(['-', '_'], " ");
        let mut chars = words.trim().chars();
        match chars.next() {
            Some(first) => first.to_uppercase().chain(chars).collect(),
            None => "Untitled note".into(),
        }
    }
}

/// Read a note's file name: `2026-11-30-1432-call-the-garage.md` gives the
/// day, the time and `call-the-garage`. The time is optional.
pub fn note_name(path: &str) -> NoteName {
    let name = basename(path);
    let stem = name.get(..name.len().saturating_sub(3)).filter(|_| name.to_ascii_lowercase().ends_with(".md")).unwrap_or(name);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let date = stem.get(..10).filter(|d| {
        let b = d.as_bytes();
        b[4] == b'-' && b[7] == b'-' && digits(&d[..4]) && digits(&d[5..7]) && digits(&d[8..10])
    });
    let Some(date) = date.filter(|_| stem.len() == 10 || stem.as_bytes()[10] == b'-') else {
        return NoteName { slug: stem.into(), ..Default::default() };
    };
    let rest = stem.get(11..).unwrap_or_default();
    let time = rest.get(..4).filter(|t| {
        let valid = digits(t) && &t[..2] < "24" && &t[2..] < "60";
        valid && (rest.len() == 4 || rest.as_bytes()[4] == b'-')
    });
    match time {
        Some(t) => NoteName {
            date: date.into(),
            time: format!("{}:{}", &t[..2], &t[2..]),
            slug: rest.get(5..).unwrap_or_default().into(),
        },
        None => NoteName { date: date.into(), slug: rest.into(), ..Default::default() },
    }
}

/// Order notes newest first, by the day and time in their names. Notes
/// without a date come last; notes written at the same time go by name.
pub fn newest_first(notes: &mut [String]) {
    notes.sort_by_cached_key(|path| {
        let n = note_name(path);
        (std::cmp::Reverse((!n.date.is_empty(), n.date, n.time)), basename(path).to_lowercase())
    });
}

/// The lines of a note that say something: after any front matter, without
/// blank lines or code fences.
fn lines(md: &str) -> impl Iterator<Item = &str> {
    let mut lines = md.lines().peekable();
    if lines.peek().is_some_and(|l| l.trim_end() == "---") {
        lines.next();
        for line in lines.by_ref() {
            if line.trim_end() == "---" {
                break;
            }
        }
    }
    lines.map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("```") && !l.starts_with("~~~"))
}

/// A line as plain text, without the marks that start it: a heading's
/// hashes, a list's bullet or number, a task's box, a quote.
fn line_text(line: &str) -> String {
    let mut l = line.trim_start_matches('#').trim_start();
    loop {
        let before = l;
        l = l.trim_start_matches('>').trim_start();
        for bullet in ["- ", "* ", "+ "] {
            l = l.strip_prefix(bullet).unwrap_or(l);
        }
        if let Some((n, rest)) = l.split_once(". ").or_else(|| l.split_once(") "))
            && !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit())
        {
            l = rest;
        }
        for task in ["[ ] ", "[x] ", "[X] "] {
            l = l.strip_prefix(task).unwrap_or(l);
        }
        if l == before {
            break;
        }
    }
    plain(l)
}

/// A note's title and the line under it, as plain text: the list shows
/// them. The title is the first line (its heading marks dropped); a note
/// with nothing in it has an empty title.
pub fn note_summary(md: &str) -> (String, String) {
    let mut texts = lines(md).map(line_text).filter(|t| !t.is_empty());
    let title = texts.next().unwrap_or_default();
    let snippet = texts.next().unwrap_or_default();
    (title, shorten(snippet, SNIPPET_CHARS))
}

/// Whether a note has nothing in it but an empty heading: it is not saved.
pub fn is_blank_note(md: &str) -> bool {
    note_summary(md).0.is_empty()
}

/// The topic's notes folder as the space already spells it (`car/Notes`
/// on a Mac where someone made it so), else `<topic>/notes`.
pub fn notes_folder(files: &[SpaceFile], topic: &str) -> String {
    let wanted = format!("{topic}/{NOTES_FOLDER}/").to_lowercase();
    files
        .iter()
        .find_map(|f| {
            let prefix = f.name.get(..wanted.len())?;
            (prefix.to_lowercase() == wanted).then(|| prefix[..prefix.len() - 1].to_string())
        })
        .unwrap_or_else(|| format!("{topic}/{NOTES_FOLDER}"))
}

/// Where a new note goes: in `folder`, named after when it was written
/// (`stamp`, local time as `2026-11-30 14:32`) and its title:
/// `car/notes/2026-11-30-1432-call-the-garage.md`. A title with no letter or
/// digit gives `…-note.md`. `taken` says whether a path is in use (ignoring
/// case); a taken name gets `-2`, `-3`….
pub fn new_note_path(folder: &str, stamp: &str, md: &str, taken: impl Fn(&str) -> bool) -> String {
    let (day, time) = stamp.trim().split_once(' ').unwrap_or((stamp.trim(), ""));
    let time: String = time.chars().filter(char::is_ascii_digit).take(4).collect();
    let when = if time.len() == 4 { format!("{day}-{time}") } else { day.to_string() };
    let mut name = slug(&note_summary(md).0);
    if name.len() > NAME_CHARS {
        name.truncate(NAME_CHARS);
        if let Some((words, _)) = name.rsplit_once('-') {
            name = words.to_string();
        }
    }
    if name.is_empty() {
        name = "note".into();
    }
    let base = format!("{folder}/{when}-{name}");
    let mut path = format!("{base}.md");
    let mut n = 2;
    while taken(&path) {
        path = format!("{base}-{n}.md");
        n += 1;
    }
    path
}
