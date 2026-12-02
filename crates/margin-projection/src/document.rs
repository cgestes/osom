use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BodyStart {
    WholeNote,
    AfterHeading,
    AfterBlankLine,
}

/// A note's YAML front matter: the block from its opening `---` line to its
/// closing `---` (or `...`) line, that line's newline included. It opens the
/// note, holds at least one property (`front_matter_entry`), and only lines
/// YAML could hold, so a note opening on a rule and some prose is not
/// mistaken for one, and is not read to its end. `None` for a note without.
pub fn front_matter(md: &str) -> Option<Range<usize>> {
    let mut lines = md.split_inclusive('\n');
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut end = md.find('\n')? + 1;
    let mut keyed = false;
    for line in lines {
        end += line.len();
        let text = line.trim_end();
        if text == "---" || text == "..." {
            return keyed.then_some(0..end);
        }
        let entry = front_matter_entry(text).is_some();
        if !entry && !text.is_empty() && !text.starts_with([' ', '\t', '-', '#']) {
            return None;
        }
        keyed |= entry;
    }
    None
}

/// A line of front matter naming a property: `key: value`, its key and value
/// trimmed. An indented line (a nested value), a list item or a comment
/// names none.
pub fn front_matter_entry(line: &str) -> Option<(&str, &str)> {
    if line.starts_with([' ', '\t', '-', '#']) {
        return None;
    }
    line.split_once(':').map(|(key, value)| (key.trim(), value.trim()))
}

/// Where the note proper starts: past its front matter and the blank lines
/// after it, or 0.
pub fn front_end(md: &str) -> usize {
    let Some(block) = front_matter(md) else { return 0 };
    let blank: usize = md[block.end..]
        .split_inclusive('\n')
        .take_while(|l| l.ends_with('\n') && l.trim().is_empty())
        .map(str::len)
        .sum();
    block.end + blank
}

/// The live title and body are slices of the original Markdown, including its line endings.
pub struct Sections {
    pub hashes: Option<Range<usize>>,
    pub title: Option<Range<usize>>,
    pub body: usize,
    pub origin: BodyStart,
    /// Where the title (or, without one, the body) may start: past the
    /// front matter (`front_end`), which no field holds.
    pub front: usize,
}

impl Sections {
    pub fn plain() -> Self {
        Self {
            hashes: None,
            title: None,
            body: 0,
            origin: BodyStart::WholeNote,
            front: 0,
        }
    }

    pub fn read(markdown: &str) -> Self {
        Self::with_origin(markdown, BodyStart::AfterBlankLine)
    }

    /// The title and body of `markdown`, past any front matter.
    pub fn with_origin(markdown: &str, origin: BodyStart) -> Self {
        let front = front_end(markdown);
        let mut parts = Self::after_front(&markdown[front..], origin);
        let shift = |r: Range<usize>| front + r.start..front + r.end;
        parts.hashes = parts.hashes.map(shift);
        parts.title = parts.title.map(shift);
        parts.body += front;
        parts.front = front;
        parts
    }

    fn after_front(markdown: &str, origin: BodyStart) -> Self {
        if origin == BodyStart::WholeNote {
            return Self::plain();
        }
        let newline = markdown.find('\n').unwrap_or(markdown.len());
        let line = markdown[..newline]
            .strip_suffix('\r')
            .unwrap_or(&markdown[..newline]);
        let indent = line.len() - line.trim_start_matches(' ').len();
        let marks = line[indent..].bytes().take_while(|&b| b == b'#').count();
        let tail = &line[indent + marks..];
        if indent > 3
            || !(1..=6).contains(&marks)
            || !(tail.is_empty() || tail.starts_with([' ', '\t']))
        {
            return Self::plain();
        }
        let start = indent + marks + usize::from(!tail.is_empty());
        // A closing sequence such as " ##" belongs to the heading markup.
        let trimmed = line.trim_end_matches([' ', '\t']);
        let before_hashes = trimmed.trim_end_matches('#');
        let end = if before_hashes.len() < trimmed.len()
            && before_hashes.len() >= start
            && before_hashes.ends_with([' ', '\t'])
        {
            before_hashes.trim_end_matches([' ', '\t']).len().max(start)
        } else {
            line.len()
        };
        let mut body = (newline + 1).min(markdown.len());
        // Keep one separating blank line in the Markdown between the two controls.
        let rest = &markdown[body..];
        let blank = if rest.starts_with("\r\n") {
            2
        } else {
            usize::from(rest.starts_with('\n'))
        };
        let origin = if origin == BodyStart::AfterBlankLine && blank > 0 {
            body += blank;
            BodyStart::AfterBlankLine
        } else {
            BodyStart::AfterHeading
        };
        Self {
            hashes: Some(indent..indent + marks),
            title: Some(start..end),
            body,
            origin,
            front: 0,
        }
    }

