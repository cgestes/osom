//! System appearance observation and window theme synchronization across
//! macOS, iOS, and the browser.
//!
//! Apps subscribe with [`use_system_theme`] to follow automatic OS/browser
//! light↔dark switches, and call [`apply`] whenever the preference or resolved
//! theme changes so native window chrome, iOS status bar / keyboard, and web
//! root attributes stay in sync.

/// A resolved appearance: light or dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

impl Theme {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub(crate) fn from_dark(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Light }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::Theme;
    use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use futures_util::StreamExt;
    use margin_ui::prelude::*;
    use std::sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    };

    #[cfg(target_os = "macos")]
    unsafe extern "C" {
        fn margin_macos_system_is_dark() -> bool;
    }

    #[cfg(target_os = "ios")]
    unsafe extern "C" {
        fn margin_ios_system_is_dark() -> bool;
        fn margin_ios_set_theme(mode: i32, dark: bool);
    }

    struct Bus {
        dark: AtomicBool,
        subscribers: Mutex<Vec<UnboundedSender<Theme>>>,
    }

    fn bus() -> &'static Bus {
        static BUS: OnceLock<Bus> = OnceLock::new();
        BUS.get_or_init(|| Bus {
            dark: AtomicBool::new(probe_platform_dark()),
            subscribers: Mutex::new(Vec::new()),
        })
    }

    fn probe_platform_dark() -> bool {
        #[cfg(target_os = "macos")]
        {
            unsafe { margin_macos_system_is_dark() }
        }
        #[cfg(target_os = "ios")]
        {
            unsafe { margin_ios_system_is_dark() }
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        {
            false
        }
    }

    pub fn system_theme() -> Theme {
        Theme::from_dark(bus().dark.load(Ordering::Relaxed))
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn refresh_from_platform() {
        notify_system_theme(Theme::from_dark(probe_platform_dark()));
    }

    /// Record a change in the OS appearance and notify live subscribers.
    pub fn notify_system_theme(theme: Theme) {
        let b = bus();
        let prev = b.dark.swap(theme.is_dark(), Ordering::Relaxed);
        if prev == theme.is_dark() {
            return;
        }
        if let Ok(mut subs) = b.subscribers.lock() {
            subs.retain(|tx| tx.unbounded_send(theme).is_ok());
        }
    }

    fn subscribe() -> UnboundedReceiver<Theme> {
        let (tx, rx) = unbounded();
        if let Ok(mut subs) = bus().subscribers.lock() {
            subs.push(tx);
        }
        rx
    }

    pub fn use_system_theme() -> Signal<Theme> {
        let mut theme = use_signal(system_theme);
        use_future(move || async move {
            let mut updates = subscribe();
            // Sync in case a notification arrived between initial read and subscribe.
            let current = system_theme();
            if *theme.peek() != current {
                theme.set(current);
            }
            while let Some(next) = updates.next().await {
                if *theme.peek() != next {
                    theme.set(next);
                }
            }
        });
        theme
    }

    pub fn apply(preference: Option<Theme>, resolved: Theme) {
        #[cfg(not(target_os = "ios"))]
        if let Some(window) =
            try_consume_context::<std::sync::Arc<dyn dioxus_native::winit::window::Window>>()
        {
            use dioxus_native::winit::window::Theme as WinitTheme;
            let winit_override = preference.map(|t| match t {
                Theme::Light => WinitTheme::Light,
                Theme::Dark => WinitTheme::Dark,
            });
            window.set_theme(winit_override);
            if preference.is_none() {
                // While overridden, macOS suppresses window-level effectiveAppearance
                // KVO events; re-read the real system theme when returning to System.
                #[cfg(target_os = "macos")]
                let live_dark = unsafe { margin_macos_system_is_dark() };
                #[cfg(not(target_os = "macos"))]
                let live_dark = matches!(window.theme(), Some(WinitTheme::Dark));
                notify_system_theme(Theme::from_dark(live_dark));
            }
        }
        #[cfg(target_os = "ios")]
        {
            let mode = match preference {
                None => 0,
                Some(Theme::Light) => 1,
                Some(Theme::Dark) => 2,
            };
            unsafe { margin_ios_set_theme(mode, resolved.is_dark()) };
        }
        #[cfg(not(target_os = "ios"))]
        let _ = resolved;
    }

    impl From<dioxus_native::winit::window::Theme> for Theme {
        fn from(theme: dioxus_native::winit::window::Theme) -> Self {
            match theme {
                dioxus_native::winit::window::Theme::Light => Self::Light,
                dioxus_native::winit::window::Theme::Dark => Self::Dark,
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::Theme;
    use margin_ui::prelude::*;
    use wasm_bindgen::{JsCast, closure::Closure};

    const DARK_QUERY: &str = "(prefers-color-scheme: dark)";
    const LIGHT_THEME_COLOR: &str = "#f3f2ef";
    const DARK_THEME_COLOR: &str = "#141412";

    fn dark_media_query() -> Option<web_sys::MediaQueryList> {
        web_sys::window()?.match_media(DARK_QUERY).ok().flatten()
    }

    pub fn system_theme() -> Theme {
        Theme::from_dark(dark_media_query().is_some_and(|mql| mql.matches()))
    }

    pub fn notify_system_theme(_theme: Theme) {}

    struct MediaListener {
        mql: web_sys::MediaQueryList,
        callback: Closure<dyn FnMut(web_sys::MediaQueryListEvent)>,
    }

    impl Drop for MediaListener {
        fn drop(&mut self) {
            let _ = self
                .mql
                .remove_event_listener_with_callback("change", self.callback.as_ref().unchecked_ref());
        }
    }

    pub fn use_system_theme() -> Signal<Theme> {
        let mut theme = use_signal(system_theme);
        let _listener = use_hook(move || {
            let mql = dark_media_query()?;
            let callback = Closure::<dyn FnMut(web_sys::MediaQueryListEvent)>::new(
                move |event: web_sys::MediaQueryListEvent| {
                    let next = Theme::from_dark(event.matches());
                    if *theme.peek() != next {
                        theme.set(next);
                    }
                },
            );
            mql.add_event_listener_with_callback("change", callback.as_ref().unchecked_ref())
                .ok()?;
            Some(std::rc::Rc::new(MediaListener { mql, callback }))
        });
        theme
    }

    pub fn apply(_preference: Option<Theme>, resolved: Theme) {
        let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        if let Some(root) = doc.document_element() {
            let _ = root.set_attribute("data-theme", resolved.as_str());
            if let Ok(html) = root.dyn_into::<web_sys::HtmlElement>() {
                let _ = html.style().set_property("color-scheme", resolved.as_str());
            }
        }
        if let Ok(Some(meta)) = doc.query_selector("meta[name=\"theme-color\"]") {
            let color = if resolved.is_dark() { DARK_THEME_COLOR } else { LIGHT_THEME_COLOR };
            let _ = meta.set_attribute("content", color);
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) use imp::refresh_from_platform;
pub use imp::{apply, notify_system_theme, system_theme, use_system_theme};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn notify_updates_cached_system_theme() {
        let initial = system_theme();
        notify_system_theme(Theme::Dark);
        assert_eq!(system_theme(), Theme::Dark);
        notify_system_theme(Theme::Light);
        assert_eq!(system_theme(), Theme::Light);
        notify_system_theme(initial);
    }
}
