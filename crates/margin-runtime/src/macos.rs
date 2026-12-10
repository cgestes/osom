//! The macOS window, with the AppKit key bridge.
//!
//! AppKit sends doCommandBySelector and winit also forwards the physical key.
//! A command the page owns is delivered once. Unpaired selectors (including
//! custom Cocoa bindings) and marked-text input still go through the native
//! renderer.
//!
//! Two attributes on the focused text input say which commands the page owns
//! beyond Enter, the arrows and forward delete:
//! - `data-range-keys="true"`: Backspace too (it clears a selected range).
//! - `data-grid-keys="true"`: word moves with a selection, as arrow keys
//!   (they extend a selection across cells).
use crate::apple::{Native, forward_to_native};
use blitz_dom::BaseDocument;
use dioxus_native::{
    DioxusNativeApplication, DocumentConfig, WindowAttributes,
    prelude::{Element, VirtualDom},
    winit::{
        application::ApplicationHandler,
        event::{ElementState, WindowEvent},
        event_loop::ActiveEventLoop,
        keyboard::{Key, NamedKey},
        platform::macos::ApplicationHandlerExtMacOS,
        window::WindowId,
    },
};
use std::{cell::RefCell, rc::Rc};

struct EditorWindow {
    app: DioxusNativeApplication,
    document: Rc<RefCell<BaseDocument>>,
    pending: Option<(WindowId, String, NamedKey)>,
}
impl EditorWindow {
    fn flush(&mut self, events: &dyn ActiveEventLoop) {
        if let Some((window, action, _)) = self.pending.take()
            && let Some(native) = self.app.macos_handler()
        {
            native.standard_key_binding(events, window, &action);
        }
    }
}
impl ApplicationHandlerExtMacOS for EditorWindow {
    fn standard_key_binding(
        &mut self,
        events: &dyn ActiveEventLoop,
        window: WindowId,
        action: &str,
    ) {
        self.flush(events);
        let doc = self.document.borrow();
        let node = doc.get_focussed_node_id().and_then(|id| doc.get_node(id));
        let input = node
            .and_then(|n| n.element_data()?.text_input_data())
            .is_some();
        let cells = node.is_some_and(|n| n.attr("data-range-keys".into()) == Some("true"));
        let in_grid = node.is_some_and(|n| n.attr("data-grid-keys".into()) == Some("true"));
        drop(doc);
        let key = match action {
            "insertNewline:" => Some(NamedKey::Enter),
            "moveUp:" | "moveUpAndModifySelection:" => Some(NamedKey::ArrowUp),
            "moveDown:" | "moveDownAndModifySelection:" => Some(NamedKey::ArrowDown),
            "moveLeft:" | "moveLeftAndModifySelection:" => Some(NamedKey::ArrowLeft),
            "moveRight:" | "moveRightAndModifySelection:" => Some(NamedKey::ArrowRight),
            "moveWordLeftAndModifySelection:" if in_grid => Some(NamedKey::ArrowLeft),
            "moveWordRightAndModifySelection:" if in_grid => Some(NamedKey::ArrowRight),
            "deleteForward:" => Some(NamedKey::Delete),
            "deleteBackward:" if cells => Some(NamedKey::Backspace),
            _ => None,
        };
        if input && let Some(key) = key {
            self.pending = Some((window, action.to_owned(), key));
        } else if let Some(native) = self.app.macos_handler() {
            native.standard_key_binding(events, window, action);
        }
    }
}
impl ApplicationHandler for EditorWindow {
    fn macos_handler(&mut self) -> Option<&mut dyn ApplicationHandlerExtMacOS> {
        Some(self)
    }
    fn window_event(&mut self, events: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let theme_changed = match &event {
            WindowEvent::ThemeChanged(theme) => Some(*theme),
            _ => None,
        };
        if let WindowEvent::KeyboardInput { event: key, .. } = &event {
            let paired = self.pending.as_ref().is_some_and(|(window, _, expected)| {
                *window == id
                    && key.state == ElementState::Pressed
                    && key.logical_key == Key::Named(*expected)
            });
            if paired {
                self.pending = None;
            } else {
                self.flush(events);
            }
        }
        self.app.window_event(events, id, event);
        if let Some(theme) = theme_changed {
            crate::theme::notify_system_theme(theme.into());
            self.document.borrow().shell_provider.request_redraw();
        }
    }
    fn about_to_wait(&mut self, events: &dyn ActiveEventLoop) {
        self.flush(events);
        self.app.about_to_wait(events);
    }
    fn proxy_wake_up(&mut self, events: &dyn ActiveEventLoop) {
        self.app.proxy_wake_up(events);
    }
    forward_to_native!(app);
}

pub(crate) fn launch(window: WindowAttributes, root: fn() -> Element) {
    let native = Native::new(VirtualDom::new(root), DocumentConfig::default());
    crate::theme::refresh_from_platform();
    let document = Rc::clone(&native.document.inner);
    let (events, app) = native.open(window);
    events
        .run_app(Box::new(EditorWindow {
            app,
            document,
            pending: None,
        }))
        .expect("native event loop");
}
