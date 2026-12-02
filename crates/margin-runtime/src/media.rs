//! In a browser: whether a CSS media query matches, as a signal that
//! follows it (`(max-width: 820px)`, `(prefers-color-scheme: dark)`).
use margin_ui::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};

fn list(query: &str) -> Option<web_sys::MediaQueryList> {
    web_sys::window()?.match_media(query).ok().flatten()
}

/// Whether `query` matches now.
pub(crate) fn matches(query: &str) -> bool {
    list(query).is_some_and(|mql| mql.matches())
}

/// Stops following the query when the component that asked goes.
struct Listener {
    mql: web_sys::MediaQueryList,
    callback: Closure<dyn FnMut(web_sys::MediaQueryListEvent)>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.mql.remove_event_listener_with_callback("change", self.callback.as_ref().unchecked_ref());
    }
}

/// `query`'s answer, through `map`, kept up to date as the window changes.
pub(crate) fn use_media_query<T: PartialEq + 'static>(query: String, map: fn(bool) -> T) -> Signal<T> {
    let mut value = use_signal(|| map(matches(&query)));
    let _listener = use_hook(move || {
        let mql = list(&query)?;
        let callback = Closure::<dyn FnMut(web_sys::MediaQueryListEvent)>::new(move |event: web_sys::MediaQueryListEvent| {
            let next = map(event.matches());
            if *value.peek() != next {
                value.set(next);
            }
        });
        mql.add_event_listener_with_callback("change", callback.as_ref().unchecked_ref()).ok()?;
        Some(std::rc::Rc::new(Listener { mql, callback }))
    });
    value
}
