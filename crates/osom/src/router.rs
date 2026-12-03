//! Where the window is, and where it has been. A `Route` is what the middle
//! of the window shows: a place, the tab of a topic, and what is open over
//! it. Every move goes through `Ui::navigate`, which keeps the steps in a
//! `History` that the title bar's back and forward buttons, ⌘[ and ⌘] walk.
//! The window's `place`, `tab` and `pane` only read the current step. On a
//! phone, each tab of the tab bar (`PhoneTab`) keeps steps of its own: the
//! router holds the shown tab's, and parks the others'.
use super::*;

/// What the middle of the window shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Route {
    pub(crate) place: Place,
    pub(crate) tab: Tab,
    pub(crate) pane: Pane,
}

impl Route {
    /// `place` as it opens: a topic on its Overview, nothing over it.
    pub(crate) fn of(place: Place) -> Self {
        Self { place, tab: Tab::Overview, pane: Pane::Tab }
    }

    /// A tab is a topic's: anywhere else it is the Overview, so Today opened
    /// with a tab (`--tab notes`, `?tab=`) is the same step as Today.
    fn settled(mut self) -> Self {
        if !matches!(self.place, Place::Topic(_)) {
            self.tab = Tab::Overview;
        }
        self
    }
}

/// Which way a key or a button moves through the steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Way {
    Back,
    Forward,
}

/// Most steps kept behind the current one.
const DEPTH: usize = 100;

/// The steps the window took: those behind the current one, and those ahead
/// of it after going back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct History {
    back: Vec<Route>,
    current: Route,
    forward: Vec<Route>,
}

impl History {
    pub(crate) fn new(current: Route) -> Self {
        Self { back: Vec::new(), current: current.settled(), forward: Vec::new() }
    }

    pub(crate) fn current(&self) -> &Route {
        &self.current
    }

    /// Move to `route`, a step back returns from. Moving to where the window
    /// is already takes no step. A new step forgets the steps ahead.
    pub(crate) fn push(&mut self, route: Route) -> bool {
        let route = route.settled();
        if route == self.current {
            return false;
        }
        let left = std::mem::replace(&mut self.current, route);
        if kept(&left) {
            self.back.push(left);
        }
        if self.back.len() > DEPTH {
            self.back.remove(0);
        }
        self.forward.clear();
        self.tidy();
        true
    }

    /// Move one step `way`; false when there is none.
    pub(crate) fn step(&mut self, way: Way) -> bool {
        let (from, to) = match way {
            Way::Back => (&mut self.back, &mut self.forward),
            Way::Forward => (&mut self.forward, &mut self.back),
        };
        let Some(route) = from.pop() else { return false };
        let left = std::mem::replace(&mut self.current, route);
        if kept(&left) {
            to.push(left);
        }
        self.tidy();
        true
    }

    /// The step `back` would return to.
    pub(crate) fn previous(&self) -> Option<&Route> {
        self.back.last()
    }

    pub(crate) fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Drop the steps `keep` refuses (a topic gone from the space); false
    /// when every step stays.
    pub(crate) fn retain(&mut self, keep: impl Fn(&Route) -> bool) -> bool {
        let before = self.back.len() + self.forward.len();
        self.back.retain(&keep);
        self.forward.retain(&keep);
        self.tidy();
        self.back.len() + self.forward.len() != before
    }

    /// Forget every step but the current one.
    pub(crate) fn forget(&mut self) {
        self.back.clear();
        self.forward.clear();
    }

    /// Merge the steps that dropping others (a new note left, a topic gone)
    /// put side by side, so each step back or forward changes the window.
    fn tidy(&mut self) {
        self.back.dedup();
        self.forward.dedup();
        while self.back.last() == Some(&self.current) {
            self.back.pop();
        }
        while self.forward.last() == Some(&self.current) {
            self.forward.pop();
        }
    }
}

/// Whether a step left stays one to return to. A new note does not: going
/// back to it would start another, and its first save already put it in the
/// topic's Notes.
fn kept(route: &Route) -> bool {
    !matches!(route.pane, Pane::NewNote(..))
}

/// A tab of the phone's tab bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PhoneTab {
    #[default]
    Today,
    Topics,
    Chat,
}

impl PhoneTab {
    pub(crate) const ALL: [Self; 3] = [Self::Today, Self::Topics, Self::Chat];

    fn index(self) -> usize {
        self as usize
    }