    pub fn title<'a>(&self, md: &'a str) -> &'a str {
        self.title.clone().map_or("", |range| &md[range])
    }
}

/// What splits a note's body into fields: a heading after the first, or a
/// table. Each gets a field of its own, and prose fills the gaps between them
/// (`gap`). The blocks the handles move are another thing: see `blocks`.
#[derive(Clone, PartialEq)]
pub enum LandmarkKind {
    Heading {
        hashes: Range<usize>,
        title: Range<usize>,
    },
    Table(usize),
}

#[derive(Clone, PartialEq)]
pub struct Landmark {
    pub line: Range<usize>,
    pub kind: LandmarkKind,
}

/// The landmarks of a note, in source order.
pub fn landmarks(md: &str, tables: &[margin_core::table::Table]) -> Vec<Landmark> {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let front = front_end(md);
    let mut result: Vec<Landmark> = tables
        .iter()
        .enumerate()
        .map(|(i, t)| Landmark {
            line: t.range.clone(),
            kind: LandmarkKind::Table(i),
        })
        .collect();
    for (event, span) in Parser::new_ext(md, Options::ENABLE_TABLES).into_offset_iter() {
        if !matches!(event, Event::Start(Tag::Heading { .. })) {
            continue;
        }
        let start = md[..span.start].rfind('\n').map_or(0, |i| i + 1);
        if start <= front {
            continue;
        } // The first ATX heading has the notebook title field; front matter has none.
        let end = start
            + md[start..]
                .split('\n')
                .next()
                .unwrap_or("")
                .trim_end_matches('\r')
                .len();
        let p = Sections::read(&md[start..end]);
        if let (Some(h), Some(title)) = (p.hashes, p.title) {
            result.push(Landmark {
                line: start..end,
                kind: LandmarkKind::Heading {
                    hashes: start + h.start..start + h.end,
                    title: start + title.start..start + title.end,
                },
            });
        }
    }
    result.sort_by_key(|landmark| landmark.line.start);
    result
}

/// Keep every intervening source line, including empty ones. Only the newline
/// terminating a neighboring block is outside the prose field.
pub fn gap(md: &str, body: usize, landmarks: &[Landmark], i: usize) -> Option<Range<usize>> {
    let left = i.checked_sub(1).and_then(|i| landmarks.get(i));
    let right = landmarks.get(i);
    let mut start = left.map_or(body, |b| b.line.end);
    if left.is_some() {
        start += newline_len(&md[start..]);
    }
    let mut end = right.map_or(md.len(), |b| b.line.start);
    if right.is_some() {
        if start >= end {
            return None;
        }
        if md[..end].ends_with("\r\n") {
            end -= 2;
        } else if md[..end].ends_with('\n') {
            end -= 1;
        }
    }
    Some(start..end.max(start))
}
pub fn newline_len(text: &str) -> usize {
    if text.starts_with("\r\n") {
        2
    } else {
        usize::from(text.starts_with('\n'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "---\ntitle: Notes\ntags: [car]\n---\n\n# Notes\n\nSample topic.\n";

    #[test]
    fn front_matter_is_kept_out_of_the_title_and_the_body() {
        assert_eq!(front_matter(NOTE), Some(0..33));
        let parts = Sections::read(NOTE);
        assert_eq!(parts.front, 34);
        assert_eq!(parts.title(NOTE), "Notes");
        assert_eq!(&NOTE[parts.body..], "Sample topic.\n");
        assert!(landmarks(NOTE, &[]).is_empty(), "the title is no landmark");
        let untitled = "---\nid: 01jd\n---\nJust text.\n";
        let parts = Sections::read(untitled);
        assert_eq!((parts.title, &untitled[parts.body..]), (None, "Just text.\n"));
        assert_eq!(Sections::with_origin(untitled, BodyStart::WholeNote).body, 17);
    }

    #[test]
    fn a_rule_opening_a_note_is_not_front_matter() {
        for md in ["---\nJust prose.\n---\nMore.\n", "---\nkey: v\nJust prose.\n---\n", "---\nno: end\n", "# Title\n---\nkey: v\n---\n", "--- \n\n"] {
            assert_eq!(front_matter(md), None, "{md:?}");
            assert_eq!(Sections::read(md).front, 0, "{md:?}");
        }
    }
}
