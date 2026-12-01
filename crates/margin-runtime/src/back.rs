//! The browser's own back: its button, its keys and a phone's swipe from
//! the edge. A page with no steps of its own would leave the app on the
//! first one. One step of the browser's history stands for the app's: back
//! goes back in the app while it can, and leaves the page once it cannot.
//! Natively there is no such button, and nothing happens.
use margin_ui::prelude::*;

/// Route the browser's back to `go_back`, which goes back a step in the app
/// and says whether it could.
pub fn use_browser_back(go_back: Callback<(), bool>) {
    imp::use_browser_back(go_back);
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use margin_ui::prelude::*;
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};

    /// The step that stands for the app's history.
    const STEP: &str = "app";

    struct Listener {
        window: web_sys::Window,
        callback: Closure<dyn FnMut(web_sys::PopStateEvent)>,
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = self.window.remove_event_listener_with_callback("popstate", self.callback.as_ref().unchecked_ref());
        }
    }

    pub(super) fn use_browser_back(go_back: Callback<(), bool>) {
        let _listener = use_hook(move || {
            let window = web_sys::window()?;
            let history = window.history().ok()?;
            history.push_state_with_url(&JsValue::from_str(STEP), "", None).ok()?;
            let callback = Closure::<dyn FnMut(web_sys::PopStateEvent)>::new(move |_| {
                // The browser is back on the page's first step.
                if go_back.call(()) {
                    let _ = history.push_state_with_url(&JsValue::from_str(STEP), "", None);
                } else {
                    let _ = history.back();
                }
            });
            window.add_event_listener_with_callback("popstate", callback.as_ref().unchecked_ref()).ok()?;
            Some(std::rc::Rc::new(Listener { window, callback }))
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use margin_ui::prelude::*;

    pub(super) fn use_browser_back(_go_back: Callback<(), bool>) {}
}
