//! A notebook that edits a page kept on a server: where it saves, whether
//! it has unsaved changes, and the Save control in the editor's bar. The page
//! and its comment file save together: anchors and applied edits in the
//! comment file always describe text the server has. The app supplies the
//! server through `PageFiles` (Osom: the agent's space). A new page can wait
//! for its first save to get its path (`PageSource::new_page`).
use super::Writing;
use crate::ui::{Button, Variant};
use crate::prelude::*;
use margin_core::files::FileFuture;
// A task of the app's, not the notebook's: it outlives the notebook.
#[cfg(target_arch = "wasm32")]
use dioxus::dioxus_vdom::spawn_forever;
#[cfg(not(target_arch = "wasm32"))]
use dioxus_native::prelude::dioxus_vdom::spawn_forever;
pub use margin_core::files::{PageFiles, WriteError};
use std::sync::Arc;

/// Names a new page at its first save, from the text being saved: the path
/// of a file the server does not have yet. An `Err` refuses the save and
/// says why.
pub type Naming = Arc<dyn Fn(String) -> FileFuture<Result<String, WriteError>>>;

/// The page a notebook edits.
#[derive(Clone)]
pub struct PageSource {
    /// The page's path on the server: `car/maintenance.md`. Empty while
    /// `naming` waits for the first save.
    pub path: String,
    pub files: Arc<dyn PageFiles>,
    /// The version the text was read at.
    pub etag: Option<String>,
    /// A page not on the server yet: its first save asks this for the path
    /// and writes the page there, and from then on everything that follows
    /// the path does (the comment file, the comment agent's turns, the bar).
    /// Nothing is written before. `None` once the page has a path.
    pub naming: Option<Naming>,
}

impl PageSource {
    /// A page that `naming` names at its first save.
    pub fn new_page(files: Arc<dyn PageFiles>, naming: Naming) -> Self {
        Self { path: String::new(), files, etag: None, naming: Some(naming) }
    }

    /// Whether the page has its path on the server yet.
    pub fn named(&self) -> bool {
        self.naming.is_none()
    }
}

impl PartialEq for PageSource {
    fn eq(&self, other: &Self) -> bool {
        let naming = match (&self.naming, &other.naming) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        self.path == other.path && self.etag == other.etag && naming
    }
}

/// Where the page stands against the server.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageState {
    pub etag: Option<String>,
    /// The document revision last saved (or read).
    pub saved_rev: u64,
    pub saving: bool,
    /// The last save's outcome: "Saved", or why it failed.
    pub note: String,
    /// The last save failed: its reason stays in the bar, over "Edited".
    pub failed: bool,
}

impl Writing {
    /// Changes not on the server yet.
    pub fn page_dirty(&self) -> bool {
        self.page.read().is_some() && *self.doc_rev.read() != self.page_state.read().saved_rev
    }

    /// Write the page if nobody changed it since it was read; then refresh
    /// the comment anchors from the saved text and save the comment file.
    /// A new page is named first, and lives at that path from then on.
    pub fn save_page(self) {
        let Some(page) = self.page.peek().clone() else {
            return;
        };
        let mut state = self.page_state;
        if state.peek().saving {
            return;
        }
        let rev = *self.doc_rev.peek();
        let text = self.contents.peek().clone();
        let etag = state.peek().etag.clone();
        {
            let mut s = state.write();
            s.saving = true;
            s.note = "Saving…".into();
        }
        spawn(async move {
            let PageSource { files, path, naming, .. } = page;
            let path = match &naming {
                Some(name) => name(text.clone()).await,
                None => Ok(path),
            };
            let result = match path {
                Ok(path) => files.write(path.clone(), text, etag).await.map(|etag| (path, etag)),
                Err(e) => Err(e),
            };
            let saved = result.is_ok();
            let named = {
                let mut s = state.write();
                s.saving = false;
                match result {
                    Ok((path, etag)) => {
                        s.etag = etag;
                        s.saved_rev = rev;
                        s.note = "Saved".into();
                        s.failed = false;
                        naming.is_some().then_some(path)
                    }
                    Err(e) => {
                        s.note = e.to_string();
                        s.failed = true;
                        None
                    }
                }
            };
            if let Some(path) = named {
                self.name_page(path).await;
            }
            // Anchors describe the saved text: refresh them only if nothing
            // changed while the save was on its way.
            if saved && *self.doc_rev.peek() == rev {
                self.commit_comments();
            }
        });
    }

    /// Save the page's edits as the notebook closes, the app having gone
    /// elsewhere (back, another tab, another page): what to write is read
    /// now, and the writes run on after the notebook is gone. A new page is
    /// named first, and an empty one writes nothing. The outcome is shown
    /// nowhere: a save the server refuses leaves its page as it was. A save
    /// already under way is left to finish.
    pub(crate) fn save_on_leave(self) {
        let Some(page) = self.page.peek().clone() else {
            return;
        };
        let state = self.page_state.peek().clone();
        if state.saving || *self.doc_rev.peek() == state.saved_rev {
            return;
        }
        let text = self.contents.peek().clone();
        let comments = self.comment_file_at_leave();
        spawn_forever(async move {
            let PageSource { files, path, naming, .. } = page;
            let path = match &naming {
                Some(name) => name(text.clone()).await,
                None => Ok(path),
            };
            let Ok(path) = path else { return };
            if files.write(path.clone(), text, state.etag).await.is_err() {
                return;
            }
            if let Some((sidecar, etag)) = comments {
                let _ = crate::comments::write_comment_file(&files, &path, &sidecar, etag).await;
            }
        });
    }

    /// The new page was written at `path`: it lives there now, and so does
    /// its comment file, read there before it is first written.
    async fn name_page(self, path: String) {
        let mut page = self.page;
        if let Some(p) = page.write().as_mut() {
            p.path = path;
            p.naming = None;
        }
        self.read_comment_file().await;
    }
}

/// Where a page stands, as its bar says it: "Edited", "Saving…", "Saved"
/// or why the last save failed; and whether Save can run.
pub(crate) struct PageStatus {
    pub note: String,
    pub can_save: bool,
}

impl Writing {
    /// The page's status, or `None` for a note that is not a page.
    pub(crate) fn page_status(&self) -> Option<PageStatus> {
        self.page.read().as_ref()?;
        let dirty = self.page_dirty();
        let state = self.page_state.read();
        let note = if state.saving {
            "Saving…".to_string()
        } else if dirty && !state.failed {
            "Edited".to_string()
        } else {
            state.note.clone()
        };
        Some(PageStatus { note, can_save: dirty && !state.saving })
    }
}

/// The page's name, state and Save button, in the editor's bar.
#[component]
pub(crate) fn PageBar(writing: Writing) -> Element {
    let Some(PageStatus { note, can_save }) = writing.page_status() else {
        return rsx! {};
    };
    let path = writing.page.read().as_ref().filter(|p| p.named()).map(|p| p.path.clone());
    rsx! {
        div { class: "flex items-center gap-2 ml-2 pl-2 border-0 border-l border-solid border-line [&_.ui-btn]:h-6",
            if let Some(path) = path { span { class: "text-muted type-mono-ui [.notebook.embedded_&]:hidden", "{path}" } }
            if !note.is_empty() { span { class: "text-faint type-hint", "{note}" } }
            Button { id: "save-page", label: "Save", variant: Variant::Primary, disabled: !can_save,
                onclick: move |_| writing.save_page() }
        }
    }
}
