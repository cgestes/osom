//! Native: the editor reads Blitz's document and Parley's text layouts
//! directly. These are the real types under the names `platform/web.rs`
//! implements over the browser's DOM, so the notebook's code is the same on both.
use super::FieldEvent;
use crate::prelude::*;

pub use blitz_dom::{BaseDocument as Document, BoundingRect, ScrollBehavior};
pub use dioxus_native::{NodeHandle, NodeId};
pub use margin_runtime::field::text_inset;

/// A text field's laid-out text: lines, glyph clusters, carets and selections.
pub mod text {
    pub use parley::{Affinity, Cluster, Cursor, Selection};
    pub type Layout = parley::Layout<blitz_dom::node::TextBrush>;
}

/// The document an element was mounted into.
pub fn mounted(event: &MountedEvent) -> Option<NodeHandle> {
    event.downcast::<NodeHandle>().cloned()
}

/// Keep the focused input's internal scroll offset aligned with its caret,
/// ensuring a full 2px CSS margin on the right edge of single-line inputs
/// so the 1.5px caret is never clipped at 1× or 2×.
pub fn keep_caret_in_view(doc: &mut Document, id: NodeId) {
    let Some(node) = doc.get_node_mut(id) else {
        return;
    };
    let width = node.final_layout().content_box_width();
    let height = node.final_layout().content_box_height();
    let Some(input) = node
        .element_data_mut()
        .and_then(|e| e.text_input_data_mut())
    else {
        return;
    };
    input.clamp_scroll_offset(width, height);
    if !input.is_multiline
        && width > 0.0
        && let Some(layout) = input.editor.try_layout()
        && let Some(caret) = input.editor.cursor_geometry(1.5)
    {
        let scale = layout.scale();
        let caret_x = caret.x0 as f32 / scale;
        let caret_pad = 2.0_f32;
        let caret_end = caret_x + caret_pad;
        let content = layout.full_width() / scale;
        let max_offset = (content.max(caret_end) - width).max(0.0);
        let mut offset = input.scroll_offset;
        if caret_end > offset + width {
            offset = caret_end - width;
        }
        if caret_x < offset {
            offset = caret_x;
        }
        input.scroll_offset = offset.clamp(0.0, max_offset);
    }
}

/// The nearest ancestor of `id` that scrolls up and down (`overflow-y`
/// `auto` or `scroll`: an app's pane, the phone's page under its bars), or
/// none when the window scrolls it. One that only scrolls sideways (a
/// table's) also computes as `overflow-y: auto`, but holds no more than it
/// shows, so it is passed over.
pub fn scroller_of(doc: &Document, id: NodeId) -> Option<NodeId> {
    use style::values::computed::Overflow;
    let mut at = doc.get_node(id)?.parent;
    while let Some(node) = at.and_then(|i| doc.get_node(i)) {
        let scrolls = node.primary_styles().is_some_and(|s| matches!(s.slow_clone_overflow_y(), Overflow::Auto | Overflow::Scroll));
        if node.parent.is_some() && scrolls && node.final_layout().scroll_height() > 0.0 {
            return Some(node.id);
        }
        at = node.parent;
    }
    None
}

/// Whether the field under a press already has its caret there. Blitz places
/// it as soon as a mouse or a finger presses.
pub fn press_places_caret(_press: &PointerData) -> bool {
    true
}

/// iOS scrolls with one finger and adjusts selections with the handles.
pub fn move_selects(pointer: &PointerData) -> bool {
    !cfg!(target_os = "ios") || pointer.pointer_type() != "touch"
}

/// Whether a click follows this release. Blitz drops the click after a touch
/// whose press the notebook cancelled (the move it synthesises before a finger
/// press starts a pan).
pub fn click_follows_release(release: &PointerData) -> bool {
    release.pointer_type() != "touch"
}

/// Whether shortcuts use ⌘: an Apple keyboard.
pub fn apple_keys() -> bool {
    cfg!(target_vendor = "apple")
}

/// The app's window, for its title. Absent when a test hosts the document.
#[derive(Clone)]
pub struct Window(std::sync::Arc<dyn dioxus_native::winit::window::Window>);

impl Window {
    pub fn set_title(&self, title: &str) {
        self.0.set_title(title);
    }
}

pub fn use_window() -> Option<Window> {
    use_hook(|| try_consume_context::<std::sync::Arc<dyn dioxus_native::winit::window::Window>>().map(Window))
}

