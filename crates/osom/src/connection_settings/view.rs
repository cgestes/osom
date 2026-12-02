//! What the connection settings show, derived once from their state. The
//! Mac's dialog draws it (`desk.rs`), and so does a phone's sheet
//! (`phone/connection.rs`): each says the same thing in its own form.
use super::*;

/// What the connection settings show.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ConnectionData {
    /// What the last action did: saved a gateway, unpaired, forgot one.
    pub(crate) notice: Option<(String, Tone)>,
    pub(crate) gateway: GatewayCard,
    pub(crate) tailnet: TailnetList,
    pub(crate) used_before: Vec<UsedGateway>,
}

/// What the connection settings do, for either form to call.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ConnectionActions {
    /// Check that an address answers as a gateway.
    pub(crate) test: Callback<String>,
    /// Put text on the clipboard; whether it could.
    pub(crate) copy: Callback<String, bool>,
    /// Forget this device's pairing with the gateway in use.
    pub(crate) unpair: Callback<()>,
    pub(crate) rescan: Callback<()>,
    /// Use a gateway the tailnet search found.
    pub(crate) select: Callback<String>,
    /// Switch to a gateway used before.
    pub(crate) switch: Callback<String>,
    pub(crate) forget: Callback<String>,
}

impl ConnectionActions {
    /// Do what a tailnet row offers.
    pub(crate) fn row(&self, action: &RowAction) {
        match action {
            RowAction::InUse { .. } => {}
            RowAction::Use { url, .. } | RowAction::UseSite { url } => self.select.call(url.clone()),
            RowAction::Open { url } => {
                #[cfg(target_arch = "wasm32")]
                let _ = hub::navigate_to_url(url);
                #[cfg(not(target_arch = "wasm32"))]
                let _ = url;
            }
        }
    }
}

/// Whether this device has a gateway, and is paired with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Link {
    NotSet,
    NotPaired,
    Paired,
}

impl Link {
    pub(crate) fn of(live: Option<&Live>) -> Self {
        match live {
            None => Self::NotSet,
            Some(l) if l.paired() => Self::Paired,
            Some(_) => Self::NotPaired,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::NotSet => "Not set",
            Self::NotPaired => "Not paired",
            Self::Paired => "Paired",
        }
    }

    pub(crate) fn tone(self) -> Tone {
        match self {
            Self::NotSet => Tone::Warn,
            Self::NotPaired => Tone::Alert,
            Self::Paired => Tone::Ok,
        }
    }
}

/// The gateway in use.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GatewayCard {
    pub(crate) link: Link,
    /// The name it gave when tested, else one from its address.
    pub(crate) name: String,
    /// Its address; empty with none.
    pub(crate) url: String,
    /// The line under its name: its address or, with none, what to do.
    pub(crate) line: String,
    /// The gateway's spaces this device knows of, once paired: `2 spaces`.
    pub(crate) spaces: Option<String>,
    /// In a browser, the gateway of the site serving the page.
    pub(crate) site: bool,
    pub(crate) checking: bool,
    /// The last test reached it: its name and how long it took.
    pub(crate) reachable: Option<String>,
    pub(crate) latency_ms: Option<u64>,
    /// Why the last test did not reach it.
    pub(crate) error: Option<String>,
}

impl GatewayCard {
    /// `spaces`: how many of the gateway's spaces are on.
    pub(super) fn of(live: Option<&Live>, spaces: usize, verify: &VerifyState) -> Self {
        let link = Link::of(live);
        let url = live.map(|l| l.endpoints.zeroclaw.clone()).unwrap_or_default();
        let verified = match verify {
            VerifyState::Ok(info) => Some(info),
            _ => None,
        };
        Self {
            link,
            name: display_gateway_name(&url, verified),
            line: display_gateway_url(&url),
            spaces: (link == Link::Paired && spaces > 0).then(|| plural(spaces, "space", "spaces")),
            site: cfg!(target_arch = "wasm32") && url.starts_with('/'),
            checking: *verify == VerifyState::Checking,
            reachable: verified.map(|info| match info.latency_ms {
                Some(ms) => format!("Reachable · {} ({ms} ms)", info.name),
                None => format!("Reachable · {}", info.name),
            }),
            latency_ms: verified.and_then(|info| info.latency_ms),
            error: match verify {
                VerifyState::Err(why) => Some(why.clone()),
                _ => None,
            },
            url,
        }
    }

