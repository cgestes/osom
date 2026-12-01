//! Whether the window is a phone's: one place at a time, with the tabs at
//! the bottom. An iPhone is one, whatever way it is held. An iPad and a
//! browser are one while their window is too narrow for the Mac's panes
//! (`PHONE_WIDTH` or less: an iPad mini held upright, Split View, a phone's
//! browser). A Mac's window never is.
use margin_ui::prelude::*;

/// The widest window laid out as a phone's, in logical pixels: the Mac's
/// three panes need more.
pub const PHONE_WIDTH: u32 = 820;

/// Whether a window `width` wide is a phone's, when its device is not one.
/// A width not known yet (0) is not.
pub fn narrow(width: u32) -> bool {
    width > 0 && width <= PHONE_WIDTH
}

/// Whether the window is a phone's, following it across widths.
pub fn use_phone() -> Signal<bool> {
    imp::use_phone()
}

#[cfg(target_os = "ios")]
pub(crate) use imp::notify_width;

#[cfg(target_os = "ios")]
mod imp {
    use super::narrow;
    use futures_channel::mpsc::{UnboundedSender, unbounded};
    use futures_util::StreamExt;
    use margin_ui::prelude::*;
    use objc2::MainThreadMarker;
    use objc2_ui_kit::{UIDevice, UIUserInterfaceIdiom};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// The window's width, in logical pixels, as UIKit last laid it out.
    static WIDTH: AtomicU32 = AtomicU32::new(0);
    static WATCHERS: Mutex<Vec<UnboundedSender<u32>>> = Mutex::new(Vec::new());

    /// The window is now `width` wide (`ios::App` after each resize).
    pub(crate) fn notify_width(width: u32) {
        if WIDTH.swap(width, Ordering::Relaxed) != width
            && let Ok(mut watchers) = WATCHERS.lock()
        {
            watchers.retain(|tx| tx.unbounded_send(width).is_ok());
        }
    }

    fn is_iphone() -> bool {
        MainThreadMarker::new().is_some_and(|mtm| UIDevice::currentDevice(mtm).userInterfaceIdiom() == UIUserInterfaceIdiom::Phone)
    }

    pub(super) fn use_phone() -> Signal<bool> {
        let iphone = use_hook(is_iphone);
        let mut phone = use_signal(move || iphone || narrow(WIDTH.load(Ordering::Relaxed)));
        use_future(move || async move {
            if iphone {
                return;
            }
            let (tx, mut widths) = unbounded();
            if let Ok(mut watchers) = WATCHERS.lock() {
                watchers.push(tx);
            }
            let mut follow = move |width: u32| {
                if *phone.peek() != narrow(width) {
                    phone.set(narrow(width));
                }
            };
            // A resize may have come between the first read and the watch.
            follow(WIDTH.load(Ordering::Relaxed));
            while let Some(width) = widths.next().await {
                follow(width);
            }
        });
        phone
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use margin_ui::prelude::*;
    use wasm_bindgen::{JsCast, closure::Closure};

    fn query() -> Option<web_sys::MediaQueryList> {
        let width = format!("(max-width: {}px)", super::PHONE_WIDTH);
        web_sys::window()?.match_media(&width).ok().flatten()
    }

    struct Listener {
        mql: web_sys::MediaQueryList,
        callback: Closure<dyn FnMut(web_sys::MediaQueryListEvent)>,
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = self.mql.remove_event_listener_with_callback("change", self.callback.as_ref().unchecked_ref());
        }
    }

    pub(super) fn use_phone() -> Signal<bool> {
        let mut phone = use_signal(|| query().is_some_and(|mql| mql.matches()));
        let _listener = use_hook(move || {
            let mql = query()?;
            let callback = Closure::<dyn FnMut(web_sys::MediaQueryListEvent)>::new(move |event: web_sys::MediaQueryListEvent| {
                if *phone.peek() != event.matches() {
                    phone.set(event.matches());
                }
            });
            mql.add_event_listener_with_callback("change", callback.as_ref().unchecked_ref()).ok()?;
            Some(std::rc::Rc::new(Listener { mql, callback }))
        });
        phone
    }
}

#[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
mod imp {
    use margin_ui::prelude::*;

    pub(super) fn use_phone() -> Signal<bool> {
        use_signal(|| false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_too_narrow_for_the_panes_is_a_phones() {
        assert!(narrow(390) && narrow(744) && narrow(PHONE_WIDTH), "an iPhone, an iPad mini held upright, the panes' edge");
        assert!(!narrow(834) && !narrow(1032), "an iPad Pro held upright");
        assert!(!narrow(0), "a width not known yet");
    }
}
