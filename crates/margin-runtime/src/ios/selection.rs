//! UIKit supplies the gestures. Use the renderer's own glyph positions so the
//! selection, the handles and the bytes sent to the clipboard always agree.
use super::Input;
use crate::field::text_inset;
use blitz_dom::{BaseDocument, BoundingRect, node::TextBrush};
use dioxus_native::NodeId;
use parley::{Affinity, Cursor, Layout, Selection};

#[derive(Clone, Copy)]
pub(super) enum Target {
    Field(NodeId),
    Passage(NodeId),
}

/// Text the renderer laid out, where it is drawn, and what is selected in it.
pub(super) struct TextBlock<'a> {
    target: Target,
    pub layout: &'a Layout<TextBrush>,
    /// The element's border box, in CSS pixels.
    pub rect: BoundingRect,
    /// Where the layout starts, in CSS pixels.
    origin: (f64, f64),
    zoom: f64,
    pub selection: Option<Selection>,
}

impl<'a> TextBlock<'a> {
    pub fn get(doc: &'a BaseDocument, target: Target) -> Option<Self> {
        let id = match target {
            Target::Field(id) | Target::Passage(id) => id,
        };
        let node = doc.get_node(id)?;
        let el = node.element_data()?;
        let rect = doc.get_client_bounding_rect(id)?;
        let (layout, inset, selection) = match target {
            Target::Field(_) => {
                let text = el.text_input_data()?;
                let layout = text.editor.try_layout()?;
                let inset = text_inset(node, text, f64::from(layout.scale()));
                (layout, inset, Some(*text.editor.raw_selection()))
            }
            Target::Passage(_) => {
                let inline = el.inline_layout_data.as_ref()?;
                if inline.text.is_empty() {
                    return None;
                }
                let l = node.final_layout();
                let inset = (
                    f64::from(l.border.left + l.padding.left),
                    f64::from(l.border.top + l.padding.top + inline.block_offset),
                );
                let layout = &inline.layout;
                let selected = doc
                    .get_text_selection_ranges()
                    .into_iter()
                    .find(|(n, _, _)| *n == id)
                    .map(|(_, a, b)| {
                        Selection::new(
                            Cursor::from_byte_index(layout, a, Affinity::Downstream),
                            Cursor::from_byte_index(layout, b, Affinity::Upstream),
                        )
                    });
                (layout, inset, selected)
            }
        };
        Some(Self {
            target,
            layout,
            rect,
            origin: (rect.x + inset.0, rect.y + inset.1),
            zoom: f64::from(doc.viewport().zoom),
            selection,
        })
    }

    fn hit(doc: &'a BaseDocument, x: f64, y: f64) -> Option<Self> {
        let zoom = f64::from(doc.viewport().zoom);
        let scroll = doc.viewport_scroll();
        let hit = doc.hit((x / zoom + scroll.x) as f32, (y / zoom + scroll.y) as f32)?;
        let node = doc.get_node(hit.node_id)?;
        let mut ancestor = Some(node);
        while let Some(n) = ancestor {
            if let Some(el) = n.element_data() {
                if matches!(el.name.local.as_ref(), "button" | "a" | "select") {
                    return None;
                }
                if el.text_input_data().is_some() {
                    return Self::get(doc, Target::Field(n.id));
                }
            }
            ancestor = n.parent.and_then(|id| doc.get_node(id));
        }
        Self::get(doc, Target::Passage(node.inline_root_ancestor()?.id))
    }

    fn point(&self, x: f64, y: f64) -> (f32, f32) {
        let scale = f64::from(self.layout.scale());
        (
            ((x / self.zoom - self.origin.0) * scale) as f32,
            ((y / self.zoom - self.origin.1) * scale) as f32,
        )
    }

    /// The caret line at `cursor`, in CSS pixels: its left edge, top and bottom.
    pub fn line(&self, cursor: Cursor) -> (f64, f64, f64) {
        let r = cursor.geometry(self.layout, 0.0);
        let scale = f64::from(self.layout.scale());
        (
            self.origin.0 + r.x0 / scale,
            self.origin.1 + r.y0 / scale,
            self.origin.1 + r.y1 / scale,
        )
    }

    fn edge(&self, cursor: Cursor) -> Edge {
        let (x, top, bottom) = self.line(cursor);
        Edge {
            x: x * self.zoom,
            top: top * self.zoom,
            bottom: bottom * self.zoom,
        }
    }
}

fn apply(doc: &mut BaseDocument, target: Target, selection: Selection) {
    match target {
        Target::Field(id) => doc.with_text_input(id, |mut edit| edit.set_selection(selection)),
        Target::Passage(id) => doc.set_text_selection(
            id,
            selection.anchor().index(),
            id,
            selection.focus().index(),
        ),
    }
    doc.shell_provider.request_redraw();
}