    /// The tab's first screen.
    pub(crate) fn root(self) -> Route {
        Route::of(match self {
            Self::Today => Place::Today,
            Self::Topics => Place::Topics,
            Self::Chat => Place::Chats,
        })
    }

    /// The steps the tab opens with: Chat opens on the general
    /// conversation, with the list of every conversation behind it.
    fn start(self) -> History {
        let mut steps = History::new(self.root());
        if self == Self::Chat {
            steps.push(Route { pane: Pane::Chat(model::GENERAL_CHAT.into()), ..self.root() });
        }
        steps
    }

    /// The tab a step belongs to.
    pub(crate) fn of(route: &Route) -> Self {
        match route.place {
            Place::Today | Place::Dashboard => Self::Today,
            Place::Chats => Self::Chat,
            Place::Topics | Place::Inbox | Place::Topic(_) => Self::Topics,
        }
    }
}

/// The phone's tab shown, and the steps of the others.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tabs {
    shown: PhoneTab,
    parked: [Option<History>; 3],
}

/// Where the window was in a space: its steps, and a phone's tabs.
#[derive(Clone, Debug)]
pub(crate) struct Steps {
    history: History,
    tabs: Tabs,
}

/// The window's history and the current step's parts, which only `Ui`'s
/// navigation writes. The parts are signals of their own, so that a view
/// reading the place does not render again when only the tab changes.
#[derive(Clone, Copy)]
pub(crate) struct Router {
    history: Signal<History>,
    tabs: Signal<Tabs>,
    /// Which way the last move went: a phone slides the screen in from that
    /// side. A tab switched or a fresh start has none.
    motion: Signal<Option<Way>>,
    place: Signal<Place>,
    tab: Signal<Tab>,
    pane: Signal<Pane>,
}

impl Router {
    /// The window's router, at `start`, and read-only views of its parts.
    pub(crate) fn use_new(start: Route) -> (Self, ReadSignal<Place>, ReadSignal<Tab>, ReadSignal<Pane>) {
        let start = start.settled();
        let router = Self {
            place: use_signal(|| start.place.clone()),
            tab: use_signal(|| start.tab),
            pane: use_signal(|| start.pane.clone()),
            history: use_signal(|| History::new(start)),
            tabs: use_signal(Tabs::default),
            motion: use_signal(|| None),
        };
        let readers = use_hook(|| (ReadSignal::new(router.place), ReadSignal::new(router.tab), ReadSignal::new(router.pane)));
        (router, readers.0, readers.1, readers.2)
    }

    /// Show the history's current step, writing only the parts that change.
    fn show(mut self) {
        let route = self.history.peek().current().clone();
        if *self.place.peek() != route.place {
            self.place.set(route.place);
        }
        if *self.tab.peek() != route.tab {
            self.tab.set(route.tab);
        }
        if *self.pane.peek() != route.pane {
            self.pane.set(route.pane);
        }
    }
}

impl Ui {
    /// Where the window is.
    pub(crate) fn route(&self) -> Route {
        self.router.history.peek().current().clone()
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.router.history.read().can_go_back()
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        self.router.history.read().can_go_forward()
    }

    /// The step the back button returns to.
    pub(crate) fn previous_route(&self) -> Option<Route> {
        self.router.history.read().previous().cloned()
    }

    /// Which way the last move went (`Router::motion`).
    pub(crate) fn motion(&self) -> Option<Way> {
        *self.router.motion.read()
    }

    /// The phone's tab shown.
    pub(crate) fn phone_tab(&self) -> PhoneTab {
        self.router.tabs.read().shown
    }

    /// Show a tab of the phone's tab bar at the step it was left on. The tab
    /// already shown goes back to its first screen.
    pub(crate) fn select_tab(mut self, tab: PhoneTab) {
        margin_runtime::haptic::play(margin_runtime::haptic::Haptic::Selection);
        let from = self.route();
        let shown = self.router.tabs.peek().shown;
        let steps = if tab == shown {
            tab.start()
        } else {
            let mut tabs = self.router.tabs.write();
            tabs.parked[shown.index()] = Some(self.router.history.peek().clone());
            tabs.shown = tab;
            tabs.parked[tab.index()].take().unwrap_or_else(|| tab.start())
        };
        self.router.history.set(steps);
        self.router.motion.set(None);
        self.arrive(&from);
    }

    /// Show `route`, a step the back button returns from.
    pub(crate) fn navigate(mut self, route: Route) {
        self.show_workspace();
        let from = self.route();
        if self.router.history.write().push(route) {
            self.router.motion.set(Some(Way::Forward));
            self.arrive(&from);
        }
    }