#[derive(Clone, Copy, Default)]
struct FieldFrame {
    editor: Option<(NodeId, parley::Generation)>,
    inner_scroll: u32,
    size: Option<[u64; 2]>,
    origin: Option<[u64; 2]>,
    viewport: [u64; 2],
}

impl FieldFrame {
    fn read(doc: &mut Document, previous: &Self) -> Self {
        let viewport = doc.viewport_scroll();
        let mut frame = Self {
            viewport: [viewport.x.to_bits(), viewport.y.to_bits()],
            ..Self::default()
        };
        let Some(id) = doc.get_focussed_node_id() else { return frame };
        let input = |doc: &Document| {
            let text = doc.get_node(id)?.element_data()?.text_input_data()?;
            Some((text.editor.generation(), text.scroll_offset.to_bits()))
        };
        let Some((generation, offset)) = input(doc) else { return frame };
        frame.editor = Some((id, generation));
        frame.inner_scroll = offset;
        if frame.editor != previous.editor {
            keep_caret_in_view(doc, id);
            frame.inner_scroll = input(doc).map_or(offset, |(_, settled)| settled);
        }
        if let Some(rect) = doc.get_client_bounding_rect(id) {
            frame.size = Some([rect.width.to_bits(), rect.height.to_bits()]);
            frame.origin = Some([rect.x.to_bits(), rect.y.to_bits()]);
        }
        frame
    }

    fn report(&self, previous: &Self, resized: bool, wheeled: bool, mut notify: impl FnMut(FieldEvent)) {
        let field_changed = self.editor != previous.editor
            || self.inner_scroll != previous.inner_scroll
            || self.size != previous.size;
        let viewport_moved = self.viewport != previous.viewport;
        if !resized && !field_changed && (viewport_moved || self.origin != previous.origin) {
            notify(FieldEvent::Scrolled);
        } else if resized || field_changed || wheeled {
            if resized || viewport_moved {
                notify(FieldEvent::ViewportChanged);
            }
            notify(FieldEvent::Changed);
        }
    }
}

/// Tell the notebook when the focused field's caret or geometry moves, so its
/// overlays follow.
pub fn use_field_watch(root: Signal<Option<NodeHandle>>, mut on_event: impl FnMut(FieldEvent) + 'static) {
    use dioxus_native::winit::event::{Ime, WindowEvent};
    let mut resized = true;
    let mut wheeled = false;
    let mut previous = FieldFrame::default();
    // Window hooks run before Blitz. On the following redraw its text editor
    // has the updated IME/selection geometry. Idle redraws need no note scan.
    dioxus_native::use_window_event(move |event, _| match event {
        WindowEvent::Ime(Ime::Preedit(text, _)) if !text.is_empty() => on_event(FieldEvent::Composing),
        WindowEvent::SurfaceResized(_) | WindowEvent::ScaleFactorChanged { .. } => resized = true,
        WindowEvent::MouseWheel { .. } => wheeled = true,
        WindowEvent::RedrawRequested => {
            let Some(handle) = root.peek().clone() else {
                return;
            };
            let changed_size = std::mem::take(&mut resized);
            let did_wheel = std::mem::take(&mut wheeled);
            if changed_size {
                handle.doc_mut().resolve_at_frame_time();
            }
            let current = FieldFrame::read(&mut handle.doc_mut(), &previous);
            current.report(&previous, changed_size, did_wheel, &mut on_event);
            previous = current;
        }
        _ => {}
    });
}

