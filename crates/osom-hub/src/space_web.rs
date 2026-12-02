//! The space in a browser: a live client of `/api/spaces/{id}`, with no copy
//! of its own. A page's version is the commit it was read at, and a save is
//! sent on that commit, so the server merges it with whatever changed since
//! (the same merge the Mac's saves get). A save never guesses its base: a new
//! file goes on the commit at which it was seen absent, and a page read
//! without a commit can't be saved.
use crate::api::{SendError, SpaceApi};
use crate::{Changed, Endpoints, Page, Result, Status, token};
use margin_core::files::{FileFuture, PageFiles, Versioned, WriteError};
use osom_topics::SpaceFile;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Who hears of the saves made in this browser ([`Space::start_sync`]).
type Listener = Box<dyn Fn(&Status, &Changed) + Send>;

/// One space of the gateway, read and written live.
#[derive(Clone)]
pub struct Space {
    api: Arc<SpaceApi>,
    /// Files read as missing, and the commit they were missing at: a new
    /// file is sent on it.
    absent: Arc<Mutex<HashMap<String, String>>>,
    on_update: Arc<Mutex<Option<Listener>>>,
}

/// Nothing syncs in a browser: every read and write goes to the server.
pub struct SyncHandle;

/// A unique id the server accepts: 8-64 characters of `[A-Za-z0-9_-]`.
fn change_id() -> String {
    let ms = js_sys::Date::now() as u64;
    let entropy = (js_sys::Math::random() * u32::MAX as f64) as u64;
    format!("w{ms:013x}-{entropy:08x}")
}

impl Space {
    pub fn open(endpoints: &Endpoints) -> Result<Self> {
        let token = token::load(&endpoints.account()?);
        Ok(Self {
            api: Arc::new(SpaceApi::new(&endpoints.zeroclaw, &endpoints.space, token)),
            absent: Arc::default(),
            on_update: Arc::default(),
        })
    }

    /// Nothing pending, nothing refused: a save either reaches the server or fails.
    pub fn status(&self) -> Status {
        Status::default()
    }

    pub fn rejected_dir(&self) -> Option<PathBuf> {
        None
    }

    /// Nothing waits to sync in a browser.
    pub fn sync_soon(&self) {}

    /// Nothing to sync: `on_update` hears of each save made here, once
    /// the server holds it, as the Mac's listener does.
    pub fn start_sync(&self, on_update: impl Fn(&Status, &Changed) + Send + 'static) -> SyncHandle {
        *self.on_update.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(on_update));
        SyncHandle
    }

    /// Every file at the head, each with its blob as its version.
    pub async fn list(&self) -> Result<Vec<SpaceFile>> {
        Ok(self
            .api
            .get_tree()
            .await?
            .files
            .into_iter()
            .map(|f| SpaceFile {
                name: f.path,
                size: f.size,
                version: f.blob,
            })
            .collect())
    }

    pub async fn read(&self, path: &str) -> Result<Page> {
        self.read_optional(path)
            .await?
            .ok_or_else(|| format!("{path}: not in the space"))
    }

    /// A page that may not exist yet.
    pub async fn read_optional(&self, path: &str) -> Result<Option<Page>> {
        let read = self.api.get_file(path, None).await?;
        let mut absent = self.absent.lock().unwrap_or_else(|e| e.into_inner());
        let Some(bytes) = read.bytes else {
            if let Some(commit) = read.commit {
                absent.insert(path.to_string(), commit);
            }
            return Ok(None);
        };
        absent.remove(path);
        Ok(Some(Page {
            path: path.into(),
            text: String::from_utf8_lossy(&bytes).into_owned(),
            etag: read.commit,
        }))
    }

    /// Send a save on the commit its text was read at (`etag`; for a new
    /// file, the commit it was seen absent at). Returns the commit that
    /// holds it, the next save's base. The listener hears of it even when
    /// the caller stops waiting (a pane closed mid-save).
    pub async fn write(&self, path: &str, text: &str, etag: Option<&str>) -> std::result::Result<String, WriteError> {
        let (me, path, text, etag) = (self.clone(), path.to_string(), text.to_string(), etag.map(str::to_string));
        let (tx, rx) = futures_channel::oneshot::channel();
        wasm_bindgen_futures::spawn_local(async move {
            let written = me.send(&path, &text, etag.as_deref()).await;
            if written.is_ok()
                && let Some(tell) = me.on_update.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            {
                tell(&Status::default(), &Changed::saved(&path));
            }
            let _ = tx.send(written);
        });
        rx.await.unwrap_or_else(|_| Err(WriteError::Failed("the save stopped".into())))
    }

    async fn send(&self, path: &str, text: &str, etag: Option<&str>) -> std::result::Result<String, WriteError> {
        let known = etag
            .map(str::to_string)
            .or_else(|| self.absent.lock().unwrap_or_else(|e| e.into_inner()).get(path).cloned());
        let Some(base) = known else {
            return Err(WriteError::Failed(format!(
                "Osom can't tell which version of {path} this was made from; open it again before saving."
            )));
        };
        let body = serde_json::json!({
            "change_id": change_id(),
            "base": base,
            "author": "Osom (browser)",
            "message": format!("Edit {path}"),
            "changes": [{ "path": path, "content": text }],
        });
        match self.api.post_commit(body).await {
            Ok(done) => {
                self.absent.lock().unwrap_or_else(|e| e.into_inner()).remove(path);
                Ok(done.commit)
            }
            Err(SendError::Retry(why) | SendError::Refused(why)) => Err(WriteError::Failed(why)),
        }
    }
}

impl PageFiles for Space {
    fn read(&self, path: String) -> FileFuture<Result<Option<Versioned>>> {
        let me = self.clone();
        Box::pin(async move {
            Ok(me
                .read_optional(&path)
                .await?
                .map(|p| Versioned { text: p.text, etag: p.etag }))
        })
    }

    fn write(&self, path: String, text: String, etag: Option<String>) -> FileFuture<std::result::Result<Option<String>, WriteError>> {
        let me = self.clone();
        Box::pin(async move { me.write(&path, &text, etag.as_deref()).await.map(Some) })
    }
}