    /// Its address can be copied: the site's own gateway has only a path.
    pub(crate) fn copyable(&self) -> bool {
        self.link != Link::NotSet && !self.url.starts_with('/')
    }

    pub(crate) fn unpair_label() -> String {
        format!("Unpair {}", device_noun())
    }

    /// What Unpair asks before it forgets the pairing.
    pub(crate) fn unpair_question(&self) -> String {
        let device = device_noun();
        format!("Unpair {device} from {}? Connecting again takes a new pairing code. Offline copies stay on {device}.", self.name)
    }
}

fn display_gateway_name(active_url: &str, verified: Option<&DiscoveredGateway>) -> String {
    if let Some(v) = verified
        && !v.name.trim().is_empty()
    {
        return v.name.clone();
    }
    if active_url.is_empty() {
        return "Not connected".into();
    }
    gateway_name(active_url)
}

fn display_gateway_url(active_url: &str) -> String {
    if active_url.is_empty() {
        return "Choose a gateway on Tailscale or enter a URL below.".into();
    }
    if active_url.starts_with('/') {
        #[cfg(target_arch = "wasm32")]
        if let Some(h) = hub::browser_origin_host() {
            return format!("{h} ({active_url})");
        }
    }
    active_url.to_owned()
}

/// The gateways on the tailnet: what the search found and what it says.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TailnetList {
    pub(crate) searching: bool,
    /// How the search went, in a word or two: `2 found`, `Tailscale off`.
    pub(crate) badge: (String, Tone),
    /// Why there are no rows, or none yet.
    pub(crate) note: Option<TailnetNote>,
    /// The gateways that answered; in a browser that uses another gateway,
    /// the site's own first.
    pub(crate) rows: Vec<TailnetRow>,
    /// The search goes on under the rows listed.
    pub(crate) more_coming: bool,
    /// Every address the search tried, and what it said.
    pub(crate) checked: Vec<hub::discovery::Checked>,
}

/// The line under the rows while the search goes on.
pub(crate) const MORE_COMING: &str = "Checking the other online peers on Tailscale…";

impl TailnetList {
    pub(crate) const TITLE: &str = if cfg!(target_arch = "wasm32") { "Other gateways on your tailnet" } else { "Available on Tailscale" };
    pub(crate) const RESCAN_LABEL: &str = if cfg!(target_arch = "wasm32") { "Check tailnet" } else { "Find on Tailscale" };

    /// `found`: the tailnet's gateways found so far (`found`); `paired`:
    /// whether this device is paired with the gateway in use.
    pub(super) fn of(scan: &ScanState, found: &[DiscoveredGateway], paired: bool) -> Self {
        let searching = *scan == ScanState::Scanning;
        let searches = hub::discovery::searches_tailnet(paired);
        let tailnet_searching = searching && searches;
        let site = match scan {
            ScanState::Done(d) => d.site.as_ref(),
            ScanState::Scanning | ScanState::Idle => None,
        };
        let rows: Vec<TailnetRow> = site.into_iter().chain(found).map(|gw| TailnetRow::of(gw, paired)).collect();
        let note = match scan {
            _ if !searches => Some(TailnetNote::PairToSearch),
            ScanState::Done(d) if found.is_empty() => Some(d.message.clone().map_or(TailnetNote::NoneFound, TailnetNote::Said)),
            _ if tailnet_searching && rows.is_empty() => Some(TailnetNote::Searching),
            ScanState::Idle if rows.is_empty() => Some(TailnetNote::NotSearched),
            _ => None,
        };
        let checked = match scan {
            ScanState::Done(d) if searches => d.checked.clone(),
            _ => Vec::new(),
        };
        Self { searching, badge: scan_badge(scan, found.len()), note, more_coming: tailnet_searching && !rows.is_empty(), rows, checked }
    }
}

