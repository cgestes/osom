//! What an app runs around its interface: the window it opens (`launch`),
//! blocking work and agent turns off the UI thread (`worker`), the restart
//! into a newer build (`restart`), where a native text field draws its
//! text (`field`), the clipboard's text at a paste (`clipboard`), the links
//! the system opens the app with (`opened`),
//! whether the window is a phone's (`form`), what a phone's hand feels
//! (`haptic`), the browser's own back (`back`), and the links the app
//! opens in a browser (`open_url`).
//! Nothing here knows the notebook.
use margin_ui::prelude::*;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(not(target_arch = "wasm32"))]
pub mod field;
#[cfg(any(target_os = "ios", all(test, not(target_arch = "wasm32"))))]
#[path = "ios/keyboard.rs"]
mod ios_keyboard;
#[cfg(not(target_arch = "wasm32"))]
pub mod restart;
pub mod back;
pub mod clipboard;
pub mod form;
#[cfg(target_arch = "wasm32")]
mod media;
pub mod haptic;
pub mod opened;
pub mod theme;
pub mod worker;

/// In a browser, restarting into a newer build is the reload button.
#[cfg(target_arch = "wasm32")]
pub mod restart {
    use margin_ui::prelude::*;

    pub fn worktree_name() -> Option<String> {
        None
    }

    pub fn use_newer_build() -> Signal<bool> {
        use_signal(|| false)
    }

    pub fn restart_app() {}
}

/// The app's name, as `launch` was given it: window titles start with it.
static APP_TITLE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Whether the active window draws its own titlebar behind the macOS traffic lights.
static INTEGRATED_TITLEBAR: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// True when the native window uses a full-size content view with transparent
/// macOS titlebar so the app's top bar acts as the window titlebar.
pub fn integrated_titlebar() -> bool {
    INTEGRATED_TITLEBAR.load(std::sync::atomic::Ordering::Relaxed)
}

/// Begin dragging the native OS window (call from a titlebar `onpointerdown`).
pub fn drag_window() {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(window) = try_consume_context::<std::sync::Arc<dyn dioxus_native::winit::window::Window>>() {
        let _ = window.drag_window();
    }
}

/// Toggle the native OS window's maximized/zoomed state (call from a titlebar `ondoubleclick`).
pub fn toggle_zoom() {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(window) = try_consume_context::<std::sync::Arc<dyn dioxus_native::winit::window::Window>>() {
        window.set_maximized(!window.is_maximized());
    }
}

/// Open a link outside the app: in the system browser, or in a browser a
/// new tab.
pub fn open_url(url: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    let _ = webbrowser::open(url);
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        let _ = window.open_with_url_and_target(url, "_blank");
    }
}

/// A window's title for `subject` (what it shows): the app's name, the
/// worktree a development build was built in, then the subject.
pub fn window_title(subject: &str) -> String {
    let app = APP_TITLE.get().map_or("Margin", String::as_str);
    match restart::worktree_name() {
        Some(worktree) => format!("{app} · {worktree} · {subject}"),
        None => format!("{app} · {subject}"),
    }
}

/// Open a window (or, in a browser, the page) titled `title` whose content
/// is `root`, set in the bundled typefaces.
pub fn launch(title: &str, size: (f64, f64), root: fn() -> Element) {
    let _ = APP_TITLE.set(title.to_owned());
    open(title, size, false, root);
}

/// Open a window whose content extends into the native macOS titlebar so the
/// app's top bar acts directly as the window titlebar. Falls back to `launch`
/// on other platforms.
pub fn launch_integrated(title: &str, size: (f64, f64), root: fn() -> Element) {
    let _ = APP_TITLE.set(title.to_owned());
    #[cfg(target_os = "macos")]
    INTEGRATED_TITLEBAR.store(true, std::sync::atomic::Ordering::Relaxed);
    open(title, size, true, root);
}

#[cfg(not(target_arch = "wasm32"))]
fn open(title: &str, size: (f64, f64), integrated: bool, root: fn() -> Element) {
    let window = dioxus_native::WindowAttributes::default().with_title(title);
    // On iPhone and iPad the window is the screen; a requested size would crop it.
    let window = if cfg!(target_os = "ios") {
        window
    } else {
        window.with_surface_size(dioxus_native::LogicalSize::new(size.0, size.1))
    };
    #[cfg(target_os = "macos")]
    let window = if integrated {
        use dioxus_native::winit::platform::macos::WindowAttributesMacOS;
        let mac = WindowAttributesMacOS::default()
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true);
        window.with_platform_attributes(Box::new(mac))
    } else {
        window
    };
    #[cfg(not(target_os = "macos"))]
    let _ = integrated;
    #[cfg(target_os = "macos")]
    macos::launch(window, root);
    #[cfg(target_os = "ios")]
    ios::launch(window, root);
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    {
        let config = dioxus_native::Config::new()
            .with_window_attributes(window)
            .with_font_ctx(margin_ui::typefaces::fonts());
        dioxus_native::launch_cfg(root, vec![], vec![Box::new(config)]);
    }
}

#[cfg(target_arch = "wasm32")]
fn open(_title: &str, _size: (f64, f64), _integrated: bool, root: fn() -> Element) {
    dioxus::launch(root);
}
