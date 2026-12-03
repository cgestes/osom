//! The spaces the window has shown since it opened, kept as they were left:
//! what it read of each, its conversations, where you were in it (a phone's
//! tabs included), and its sync, which goes on. Switching back to one shows
//! it at once, where you left it, then reads what changed meanwhile. A
//! space not shown yet opens on the phone's tab you are on (Today on a Mac).
//! Another gateway, or pairing again, forgets them all.
use super::*;
use crate::router::Steps;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

/// A space set aside while another shows.
pub(super) struct Parked {
    pub live: Live,
    ws: Option<Workspace>,
    turns: HashMap<String, Vec<ChatLine>>,
    filed: HashMap<String, String>,
    steps: Steps,
    chat_scope: ChatScope,
}

impl Parked {
    /// The transcripts it keeps, by session key.
    pub fn turns(&mut self) -> &mut HashMap<String, Vec<ChatLine>> {
        &mut self.turns
    }
}

/// A space's background sync, and whether the window shows that space:
/// only the shown one's tells the window how it stands and what it pulled.
pub(super) struct Syncing {
    _handle: hub::SyncHandle,
    shown: Arc<AtomicBool>,
}

/// The window's syncs, by `answers::space_key`.
pub(super) type Syncs = Signal<HashMap<String, Syncing>>;

/// Sync `space` (named `key`), the one shown from now on; the others the
/// window keeps go on quietly. `None`: stop them all. `on_update` tells the
/// window of the shown space's sync.
pub(super) fn sync(mut syncs: Syncs, space: Option<(String, hub::Space)>, on_update: impl Fn(&hub::Status, &hub::Changed) + Send + 'static) {
    let mut all = syncs.write();
    for s in all.values() {
        s.shown.store(false, Ordering::Relaxed);
    }
    let Some((key, space)) = space else {
        all.clear();
        return;
    };
    if let Some(s) = all.get(&key) {
        s.shown.store(true, Ordering::Relaxed);
        return;
    }
    let shown = Arc::new(AtomicBool::new(true));
    let handle = space.start_sync({
        let shown = shown.clone();
        move |status, files| {
            if shown.load(Ordering::Relaxed) {
                on_update(status, files);
            }
        }
    });
    all.insert(key, Syncing { _handle: handle, shown });
}

impl Ui {
    /// Set the space shown aside, as it is.
    pub(super) fn park(mut self) {
        let Some(live) = self.live.peek().clone().filter(|l| l.space.is_some()) else { return };
        let ws = self.ws.write().take();
        let turns = std::mem::take(&mut *self.turns.write());
        let filed = std::mem::take(&mut *self.filed.write());
        let parked = Parked { live, ws, turns, filed, steps: self.steps(), chat_scope: *self.chat_scope.peek() };
        self.parked.write().insert(answers::space_key(&parked.live.endpoints), parked);
    }

    /// Show a space set aside, through `live`, where it was left; then read
    /// what changed while it was.
    pub(super) fn resume(mut self, live: Live, p: Parked) {
        self.ws.set(p.ws);
        self.turns.set(p.turns);
        self.filed.set(p.filed);
        self.error.set(None);
        self.link_error.set(None);
        self.bind_live(live);
        self.return_to(p.steps);
        self.chat_scope.set(p.chat_scope);
        self.refresh.call(());
    }

    /// Forget the spaces set aside, and stop their syncs: they are of the
    /// gateway, or the pairing, before.
    pub(super) fn forget_parked(mut self) {
        self.parked.write().clear();
        self.syncs.write().clear();
    }

    /// Forget the spaces set aside that the gateway no longer has, or has
    /// archived.
    pub(super) fn forget_gone_spaces(mut self, list: &[hub::SpaceInfo]) {
        let Some(current) = self.live() else { return };
        let kept: HashSet<String> = list.iter().filter(|s| s.enabled).map(|s| answers::space_key(&current.endpoints.with_space(s))).collect();
        let shown = answers::space_key(&current.endpoints);
        if self.parked.peek().keys().any(|k| !kept.contains(k)) {
            self.parked.write().retain(|k, _| kept.contains(k));
        }
        if self.syncs.peek().keys().any(|k| *k != shown && !kept.contains(k)) {
            self.syncs.write().retain(|k, _| *k == shown || kept.contains(k));
        }
    }
}