/// The tailnet's gateways found so far. A browser shows the one it uses only
/// as its gateway, not among the others.
pub(super) fn found(scan: &ScanState, streamed: &[DiscoveredGateway]) -> Vec<DiscoveredGateway> {
    let rows = match scan {
        ScanState::Done(d) => &d.gateways[..],
        ScanState::Scanning | ScanState::Idle => streamed,
    };
    rows.iter().filter(|g| !cfg!(target_arch = "wasm32") || !g.in_use).cloned().collect()
}

fn scan_badge(scan: &ScanState, count: usize) -> (String, Tone) {
    match scan {
        ScanState::Scanning => ("Scanning…".into(), Tone::Accent),
        ScanState::Done(d) => match d.state {
            TailscaleState::Stopped => ("Tailscale off".into(), Tone::Warn),
            TailscaleState::Unavailable if count == 0 => ("Unavailable".into(), Tone::Warn),
            _ => (format!("{count} found"), Tone::Neutral),
        },
        ScanState::Idle => (if cfg!(target_arch = "wasm32") { "Tailnet" } else { "Not scanned" }.into(), Tone::Neutral),
    }
}

/// Why the tailnet's list has no rows, or none yet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TailnetNote {
    /// A browser searches the tailnet through its gateway, once paired.
    PairToSearch,
    NotSearched,
    Searching,
    /// The search said why it found none: Tailscale is off, say.
    Said(String),
    NoneFound,
}

impl TailnetNote {
    pub(crate) fn text(&self) -> String {
        match self {
            Self::PairToSearch => "Pair this browser above to discover other Osom gateways on your tailnet.".into(),
            Self::NotSearched => "Rescan to look for Osom gateways on your tailnet.".into(),
            Self::Searching => "Scanning Tailscale peers and services…".into(),
            Self::Said(why) => why.clone(),
            // Where the search looked.
            Self::NoneFound if cfg!(target_arch = "wasm32") => "No other Osom gateways answered on this tailnet.".into(),
            Self::NoneFound if cfg!(target_os = "ios") => {
                "No Osom gateway answered at the known Tailscale addresses. Checks osom in MagicDNS, cached tailnet peers, and Mac install hosts.".into()
            }
            Self::NoneFound => "No Osom gateway answered on this tailnet.".into(),
        }
    }
}

/// A gateway the tailnet search found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TailnetRow {
    /// The address it answered at.
    pub(crate) url: String,
    pub(crate) name: String,
    /// Its address as shown: the site's own by its host.
    pub(crate) address: String,
    pub(crate) os: Option<String>,
    pub(crate) latency_ms: Option<u64>,
    /// Other addresses the same server answered at.
    pub(crate) also: Vec<String>,
    pub(crate) paired: bool,
    /// In use, paired, or waiting to be (a browser pairs with its own only).
    pub(crate) state: Option<(&'static str, Tone)>,
    /// A Tailscale Service, or the site serving the page.
    pub(crate) kind: Option<&'static str>,
    pub(crate) action: RowAction,
}

impl TailnetRow {
    fn of(gw: &DiscoveredGateway, active_paired: bool) -> Self {
        let state = if gw.in_use {
            Some(("In use", Tone::Ok))
        } else if gw.paired {
            Some(("Paired", Tone::Neutral))
        } else if cfg!(target_arch = "wasm32") {
            None
        } else {
            Some(("Needs pairing", Tone::Warn))
        };
        Self {
            url: gw.url.clone(),
            name: gw.name.clone(),
            address: if gw.kind == GatewayKind::Site { gateway_display_host(&gw.url) } else { gw.url.clone() },
            os: gw.os.clone(),
            latency_ms: gw.latency_ms,
            also: gw.also.clone(),
            paired: gw.paired,
            state,
            kind: kind_label(gw.kind),
            action: RowAction::of(gw, active_paired),
        }
    }

