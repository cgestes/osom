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

/// A space set aside while another shows, with its sync, which goes on.
pub(super) struct Parked {
    pub live: Live,
    pub view: SpaceView,
    steps: Steps,
    sync: Option<Syncing>,
}

/// What the window shows of a space, besides its steps and transcripts
/// (`Ui::turns`, by space): what it read of it, the chats filed meanwhile,
/// and which conversation the chat panel holds. A space not read yet has
/// none.
#[derive(Default)]
pub(super) struct SpaceView {
    ws: Option<Workspace>,
    filed: HashMap<String, String>,
    chat_scope: ChatScope,
}

/// A space's background sync, and whether the window shows that space:
/// only the shown one's tells the window how it stands and what it pulled.
pub(super) struct Syncing {
    _handle: hub::SyncHandle,
    shown: Arc<AtomicBool>,
}

impl Syncing {
    fn show(&self, shown: bool) {
        self.shown.store(shown, Ordering::Relaxed);
    }
}

/// The sync of the space shown, by its `space_key`; a space set aside
/// keeps its own (`Parked`).
pub(super) type ShownSync = Signal<Option<(String, Syncing)>>;

/// Sync `space` (named `key`), the one shown, unless its sync came back
/// with it (`resume`). `None`: stop it. `on_update` tells the window of
/// the shown space's sync.
pub(super) fn sync(mut shown: ShownSync, space: Option<(String, hub::Space)>, on_update: impl Fn(&hub::Status, &hub::Changed) + Send + 'static) {
    let Some((key, space)) = space else {
        shown.set(None);
        return;
    };
    if shown.peek().as_ref().is_some_and(|(k, _)| *k == key) {
        return;
    }
    let flag = Arc::new(AtomicBool::new(true));
    let handle = space.start_sync({
        let flag = flag.clone();
        move |status, files| {
            if flag.load(Ordering::Relaxed) {
                on_update(status, files);
            }
        }
    });
    shown.set(Some((key, Syncing { _handle: handle, shown: flag })));
}

impl Ui {
    /// Take what the window shows of the space shown, leaving it empty.
    fn take_view(mut self) -> SpaceView {
        SpaceView {
            ws: self.ws.write().take(),
            filed: std::mem::take(&mut *self.filed.write()),
            chat_scope: *self.chat_scope.peek(),
        }
    }

    /// Show `view` of a space, with nothing said yet of it.
    pub(super) fn put_view(mut self, view: SpaceView) {
        self.ws.set(view.ws);
        self.filed.set(view.filed);
        self.chat_scope.set(view.chat_scope);
        self.error.set(None);
        self.link_error.set(None);
    }

    /// Set the space shown aside, as it is.
    pub(super) fn park(mut self) {
        let Some(live) = self.live.peek().clone().filter(|l| l.space.is_some()) else { return };
        let sync = self.syncing.write().take().map(|(_, s)| s);
        if let Some(s) = &sync {
            s.show(false);
        }
        let parked = Parked { steps: self.steps(), view: self.take_view(), live, sync };
        self.parked.write().insert(space_key(&parked.live.endpoints), parked);
    }

    /// Show a space set aside, through `live`, where it was left; then read
    /// what changed while it was.
    pub(super) fn resume(mut self, live: Live, p: Parked) {
        // Arriving at a topic sets its chat: the one it held comes after.
        let scope = p.view.chat_scope;
        if let Some(s) = p.sync {
            s.show(true);
            self.syncing.set(Some((space_key(&live.endpoints), s)));
        }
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
        self.syncing.set(None);
        self.turns.write().clear();
    }

    /// Forget the spaces set aside that the gateway no longer has, or has
    /// archived.
    pub(super) fn forget_gone_spaces(mut self, list: &[hub::SpaceInfo]) {
        let Some(shown) = self.shown_space() else { return };
        let kept: HashSet<String> = list.iter().filter(|s| s.enabled).filter_map(|s| self.space_key_of(s)).collect();
        self.parked.write().retain(|k, _| kept.contains(k));
        self.turns.write().retain(|k, _| *k == shown || kept.contains(k));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::test_support::{healthy, in_app, live_space, serve, space_info, window_showing};

    /// The sync a space shown again brings back: its own, not a new one.
    fn shown_flag(ui: &Ui) -> Option<(String, Arc<AtomicBool>)> {
        ui.syncing.peek().as_ref().map(|(k, s)| (k.clone(), s.shown.clone()))
    }

    #[test]
    fn a_space_set_aside_keeps_its_sync_and_brings_it_back() {
        let server = serve(|_, target, _| healthy(target));
        let tmp = tempfile::tempdir().unwrap();
        let (family, personal) = (live_space(tmp.path(), &server.url, "family"), live_space(tmp.path(), &server.url, "personal"));
        let doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        in_app(&doc, |ui| {
            ui.bind_live(family.clone());
            let (key, first) = shown_flag(&ui).expect("the shown space syncs");
            assert_eq!(key, space_key(&family.endpoints));

            ui.switch_space_inner(space_info("personal", ""), true);
            assert!(!first.load(Ordering::Relaxed), "set aside, it syncs quietly");
            assert!(ui.parked.peek().get(&key).is_some_and(|p| p.sync.is_some()), "with the space it belongs to");
            assert_eq!(shown_flag(&ui).map(|(k, _)| k), Some(space_key(&personal.endpoints)));

            ui.switch_space_inner(space_info("family", ""), true);
            let (again, flag) = shown_flag(&ui).unwrap();
            assert_eq!(again, key);
            assert!(Arc::ptr_eq(&flag, &first) && flag.load(Ordering::Relaxed), "the same sync, shown again");
        });
    }
}