    /// Move one step back or forward.
    pub(crate) fn step(mut self, way: Way) {
        let from = self.route();
        if self.router.history.write().step(way) {
            self.router.motion.set(Some(way));
            self.show_workspace();
            self.arrive(&from);
        }
    }

    /// Return to the step before.
    pub(crate) fn back(self) {
        self.step(Way::Back);
    }

    /// Go again to the step the back button left.
    pub(crate) fn forward(self) {
        self.step(Way::Forward);
    }

    /// Close the page or conversation open over the place: back to the step
    /// under it when the window came from there, else to the place's tab.
    pub(crate) fn close_pane(self) {
        let route = self.route();
        let under = Route { pane: Pane::Tab, ..route };
        if self.router.history.peek().previous() == Some(&under) {
            self.back();
        } else {
            self.navigate(under);
        }
    }

    /// Show `place` with no step behind it: the steps of another space lead
    /// nowhere.
    pub(crate) fn start_over(mut self, place: Place) {
        let from = self.route();
        let route = Route::of(place);
        // A phone's tabs start afresh too, on the tab the place belongs to.
        self.router.tabs.set(Tabs { shown: PhoneTab::of(&route), parked: Default::default() });
        self.router.history.set(History::new(route));
        self.router.motion.set(None);
        self.show_workspace();
        self.arrive(&from);
    }

    /// Where the window is in the space shown, to return to (`parked`).
    pub(crate) fn steps(&self) -> Steps {
        Steps { history: self.router.history.peek().clone(), tabs: self.router.tabs.peek().clone() }
    }

    /// Be where `steps` left the window, in the space shown again.
    pub(crate) fn return_to(mut self, steps: Steps) {
        let from = self.route();
        self.router.history.set(steps.history);
        self.router.tabs.set(steps.tabs);
        self.router.motion.set(None);
        self.show_workspace();
        self.arrive(&from);
    }

    /// Start in a space the window has not shown yet: on a phone, on the
    /// tab shown, at its first screen (Chat on the general conversation);
    /// elsewhere, at Today.
    pub(crate) fn start_afresh(mut self) {
        if !*self.phone.peek() {
            self.start_over(Place::Today);
            return;
        }
        let from = self.route();
        let tab = self.router.tabs.peek().shown;
        self.router.tabs.set(Tabs { shown: tab, parked: Default::default() });
        self.router.history.set(tab.start());
        self.router.motion.set(None);
        self.show_workspace();
        self.arrive(&from);
    }

    /// Show `route` in place of the current step, adding none: a new note
    /// written as its pane closed opens as its page.
    pub(crate) fn replace(mut self, route: Route) {
        let from = self.route();
        self.router.history.write().current = route;
        self.arrive(&from);
    }

    /// Forget the steps behind and ahead, staying where the window is, and
    /// those a phone's other tabs kept.
    pub(crate) fn forget_steps(mut self) {
        self.router.history.write().forget();
        let shown = PhoneTab::of(&self.route());
        self.router.tabs.set(Tabs { shown, parked: Default::default() });
    }

    /// On a phone, the page a move shows takes the screen.
    fn show_workspace(mut self) {
        if *self.column.peek() != Column::Workspace {
            self.column.set(Column::Workspace);
        }
    }

    /// What the window does on arriving at the current step from `from`:
    /// at another topic, its chat follows it and the sidebar shows it.
    fn arrive(mut self, from: &Route) {
        self.router.show();
        let to = self.route();
        if to.place != from.place {
            self.filter.set(None);
            if let Place::Topic(id) = &to.place {
                self.chat_scope.set(ChatScope::Context);
                self.unfold_ancestors(id);
            }
        }
        if to.place == Place::Today && to.pane == Pane::Tab && *from != to {
            self.refresh.call(());
        }
    }
}

