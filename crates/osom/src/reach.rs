//! The window's connection to its gateway: whether it answers, and when it
//! does not, why, in words, with what fixes it. A call that fails (a sync,
//! a read, a message) has the window ask `hub::reach::check` why. While the
//! gateway is down the window asks again, sooner and sooner apart up to a
//! minute, and at once when this device's network changes; once it answers,
//! the window syncs and reads again by itself and says so for a moment.
use super::*;
use crate::connection_settings::device_noun;
use hub::reach::Trouble;
use std::time::Duration;

/// Where the window's gateway stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Reach {
    /// Nothing known to be wrong.
    #[default]
    Up,
    /// A call failed: the window is finding out why.
    Checking,
    /// Why the gateway can't be used, since when (Unix seconds).
    Down { trouble: Trouble, since: i64 },
}

impl Reach {
    /// The trouble, while the gateway is down.
    pub(crate) fn trouble(&self) -> Option<&Trouble> {
        match self {
            Self::Down { trouble, .. } => Some(trouble),
            _ => None,
        }
    }

    /// Whether the window knows, or is finding out, that the gateway can't
    /// be used: what fails meanwhile says nothing of its own.
    pub(crate) fn explains_failures(&self) -> bool {
        match self {
            Self::Up => false,
            Self::Checking => true,
            // The space syncs while only ZeroClaw is down: a sync that fails
            // then is the space's own trouble.
            Self::Down { trouble, .. } => *trouble != Trouble::AgentDown,
        }
    }
}

/// How long the window waits before asking again, after `tries` checks
/// that found the gateway down.
fn backoff(tries: u32) -> Duration {
    Duration::from_secs((2u64 << tries.min(5)).min(60))
}

/// How often, while the gateway is down, the window looks whether this
/// device's network changed.
const LOOK: Duration = Duration::from_secs(2);

/// How long the window says it is back online.
const BACK_FOR: Duration = Duration::from_secs(4);

impl Ui {
    /// Find out whether the gateway answers, without saying so yet: when
    /// the window binds a gateway, or the user asks.
    pub(crate) fn check_reach(self) {
        self.reach_kick.call(());
    }

    /// A call to the gateway failed: say the window is finding out why,
    /// unless it knows already.
    pub(crate) fn suspect(mut self) {
        if *self.reach.peek() == Reach::Up {
            self.reach.set(Reach::Checking);
        }
        self.reach_kick.call(());
    }

    /// Follow the space's sync: a sync that starts failing, or works again,
    /// has the window ask why.
    pub(crate) fn sync_changed(self, before: &hub::Status, now: &hub::Status) {
        if before.offline.is_some() != now.offline.is_some() {
            if now.offline.is_some() { self.suspect() } else { self.check_reach() }
        }
    }

    /// The gateway answers again: sync, read and send what waits.
    fn came_back(mut self, live: &Live) {
        let was_down = self.reach.peek().trouble().is_some();
        self.reach.set(Reach::Up);
        if !was_down {
            return;
        }
        if let Some(space) = live.space.as_ref() {
            space.sync_soon();
        }
        self.refresh_all();
        self.back.set(true);
        let mut back = self.back;
        self.spawn_refresh(async move {
            hub::pause(BACK_FOR).await;
            back.set(false);
        });
    }

    fn went_down(mut self, trouble: Trouble) {
        let since = match &*self.reach.peek() {
            Reach::Down { trouble: was, since } if *was == trouble => *since,
            _ => dates::now(),
        };
        self.back.set(false);
        self.reach.set(Reach::Down { trouble, since });
    }
}

/// Ask whether the gateway answers each time the window is asked to, and,
/// while it is down, again after a while or when the network changes.
pub(crate) async fn follow(mut ui: Ui, mut kicks: watch::Receiver<u64>) {
    let mut tries = 0;
    loop {
        if ui.reach.peek().trouble().is_some() {
            wait_while_down(&mut kicks, backoff(tries)).await;
        } else if kicks.changed().await.is_err() {
            return;
        }
        kicks.borrow_and_update();
        let Some(live) = ui.live().filter(Live::paired) else {
            tries = 0;
            ui.reach.set(Reach::Up);
            continue;
        };
        ui.checking.set(true);
        let trouble = live.zc.trouble().await;
        ui.checking.set(false);
        if !ui.is_current(&live) {
            continue;
        }
        match trouble {
            None => {
                tries = 0;
                ui.came_back(&live);
            }
            Some(trouble) => {
                tries += 1;
                ui.went_down(trouble);
            }
        }
    }
}

