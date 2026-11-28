//! The space in a browser: a live client of `/api/spaces/{id}`, with no copy
//! of its own. A page's version is the commit it was read at, and a save is
//! sent on that commit, so the server merges it with whatever changed since
//! (the same merge the Mac's saves get).
use crate::api::{SendError, SpaceApi};
use crate::{Endpoints, Page, Result, Status, token};
use margin_core::files::{FileFuture, PageFiles, Versioned, WriteError};
use osom_topics::SpaceFile;
use std::path::PathBuf;
use std::sync::Arc;

/// One space of the gateway, read and written live.
#[derive(Clone)]
pub struct Space {
    api: Arc<SpaceApi>,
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
        Ok(Self {
            api: Arc::new(SpaceApi::new(&endpoints.zeroclaw, &endpoints.space, token::load(endpoints.account()))),
        })
    }

    /// Nothing pending, nothing refused: a save either reaches the server or fails.
    pub fn status(&self) -> Status {
        Status::default()
    }

    pub fn rejected_dir(&self) -> Option<PathBuf> {
        None
    }

    pub fn start_sync(&self, _on_update: impl Fn(&Status, bool) + Send + 'static) -> SyncHandle {
        SyncHandle
    }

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
        let Some((bytes, commit)) = self.api.get_file(path, None).await? else {
            return Ok(None);
        };
        Ok(Some(Page {
            path: path.into(),
            text: String::from_utf8_lossy(&bytes).into_owned(),
            etag: commit,
        }))
    }

    /// Send a save on the commit it was made on (`etag`; the head for a new
    /// file). Returns the commit that holds it, the next save's base.
    pub async fn write(&self, path: &str, text: &str, etag: Option<&str>) -> std::result::Result<String, WriteError> {
        let base = match etag {
            Some(commit) => commit.to_string(),
            None => self.api.get_tree().await.map_err(WriteError::Failed)?.head,
        };
        let body = serde_json::json!({
            "change_id": change_id(),
            "base": base,
            "author": "Osom (browser)",
            "message": format!("Edit {path}"),
            "changes": [{ "path": path, "content": text }],
        });
        match self.api.post_commit(body).await {
            Ok(done) => Ok(done.commit),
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
