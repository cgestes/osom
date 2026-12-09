//! Slash command menu (`/`) on an empty line for fast keyboard/mouse block insertion.
use super::band::Band;
use super::{Field, Writing, report};
use crate::Icon;
use crate::platform::text_inset;
use crate::prelude::*;
use margin_core::callout::CalloutKind;

/// The slash menu: what it offers, and the highlighted row.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Slash {
    pub menu: Signal<Option<SlashState>>,
    pub selected: Signal<usize>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct SlashState {
    pub field: Field,
    pub slash_source: usize,
    pub query: String,
    pub x: f32,
    pub y: f32,
    /// The tallest the menu can be: past it, it scrolls.
    pub max_h: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SlashKind {
    H1,
    H2,
    H3,
    Bullet,
    Task,
    Quote,
    Callout(CalloutKind),
    CodeBlock,
    Table,
    Rule,
    Image,
}

pub struct SlashItem {
    pub kind: SlashKind,
    pub id: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
    pub keywords: &'static [&'static str],
    pub glyph: Option<&'static str>,
    pub icon: Option<Icon>,
}

const ITEMS: &[SlashItem] = &[
    SlashItem {
        kind: SlashKind::H1,
        id: "slash-h1",
        title: "Heading 1",
        hint: "#",
        keywords: &["h1", "heading1", "title", "big"],
        glyph: Some("H1"),
        icon: None,
    },
    SlashItem {
        kind: SlashKind::H2,
        id: "slash-h2",
        title: "Heading 2",
        hint: "##",
        keywords: &["h2", "heading2", "section"],
        glyph: Some("H2"),
        icon: None,
    },
    SlashItem {
        kind: SlashKind::H3,
        id: "slash-h3",
        title: "Heading 3",
        hint: "###",
        keywords: &["h3", "heading3", "sub"],
        glyph: Some("H3"),
        icon: None,
    },
    SlashItem {
        kind: SlashKind::Bullet,
        id: "slash-bullet",
        title: "Bullet list",
        hint: "-",
        keywords: &["bullet", "list", "ul"],
        glyph: None,
        icon: Some(Icon::List),
    },
    SlashItem {
        kind: SlashKind::Task,
        id: "slash-task",
        title: "Checklist",
        hint: "- [ ]",
        keywords: &["task", "todo", "check", "checkbox"],
        glyph: None,
        icon: Some(Icon::Task),
    },
    SlashItem {
        kind: SlashKind::Quote,
        id: "slash-quote",
        title: "Blockquote",
        hint: ">",
        keywords: &["quote", "blockquote"],
        glyph: None,
        icon: Some(Icon::Quote),
    },
    SlashItem {
        kind: SlashKind::Callout(CalloutKind::Note),
        id: "slash-callout",
        title: "Note callout",
        hint: "[!NOTE]",
        keywords: &["callout", "note", "info", "admonition", "banner"],
        glyph: None,
        icon: Some(crate::callout_icon(CalloutKind::Note)),
    },
    SlashItem {
        kind: SlashKind::Callout(CalloutKind::Tip),
        id: "slash-tip",
        title: "Tip callout",
        hint: "[!TIP]",
        keywords: &["tip", "callout", "hint", "idea", "admonition"],
        glyph: None,
        icon: Some(crate::callout_icon(CalloutKind::Tip)),
    },
    SlashItem {
        kind: SlashKind::Callout(CalloutKind::Important),
        id: "slash-important",
        title: "Important callout",
        hint: "[!IMPORTANT]",
        keywords: &["important", "callout", "key", "admonition"],
        glyph: None,
        icon: Some(crate::callout_icon(CalloutKind::Important)),
    },
    SlashItem {
        kind: SlashKind::Callout(CalloutKind::Warning),
        id: "slash-warning",
        title: "Warning callout",
        hint: "[!WARNING]",
        keywords: &["warning", "warn", "callout", "alert", "admonition"],
        glyph: None,
        icon: Some(crate::callout_icon(CalloutKind::Warning)),
    },
    SlashItem {
        kind: SlashKind::Callout(CalloutKind::Caution),
        id: "slash-caution",
        title: "Caution callout",
        hint: "[!CAUTION]",
        keywords: &["caution", "danger", "callout", "error", "admonition"],
        glyph: None,
        icon: Some(crate::callout_icon(CalloutKind::Caution)),
    },
    SlashItem {
        kind: SlashKind::CodeBlock,
        id: "slash-code",
        title: "Code block",
        hint: "```",
        keywords: &["code", "fence", "pre", "snippet"],
        glyph: None,
        icon: Some(Icon::Code),
    },
    SlashItem {
        kind: SlashKind::Table,
        id: "slash-table",
        title: "Table",
        hint: "| |",
        keywords: &["table", "grid", "columns"],
        glyph: None,
        icon: Some(Icon::Table),
    },
    SlashItem {
        kind: SlashKind::Rule,
        id: "slash-rule",
        title: "Divider",
        hint: "---",
        keywords: &["rule", "hr", "divider", "line"],
        glyph: None,
        icon: Some(Icon::Rule),
    },
    SlashItem {
        kind: SlashKind::Image,
        id: "slash-image",
        title: "Image",
        hint: "![ ]",
        keywords: &["image", "img", "photo", "picture"],
        glyph: None,
        icon: Some(Icon::Image),
    },
];

