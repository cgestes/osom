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
pub use margin_core::files::{PageFiles, WriteError};
use std::sync::Arc;

/// Names a new page at its first save, from the text being saved: the path
/// of a file the server does not have yet. An `Err` refuses the save and
/// says why.
pub type Naming = Arc<dyn Fn(String) -> FileFuture<Result<String, WriteError>>>;

/// Told, on the app's thread, the path a new page was first written at.
pub type Named = std::rc::Rc<dyn Fn(String)>;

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
    /// Told the path a new page gets at its first write, even one made as
    /// the notebook closes (`PageSource::when_named`).
    pub named: Option<Named>,
}

impl PageSource {
    /// A page that `naming` names at its first save.
    pub fn new_page(files: Arc<dyn PageFiles>, naming: Naming) -> Self {
        Self { path: String::new(), files, etag: None, naming: Some(naming), named: None }
    }

    /// Tell `named` the path the new page gets at its first write.
    pub fn when_named(self, named: Named) -> Self {
        Self { named: Some(named), ..self }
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
        let named = match (&self.named, &other.named) {
            (Some(a), Some(b)) => std::rc::Rc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        self.path == other.path && self.etag == other.etag && naming && named
    }
}

thread_local! {
    /// The saves on their way, by page path (case folded: the Mac's disk
    /// ignores case), and who waits for them to land.
    static SAVING: std::cell::RefCell<std::collections::HashMap<String, (usize, Vec<futures_channel::oneshot::Sender<()>>)>> = Default::default();
}

/// A save of a page on its way: the page counts as settled once it lands.
struct Saving(String);

impl Saving {
    fn of(path: &str) -> Option<Self> {
        (!path.is_empty()).then(|| {
            let key = path.to_lowercase();
            SAVING.with(|s| s.borrow_mut().entry(key.clone()).or_default().0 += 1);
            Self(key)
        })
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        SAVING.with(|s| {
            let mut s = s.borrow_mut();
            if let Some((count, waiting)) = s.get_mut(&self.0) {
                *count -= 1;
                if *count == 0 {
                    for w in waiting.drain(..) {
                        let _ = w.send(());
                    }
                    s.remove(&self.0);
                }
            }
        });
    }
}

/// Once every save of `path` on its way has landed: read a page after this
/// to see what a notebook that just closed on it wrote.
pub async fn page_settled(path: &str) {
    let wait = SAVING.with(|s| {
        let mut s = s.borrow_mut();
        let (count, waiting) = s.get_mut(&path.to_lowercase())?;
        (*count > 0).then(|| {
            let (tx, rx) = futures_channel::oneshot::channel();
            waiting.push(tx);
            rx
        })
    });
    if let Some(landed) = wait {
        let _ = landed.await;
    }
}

/// Where the page stands against the server.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageState {
    pub etag: Option<String>,
    /// The document revision last saved (or read).
    pub saved_rev: u64,
    pub saving: bool,
    /// The revision the save under way writes.
    pub saving_rev: u64,
    /// The last save's outcome: "Saved", or why it failed.
    pub note: String,
    /// The last save failed: its reason stays in the bar, over "Edited".
    pub failed: bool,
}

/// What a notebook closing during a save leaves to that save: the text
/// typed since it began, if any, and the comment file as it stands then.
pub(crate) struct Leftover {
    text: Option<String>,
    comments: Option<(margin_core::comments::Sidecar, Option<String>)>,
}

impl Leftover {
    /// Write it over the version of `path` a save just made (`etag`). The
    /// comment file follows the text it describes, so it waits for it.
    async fn write(self, files: &Arc<dyn PageFiles>, path: &str, etag: Option<String>) {
        if let Some(text) = self.text
            && files.write(path.to_owned(), text, etag).await.is_err()
        {
            return;
        }
        write_comments(files, path, self.comments).await;
    }
}

/// Write a comment file kept as a notebook closed. A new page's was kept
/// before the page had its path.
async fn write_comments(files: &Arc<dyn PageFiles>, path: &str, comments: Option<(margin_core::comments::Sidecar, Option<String>)>) {
    if let Some((mut sidecar, etag)) = comments {
        sidecar.page = path.to_owned();
        let _ = crate::comments::write_comment_file(files, path, &sidecar, etag).await;
    }
}

/// A save on its way, shared with the task writing it: the `Leftover` to
/// write after it, if the notebook closes before it lands.
#[derive(Default)]
pub(crate) struct InFlight(std::cell::RefCell<Option<Leftover>>);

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
            s.saving_rev = rev;
            s.note = "Saving…".into();
        }
        let flight = std::rc::Rc::new(InFlight::default());
        let mut in_flight = self.in_flight;
        in_flight.set(Some(flight.clone()));
        let saving = Saving::of(&page.path);
        // The app's task, not the notebook's: leaving the page lets it land.
        spawn_forever(async move {
            let _saving = saving;
            let PageSource { files, path, naming, named, .. } = page;
            let path = match &naming {
                Some(name) => name(text.clone()).await,
                None => Ok(path),
            };
            // A new page has its path now: whoever opens it waits for this.
            let _landing = naming.as_ref().and(path.as_ref().ok()).and_then(|path| Saving::of(path));
            let result = match path {
                Ok(path) => files.write(path.clone(), text, etag).await.map(|etag| (path, etag)),
                Err(e) => Err(e),
            };
            let tell = |path: &str| {
                if let (true, Some(named)) = (naming.is_some(), &named) {
                    named(path.to_owned());
                }
            };
            // The notebook closed while this was on its way: write what it
            // left (the text typed since, the comment file) over the version
            // this save made, and only then say where a new page is.
            let left = flight.0.borrow_mut().take();
            if let Some(left) = left {
                if let Ok((path, etag)) = result {
                    left.write(&files, &path, etag).await;
                    tell(&path);
                }
                return;
            }
            if let Ok((path, _)) = &result {
                tell(path);
            }
            // Closed with nothing more: nothing left to show the outcome on.
            if state.try_peek().is_err() {
                return;
            }
            in_flight.set(None);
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
                if state.try_peek().is_err() {
                    return;
                }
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
    /// already under way finishes, then writes what was typed since.
    pub(crate) fn save_on_leave(self) {
        let Some(page) = self.page.peek().clone() else {
            return;
        };
        let state = self.page_state.peek().clone();
        let rev = *self.doc_rev.peek();
        if state.saving {
            // The save on its way writes what was typed since and the comment
            // file, once it lands: with the notebook gone, nothing else will.
            if let Some(flight) = self.in_flight.peek().as_ref() {
                let text = (rev != state.saving_rev).then(|| self.contents.peek().clone());
                *flight.0.borrow_mut() = Some(Leftover { text, comments: self.comment_file_at_leave() });
            }
            return;
        }
        if rev == state.saved_rev {
            return;
        }
        let text = self.contents.peek().clone();
        let comments = self.comment_file_at_leave();
        let saving = Saving::of(&page.path);
        spawn_forever(async move {
            let _saving = saving;
            let PageSource { files, path, naming, named, .. } = page;
            let path = match &naming {
                Some(name) => name(text.clone()).await,
                None => Ok(path),
            };
            let Ok(path) = path else { return };
            let _landing = naming.as_ref().and_then(|_| Saving::of(&path));
            if files.write(path.clone(), text, state.etag).await.is_err() {
                return;
            }
            write_comments(&files, &path, comments).await;
            if let (true, Some(named)) = (naming.is_some(), &named) {
                named(path);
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