#[repr(C)]
#[derive(Default)]
pub(super) struct EditState {
    pub field: bool,
    pub editable: bool,
    pub selected: bool,
    can_select_all: bool,
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn margin_edit_state(input: &Input) -> EditState {
    let Ok(doc) = input.doc.try_borrow() else {
        return EditState::default();
    };
    let node = doc.get_focussed_node_id().and_then(|id| doc.get_node(id));
    if let Some(node) = node
        && let Some(text) = node.element_data().and_then(|el| el.text_input_data())
    {
        // The notebook owns selections that cross a heading, body or table cell.
        let extent =
            std::iter::successors(Some(node), |n| n.parent.and_then(|id| doc.get_node(id)))
                .find_map(|n| n.attr("data-edit-selection".into()));
        let range = text.editor.raw_selection().text_range();
        let selected = !range.is_empty() || matches!(extent, Some("range" | "all"));
        let can_select_all = match extent {
            Some("all") => false,
            Some(_) => true,
            None => range.len() < text.editor.raw_text().len(),
        };
        EditState {
            field: true,
            editable: node.attr("readonly".into()).is_none(),
            selected,
            can_select_all,
        }
    } else {
        EditState {
            selected: doc.has_text_selection(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Touch {
    target: Target,
    point: (f32, f32),
    previous: Option<Selection>,
}

#[derive(Clone, Copy)]
pub(super) struct MenuRequest {
    pub x: f64,
    pub y: f64,
    taps: u8,
}

#[unsafe(no_mangle)]
extern "C" fn margin_begin_touch(input: &Input, x: f64, y: f64) -> bool {
    // Capture before the renderer places its caret and the keyboard moves the field.
    input.tracking_selection.set(false);
    input.menu.set(None);
    let mut editable = false;
    input.touch.set(input.doc.try_borrow().ok().and_then(|doc| {
        let block = TextBlock::hit(&doc, x, y)?;
        editable = matches!(block.target, Target::Field(id) if doc.get_node(id)
            .is_some_and(|node| node.attr("readonly".into()).is_none()));
        let p = block.point(x, y);
        let index = Cursor::from_point(block.layout, p.0, p.1).index();
        let previous = block.selection.filter(|s| {
            let range = s.text_range();
            !matches!(block.target, Target::Field(id) if doc.get_focussed_node_id() != Some(id))
                && (range.start..=range.end).contains(&index)
        });
        Some(Touch {
            target: block.target,
            point: p,
            previous,
        })
    }));
    if let Some(shell) = input.shell.get() {
        shell.keyboard.lock().unwrap().begin_touch(editable);
    }
    input.touch.get().is_some()
}

#[unsafe(no_mangle)]
extern "C" fn margin_request_menu(input: &Input, x: f64, y: f64, taps: u8) {
    let keyboard_pending = input.shell.get().is_some_and(|shell| {
        shell.keyboard.lock().unwrap().recognize_tap()
    });
    let show_menu = input.touch.get().is_some_and(|touch| taps != 1 || touch.previous.is_some());
    if show_menu {
        input.menu.set(Some(MenuRequest { x, y, taps }));
    }
    if show_menu || keyboard_pending {
        input.doc.borrow().shell_provider.request_redraw();
    }
}

pub(super) fn select_for_menu(input: &Input, request: MenuRequest) -> bool {
    let Some(touch) = input.touch.take() else {
        return false;
    };
    let mut doc = input.doc.borrow_mut();
    let Some(block) = TextBlock::get(&doc, touch.target) else {
        return false;
    };
    let (x, y) = touch.point;
    let selection = match (request.taps, touch.previous, block.target) {
        (1, Some(s), _) => s,
        (0, Some(s), _) if !s.is_collapsed() => s,
        (3, _, _) | (0, _, Target::Passage(_)) => {
            Selection::hard_line_from_point(block.layout, x, y)
        }
        _ => Selection::word_from_point(block.layout, x, y),
    };
    apply(&mut doc, touch.target, selection);
    true
}

#[repr(C)]
#[derive(Default, Copy, Clone)]
struct Edge {
    x: f64,
    top: f64,
    bottom: f64,
}

fn selected_block(doc: &BaseDocument) -> Option<TextBlock<'_>> {
    if let Some(id) = doc.get_focussed_node_id()
        && let Some(block) = TextBlock::get(doc, Target::Field(id))
    {
        return Some(block);
    }
    let (id, _, _) = *doc.get_text_selection_ranges().first()?;
    TextBlock::get(doc, Target::Passage(id))
}

fn ordered(selection: Selection) -> (Cursor, Cursor) {
    if selection.anchor().index() <= selection.focus().index() {
        (selection.anchor(), selection.focus())
    } else {
        (selection.focus(), selection.anchor())
    }
}

#[unsafe(no_mangle)]
extern "C" fn margin_selection_edges(input: &Input, start: &mut Edge, end: &mut Edge) -> u8 {
    let Ok(doc) = input.doc.try_borrow() else {
        return 0;
    };
    let Some(block) = selected_block(&doc) else {
        return 0;
    };
    let Some(s) = block.selection else {
        return 0;
    };
    let (a, b) = ordered(s);
    *start = block.edge(a);
    *end = block.edge(b);
    if s.is_collapsed() { 1 } else { 2 }
}

#[unsafe(no_mangle)]
extern "C" fn margin_drag_selection(input: &Input, start: bool, x: f64, y: f64) {
    let Ok(mut doc) = input.doc.try_borrow_mut() else {
        return;
    };
    let Some(block) = selected_block(&doc) else {
        return;
    };
    let Some(s) = block.selection.filter(|s| !s.is_collapsed()) else {
        return;
    };
    let (a, b) = ordered(s);
    let (x, y) = block.point(x, y);
    let cursor = Cursor::from_point(block.layout, x, y);
    let range = if start && cursor.index() < b.index() {
        Selection::new(b, cursor)
    } else if !start && cursor.index() > a.index() {
        Selection::new(a, cursor)
    } else {
        return;
    };
    let target = block.target;
    apply(&mut doc, target, range);
}
