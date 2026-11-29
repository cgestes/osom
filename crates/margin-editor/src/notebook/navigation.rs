use super::document::{self, LandmarkKind, BodyStart};
use crate::platform::{text, text_inset};
use super::{Field, Writing};
use crate::prelude::*;

impl Writing {
    // One stop per heading/blank line/prose field or grid row, in document order.
    // Wrapped lines within a prose field come directly from its Parley layout.
    pub(super) fn stops(self) -> Vec<Field> {
        let md = self.contents.read();
        let parts = self.sections(&md);
        let landmarks = self.landmarks.read();
        let tables = self.tables.read();
        let mut result = vec![Field::Title];
        if parts.origin == BodyStart::AfterBlankLine {
            result.push(Field::TitleGap);
        }
        for i in 0..=landmarks.len() {
            if document::gap(&md, parts.body, &landmarks, i).is_some() {
                result.push(Field::Body(i));
            }
            if let Some(landmark) = landmarks.get(i) {
                match landmark.kind {
                    LandmarkKind::Heading { .. } => result.push(Field::Heading(i)),
                    LandmarkKind::Table(t) => {
                        result.extend((0..tables[t].rows.len()).map(|r| Field::Cell(t, r, 0)))
                    }
                }
            }
        }
        result
    }

    pub fn grid_exit(self, t: usize, down: bool) {
        let stops = self.stops();
        let edge = if down {
            self.tables.read()[t].rows.len() - 1
        } else {
            0
        };
        let Some(i) = stops.iter().position(|f| *f == Field::Cell(t, edge, 0)) else {
            return;
        };
        let next = if down { i + 1 } else { i.saturating_sub(1) };
        if let Some(&field) = stops.get(next) {
            let bounds = self.range(field, &self.contents.read());
            self.open(field, [if down { bounds.start } else { bounds.end }; 2]);
        }
    }

