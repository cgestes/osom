//! The gateway and space the window is bound to: binding a `Live`,
//! switching gateways and spaces, and keeping the active space in line
//! with the server's list of spaces.
use super::*;

impl Ui {
    pub(crate) fn live(&self) -> Option<Live> {
        self.live.read().clone()
    }

    /// Space changes and re-pairing create a new client. Agent metadata updates keep it.
    pub(crate) fn is_current(&self, live: &Live) -> bool {
        self.live.peek().as_ref().is_some_and(|now| std::sync::Arc::ptr_eq(&now.zc, &live.zc))
    }

    /// A refresh belongs to the window even when the menu that started it closes.
    pub(crate) fn spawn_refresh(&self, task: impl Future<Output = ()> + 'static) {
        dioxus_vdom::Runtime::current().spawn(self.live.origin_scope(), task);
    }

    /// Display title of the currently active space (or empty when unconfigured).
    pub(crate) fn active_space_title(&self) -> String {
        let active_id = self.live().map(|l| l.endpoints.space).unwrap_or_default();
        self.spaces
            .read()
            .iter()
            .find(|s| s.enabled && crate::spaces_ui::is_shown(s, &active_id))
            .map(|s| s.display_title().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(active_id)
    }

    /// The model `agent` answers with, once ZeroClaw has said.
    pub(crate) fn model_of(&self, agent: &str) -> Option<String> {
        self.agent_model
            .read()
            .as_ref()
            .filter(|(alias, _)| alias == agent)
            .map(|(_, model)| model.clone())
    }

    /// Ask ZeroClaw which model the window's agent answers with.
    pub(crate) fn refresh_agent_model(mut self) {
        let Some(live) = self.live().filter(|l| l.zc.paired() && !l.endpoints.agent.is_empty()) else {
            self.agent_model.set(None);
            return;
        };
        let agent = live.endpoints.agent.clone();
        self.spawn_refresh(async move {
            let model = live.zc.agent_model(&agent).await.ok().flatten();
            if self.is_current(&live) && self.live.peek().as_ref().is_some_and(|l| l.endpoints.agent == agent) {
                self.agent_model.set(model.map(|m| (agent, m)));
            }
        });
    }

    pub(crate) fn bind_live(mut self, live: Live) {
        let space = live.space.clone().map(|s| (space_key(&live.endpoints), s));
        self.chat.set(ChatState::default());
        self.sync.set(space.as_ref().map(|(_, s)| s.status()).unwrap_or_default());
        let same_gateway = self.live.peek().as_ref().is_some_and(|old| old.endpoints.zeroclaw == live.endpoints.zeroclaw);
        self.outbox.set(chat::outbox_of(&live.endpoints));
        self.watch_gateway(&live.endpoints);
        self.live.set(Some(live));
        // What was known of another gateway is not of this one, until the
        // window has asked.
        if !same_gateway {
            self.reach.set(Reach::Up);
            self.back.set(false);
        }
        self.check_reach();
        self.start_sync.call(space);
        self.refresh_spaces();
        self.agent_model.set(None);
        self.refresh_agent_model();
    }

    /// Reset all space-scoped state and bind the window to `next_live`; the
    /// spaces kept from before are forgotten (`parked`). With `afresh`, the
    /// window starts at the space's start (`start_afresh`).
    pub(crate) fn apply_live(self, next_live: Live, afresh: bool) {
        self.forget_parked();
        self.show_space(next_live, afresh);
    }

    /// Bind the window to `next_live`, a space it does not keep, from
    /// nothing read yet.
    fn show_space(mut self, next_live: Live, afresh: bool) {
        let changed_gateway = self.live.peek().as_ref().is_none_or(|old| old.endpoints.zeroclaw != next_live.endpoints.zeroclaw);
        let changed_space = changed_gateway || self.live.peek().as_ref().is_some_and(|old| !old.endpoints.space.eq_ignore_ascii_case(&next_live.endpoints.space));
        let needs_pairing = changed_gateway && !next_live.paired();
        if changed_gateway {
            self.spaces.set(Vec::new());
            answers::let_go_of_others(self, &next_live.endpoints.zeroclaw);
        }
        // An answer on its way in this gateway goes on in its space (`answers`).
        self.put_view(parked::SpaceView::default());
        self.turns.write().remove(&space_key(&next_live.endpoints));
        self.bind_live(next_live);
        // Another space's steps lead nowhere.
        if afresh {
            self.start_afresh();
        } else if changed_space {
            self.forget_steps();
        }
        self.refresh.call(());
        if needs_pairing {
            self.open_pairing();
        }
    }

    pub(crate) fn open_pairing(mut self) {
        self.connection_modal.set(true);
    }

    pub(crate) fn open_connection(mut self) {
        self.connection_modal.set(true);
    }

    pub(crate) fn close_connection(mut self) {
        self.connection_modal.set(false);
    }

    /// Refresh now: the space, the list of spaces, and the agent's model.
    pub(crate) fn refresh_all(self) {
        self.refresh.call(());
        self.refresh_spaces();
        self.refresh_agent_model();
    }

    /// Refresh the list of spaces from ZeroClaw (falling back to the local cache)
    /// and reconcile the active space when the server answers authoritatively.
    pub(crate) fn refresh_spaces(mut self) {
        let Some(live) = self.live() else { return };
        let expected_gateway = live.endpoints.zeroclaw.clone();
        let expected_space = live.endpoints.space.clone();
        self.spawn_refresh(async move {
            let (list, online) = load_spaces_list(&live).await;
            if !self.is_current(&live) {
                return;
            }
            self.spaces.set(list.clone());
            if online {
                self.forget_gone_spaces(&list);
            }
            self.reconcile_spaces(&expected_gateway, &expected_space, &list, online);
        });
    }

    pub(crate) fn open_spaces(mut self) {
        self.spaces_modal.set(true);
    }

    pub(crate) fn close_spaces(mut self) {
        self.spaces_modal.set(false);
    }

    /// Keep the active space aligned with an authoritative server list:
    /// if the saved space is missing or archived on the server, switch to the
    /// first active space or clear the active space when none exist.
    pub(crate) fn reconcile_spaces(mut self, expected_gateway: &str, expected_space: &str, list: &[hub::SpaceInfo], online: bool) {
        if !online {
            return;
        }
        let Some(current) = self.live() else { return };
        if current.endpoints.zeroclaw != expected_gateway || current.endpoints.space != expected_space {
            return;
        }
        match resolve_active_space(&current.endpoints, current.space.is_some(), list) {
            SpaceResolution::Keep => {}
            SpaceResolution::UpdateAgents(next) => {
                if let Err(error) = remember_space(&next) {
                    self.error.set(Some(error));
                }
                let agent_changed = current.endpoints.agent != next.agent;
                self.live.set(Some(Live { endpoints: next, ..current }));
                if agent_changed {
                    self.refresh_agent_model();
                }
                self.refresh.call(());
            }
            SpaceResolution::Switch(first) => {
                let close = !*self.spaces_modal.peek();
                self.switch_space_inner(first, close);
            }
            SpaceResolution::Clear => self.clear_active_space(),
        }
    }

    /// Clear the active space when the server has no enabled spaces, stopping
    /// background sync and dropping stale local space state.
    pub(crate) fn clear_active_space(self) {
        let Some(current) = self.live() else { return };
        let next_endpoints = current.endpoints.without_space();
        let Ok(next_live) = Live::new(next_endpoints.clone()) else {
            return;
        };
        let _ = remember_space(&next_endpoints);
        self.apply_live(next_live, false);
        self.open_spaces();
    }

    /// Switch the active isolated space, clearing all space-scoped UI state so
    /// nothing bleeds across space boundaries.
    pub(crate) fn switch_space(self, target: hub::SpaceInfo) {
        self.switch_space_inner(target, true);
    }

    /// Show space `target`. The one shown is set aside as it is (`parked`):
    /// one set aside before shows again at once, where it was left; another
    /// opens at its start.
    pub(crate) fn switch_space_inner(mut self, target: hub::SpaceInfo, close: bool) {
        let Some(current) = self.live() else { return };
        let next_endpoints = current.endpoints.with_space(&target);
        let same = space_key(&next_endpoints) == space_key(&current.endpoints);
        // The space shown is never set aside: only another comes back.
        let kept = self.parked.write().remove(&space_key(&next_endpoints));
        let next_live = match kept.as_ref().map(|p| &p.live).or(same.then_some(&current)) {
            Some(live) => Live { endpoints: next_endpoints.clone(), ..live.clone() },
            None => match Live::new(next_endpoints.clone()) {
                Ok(live) => live,
                Err(e) => {
                    self.error.set(Some(e));
                    return;
                }
            },
        };
        let _ = remember_space(&next_endpoints);
        if close {
            self.close_spaces();
        }
        if !same {
            self.park();
        }
        match kept {
            Some(p) => self.resume(next_live, p),
            None => self.show_space(next_live, true),
        }
    }
}

/// Remember `endpoints`' space as the one the app opens with. A test's
/// window never does: a test run's windows share their settings
/// (`test_support::isolate`), and one test's space would become the next
/// one's to open with.
fn remember_space(endpoints: &Endpoints) -> Result<(), String> {
    if cfg!(test) { Ok(()) } else { endpoints.save_space() }
}

/// What to do with the currently selected space after the server answers
/// `GET /api/spaces?include_archived=true`.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum SpaceResolution {
    Keep,
    UpdateAgents(Endpoints),
    Switch(hub::SpaceInfo),
    Clear,
}

pub(super) fn resolve_active_space(current: &Endpoints, has_space: bool, list: &[hub::SpaceInfo]) -> SpaceResolution {
    let mut active = list.iter().filter(|s| s.enabled);
    if let Some(space) = active.clone().find(|s| !current.space.is_empty() && s.id == current.space) {
        let next = current.with_space(space);
        return if next == *current { SpaceResolution::Keep } else { SpaceResolution::UpdateAgents(next) };
    }
    if let Some(first) = active.next() {
        SpaceResolution::Switch(first.clone())
    } else if !current.space.is_empty() || has_space {
        SpaceResolution::Clear
    } else {
        SpaceResolution::Keep
    }
}