    /// Its address, system and time to answer, on one line.
    pub(crate) fn detail(&self) -> String {
        [Some(self.address.clone()), self.os.clone(), self.latency_ms.map(|ms| format!("{ms} ms"))]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

pub(super) fn kind_label(kind: GatewayKind) -> Option<&'static str> {
    match kind {
        GatewayKind::Service => Some("Tailscale Service"),
        GatewayKind::Site => Some("This site"),
        GatewayKind::Host | GatewayKind::Saved => None,
    }
}

/// What choosing a tailnet's gateway does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RowAction {
    /// Nothing: it is the gateway in use, `paired` or not.
    InUse { paired: bool },
    /// Switch to it when `paired`; else connect, which asks for its code.
    Use { url: String, paired: bool },
    /// In a browser, go back to the gateway of the site serving the page.
    UseSite { url: String },
    /// In a browser, open another gateway in its own site.
    Open { url: String },
}

impl RowAction {
    fn of(gw: &DiscoveredGateway, active_paired: bool) -> Self {
        let url = gw.url.clone();
        if cfg!(target_arch = "wasm32") {
            return if gw.kind == GatewayKind::Site { Self::UseSite { url } } else { Self::Open { url } };
        }
        if gw.in_use { Self::InUse { paired: active_paired } } else { Self::Use { url, paired: gw.paired } }
    }
}

/// What a button that uses a gateway says: Switch once paired with it, else
/// Connect, which asks for its pairing code first.
pub(crate) fn use_verb(paired: bool) -> &'static str {
    if paired { "Switch" } else { "Connect" }
}

/// A gateway this device paired with before, that it does not use now and
/// that did not answer the search. Switching to it opens its offline
/// copies; they sync once it answers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UsedGateway {
    pub(crate) url: String,
    pub(crate) name: String,
    pub(crate) paired: bool,
    /// The search has run, and it did not answer.
    pub(crate) silent: bool,
}

impl UsedGateway {
    /// The gateways in `known` but neither `current` nor among those that
    /// `answered`. `paired` says whether the device still has a gateway's
    /// pairing.
    pub(super) fn list(
        known: &[String],
        current: Option<&Endpoints>,
        answered: &[DiscoveredGateway],
        scanned: bool,
        paired: impl Fn(&str) -> bool,
    ) -> Vec<Self> {
        known
            .iter()
            .filter(|url| !current.is_some_and(|e| e.uses_gateway(url)))
            .filter(|url| !answered.iter().any(at(url)))
            .map(|url| Self { url: url.clone(), name: gateway_name(url), paired: paired(url), silent: scanned })
            .collect()
    }

    /// Paired, not answering, in one line.
    pub(crate) fn state(&self) -> String {
        let said = [self.paired.then_some("Paired"), self.silent.then_some("not answering")].into_iter().flatten().collect::<Vec<_>>();
        capitalize(&said.join(" · "))
    }

    /// What Forget asks before it forgets the pairing.
    pub(crate) fn forget_question(&self) -> String {
        format!("Forget {}? This removes its pairing from {}. Its offline copies stay.", self.name, device_noun())
    }
}

/// Whether a row is the gateway at `url`, at any of its addresses.
fn at(url: &str) -> impl Fn(&DiscoveredGateway) -> bool {
    let wanted = Endpoints::new("", url, "");
    move |gw| gw.urls().any(|address| wanted.uses_gateway(address))
}

