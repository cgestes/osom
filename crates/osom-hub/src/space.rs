//! The space on the Mac: a copy kept on disk ([`spaces::Replica`]), read and
//! written without the network, and kept in step with `/api/spaces/{id}` by
//! one background sync ([`Space::start_sync`]).
use crate::api::SpaceApi;
use crate::{Changed, Endpoints, Page, Result, Status, config_dir, encode, spaces, sse, token, ws};
use margin_core::comments as comment_file;
use margin_core::files::{FileFuture, PageFiles, Versioned, WriteError};
use osom_topics::SpaceFile;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// What a [`Space`]'s clones share: the sync status, who hears about it,
/// and the background sync's wake-up.
#[derive(Default)]
struct Shared {
    status: Mutex<Status>,
    on_update: Mutex<Option<Box<dyn Fn(&Status, &Changed) + Send>>>,
    wake: Mutex<bool>,
    woken: Condvar,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Percent-encode one folder name and refuse empty or dot names (`.`, `..`)
/// that would leave the folder above.
pub(crate) fn safe_dir_segment(raw: &str) -> Result<String> {
    let encoded = encode(raw.trim());
    if encoded.is_empty() || encoded == "." || encoded == ".." {
        return Err(format!("invalid directory segment '{raw}'"));
    }
    Ok(encoded)
}

/// This computer's short name, for commit authors.
fn device_name() -> String {
    let mut buf = [0u8; 256];
    unsafe extern "C" {
        fn gethostname(name: *mut std::ffi::c_char, len: usize) -> i32;
    }
    // SAFETY: `buf` is writable for its whole length.
    let ok = unsafe { gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0;
    let name = ok
        .then(|| {
            let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
            String::from_utf8_lossy(&buf[..end]).into_owned()
        })
        .unwrap_or_default();
    let short = name.split('.').next().unwrap_or("").trim().to_string();
    if short.is_empty() { "device".into() } else { short }
}

/// One space of the gateway, kept on this Mac. Reads and writes only touch
/// the copy; [`Space::start_sync`] keeps it in step in the background.
#[derive(Clone)]
pub struct Space {
    replica: spaces::Replica,
    api: Arc<SpaceApi>,
    shared: Arc<Shared>,
}

impl Space {
    /// The copy of `endpoints.space`, under
    /// `spaces-v2/<gateway digest>/<encoded space id>/` in the app's config folder.
    pub fn open(endpoints: &Endpoints) -> Result<Self> {
        let account = endpoints.account()?;
        let dir = crate::storage::migration::spaces(&config_dir(), &account).join(safe_dir_segment(&endpoints.space)?);
        let author = format!("Osom ({})", device_name());
        Ok(Self::with(
            spaces::Replica::open(&dir, &author)?,
            SpaceApi::new(&endpoints.zeroclaw, &endpoints.space, token::load(&account)),
        ))
    }

    pub fn with(replica: spaces::Replica, api: SpaceApi) -> Self {
        Self {
            replica,
            api: Arc::new(api),
            shared: Arc::default(),
        }
    }

    /// The folder holding the copy.
    pub fn dir(&self) -> &Path {
        self.replica.dir()
    }

    /// Where edits the server refused are kept.
    pub fn rejected_dir(&self) -> Option<PathBuf> {
        Some(self.replica.dir().join("rejected"))
    }

    /// Where the sync stands, with the copy's counts read now.
    pub fn status(&self) -> Status {
        let mut s = lock(&self.shared.status).clone();
        self.count(&mut s);
        s
    }

    fn count(&self, s: &mut Status) {
        s.pending = self.replica.pending();
        s.rejected = self.replica.rejected();
        s.never_synced = self.replica.head().is_none();
    }

    /// Send pending edits, then pull, on this thread. Offline is not an
    /// error: the status records it and the outbox waits.
    pub fn sync_now(&self) -> Result<spaces::Report> {
        self.update(|s| s.syncing = true, Changed::Nothing);
        let result = self.replica.sync(self.api.as_ref());
        let changed = if result.as_ref().is_ok_and(|r| !r.pulled.is_empty()) { Changed::Pulled } else { Changed::Nothing };
        self.update(
            |s| {
                s.syncing = false;
                match &result {
                    Ok(r) => {
                        s.offline = r.offline.clone();
                        for (seen, new) in [(&mut s.conflicts, &r.conflicts), (&mut s.skipped, &r.skipped)] {
                            for path in new {
                                if !seen.contains(path) {
                                    seen.push(path.clone());
                                }
                            }
                        }
                    }
                    Err(e) => s.offline = Some(e.clone()),
                }
            },
            changed,
        );
        result
    }

    /// [`Space::sync_now`] on a thread of its own, awaited from any executor.
    pub async fn sync(&self) -> Result<spaces::Report> {
        let me = self.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(me.sync_now());
        });
        rx.await.map_err(|_| "the sync stopped".to_string())?
    }