pub fn matching_items(query: &str) -> Vec<&'static SlashItem> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return ITEMS.iter().collect();
    }
    let mut primary = Vec::new();
    let mut callouts = Vec::new();
    for item in ITEMS {
        if item.title.to_ascii_lowercase().contains(&q)
            || item.keywords.iter().any(|k| k.contains(&q))
        {
            if matches!(item.kind, SlashKind::Callout(_)) {
                callouts.push(item);
            } else {
                primary.push(item);
            }
        }
    }
    primary.extend(callouts);
    primary
}

impl Writing {
    pub fn refresh_slash(mut self) {
        let next = self.compute_slash();
        let prev = self.slash.menu.peek().clone();
        if prev != next {
            match (&prev, &next) {
                (Some(p), Some(n)) if p.slash_source == n.slash_source => {
                    let count = matching_items(&n.query).len().max(1);
                    let sel = (*self.slash.selected.peek()).min(count - 1);
                    if *self.slash.selected.peek() != sel {
                        self.slash.selected.set(sel);
                    }
                }
                _ => {
                    if *self.slash.selected.peek() != 0 {
                        self.slash.selected.set(0);
                    }
                }
            }
            if prev.is_none() && next.is_some() {
                self.close_menus();
            }
            self.slash.menu.set(next);
        }
    }

    fn compute_slash(self) -> Option<SlashState> {
        if self.span.peek().is_some()
            || self.grid.cells.peek().is_some()
            || self.drag.peek().is_some()
            || self.selected_text.peek().is_some()
            || self.marker.peek().is_some()
        {
            return None;
        }
        let field = (*self.active.peek())?;
        if !matches!(field, Field::Body(_)) {
            return None;
        }
        let [a, b] = self.absolute_selection()?;
        if a != b {
            return None;
        }
        let md = self.contents.read();
        let head = md.floor_char_boundary(b.min(md.len()));
        let line_start = md[..head].rfind('\n').map_or(0, |i| i + 1);
        let line_end = head + md[head..].find('\n').unwrap_or(md.len() - head);
        let line = md[line_start..line_end].trim_end_matches('\r');
        if !line.starts_with('/') || head < line_start + 1 || line.len() > 24 {
            return None;
        }
        let query = &md[line_start + 1..head];
        if query.chars().any(char::is_whitespace) || line_end > head {
            return None;
        }
        let matches = matching_items(query);
        if matches.is_empty() {
            return None;
        }
        let handle = self.root.peek().clone()?;
        let doc = handle.doc();
        let id = doc.get_element_by_id(&field.id())?;
        let node = doc.get_node(id)?;
        let input = node.element_data()?.text_input_data()?;
        let layout = input.editor.try_layout()?;
        let rect = doc.get_client_bounding_rect(id)?;
        let caret = input.editor.raw_selection().focus().geometry(layout, 0.0);
        let scale = f64::from(layout.scale());
        let inset = text_inset(node, input, scale);
        let vw = doc.viewport().logical_size().0;
        let band = Band::of(&doc, self.phone);
        let menu_w = 216.0_f64;
        let max_h = band.height().min(320.0).floor();
        let menu_h = (matches.len() as f64 * 30.0 + 12.0).min(max_h);
        let raw_x = rect.x + inset.0 + caret.x0 / scale;
        let line_top = rect.y + inset.1 + caret.y0 / scale;
        let line_bottom = rect.y + inset.1 + caret.y1 / scale;
        let x = raw_x.clamp(8.0, (f64::from(vw) - menu_w - 8.0).max(8.0)) as f32;
        let y = band.beside(line_top, line_bottom, menu_h, 4.0).0 as f32;
        Some(SlashState {
            field,
            slash_source: line_start,
            query: query.to_owned(),
            x,
            y,
            max_h: max_h as f32,
        })
    }