/// Each time the space is read, forget the steps to topics it no longer
/// has, so that the back and forward buttons only offer steps that lead
/// somewhere.
pub(crate) fn use_forget_gone_topics(ui: Ui) {
    use_effect(move || {
        let ws = ui.ws.read();
        let Some(ws) = ws.as_ref() else { return };
        let keep = |r: &Route| match &r.place {
            Place::Topic(id) => ws.find(id).is_some(),
            Place::Today | Place::Inbox | Place::Topics | Place::Chats | Place::Dashboard => true,
        };
        let mut history = ui.router.history;
        // Most reloads lose no topic: look before copying the steps.
        // A step behind or ahead at a gone topic (the one shown says it is gone).
        let lost = |h: &History| !h.back.iter().chain(h.forward.iter()).all(keep);
        if lost(&history.peek()) {
            let mut next = history.peek().clone();
            next.retain(keep);
            history.set(next);
        }
        // A phone's other tabs keep steps too; one at a gone topic starts afresh.
        let mut tabs = ui.router.tabs;
        let stale = |h: &History| lost(h) || !keep(&h.current);
        if tabs.peek().parked.iter().flatten().any(|h| stale(h)) {
            let mut next = tabs.peek().clone();
            for (i, parked) in next.parked.iter_mut().enumerate() {
                if let Some(h) = parked.as_mut()
                    && stale(h)
                {
                    if keep(&h.current) {
                        h.retain(keep);
                    } else {
                        *parked = Some(PhoneTab::ALL[i].start());
                    }
                }
            }
            tabs.set(next);
        }
    });
}

/// The phone's tabs follow the window becoming a phone's and back. On a
/// phone, the steps so far become the tab's the current one belongs to,
/// from its first screen; the other tabs start afresh. Leaving it, a phone's
/// list (Topics, Chats) gives way to Today.
pub(crate) fn use_phone_tabs(mut ui: Ui) {
    let mut was_phone = use_signal(|| false);
    use_effect(move || {
        let phone = (ui.phone)();
        if phone == *was_phone.peek() {
            return;
        }
        was_phone.set(phone);
        let route = ui.route();
        if phone {
            let tab = PhoneTab::of(&route);
            let mut steps = History::new(tab.root());
            steps.push(route);
            ui.router.history.set(steps);
            ui.router.tabs.set(Tabs { shown: tab, parked: Default::default() });
            ui.router.show();
        } else if matches!(route.place, Place::Topics | Place::Chats) {
            ui.start_over(Place::Today);
        }
    });
}

/// In a browser, its own back (its button, ⌘[, a phone's swipe from the
/// edge) goes back a step in the window while there is one.
pub(crate) fn use_browser_back(ui: Ui) {
    margin_runtime::back::use_browser_back(use_callback(move |()| {
        let can = ui.router.history.peek().can_go_back();
        if can {
            ui.back();
        }
        can
    }));
}

/// ⌘[ and ⌘] (Ctrl elsewhere): the bracket as typed, with whatever Shift or
/// Option the layout needs for it (⌥⇧5 on a French Mac), or the key where a
/// US layout has it.
pub(crate) fn history_key(e: &KeyboardEvent) -> Option<Way> {
    let mods = e.modifiers();
    if e.is_composing() || !mods.intersects(Modifiers::META | Modifiers::CONTROL) {
        return None;
    }
    match e.key() {
        Key::Character(k) if k == "[" => return Some(Way::Back),
        Key::Character(k) if k == "]" => return Some(Way::Forward),
        _ => {}
    }
    if mods.shift() || mods.alt() {
        return None;
    }
    match e.code() {
        Code::BracketLeft => Some(Way::Back),
        Code::BracketRight => Some(Way::Forward),
        _ => None,
    }
}

/// Keeps ⌘[ and ⌘] in a page being edited: a key meant for the text must
/// not take the window to another step, leaving the text unsaved.
pub(crate) fn keep_history_keys(e: KeyboardEvent) {
    if history_key(&e).is_some() {
        e.stop_propagation();
    }
}