/// Wait `wait`, or less: until the window is asked to check, or this
/// device's network changes.
async fn wait_while_down(kicks: &mut watch::Receiver<u64>, wait: Duration) {
    let here = hub::reach::here().await;
    let mut waited = Duration::ZERO;
    while waited < wait {
        hub::pause(LOOK).await;
        waited += LOOK;
        if kicks.has_changed().unwrap_or(true) || hub::reach::here().await != here {
            return;
        }
    }
}

/// What the window says of a trouble.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Words {
    /// What is wrong: "home is asleep or off".
    pub headline: String,
    /// What it means, and what to do.
    pub hint: String,
    /// The one action that fixes it, when Osom can take it.
    pub fix: Option<Fix>,
}

/// An action that fixes a trouble.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fix {
    /// Open Tailscale, to turn it on.
    OpenTailscale,
    /// Pair this device again.
    Pair,
}

impl Fix {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::OpenTailscale => "Open Tailscale",
            Self::Pair => "Pair again",
        }
    }

    pub(crate) fn run(self, ui: Ui) {
        match self {
            #[cfg(target_os = "macos")]
            Self::OpenTailscale => {
                hub::reach::open_tailscale();
            }
            #[cfg(not(target_os = "macos"))]
            Self::OpenTailscale => {}
            Self::Pair => ui.open_connection(),
        }
    }
}

/// What the window knows around a trouble, for its words.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Around {
    /// The gateway's machine, as people call it: `home`.
    pub machine: String,
    /// This device keeps a copy of the space (a Mac, an iPhone).
    pub has_copy: bool,
    /// The space syncs.
    pub space_syncs: bool,
    /// Now, in Unix seconds.
    pub now: i64,
}