pub(super) fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gateway(url: &str, paired: bool) -> DiscoveredGateway {
        DiscoveredGateway {
            url: url.into(),
            name: host(url),
            kind: GatewayKind::Host,
            os: Some("linux".into()),
            latency_ms: Some(12),
            paired,
            is_self: false,
            server_id: None,
            also: Vec::new(),
            in_use: false,
        }
    }

    fn done(gateways: Vec<DiscoveredGateway>, message: Option<&str>) -> ScanState {
        ScanState::Done(TailnetDiscovery { gateways, message: message.map(Into::into), ..Default::default() })
    }

    #[test]
    fn with_no_gateway_the_card_says_what_to_do() {
        let card = GatewayCard::of(None, 3, &VerifyState::Idle);
        assert_eq!((card.link, card.name.as_str()), (Link::NotSet, "Not connected"));
        assert!(card.line.starts_with("Choose a gateway"));
        assert_eq!(card.spaces, None, "no spaces without a gateway");
        assert!(!card.copyable());
    }

    #[test]
    fn an_unverified_gateway_is_named_by_its_machine_or_its_whole_address() {
        assert_eq!(display_gateway_name("https://box.tail0.ts.net:8444", None), "box :8444");
        assert_eq!(display_gateway_name("http://127.0.0.1:18845", None), "127.0.0.1 :18845");
        // The name in Used before and the status menu.
        assert_eq!(gateway_name("http://127.0.0.1:18845"), "127.0.0.1 :18845");
    }

    #[test]
    fn a_tested_gateway_says_how_it_answered() {
        let reached = VerifyState::Ok(DiscoveredGateway { name: "box".into(), ..gateway("https://box.tail0.ts.net:8444", true) });
        let card = GatewayCard::of(None, 0, &reached);
        assert_eq!(card.reachable.as_deref(), Some("Reachable · box (12 ms)"));
        assert_eq!((card.name.as_str(), card.latency_ms), ("box", Some(12)));
        let failed = GatewayCard::of(None, 0, &VerifyState::Err("No answer".into()));
        assert_eq!((failed.reachable, failed.error.as_deref()), (None, Some("No answer")));
        assert!(GatewayCard::of(None, 0, &VerifyState::Checking).checking);
    }

    #[test]
    fn the_tailnet_says_why_it_lists_no_gateway() {
        assert_eq!(TailnetList::of(&ScanState::Idle, &[], true).note, Some(TailnetNote::NotSearched));
        let searching = TailnetList::of(&ScanState::Scanning, &[], true);
        assert_eq!(searching.note, Some(TailnetNote::Searching));
        assert!(searching.searching && !searching.more_coming);
        assert_eq!(TailnetList::of(&done(vec![], None), &[], true).note, Some(TailnetNote::NoneFound));
        let off = TailnetList::of(&done(vec![], Some("Tailscale is off.")), &[], true);
        assert_eq!(off.note, Some(TailnetNote::Said("Tailscale is off.".into())));
        // A gateway that answered while the search goes on: its row, and
        // a line saying more may come.
        let box_ = gateway("https://box.tail0.ts.net:8444", true);
        let streaming = TailnetList::of(&ScanState::Scanning, std::slice::from_ref(&box_), true);
        assert_eq!((streaming.note, streaming.rows.len(), streaming.more_coming), (None, 1, true));
        let found = TailnetList::of(&done(vec![box_.clone()], None), &[box_], true);
        assert_eq!((found.note, found.badge), (None, ("1 found".to_string(), Tone::Neutral)));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_tailnet_row_says_whether_it_is_in_use_paired_or_waiting() {
        let mut in_use = gateway("https://box.tail0.ts.net:8444", true);
        in_use.in_use = true;
        let row = TailnetRow::of(&in_use, true);
        assert_eq!((row.state, row.action), (Some(("In use", Tone::Ok)), RowAction::InUse { paired: true }));
        let other = TailnetRow::of(&gateway("https://nas.tail0.ts.net:8444", false), true);
        assert_eq!(other.state, Some(("Needs pairing", Tone::Warn)));
        assert_eq!(other.action, RowAction::Use { url: "https://nas.tail0.ts.net:8444".into(), paired: false });
        assert_eq!(other.detail(), "https://nas.tail0.ts.net:8444 · linux · 12 ms");
    }

    #[test]
    fn used_before_lists_the_gateways_neither_in_use_nor_answering() {
        let known = ["https://box.tail0.ts.net:8444", "https://nas.tail0.ts.net:8444", "https://old.tail0.ts.net:8444"].map(String::from);
        let current = Endpoints::new("", "https://box.tail0.ts.net:8444", "");
        let mut nas = gateway("https://nas-service.tail0.ts.net", true);
        nas.also = vec!["https://nas.tail0.ts.net:8444".into()];
        let rows = UsedGateway::list(&known, Some(&current), &[nas], true, |url| url.contains("old"));
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!((rows[0].name.as_str(), rows[0].state()), ("old :8444", "Paired · not answering".to_string()));
        let unpaired = UsedGateway { paired: false, ..rows[0].clone() };
        assert_eq!(unpaired.state(), "Not answering", "the line starts with a capital");
        assert!(rows[0].forget_question().starts_with("Forget old :8444? This removes its pairing from this "));
    }
}
