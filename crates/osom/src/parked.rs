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
    pub view: SpaceView,
    steps: Steps,
}

/// What the window shows of a space, besides its steps: what it read of
/// it, its transcripts (by session key), the chats filed meanwhile, and
/// which conversation the chat panel holds. A space not read yet has none.
#[derive(Default)]
pub(super) struct SpaceView {
    ws: Option<Workspace>,
    pub turns: HashMap<String, Vec<ChatLine>>,
    filed: HashMap<String, String>,
    chat_scope: ChatScope,
}

/// A space's background sync, and whether the window shows that space:
/// only the shown one's tells the window how it stands and what it pulled.
pub(super) struct Syncing {
    _handle: hub::SyncHandle,
    shown: Arc<AtomicBool>,
}

/// The window's syncs, by `space_key`.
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
    /// Take what the window shows of the space shown, leaving it empty.
    fn take_view(mut self) -> SpaceView {
        SpaceView {
            ws: self.ws.write().take(),
            turns: std::mem::take(&mut *self.turns.write()),
            filed: std::mem::take(&mut *self.filed.write()),
            chat_scope: *self.chat_scope.peek(),
        }
    }

    /// Show `view` of a space, with nothing said yet of it.
    pub(super) fn put_view(mut self, view: SpaceView) {
        self.ws.set(view.ws);
        self.turns.set(view.turns);
        self.filed.set(view.filed);
        self.chat_scope.set(view.chat_scope);
        self.error.set(None);
        self.link_error.set(None);
    }

    /// Set the space shown aside, as it is.
    pub(super) fn park(mut self) {
        let Some(live) = self.live.peek().clone().filter(|l| l.space.is_some()) else { return };
        let parked = Parked { steps: self.steps(), view: self.take_view(), live };
        self.parked.write().insert(space_key(&parked.live.endpoints), parked);
    }

    /// Show a space set aside, through `live`, where it was left; then read
    /// what changed while it was.
    pub(super) fn resume(mut self, live: Live, p: Parked) {
        // Arriving at a topic sets its chat: the one it held comes after.
        let scope = p.view.chat_scope;
        self.put_view(p.view);
        self.bind_live(live);
        self.return_to(p.steps);
        self.chat_scope.set(scope);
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
        let Some(shown) = self.shown_space() else { return };
        let kept: HashSet<String> = list.iter().filter(|s| s.enabled).filter_map(|s| self.space_key_of(s)).collect();
        self.parked.write().retain(|k, _| kept.contains(k));
        self.syncs.write().retain(|k, _| *k == shown || kept.contains(k));
    }
}
