//! Cross-platform scroll container and native clipboard helpers for Blitz and
//! Dioxus Web, keeping platform-specific node handles inside `margin-ui`.
use crate::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use blitz_dom::ScrollBehavior;
#[cfg(not(target_arch = "wasm32"))]
use dioxus_native::NodeHandle;

/// A mounted scrollable element: Blitz's `NodeHandle` natively, Dioxus's
/// `MountedData` in a browser.
#[derive(Clone)]
pub struct ScrollHandle {
    #[cfg(not(target_arch = "wasm32"))]
    inner: NodeHandle,
    #[cfg(target_arch = "wasm32")]
    inner: std::rc::Rc<MountedData>,
}

/// Capture a `ScrollHandle` from an `onmounted` event.
pub fn capture_scroll(e: &MountedEvent) -> Option<ScrollHandle> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        e.downcast::<NodeHandle>().cloned().map(|inner| ScrollHandle { inner })
    }
    #[cfg(target_arch = "wasm32")]
    {
        Some(ScrollHandle { inner: e.data() })
    }
}

/// Scroll `handle` to the bottom of its content.
pub fn scroll_to_bottom(handle: &ScrollHandle) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut doc = handle.inner.doc_mut();
        let id = handle.inner.node_id();
        let target = doc.get_node(id).map_or(0.0, |n| {
            f64::from((n.scroll_height() - n.final_layout().size.height).max(0.0))
        });
        doc.scroll_to(id, 0.0, target, ScrollBehavior::Instant);
        doc.shell_provider.request_redraw();
    }
    #[cfg(target_arch = "wasm32")]
    {
        let el = handle.inner.clone();
        spawn(async move {
            if let (Ok(size), Ok(rect)) = (el.get_scroll_size().await, el.get_client_rect().await) {
                let target = (size.height - rect.size.height).max(0.0);
                let to = dioxus::html::geometry::PixelsVector2D::new(0.0, target);
                let _ = el.scroll(to, dioxus::html::ScrollBehavior::Instant).await;
            }
        });
    }
}

/// Check whether `handle` is within `threshold` logical pixels of the bottom.
pub fn check_near_bottom(handle: &ScrollHandle, threshold: f64, on_result: impl FnOnce(bool) + 'static) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let doc = handle.inner.doc();
        let near = doc.get_node(handle.inner.node_id()).map_or(true, |n| {
            let max_scroll = f64::from((n.scroll_height() - n.final_layout().size.height).max(0.0));
            max_scroll - n.scroll_offset().y <= threshold
        });
        on_result(near);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let el = handle.inner.clone();
        spawn(async move {
            let near = match (
                el.get_scroll_offset().await,
                el.get_scroll_size().await,
                el.get_client_rect().await,
            ) {
                (Ok(offset), Ok(size), Ok(rect)) => {
                    let max_scroll = (size.height - rect.size.height).max(0.0);
                    max_scroll - offset.y <= threshold
                }
                _ => true,
            };
            on_result(near);
        });
    }
}

/// The native OS clipboard's text, via Blitz's `shell_provider`. `None` on
/// `wasm32`, where reading needs the browser's permission prompt.
pub fn read_native_clipboard(handle: &ScrollHandle) -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        handle.inner.doc().shell_provider.get_clipboard_text().ok()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = handle;
        None
    }
}

/// Copy `text` to the native OS clipboard via Blitz's `shell_provider`.
/// Returns `false` on `wasm32`, where callers use the browser Clipboard API.
pub fn copy_native_clipboard(handle: &ScrollHandle, text: String) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        handle.inner.doc().shell_provider.set_clipboard_text(text).is_ok()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (handle, text);
        false
    }
}
