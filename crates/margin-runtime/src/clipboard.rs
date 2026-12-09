//! The clipboard's text, read the moment a page asks: for a paste the page
//! makes itself, as the notebook's (which splits a table or a Markdown
//! fragment) and a Paste button's. Blitz reads the clipboard only for its
//! own paste into the focused text field, and hands the text over a turn of
//! the event loop later (`ShellProvider::request_clipboard_text`). Writes go
//! through Blitz (`ShellProvider::set_clipboard_text`).
use std::cell::RefCell;

thread_local! {
    /// What a test reads in place of the system clipboard (`fake`).
    static FAKE: RefCell<Option<Box<dyn Fn() -> Option<String>>>> = const { RefCell::new(None) };
}

/// The clipboard's text: the system pasteboard's on a Mac and an iPhone.
/// `None` in a browser, which hands a page its paste with the paste event.
pub fn text() -> Option<String> {
    FAKE.with_borrow(|fake| fake.as_ref().map(|read| read())).unwrap_or_else(system)
}

/// Read the clipboard from `read` on this thread, in place of the system
/// pasteboard, as a test does.
pub fn fake(read: impl Fn() -> Option<String> + 'static) {
    FAKE.set(Some(Box::new(read)));
}

/// The system pasteboard's text. Only the main thread, where the window's
/// events run, reads it.
pub(crate) fn system() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        objc2::MainThreadMarker::new()?;
        NSPasteboard::generalPasteboard()
            .stringForType(unsafe { NSPasteboardTypeString })
            .map(|text| text.to_string())
    }
    #[cfg(target_os = "ios")]
    {
        objc2::MainThreadMarker::new()?;
        unsafe { objc2_ui_kit::UIPasteboard::generalPasteboard().string() }.map(|text| text.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    None
}