    /// Sync in the background until the handle drops: now, after each
    /// write, when the server announces a commit, and every minute while
    /// edits wait or the last sync stopped early. `on_update` gets each new
    /// status, with what changed in the copy's files: a pull, or a write or
    /// delete made on this Mac (told before it returns).
    pub fn start_sync(&self, on_update: impl Fn(&Status, &Changed) + Send + 'static) -> SyncHandle {
        *lock(&self.shared.on_update) = Some(Box::new(on_update));
        let stop = Arc::new(AtomicBool::new(false));
        std::thread::spawn({
            let (me, stop) = (self.clone(), stop.clone());
            move || {
                let mut retry = None;
                while me.wait(&stop, retry) {
                    let _ = me.sync_now();
                    let s = me.status();
                    retry = (s.pending > 0 || s.offline.is_some()).then_some(Duration::from_secs(60));
                }
            }
        });
        let events = sse::subscribe(self.api.url("/events"), self.api.token(), {
            let me = self.clone();
            move |head| {
                if me.replica.head().as_deref() != Some(head.as_str()) || me.replica.pending() > 0 {
                    me.wake();
                }
            }
        });
        self.wake();
        SyncHandle {
            space: self.clone(),
            stop,
            _events: events,
        }
    }

    /// Sync now, rather than at the next retry: the gateway answers again.
    pub fn sync_soon(&self) {
        self.wake();
    }

    fn wake(&self) {
        *lock(&self.shared.wake) = true;
        self.shared.woken.notify_all();
    }

    /// Wait to be woken, or for `retry` to pass; `false` once stopped.
    fn wait(&self, stop: &AtomicBool, retry: Option<Duration>) -> bool {
        let mut woken = lock(&self.shared.wake);
        while !*woken && !stop.load(Ordering::Relaxed) {
            match retry {
                Some(after) => {
                    let (w, waited) = self.shared.woken.wait_timeout(woken, after).unwrap_or_else(|e| e.into_inner());
                    woken = w;
                    if waited.timed_out() {
                        break;
                    }
                }
                None => woken = self.shared.woken.wait(woken).unwrap_or_else(|e| e.into_inner()),
            }
        }
        *woken = false;
        !stop.load(Ordering::Relaxed)
    }

    /// Change the status, refresh what the copy says, and tell the
    /// listener, in order.
    fn update(&self, change: impl FnOnce(&mut Status), files: Changed) {
        let mut s = lock(&self.shared.status);
        change(&mut s);
        self.count(&mut s);
        if let Some(tell) = lock(&self.shared.on_update).as_ref() {
            tell(&s, &files);
        }
    }

    fn list_now(&self) -> Result<Vec<SpaceFile>> {
        Ok(self
            .replica
            .list()?
            .into_iter()
            .map(|f| SpaceFile {
                name: f.path,
                size: f.size,
                version: Some(f.stamp),
            })
            .collect())
    }

    fn read_now(&self, path: &str) -> Result<Option<Page>> {
        let Some(bytes) = self.replica.read(path)? else {
            return Ok(None);
        };
        Ok(Some(Page {
            path: path.into(),
            etag: Some(spaces::version(&bytes)),
            text: String::from_utf8_lossy(&bytes).into_owned(),
        }))
    }

    fn write_now(&self, path: &str, text: &str, etag: Option<&str>) -> std::result::Result<String, WriteError> {
        let version = self.replica.write(path, text.as_bytes(), etag)?;
        self.update(|_| {}, Changed::saved(path));
        self.wake();
        Ok(version)
    }

