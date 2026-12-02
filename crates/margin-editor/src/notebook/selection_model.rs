//! The focused input projects part of the Markdown selection. Its anchor and
//! moving end may be on opposite sides of a widget or hidden syntax.
use super::{ByteSelection, Field, Sections, Writing, document::BodyStart, report};
use crate::platform::{text, text_inset};
use crate::prelude::*;

impl Writing {
    pub fn absolute_selection(self) -> Option<ByteSelection> {
        if let Some(span) = *self.span.peek() {
            return Some(span);
        }
        let field = (*self.active.peek())?;
        let proj = self.projection_peek(field);
        let root = self.root.peek();
        let doc = root.as_ref()?.doc();
        let id = doc.get_element_by_id(&field.id())?;
        let editor = &doc.get_node(id)?.element_data()?.text_input_data()?.editor;
        if editor.raw_text() != proj.display {
            return (*self.cursor_source.peek()).or_else(|| {
                let selected = editor.raw_selection();
                Some([
                    proj.display_to_source(selected.anchor().index()),
                    proj.display_to_source(selected.focus().index()),
                ])
            });
        }
        let selected = editor.raw_selection();
        Some([
            proj.display_to_source(selected.anchor().index()),
            proj.display_to_source(selected.focus().index()),
        ])
    }

    pub fn open(mut self, field: Field, absolute: ByteSelection) {
        if self.grid.quiet.peek().is_some() {
            self.grid.quiet.set(None);
        }
        self.keep_cells_in(field);
        if self.parked_selection.peek().is_some() {
            self.parked_selection.set(None);
        }
        let md = self.contents.read();
        let next_body = if matches!(field, Field::Body(_)) {
            let parts = Sections::read(&md);
            Some(
                if parts.origin == BodyStart::AfterBlankLine && absolute[1] < parts.body {
                    BodyStart::AfterHeading
                } else {
                    parts.origin
                },
            )
        } else {
            None
        };
        if *self.body.peek() != next_body {
            self.body.set(next_body);
        }
        if self.literal.peek().is_some() {
            self.literal.set(None);
        }
        if *self.active.peek() != Some(field) {
            self.active.set(Some(field));
        }
        // Keep inline delimiter projection steady under a moving pointer during drags;
        // `end_drag` settles `cursor_source` once when the pointer is released.
        if self.drag.peek().is_none() && *self.cursor_source.peek() != Some(absolute) {
            self.cursor_source.set(Some(absolute));
        }
        let range = self.range(field, &md);
        let cross = absolute[0] != absolute[1]
            && absolute
                .iter()
                .any(|i| !((range.start..=range.end).contains(i)));
        let next_span = cross.then_some(absolute);
        if *self.span.peek() != next_span {
            self.span.set(next_span);
        }
        let selected = if cross { [absolute[1]; 2] } else { absolute };
        drop(md);
        let proj = self.projection_peek(field);
        let local = selected.map(|i| proj.source_to_display(i));
        self.focus.set(Some((field, local)));
        *self.last_tracked.write_unchecked() = None;
        self.note.peek().remember_selection(absolute);
        self.track(absolute);
    }

    pub(super) fn history(mut self, source: bool, redo: bool) {
        self.clear_cells();
        self.grid.menu.set(None);
        let selected = if source {
            super::selection(self.root, Field::Source)
        } else {
            self.absolute_selection()
        };
        if let Some(s) = selected {
            self.note.peek().remember_selection(s);
        }
        let result = if redo {
            self.note.write().redo()
        } else {
            self.note.write().undo()
        };
        if matches!(result, Ok(true)) {
            let md = self.contents.read().clone();
            let range = self
                .note
                .peek()
                .take_history_selection()
                .or(selected)
                .unwrap_or([0; 2])
                .map(|p| md.floor_char_boundary(p.min(md.len())));
            if source {
                self.focus.set(Some((Field::Source, range)));
            } else {
                self.body.set(None);
                self.draft_table.set(None);
                self.open(self.field_at(range[1]), range);
            }
        }
        report(result, self.message);
    }
}