/// The title bar's back and forward buttons.
#[component]
pub(crate) fn HistoryButtons() -> Element {
    let ui = use_context::<Ui>();
    let (back, forward) = if cfg!(target_arch = "wasm32") { ("Back", "Forward") } else { ("Back (⌘[)", "Forward (⌘])") };
    rsx! {
        Button { id: "osom-back", label: "Back", icon: Icon::ChevronLeft, variant: Variant::Icon,
            disabled: !ui.can_go_back(), tip: Some(back.to_string()), onclick: move |_| ui.back() }
        Button { id: "osom-forward", label: "Forward", icon: Icon::ChevronRight, variant: Variant::Icon,
            disabled: !ui.can_go_forward(), tip: Some(forward.to_string()), onclick: move |_| ui.forward() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topic(id: &str) -> Route {
        Route::of(Place::Topic(id.into()))
    }

    #[test]
    fn back_and_forward_walk_the_steps_and_a_new_step_forgets_those_ahead() {
        let mut h = History::new(Route::of(Place::Today));
        assert!(!h.can_go_back() && !h.can_go_forward());
        assert!(h.push(topic("car")));
        assert!(!h.push(topic("car")), "where the window is already is no step");
        let doc = Route { pane: Pane::Doc("car/log.md".into()), ..topic("car") };
        assert!(h.push(doc.clone()));

        assert!(h.step(Way::Back));
        assert_eq!(h.current(), &topic("car"));
        assert!(h.step(Way::Back));
        assert_eq!(h.current(), &Route::of(Place::Today));
        assert!(!h.step(Way::Back), "nothing before the first step");
        assert!(h.step(Way::Forward));
        assert!(h.step(Way::Forward));
        assert_eq!(h.current(), &doc);
        assert!(!h.step(Way::Forward));

        assert!(h.step(Way::Back));
        assert!(h.push(topic("house")));
        assert!(!h.can_go_forward(), "a new step forgets the steps ahead");
        assert_eq!(h.previous(), Some(&topic("car")));
    }

    #[test]
    fn a_new_note_left_is_no_step_to_return_to() {
        let mut h = History::new(topic("car"));
        h.push(Route { pane: Pane::NewNote("car".into(), 1), ..topic("car") });
        h.push(Route { tab: Tab::Notes, ..topic("car") });
        assert!(h.step(Way::Back));
        assert_eq!(h.current(), &topic("car"), "back skips the note");
        assert!(h.step(Way::Forward));
        assert_eq!(h.current().tab, Tab::Notes);

        h.push(Route { pane: Pane::NewNote("car".into(), 2), ..topic("car") });
        assert!(h.step(Way::Back));
        assert!(!h.can_go_forward(), "forward does not start the note again");
    }

    #[test]
    fn steps_left_side_by_side_merge() {
        // A topic's Notes, a new note over them, then the Notes again.
        let notes = Route { tab: Tab::Notes, ..topic("car") };
        let mut h = History::new(Route::of(Place::Today));
        h.push(notes.clone());
        h.push(Route { pane: Pane::NewNote("car".into(), 1), ..notes.clone() });
        h.push(notes);
        assert_eq!(h.previous(), Some(&Route::of(Place::Today)), "no step back to the same tab");

        // Today, car, Today, house without car: Today once behind house.
        let mut h = History::new(Route::of(Place::Today));
        h.push(topic("car"));
        h.push(Route::of(Place::Today));
        h.push(topic("house"));
        assert!(h.retain(|r| r.place != Place::Topic("car".into())));
        assert!(h.step(Way::Back));
        assert!(!h.can_go_back(), "Today once");
        assert!(!h.retain(|_| true), "nothing dropped");
    }

    #[test]
    fn a_tab_is_a_topics_own() {
        let mut h = History::new(Route { tab: Tab::Notes, ..Route::of(Place::Today) });
        assert_eq!(h.current(), &Route::of(Place::Today));
        assert!(!h.push(Route { tab: Tab::Questions, ..Route::of(Place::Today) }), "the same Today");
        assert!(h.push(Route { tab: Tab::Notes, ..topic("car") }));
        assert_eq!(h.current().tab, Tab::Notes);
    }

    #[test]
    fn history_keeps_its_last_hundred_steps() {
        let mut h = History::new(Route::of(Place::Today));
        for i in 0..150 {
            h.push(topic(&i.to_string()));
        }
        let mut steps = 0;
        while h.step(Way::Back) {
            steps += 1;
        }
        assert_eq!(steps, DEPTH);
        assert_eq!(h.current(), &topic("49"));
    }

    #[test]
    fn retain_drops_steps_on_both_sides() {
        let mut h = History::new(topic("gone"));
        h.push(Route::of(Place::Today));
        h.push(topic("gone"));
        h.push(Route::of(Place::Inbox));
        h.step(Way::Back);
        // Behind: gone, Today. Ahead: Inbox.
        h.retain(|r| r.place != Place::Topic("gone".into()));
        assert_eq!(h.current(), &topic("gone"), "the current step stays");
        assert!(h.step(Way::Back));
        assert_eq!(h.current(), &Route::of(Place::Today));
        assert!(!h.can_go_back());
        assert!(h.step(Way::Forward));
        assert!(h.step(Way::Forward), "Inbox is still ahead");
        assert_eq!(h.current(), &Route::of(Place::Inbox));
    }
}