    pub fn slash_key(mut self, event: &KeyboardEvent) -> bool {
        let Some(state) = self.slash.menu.peek().clone() else {
            return false;
        };
        if event.is_composing()
            || event
                .modifiers()
                .intersects(Modifiers::CONTROL | Modifiers::META | Modifiers::ALT)
        {
            return false;
        }
        let matches = matching_items(&state.query);
        if matches.is_empty() {
            self.slash.menu.set(None);
            return false;
        }
        let sel = (*self.slash.selected.peek()).min(matches.len() - 1);
        match event.key() {
            Key::Named(NamedKey::Escape) => {
                event.prevent_default();
                event.stop_propagation();
                self.slash.menu.set(None);
                true
            }
            Key::Named(NamedKey::ArrowDown) => {
                event.prevent_default();
                event.stop_propagation();
                self.slash.selected.set((sel + 1) % matches.len());
                true
            }
            Key::Named(NamedKey::ArrowUp) => {
                event.prevent_default();
                event.stop_propagation();
                self.slash.selected.set(if sel == 0 {
                    matches.len() - 1
                } else {
                    sel - 1
                });
                true
            }
            Key::Named(NamedKey::Enter | NamedKey::Tab) => {
                event.prevent_default();
                event.stop_propagation();
                let item = matches[sel];
                self.execute_slash(item.kind);
                true
            }
            _ => false,
        }
    }

    pub fn execute_slash(mut self, kind: SlashKind) {
        let Some(state) = self.slash.menu.take() else {
            return;
        };
        let end = state.slash_source + 1 + state.query.len();
        let md = self.contents.read().clone();
        if end > md.len() || state.slash_source > end {
            return;
        }
        // Remove the `/query` trigger text first so the line is clean.
        report(
            self.note.write().replace(state.slash_source..end, ""),
            self.message,
        );
        self.open(self.field_at(state.slash_source), [state.slash_source; 2]);
        let field = self.field_at(state.slash_source);
        match kind {
            SlashKind::H1 => {
                self.set_heading_level(field, 1);
            }
            SlashKind::H2 => {
                self.set_heading_level(field, 2);
            }
            SlashKind::H3 => {
                self.set_heading_level(field, 3);
            }
            SlashKind::Bullet => self.toggle_line_prefix("- "),
            SlashKind::Task => {
                self.toggle_line_task(field);
            }
            SlashKind::Quote => self.toggle_line_prefix("> "),
            SlashKind::Callout(kind) => self.insert_callout(kind),
            SlashKind::CodeBlock => self.insert_code_block(),
            SlashKind::Table => self.insert_table(false),
            SlashKind::Rule => self.insert_rule(),
            SlashKind::Image => self.insert_image(),
        }
    }
}

#[component]
pub fn SlashMenu(writing: Writing) -> Element {
    let Some(state) = (writing.slash.menu)() else {
        return rsx! {};
    };
    let matches = matching_items(&state.query);
    if matches.is_empty() {
        return rsx! {};
    }
    let active_idx = (writing.slash.selected)().min(matches.len() - 1);
    rsx! {
        crate::ui::Menu {
            id: "slash-menu",
            class: "fixed z-[14] w-[236px] overflow-y-auto",
            role: "listbox",
            label: "Insert block",
            style: format!("left:{:.0}px; top:{:.0}px; max-height:{:.0}px;", state.x, state.y, state.max_h),
            for (i, item) in matches.into_iter().enumerate() {
                crate::ui::MenuItem {
                    key: "{item.id}",
                    id: item.id.to_string(),
                    label: item.title.to_string(),
                    icon: item.icon,
                    badge: item.glyph.map(String::from),
                    hint: item.hint.to_string(),
                    option: true,
                    active: i == active_idx,
                    onhover: move |_| {
                        let mut w = writing;
                        if *w.slash.selected.peek() != i {
                            w.slash.selected.set(i);
                        }
                    },
                    onclick: move |_| writing.execute_slash(item.kind),
                }
            }
        }
    }
}
