//! UIKit owns the keyboard geometry and edit menu. Edits re-enter Blitz through
//! its normal key event path so Dioxus receives input, selection and undo events.
use super::ios_keyboard::Keyboard;
use crate::apple::{Native, forward_to_native};
use blitz_dom::BaseDocument;
use blitz_shell::BlitzShellProxy;
use blitz_traits::{
    navigation::{NavigationOptions, NavigationProvider},
    net::{Method, NetHandler, NetProvider, Request},
    shell::{ClipboardError, ShellProvider},
};
use dioxus_native::{
    DioxusNativeApplication, DocumentConfig, WindowAttributes,
    prelude::*,
    winit::{
        application::ApplicationHandler,
        cursor::CursorIcon,
        event::{ElementState, Ime, KeyEvent, WindowEvent},
        event_loop::ActiveEventLoop,
        keyboard::{Key, KeyCode, KeyLocation, ModifiersState},
        raw_window_handle::{HasWindowHandle, RawWindowHandle},
        window::WindowId,
    },
};
use objc2::MainThreadMarker;
use objc2_foundation::NSString;
use objc2_ui_kit::UIPasteboard;
use std::{
    cell::{Cell, OnceCell, RefCell},
    ffi::c_void,
    rc::Rc,
    sync::{Arc, Mutex},
};

mod selection;
use selection::{MenuRequest, Target, TextBlock, Touch, margin_edit_state};

unsafe extern "C" {
    fn margin_install_input(view: *mut c_void, controller: *mut c_void, context: *const c_void);
    fn margin_show_menu(host: *mut c_void, x: f64, y: f64);
    fn margin_update_handles(host: *mut c_void);
}

// Keep the bundled assets and external link handling of the normal native launcher.
struct Bundle;
impl NetProvider for Bundle {
    fn fetch(&self, _doc: usize, request: Request, handler: Box<dyn NetHandler>) {
        if request.url.scheme() == "dioxus"
            && let Ok(response) = dioxus_asset_resolver::native::serve_asset(request.url.path())
        {
            handler.bytes(request.url.to_string(), response.into_body().into());
        }
    }
}
impl NavigationProvider for Bundle {
    fn navigate_to(&self, options: NavigationOptions) {
        if options.method == Method::GET
            && matches!(options.url.scheme(), "https" | "http" | "mailto")
        {
            let _ = webbrowser::open(options.url.as_str());
        }
    }
}

struct IosShell {
    platform: Arc<dyn ShellProvider>,
    keyboard: Mutex<Keyboard>,
    /// The pasteboard's text for Blitz's paste into the focused field, until
    /// the event loop hands it over (`App::proxy_wake_up`).
    pasted: Mutex<Option<String>>,
    proxy: BlitzShellProxy,
}

impl IosShell {
    fn settle_keyboard(&self, input: &Input, touch_ended: bool) {
        let change = self
            .keyboard
            .lock()
            .unwrap()
            .settle(touch_ended, || margin_edit_state(input).editable);
        if let Some(enabled) = change {
            self.platform.set_ime_enabled(enabled);
        }
    }
}

impl ShellProvider for IosShell {
    /// Blitz pastes into the focused field once the text arrives; UIKit's
    /// pasteboard is read for a user-initiated paste only, and winit has no
    /// clipboard on iOS.
    fn request_clipboard_text(&self) -> Result<(), ClipboardError> {
        let text = crate::clipboard::system().ok_or(ClipboardError)?;
        *self.pasted.lock().unwrap() = Some(text);
        self.proxy.wake_up();
        Ok(())
    }

    fn set_clipboard_text(&self, text: String) -> Result<(), ClipboardError> {
        MainThreadMarker::new().ok_or(ClipboardError)?;
        unsafe { UIPasteboard::generalPasteboard().setString(Some(&NSString::from_str(&text))) };
        Ok(())
    }

    fn request_redraw(&self) {
        self.platform.request_redraw();
    }
    fn set_cursor(&self, icon: Option<CursorIcon>) {
        self.platform.set_cursor(icon);
    }
    fn set_window_title(&self, title: String) {
        self.platform.set_window_title(title);
    }
    fn set_ime_enabled(&self, enabled: bool) {
        // Blitz requests the IME while it still holds the document and changes
        // focus. Check the settled field before asking UIKit for a keyboard.
        self.keyboard.lock().unwrap().request(enabled);
        self.platform.request_redraw();
    }
    fn set_ime_cursor_area(&self, x: f32, y: f32, w: f32, h: f32) {
        self.platform.set_ime_cursor_area(x, y, w, h);
    }
}

struct Input {
    doc: Rc<RefCell<BaseDocument>>,
    window: Cell<Option<WindowId>>,
    host: Cell<*mut c_void>,
    touch: Cell<Option<Touch>>,
    menu: Cell<Option<MenuRequest>>,
    tracking_selection: Cell<bool>,
    keys: RefCell<Vec<u8>>,
    keyboard_settled: Cell<bool>,
    shell: OnceCell<Arc<IosShell>>,
    proxy: BlitzShellProxy,
}

