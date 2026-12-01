//! Whether the window is a phone's: one place at a time, with the tabs at
//! the bottom. An iPhone is one, whatever way it is held; an iPad is not,
//! whatever its width. A browser is one while it is at most `PHONE_WIDTH`
//! wide, and a Mac's window never is.
use margin_ui::prelude::*;

/// The widest browser window laid out as a phone's, in CSS pixels.
pub const PHONE_WIDTH: u32 = 700;

/// Whether the window is a phone's, following a browser across the width.
pub fn use_phone() -> Signal<bool> {
    imp::use_phone()
}

#[cfg(target_os = "ios")]
mod imp {
    use margin_ui::prelude::*;
    use objc2::MainThreadMarker;
    use objc2_ui_kit::{UIDevice, UIUserInterfaceIdiom};

    pub(super) fn use_phone() -> Signal<bool> {
        use_signal(|| {
            MainThreadMarker::new()
                .is_some_and(|mtm| UIDevice::currentDevice(mtm).userInterfaceIdiom() == UIUserInterfaceIdiom::Phone)
        })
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