    fn delete_now(&self, path: &str) -> Result<()> {
        self.replica.delete(path)?;
        self.update(|_| {}, Changed::saved(path));
        self.wake();
        Ok(())
    }

    /// Every file of the copy.
    pub async fn list(&self) -> Result<Vec<SpaceFile>> {
        let me = self.clone();
        ws::blocking(move || me.list_now()).await
    }

    pub async fn read(&self, path: &str) -> Result<Page> {
        self.read_optional(path)
            .await?
            .ok_or_else(|| format!("{path}: not in the space"))
    }

    /// A page that may not exist yet.
    pub async fn read_optional(&self, path: &str) -> Result<Option<Page>> {
        let (me, path) = (self.clone(), path.to_string());
        ws::blocking(move || me.read_now(&path)).await
    }

    /// Save a page on this Mac if the copy is still at `etag` (`None`:
    /// whatever is there), and queue it for the server. Returns the new
    /// version.
    pub async fn write(&self, path: &str, text: &str, etag: Option<&str>) -> std::result::Result<String, WriteError> {
        let (me, path, text, etag) = (self.clone(), path.to_string(), text.to_string(), etag.map(str::to_string));
        ws::blocking(move || me.write_now(&path, &text, etag.as_deref())).await
    }

    pub async fn delete(&self, path: &str) -> Result<()> {
        let (me, path) = (self.clone(), path.to_string());
        ws::blocking(move || me.delete_now(&path)).await
    }

    /// A comment file, with the conflict copies the server made of it
    /// merged in. The merge is in memory and idempotent: the copies stay,
    /// and the version is the main file's, so the editor's next save writes
    /// the merge over it. A copy that can't be parsed is left out.
    fn read_comments_now(&self, path: &str) -> Result<Option<Page>> {
        let Some(mut page) = self.read_now(path)? else {
            return Ok(None);
        };
        let Some((dir, name)) = path.rsplit_once('/') else {
            return Ok(Some(page));
        };
        let prefix = format!("{}.conflict-", name.strip_suffix(".json").unwrap_or(name));
        let copies: Vec<String> = self
            .replica
            .list_dir(dir)?
            .into_iter()
            .filter(|p| p.rsplit('/').next().is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".json")))
            .collect();
        if copies.is_empty() {
            return Ok(Some(page));
        }
        // An unreadable main file is the editor's to report.
        let Ok(mut merged) = comment_file::Sidecar::parse(&page.text) else {
            return Ok(Some(page));
        };
        for copy in copies {
            if let Ok(Some(bytes)) = self.replica.read(&copy)
                && let Ok(theirs) = comment_file::Sidecar::parse(&String::from_utf8_lossy(&bytes))
            {
                merged = comment_file::merge(&merged, &theirs);
            }
        }
        page.text = merged.to_json();
        Ok(Some(page))
    }
}

/// A space's background sync ([`Space::start_sync`]); it stops when dropped.
pub struct SyncHandle {
    space: Space,
    stop: Arc<AtomicBool>,
    _events: sse::Subscription,
}

impl Drop for SyncHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.space.wake();
    }
}

/// `_margin/comments/<page>.json`.
fn is_comment_file(path: &str) -> bool {
    path.strip_prefix(comment_file::ROOT)
        .and_then(|p| p.strip_prefix("/comments/"))
        .is_some_and(|p| p.ends_with(".json"))
}

/// The editor reads and saves pages (and comment files) through the copy.
impl PageFiles for Space {
    fn read(&self, path: String) -> FileFuture<Result<Option<Versioned>>> {
        let me = self.clone();
        Box::pin(ws::blocking(move || {
            let page = if is_comment_file(&path) { me.read_comments_now(&path)? } else { me.read_now(&path)? };
            Ok(page.map(|p| Versioned { text: p.text, etag: p.etag }))
        }))
    }

    fn write(&self, path: String, text: String, etag: Option<String>) -> FileFuture<std::result::Result<Option<String>, WriteError>> {
        let me = self.clone();
        Box::pin(ws::blocking(move || me.write_now(&path, &text, etag.as_deref()).map(Some)))
    }
}