// The native view holds an Rc and releases it in dealloc. UIKit calls these
// functions on the main thread; canPerformAction can also run during layout.
#[unsafe(no_mangle)]
unsafe extern "C" fn margin_drop_input(context: *const Input) {
    let input = unsafe { Rc::from_raw(context) };
    input.host.set(std::ptr::null_mut());
}

#[unsafe(no_mangle)]
extern "C" fn margin_input_ready(input: &Input, host: *mut c_void) {
    input.host.set(host);
}

#[unsafe(no_mangle)]
extern "C" fn margin_keyboard_settled(input: &Input) {
    input.keyboard_settled.set(true);
    input.proxy.wake_up();
}

#[unsafe(no_mangle)]
extern "C" fn margin_edit_key(input: &Input, key: u8) {
    input.keys.borrow_mut().push(key);
    input.proxy.wake_up();
}

#[unsafe(no_mangle)]
extern "C" fn margin_ios_theme_changed(dark: bool) {
    crate::theme::notify_system_theme(crate::theme::Theme::from_dark(dark));
}

/// Where the focused field's caret is, as far as revealing it goes. The line
/// is measured inside the field, so scrolling by hand does not change it.
#[derive(PartialEq)]
struct Caret {
    field: dioxus_native::NodeId,
    byte: usize,
    line_y: f64,
    height: f64,
    viewport: (u32, u32),
}

impl Caret {
    /// The focused field's caret, and how far to scroll its container to show
    /// it: a short field whole, a long one around the caret's line.
    fn focused(doc: &BaseDocument) -> Option<(Self, f64)> {
        let field = doc.get_focussed_node_id()?;
        let block = TextBlock::get(doc, Target::Field(field))?;
        let focus = block.selection?.focus();
        let rect = block.rect;
        let bottom = f64::from(doc.viewport().logical_size().1);
        let (top, end) = if rect.height <= bottom / 2.0 {
            (rect.y, rect.y + rect.height)
        } else {
            let (_, top, end) = block.line(focus);
            (top, end)
        };
        let caret = Self {
            field,
            byte: focus.index(),
            line_y: focus.geometry(block.layout, 0.0).y0,
            height: rect.height,
            viewport: doc.viewport().window_size,
        };
        Some((caret, (top - 16.0).min(0.0) + (end + 16.0 - bottom).max(0.0)))
    }
}

struct App {
    native: DioxusNativeApplication,
    input: Rc<Input>,
    last_caret: Option<Caret>,
}

impl App {
    fn edit(&mut self, loop_: &dyn ActiveEventLoop, id: WindowId, key: u8) {
        let state = margin_edit_state(&self.input);
        if matches!(key, b'x' | b'v') && !state.editable {
            return;
        }
        if key == b'c' && state.selected && !state.field {
            let doc = self.input.doc.borrow();
            if let Some(text) = doc.get_selected_text() {
                let _ = doc.shell_provider.set_clipboard_text(text);
            }
            return;
        }
        let code = match key {
            b'a' => KeyCode::KeyA,
            b'c' => KeyCode::KeyC,
            b'v' => KeyCode::KeyV,
            b'x' => KeyCode::KeyX,
            _ => return,
        };
        let logical = Key::Character(char::from(key).to_string().into());
        // Blitz uses Control as its editing modifier on iOS.
        self.native.window_event(
            loop_,
            id,
            WindowEvent::ModifiersChanged(ModifiersState::CONTROL.into()),
        );
        for state in [ElementState::Pressed, ElementState::Released] {
            self.native.window_event(
                loop_,
                id,
                WindowEvent::KeyboardInput {
                    device_id: None,
                    is_synthetic: true,
                    event: KeyEvent {
                        physical_key: code.into(),
                        logical_key: logical.clone(),
                        key_without_modifiers: logical.clone(),
                        text: None,
                        text_with_all_modifiers: None,
                        location: KeyLocation::Standard,
                        state,
                        repeat: false,
                    },
                },
            );
        }
        self.native.window_event(
            loop_,
            id,
            WindowEvent::ModifiersChanged(ModifiersState::empty().into()),
        );
    }