/// "This Mac", "This iPhone", "This browser".
fn this_device() -> String {
    let noun = device_noun();
    let mut chars = noun.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// When Tailscale last saw a machine: "3 h ago", "yesterday", "on 24 Nov".
fn seen(now: i64, t: i64) -> String {
    match calendar::ago(now, t).as_str() {
        "now" => "just now".into(),
        "Yesterday" => "yesterday".into(),
        ago if ago.ends_with(" min") || ago.ends_with(" h") => format!("{ago} ago"),
        day => format!("on {day}"),
    }
}

/// What the window says of `trouble`.
pub(crate) fn words(trouble: &Trouble, around: &Around) -> Words {
    let Around { machine, has_copy, space_syncs, now } = around;
    let (device, this) = (device_noun(), this_device());
    let back = if *has_copy {
        "Osom shows its copy of the space, and sends your edits once it's back."
    } else {
        "The space opens again once it's back."
    };
    let (headline, hint, fix) = match trouble {
        Trouble::NoNetwork => (
            format!("{this} is offline"),
            if *has_copy { "Osom shows its copy of the space, and sends your edits once the network is back." } else { "The space opens again once the network is back." }.to_string(),
            None,
        ),
        Trouble::TailscaleOff => (
            format!("Tailscale is off on {device}"),
            format!("Turn it on to reach {machine}."),
            cfg!(target_os = "macos").then_some(Fix::OpenTailscale),
        ),
        Trouble::Away { last_seen } => {
            let when = last_seen.map(|t| format!("Tailscale last saw it {}. ", seen(*now, t))).unwrap_or_default();
            (format!("{machine} is asleep or off"), format!("{when}{back}"), None)
        }
        Trouble::ServerDown => (
            format!("osom-server isn't running on {machine}"),
            format!("Start it there; Osom reconnects by itself. {back}"),
            None,
        ),
        Trouble::NoAnswer => {
            let tailscale = if cfg!(target_os = "ios") { " Is Tailscale on?" } else { "" };
            (
                format!("{machine} isn't answering"),
                format!("It may be asleep, or osom-server may have stopped.{tailscale} {back}"),
                None,
            )
        }
        Trouble::AgentDown => {
            let space = if *space_syncs { " The space still syncs." } else { "" };
            (
                "The agent isn't answering".to_string(),
                format!("ZeroClaw isn't running on {machine}.{space} Messages wait until it's back."),
                None,
            )
        }
        Trouble::Unpaired => (
            format!("{machine} no longer accepts {device}"),
            "Pair it again with a new pairing code from the gateway.".to_string(),
            Some(Fix::Pair),
        ),
        Trouble::Failed(why) => (format!("{machine} answered with an error"), why.clone(), None),
    };
    Words { headline, hint, fix }
}

/// The gateway's machine, as people call it: the first label of its host
/// (an address whole), the page's own in a browser that reaches the
/// gateway at `/_zeroclaw`.
pub(crate) fn machine(gateway: &str) -> String {
    let name = crate::connection_settings::gateway_name(gateway);
    match name.split(' ').next() {
        Some(first) if !first.is_empty() && name != "This server" => first.into(),
        _ => "The gateway".into(),
    }
}

impl Ui {
    /// What the window knows around the current trouble.
    pub(crate) fn around(&self) -> Around {
        let live = self.live();
        let sync = self.sync.read();
        Around {
            machine: live.as_ref().map(|l| machine(&l.endpoints.zeroclaw)).unwrap_or_default(),
            has_copy: !cfg!(target_arch = "wasm32") && live.as_ref().is_some_and(|l| l.space.is_some()) && !sync.never_synced,
            space_syncs: sync.offline.is_none(),
            now: dates::now(),
        }
    }

    /// The words for the current trouble, while the gateway is down.
    pub(crate) fn reach_words(&self) -> Option<Words> {
        let reach = self.reach.read();
        reach.trouble().map(|t| words(t, &self.around()))
    }
}

/// Why the gateway can't be used, what waits for it, and what to do: Try
/// now, and the fix when Osom can take it. Nothing while it answers.
#[component]
pub(crate) fn ReachCard(#[props(default)] id: Option<String>) -> Element {
    let ui = use_context::<Ui>();
    let Some(Words { headline, hint, fix }) = ui.reach_words() else {
        return rsx! {};
    };
    let checking = (ui.checking)();
    let pending = ui.sync.read().pending;
    let dot = if fix == Some(Fix::Pair) { "bg-alert" } else { "bg-warn" };
    rsx! {
        div { id: id.unwrap_or_else(|| "osom-reach".into()), class: "flex flex-col gap-1 text-left", role: "status",
            div { class: "flex items-center gap-2 min-w-0",
                span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full {dot}" }
                span { class: "font-medium text-ink", "{headline}" }
            }
            div { class: "pl-[15px] text-muted text-small", "{hint}" }
            if pending > 0 {
                div { class: "pl-[15px] text-faint text-small",
                    if pending == 1 { "1 edit waits to be sent." } else { "{pending} edits wait to be sent." }
                }
            }
            div { class: "flex flex-wrap gap-2 pl-[15px] mt-1",
                Button { id: "osom-reach-retry", label: "Try now", text: if checking { "Checking…" } else { "Try now" }, icon: Icon::Refresh,
                    disabled: checking, onclick: move |_| ui.check_reach() }
                if let Some(fix) = fix {
                    Button { id: "osom-reach-fix", label: fix.label(), text: fix.label(), variant: Variant::Primary, onclick: move |_| fix.run(ui) }
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::test_support::{serve, window_showing};
    use margin_editor::testing::{has, render, settle, tap, text};
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A gateway whose osom-server answers while `up`; else `tailscale
    /// serve` answers for it, with a 502.
    fn gateway(up: Arc<AtomicBool>) -> crate::test_support::Server {
        serve(move |_, target, _| match target {
            _ if !up.load(Ordering::Relaxed) => ("502 Bad Gateway", ""),
            "/_osom/health" => ("200 OK", "ok"),
            "/api/spaces" => ("200 OK", "[]"),
            _ => ("200 OK", "{}"),
        })
    }

    /// The window bound to the gateway at `url`, with no space of its own,
    /// after a call to it failed with `error`.
    fn failed_call(doc: &mut dioxus_native::DioxusDocument, url: &str, error: &str) {
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            // The window booted from this machine's setup: its sync would
            // tell of another space.
            ui.start_sync.call(None);
            ui.sync.set(hub::Status::default());
            let endpoints = Endpoints::new("", url, "");
            ui.live.set(Some(Live { zc: Arc::new(hub::ZeroClaw::new(url, Some("tok".into()))), space: None, endpoints }));
            ui.error.set(Some(error.into()));
            ui.suspect();
        });
        render(doc);
    }

    fn reach(doc: &dioxus_native::DioxusDocument) -> Reach {
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().reach.peek().clone())
    }

    #[test]
    fn a_gateway_that_stops_answering_is_explained_once_and_the_window_comes_back_by_itself() {
        let up = Arc::new(AtomicBool::new(false));
        let server = gateway(up.clone());
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        let raw = "error sending request for url (http://home.invalid/api/spaces/x/tree)";
        failed_call(&mut doc, &server.url, raw);

        settle(&mut doc, Duration::from_secs(10), |doc| reach(doc).trouble().is_some());
        render(&mut doc);
        assert_eq!(reach(&doc).trouble(), Some(&Trouble::ServerDown));
        let page = text(&doc, "osom-main");
        assert!(!page.contains("error sending request"), "the raw error stays out of the page: {page}");
        assert!(text(&doc, "osom-status-trigger").contains("Offline"));

        // The status menu says why, and what to do.
        tap(&mut doc, "osom-status-trigger");
        let card = text(&doc, "osom-reach");
        assert!(card.contains("osom-server isn't running on 127.0.0.1"), "{card}");
        assert!(text(&doc, "osom-status-gateway").contains("Unreachable"));

        // It answers again: Try now finds it, and the window says so.
        up.store(true, Ordering::Relaxed);
        tap(&mut doc, "osom-reach-retry");
        settle(&mut doc, Duration::from_secs(10), |doc| reach(doc) == Reach::Up);
        render(&mut doc);
        assert!(text(&doc, "osom-status-trigger").contains("Back online"));
        assert!(!has(&doc, "osom-reach"), "nothing left to explain");
    }

    #[test]
    fn a_phone_says_why_on_each_screen_and_more_in_settings() {
        let up = Arc::new(AtomicBool::new(false));
        let server = gateway(up);
        let mut doc = window_showing(Start::new(Some("today"), None, None), (390, 844), Workspace::default());
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().phone.set(true));
        failed_call(&mut doc, &server.url, "error sending request");
        settle(&mut doc, Duration::from_secs(10), |doc| reach(doc).trouble().is_some());
        render(&mut doc);
        let strip = text(&doc, "phone-offline");
        assert!(strip.contains("osom-server isn't running on 127.0.0.1"), "{strip}");
        tap(&mut doc, "phone-offline-details");
        let row = text(&doc, "phone-reach");
        assert!(row.contains("Start it there") && row.contains("Try now"), "{row}");
    }

    fn around() -> Around {
        Around { machine: "home".into(), has_copy: true, space_syncs: true, now: 1_000_000 }
    }

    #[test]
    fn each_trouble_says_what_is_wrong_and_what_to_do() {
        let say = |t: Trouble| words(&t, &around());
        let device = device_noun();
        assert_eq!(say(Trouble::TailscaleOff).headline, format!("Tailscale is off on {device}"));
        assert_eq!(say(Trouble::TailscaleOff).fix, cfg!(target_os = "macos").then_some(Fix::OpenTailscale));
        let away = say(Trouble::Away { last_seen: Some(1_000_000 - 2 * 3600) });
        assert_eq!(away.headline, "home is asleep or off");
        assert!(away.hint.starts_with("Tailscale last saw it 2 h ago. Osom shows its copy"), "{}", away.hint);
        assert_eq!(say(Trouble::ServerDown).headline, "osom-server isn't running on home");
        assert!(say(Trouble::AgentDown).hint.contains("The space still syncs."));
        assert!(!words(&Trouble::AgentDown, &Around { space_syncs: false, ..around() }).hint.contains("still syncs"));
        assert_eq!(say(Trouble::Unpaired).fix, Some(Fix::Pair));
        assert_eq!(say(Trouble::Failed("HTTP 500: boom".into())).hint, "HTTP 500: boom");
        let fresh = words(&Trouble::NoNetwork, &Around { has_copy: false, ..around() });
        assert_eq!(fresh.hint, "The space opens again once the network is back.");
    }

    #[test]
    fn a_machine_last_seen_long_ago_is_named_by_its_day() {
        let now = 1_000_000;
        assert_eq!(seen(now, now - 30), "just now");
        assert_eq!(seen(now, now - 600), "10 min ago");
        assert_eq!(seen(now, now - 30 * 3600), "yesterday");
        assert!(seen(now, now - 5 * 86400).starts_with("on "));
    }

    #[test]
    fn the_window_asks_again_sooner_then_once_a_minute() {
        let waits: Vec<u64> = (0..8).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60, 60]);
    }

    #[test]
    fn a_gateway_is_called_by_its_machine() {
        assert_eq!(machine("https://home.tail0b.ts.net:8444"), "home");
        assert_eq!(machine("http://127.0.0.1:18845"), "127.0.0.1");
        assert_eq!(machine("/_zeroclaw"), "The gateway");
    }
}