    pub fn vertical(mut self, field: Field, down: bool, extend: bool) -> bool {
        let Some(handle) = self.root.peek().clone() else {
            return false;
        };
        let doc = handle.doc();
        let node = |f: Field| doc.get_node(doc.get_element_by_id(&f.id())?);
        let input = |f: Field| node(f)?.element_data()?.text_input_data();
        let Some(from) = input(field) else {
            return false;
        };
        let Some(layout) = from.editor.try_layout() else {
            return false;
        };
        let caret = from.editor.raw_selection().focus().geometry(layout, 0.0);
        let mid = ((caret.y0 + caret.y1) * 0.5) as f32;
        let line = layout
            .lines()
            .position(|l| mid < l.metrics().block_max_coord)
            .unwrap_or(layout.len().saturating_sub(1));
        let inside = if down {
            (line + 1 < layout.len()).then_some(line + 1)
        } else {
            line.checked_sub(1)
        };
        // Where a field's text starts across the window, so the goal column
        // carries from one field to the next.
        let text_left = |f: Field| -> Option<f64> {
            let node = node(f)?;
            let input = node.element_data()?.text_input_data()?;
            let scale = f64::from(input.editor.try_layout()?.scale());
            Some(doc.get_client_bounding_rect(node.id)?.x + text_inset(node, input, scale).0)
        };
        let measured = text_left(field).unwrap_or(0.0) + caret.x0 / f64::from(layout.scale());
        let x = self.goal_x.peek().unwrap_or(measured);
        let (mut target, target_line) = if let Some(line) = inside {
            (field, Some(line))
        } else {
            let stops = self.stops();
            let row = match field {
                Field::Cell(t, r, _) => Field::Cell(t, r, 0),
                other => other,
            };
            let Some(i) = stops.iter().position(|f| *f == row) else {
                return false;
            };
            let next = if down {
                i.checked_add(1)
            } else {
                i.checked_sub(1)
            };
            let Some(next) = next.and_then(|i| stops.get(i)).copied() else {
                // On the last visual line of the document (down) or first line (up),
                // move to the end / start of the line instead of swallowing the key.
                let target_pos = if down { from.editor.raw_text().len() } else { 0 };
                drop(doc);
                self.clear_goal();
                let abs = self.projection(field).display_to_source(target_pos);
                let anchor = if extend {
                    self.absolute_selection().map_or(abs, |s| s[0])
                } else {
                    abs
                };
                if self.absolute_selection() != Some([anchor, abs]) {
                    self.open(field, [anchor, abs]);
                }
                return true;
            };
            (next, None)
        };
        if let Field::Cell(t, r, _) = target {
            target = match field {
                Field::Cell(old, _, c) if old == t => Field::Cell(t, r, c),
                _ => self.column_at(&doc, t, r, x).unwrap_or(target),
            };
        }
        let Some(to) = input(target) else {
            return false;
        };
        let Some(layout) = to.editor.try_layout() else {
            return false;
        };
        let row = target_line.unwrap_or(if down {
            0
        } else {
            layout.len().saturating_sub(1)
        });
        let Some(line) = layout.get(row) else {
            return false;
        };
        let source = to.editor.raw_text();
        let line_range = line.text_range();
        let start = line_range.start.min(source.len());
        let end = start
            + source[start..line_range.end.min(source.len())]
                .trim_end_matches(['\r', '\n'])
                .len();
        let x_in_field = (x - text_left(target).unwrap_or(0.0)) as f32;
        let y = (line.metrics().block_min_coord + line.metrics().block_max_coord) * 0.5;
        let cursor = text::Cursor::from_point(layout, x_in_field * layout.scale(), y);
        let mut pos = cursor.index().clamp(start, end);
        if pos == end && end == line_range.end && end < source.len() && start < end {
            // A downstream caret at a soft wrap belongs to the next visual line.
            if let Some(cluster) = text::Cluster::from_byte_index(layout, end - 1) {
                pos = cluster.text_range().start;
            }
        }
        drop(doc);
        self.goal_x.set(Some(x));
        let proj = self.projection(target);
        let abs = proj.display_to_source(pos);
        let anchor = if extend {
            self.absolute_selection().map_or(abs, |s| s[0])
        } else {
            abs
        };
        self.open(target, [anchor, abs]);
        true
    }
    pub(super) fn neighbor(self, field: Field, forward: bool) -> Option<Field> {
        let stops = self.stops();
        let mut row = field;
        if let Field::Cell(t, r, c) = field {
            let width = self.tables.read()[t].width();
            if forward && c + 1 < width {
                return Some(Field::Cell(t, r, c + 1));
            }
            if !forward && c > 0 {
                return Some(Field::Cell(t, r, c - 1));
            }
            row = Field::Cell(t, r, 0);
        }
        let i = stops.iter().position(|f| *f == row)?;
        let next = *stops.get(if forward { i + 1 } else { i.checked_sub(1)? })?;
        if let Field::Cell(t, r, _) = next
            && !forward
        {
            return Some(Field::Cell(t, r, self.tables.read()[t].width() - 1));
        }
        Some(next)
    }
    pub(super) fn horizontal(
        self,
        field: Field,
        [anchor, head]: super::ByteSelection,
        right: bool,
        extend: bool,
    ) -> bool {
        let md = self.contents.read();
        let selected = anchor.min(head)..anchor.max(head);
        let span = self.span.peek().is_some();
        let bounds = self.range(field, &md);
        if !extend && !selected.is_empty() {
            if !span {
                return false;
            }
            let pos = if right { selected.end } else { selected.start };
            self.open(self.field_at(pos), [pos; 2]);
        } else if head == if right { bounds.end } else { bounds.start } {
            let Some(target) = self.neighbor(field, right) else {
                return false;
            };
            let target_range = self.range(target, &md);
            let pos = if right {
                target_range.start
            } else {
                target_range.end
            };
            self.open(target, [if extend { anchor } else { pos }, pos]);
        } else if span && extend {
            let Some(handle) = self.root.peek().clone() else {
                return false;
            };
            let doc = handle.doc();
            let Some(input) = doc
                .get_element_by_id(&field.id())
                .and_then(|id| doc.get_node(id)?.element_data()?.text_input_data())
            else {
                return false;
            };
            let Some(layout) = input.editor.try_layout() else {
                return false;
            };
            let cursor = input.editor.raw_selection().focus();
            let next = if right {
                cursor.next_visual(layout)
            } else {
                cursor.previous_visual(layout)
            };
            drop(doc);
            let pos = self.projection(field).display_to_source(next.index());
            self.open(field, [anchor, pos]);
        } else {
            return false;
        }
        true
    }
}