    /// Keep the focused field's caret clear of the keyboard while it is open.
    fn reveal_caret(&mut self) {
        let keyboard_open = self
            .input
            .shell
            .get()
            .is_some_and(|shell| shell.keyboard.lock().unwrap().enabled);
        let mut doc = self.input.doc.borrow_mut();
        let Some((caret, dy)) = keyboard_open.then(|| Caret::focused(&doc)).flatten() else {
            self.last_caret = None;
            return;
        };
        // An editable block can mount after the first keyboard resize. Check
        // after layout, without snapping back when the user scrolls by hand.
        if self.last_caret.as_ref() == Some(&caret) {
            return;
        }
        let parent = doc.get_node(caret.field).and_then(|node| node.parent);
        self.last_caret = Some(caret);
        if dy != 0.0
            && let Some(parent) = parent
            && doc.scroll_node_by_has_changed(parent, 0.0, -dy)
        {
            doc.shell_provider.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn window_event(&mut self, e: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let scale = self.input.doc.borrow().viewport().scale_f64();
        let touch_ended = self
            .input
            .shell
            .get()
            .is_some_and(|shell| shell.keyboard.lock().unwrap().observe(&event, scale));
        let redraw = matches!(event, WindowEvent::RedrawRequested);
        let resized = matches!(event, WindowEvent::SurfaceResized(_));
        if matches!(
            event,
            WindowEvent::SurfaceResized(_)
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::Ime(_)
        ) {
            self.last_caret = None;
        }
        self.native.window_event(e, id, event);
        if resized {
            // An iPad's window is a phone's while it is narrow (`form`).
            crate::form::notify_width(self.input.doc.borrow().viewport().logical_size().0.round() as u32);
        }
        if (redraw || touch_ended)
            && let Some(shell) = self.input.shell.get()
        {
            shell.settle_keyboard(&self.input, touch_ended);
        }
        if redraw {
            self.reveal_caret();
            let host = self.input.host.get();
            if !host.is_null() {
                if let Some(menu) = self.input.menu.take()
                    && selection::select_for_menu(&self.input, menu)
                {
                    self.input.tracking_selection.set(true);
                    unsafe { margin_show_menu(host, menu.x, menu.y) };
                } else if self.input.tracking_selection.get() {
                    unsafe { margin_update_handles(host) };
                }
            }
        }
    }
    fn proxy_wake_up(&mut self, e: &dyn ActiveEventLoop) {
        let pending = std::mem::take(&mut *self.input.keys.borrow_mut());
        if let Some(id) = self.input.window.get() {
            for key in pending {
                self.edit(e, id, key);
                self.last_caret = None;
            }
            // Blitz's paste into the focused field (`request_clipboard_text`)
            // goes in as typed text, as the text winit hands it on a Mac does.
            let pasted = self.input.shell.get().and_then(|shell| shell.pasted.lock().unwrap().take());
            if let Some(text) = pasted {
                self.native.window_event(e, id, WindowEvent::Ime(Ime::Commit(text)));
                self.last_caret = None;
            }
        }
        self.native.proxy_wake_up(e);
        if self.input.keyboard_settled.replace(false) {
            self.last_caret = None;
            self.input.doc.borrow().shell_provider.request_redraw();
        }
    }
    fn about_to_wait(&mut self, e: &dyn ActiveEventLoop) {
        self.native.about_to_wait(e);
    }
    forward_to_native!(native);
}

/// Keep the last panic in the app's `Library/Caches/last-panic.txt`, then
/// let the default hook have it: a panic in a touch or a frame aborts the
/// app, and the crash report says only `abort()`. `devicectl` copies the
/// file from the app's container (docs/using-osom.md says how).
fn record_panics() {
    let path = std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join("Library/Caches/last-panic.txt"));
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(path) = &path {
            let _ = std::fs::write(path, format!("{info}\n\n{}\n", std::backtrace::Backtrace::force_capture()));
        }
        default(info);
    }));
}

pub(super) fn launch(window: WindowAttributes, root: fn() -> Element) {
    record_panics();
    fn host(root: fn() -> Element) -> Element {
        let window = dioxus_native::use_window();
        use_hook(move || {
            let input = consume_context::<Rc<Input>>();
            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::UiKit(raw) = handle.as_raw()
                && let Some(controller) = raw.ui_view_controller
            {
                input.window.set(Some(window.id()));
                let mut doc = input.doc.borrow_mut();
                let shell = input.shell.get_or_init(|| {
                    Arc::new(IosShell {
                        platform: doc.shell_provider.clone(),
                        keyboard: Mutex::default(),
                        pasted: Mutex::default(),
                        proxy: input.proxy.clone(),
                    })
                });
                doc.shell_provider = shell.clone();
                drop(doc);
                unsafe {
                    margin_install_input(
                        raw.ui_view.as_ptr(),
                        controller.as_ptr(),
                        Rc::into_raw(input).cast(),
                    )
                };
            }
        });
        root()
    }
    let vdom = VirtualDom::new_with_props(host, root);
    let assets: Arc<dyn NetProvider> = Arc::new(Bundle);
    vdom.provide_root_context(assets.clone());
    let native = Native::new(
        vdom,
        DocumentConfig {
            net_provider: Some(assets),
            navigation_provider: Some(Arc::new(Bundle)),
            ..Default::default()
        },
    );
    let input = Rc::new(Input {
        doc: native.document.inner.clone(),
        window: Cell::new(None),
        host: Cell::new(std::ptr::null_mut()),
        touch: Cell::new(None),
        menu: Cell::new(None),
        tracking_selection: Cell::new(false),
        keys: RefCell::new(Vec::new()),
        keyboard_settled: Cell::new(false),
        shell: OnceCell::new(),
        proxy: native.proxy.clone(),
    });
    native.document.vdom.provide_root_context(input.clone());
    let (events, native) = native.open(window);
    events
        .run_app(Box::new(App {
            native,
            input,
            last_caret: None,
        }))
        .expect("iOS event loop");
}