/// Report what the user did, for the inspector: each redraw's key presses,
/// composition, pointer buttons, scrolling and resizing, as short labels.
pub fn use_input_trace(mut on_inputs: impl FnMut(Vec<String>) + 'static) {
    use dioxus_native::winit::event::{Ime, WindowEvent};
    use dioxus_native::winit::keyboard::{Key as WindowKey, NamedKey as WindowNamed};
    let mut pending = vec!["Opened inspector".to_owned()];
    let mut modifiers = String::new();
    dioxus_native::use_window_event(move |event, _| {
        // AppKit can deliver input to an occluded window between redraws.
        // Report the preceding input before a key takes its own observation.
        if let WindowEvent::KeyboardInput { event: key, .. } = event
            && key.state.is_pressed()
        {
            if !pending.is_empty() {
                on_inputs(std::mem::take(&mut pending));
            }
            // The inspector's own keys are not inputs to the note.
            if matches!(
                key.logical_key,
                WindowKey::Named(WindowNamed::F8 | WindowNamed::F9)
            ) {
                return;
            }
        }
        let label = match event {
            WindowEvent::ModifiersChanged(m) => {
                let m = m.state();
                modifiers = [
                    (m.meta_key(), "Meta+"),
                    (m.control_key(), "Ctrl+"),
                    (m.alt_key(), "Alt+"),
                    (m.shift_key(), "Shift+"),
                ]
                .into_iter()
                .filter_map(|(on, name)| on.then_some(name))
                .collect();
                return;
            }
            WindowEvent::KeyboardInput { event: key, .. } if key.state.is_pressed() => format!(
                "{modifiers}{:?}{}",
                key.logical_key,
                if key.repeat { " (repeat)" } else { "" }
            ),
            WindowEvent::Ime(Ime::Commit(s)) => format!("IME commit {s:?}"),
            WindowEvent::Ime(Ime::Preedit(s, selection)) => {
                format!("IME preedit {s:?} {selection:?}")
            }
            WindowEvent::PointerButton {
                state,
                button,
                position,
                ..
            } => format!(
                "{modifiers}{button:?} {state:?} at {:.0},{:.0} px",
                position.x, position.y
            ),
            WindowEvent::MouseWheel { delta, .. } => format!("Scroll {delta:?}"),
            WindowEvent::SurfaceResized(size) => {
                format!("Resize {}×{} px", size.width, size.height)
            }
            WindowEvent::Focused(focused) => format!("Window focused {focused}"),
            WindowEvent::RedrawRequested if !pending.is_empty() => {
                on_inputs(std::mem::take(&mut pending));
                return;
            }
            _ => return,
        };
        if pending.len() < super::TRACE_BATCH {
            pending.push(label);
        }
    });
}

/// Save an inspection report as a file only its owner can read (it holds the
/// note's text), in `MARGIN_REPORT_DIR` or the system's temporary directory.
/// Says where it went.
pub fn save_report(bytes: &[u8]) -> std::io::Result<String> {
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};
    let dir = std::env::var_os("MARGIN_REPORT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("margin-reports"));
    std::fs::create_dir_all(&dir)?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(std::io::Error::other)?
        .as_nanos();
    let path = dir.join(format!("margin-{time}-{}.json", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&path)?.write_all(bytes)?;
    Ok(path.display().to_string())
}

/// Blitz places a touch's caret only where the notebook does.
pub fn keep_touch_caret(_doc: &Document, _id: NodeId) {}

/// Put `text` on the clipboard, then run `then` if it is there.
pub fn copy_then(root: &NodeHandle, text: String, then: impl FnOnce() + 'static) {
    if root.doc().shell_provider.set_clipboard_text(text).is_ok() {
        then();
    }
}

/// Blitz gets its fonts from the font context and needs no page defaults.
#[component]
pub fn Head() -> Element {
    rsx! {}
}

#[cfg(test)]
mod field_watch_tests {
    use super::{FieldEvent, FieldFrame};

    #[test]
    fn scrolling_only_moves_overlays_until_the_field_or_viewport_resizes() {
        let previous = FieldFrame {
            editor: Some((super::NodeId::default(), parley::Generation::default())),
            origin: Some([0, 0]),
            size: Some([300.0_f64.to_bits(), 100.0_f64.to_bits()]),
            ..FieldFrame::default()
        };
        let events = |frame: &FieldFrame, resized, wheeled| {
            let mut events = Vec::new();
            frame.report(&previous, resized, wheeled, |e| events.push(e));
            events
        };
        let mut frame = previous;
        assert!(events(&frame, false, false).is_empty());
        assert_eq!(events(&frame, false, true), [FieldEvent::Changed]);

        frame.viewport[1] = 20.0_f64.to_bits();
        assert_eq!(events(&frame, false, true), [FieldEvent::Scrolled]);
        assert_eq!(events(&frame, true, false), [FieldEvent::ViewportChanged, FieldEvent::Changed]);

        frame.viewport = previous.viewport;
        frame.origin = Some([0, 40.0_f64.to_bits()]);
        assert_eq!(events(&frame, false, false), [FieldEvent::Scrolled]);

        frame.size = Some([300.0_f64.to_bits(), 200.0_f64.to_bits()]);
        assert_eq!(events(&frame, false, false), [FieldEvent::Changed]);
    }
}