/// An auto-sized prose field can be taller than the window. Scroll to the
/// shaped caret inside it so the next line stays visible at every zoom level.
pub(super) fn scroll_caret(doc: &mut crate::platform::Document, id: crate::platform::NodeId) {
    crate::platform::keep_caret_in_view(doc, id);
    let Some(node) = doc.get_node(id) else { return };
    let Some(input) = node.element_data().and_then(|e| e.text_input_data()) else {
        return;
    };
    let Some(layout) = input.editor.try_layout() else {
        return;
    };
    let Some(rect) = doc.get_client_bounding_rect(id) else {
        return;
    };
    let scale = f64::from(layout.scale());
    let origin = rect.y + text_inset(node, input, scale).1;
    let caret = input.editor.raw_selection().focus().geometry(layout, 0.0);
    let top = origin + caret.y0 / scale;
    let bottom = origin + caret.y1 / scale;
    // The field's nearest scroller moves it: an app's pane, or on a phone the
    // page under the notebook's floating bars (`#note-scroll`), whose padding
    // is what they cover. Without one the window scrolls it.
    let window = f64::from(doc.viewport().logical_size().1);
    let scroller = crate::platform::scroller_of(doc, id);
    let (shown_top, shown_bottom) = scroller
        .and_then(|s| {
            let r = doc.get_client_bounding_rect(s)?;
            let pad = doc.get_node(s)?.final_layout().padding;
            Some(((r.y + f64::from(pad.top)).max(0.0), (r.y + r.height - f64::from(pad.bottom)).min(window)))
        })
        .unwrap_or((0.0, window));
    let margin = ((shown_bottom - shown_top) * 0.14).min(52.0);
    let dy = (top - (shown_top + margin)).min(0.0) + (bottom - (shown_bottom - margin)).max(0.0);
    if dy != 0.0
        && let Some(target) = scroller.or_else(|| doc.try_root_element().map(|n| n.id))
    {
        doc.scroll_by(target, 0.0, dy, crate::platform::ScrollBehavior::Instant);
    }
}

// This is only painted when the selection spans native fields. Parley supplies
// the per-line, bidi-aware rectangles from exactly the layout used for typing.
#[component]
pub(super) fn SelectionInk(writing: Writing, field: Field) -> Element {
    let Some([anchor, head]) = (writing.span)() else {
        return rsx! {};
    };
    let md = writing.contents.read();
    let bounds = writing.range(field, &md);
    let start = anchor.min(head).max(bounds.start);
    let end = anchor.max(head).min(bounds.end);
    if start > end || start == end && !bounds.is_empty() {
        return rsx! {};
    }
    let root = writing.root.read();
    let Some(doc) = root.as_ref().map(|h| h.doc()) else {
        return rsx! {};
    };
    let Some(node) = doc
        .get_element_by_id(&field.id())
        .and_then(|id| doc.get_node(id))
    else {
        return rsx! {};
    };
    let Some(input) = node.element_data().and_then(|e| e.text_input_data()) else {
        return rsx! {};
    };
    let Some(layout) = input.editor.try_layout() else {
        return rsx! {};
    };
    let proj = writing.projection_peek(field);
    let cursor = |p| {
        text::Cursor::from_byte_index(
            layout,
            proj.source_to_display(p),
            text::Affinity::Downstream,
        )
    };
    let selected = text::Selection::new(cursor(start), cursor(end));
    let scale = f64::from(layout.scale());
    let (x, y) = text_inset(node, input, scale);
    let rects = if start == end {
        vec![(cursor(start).geometry(layout, 3.0), 0)]
    } else {
        selected.geometry(layout)
    };
    rsx! { for (rect,_) in rects {
        span { class: "selection-ink", aria_hidden: "true",
            style: format!("left:{}px; top:{}px; width:{}px; height:{}px;",x+rect.x0/scale,y+rect.y0/scale,(rect.x1-rect.x0)/scale,(rect.y1-rect.y0)/scale) }
    } }
}
