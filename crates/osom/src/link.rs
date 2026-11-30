//! A link to a place in a space: `https://<osom-server>/go/<space>/<path>`.
//! The path is a topic (`car`, `people/nikki`) or a page (`car/log.md`,
//! optionally with `#heading`); a link with no path opens the space's
//! Today. `?tab=questions` opens that tab of a topic.
//!
//! `osom://go/<space>/<path>` is the same link for the Mac and iPhone apps.
//! The https link always reaches a browser first: osom-server's page at
//! `/go/` hands it to the app where this browser was told to
//! ([`IN_APP_KEY`]), and otherwise opens it in osom-web at
//! `/?go=<space>/<path>`, which offers the app ([`open_in_app`]).
use super::*;

/// The apps' own URL scheme.
pub const SCHEME: &str = "osom";

/// The `localStorage` entry, set to `app`, that makes a browser hand links
/// to the app. osom-server's `/go/` page reads it.
pub const IN_APP_KEY: &str = "osom.links";

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    space: String,
    target: Target,
    tab: Option<Tab>,
}

#[derive(Clone, Debug, PartialEq)]
enum Target {
    Today,
    Topic(String),
    /// A page of the space, with its `#heading` when the link names one.
    Page(String),
}

impl Link {
    /// `url` as a link: an https link or an `osom:` one, or a path alone
    /// (`/go/…`). `None` when it is not a link to a space.
    pub fn parse(url: &str) -> Option<Self> {
        let (url, fragment) = url.split_once('#').map_or((url, None), |(u, f)| (u, Some(f)));
        let (url, query) = url.split_once('?').map_or((url, None), |(u, q)| (u, Some(q)));
        let path = match url.split_once("://") {
            None => url.to_string(),
            Some((scheme, rest)) => {
                let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
                match scheme.to_ascii_lowercase().as_str() {
                    // `osom://go/<space>/…`: `go` is the host.
                    SCHEME => format!("/{host}/{path}"),
                    "https" | "http" => format!("/{path}"),
                    _ => return None,
                }
            }
        };
        let mut segments = path
            .strip_prefix("/go/")?
            .split('/')
            .filter(|s| !s.is_empty())
            .map(|s| decode(s, false));
        let space = segments.next()?;
        let parts: Vec<String> = segments.collect();
        if std::iter::once(&space)
            .chain(&parts)
            .any(|s| s == "." || s == ".." || s.contains(['/', '\\', '\0']))
        {
            return None;
        }
        let path = parts.join("/");
        let target = if path.is_empty() {
            Target::Today
        } else if path.to_ascii_lowercase().ends_with(".md") {
            match fragment.map(|f| decode(f, false)).filter(|f| !f.is_empty()) {
                Some(heading) => Target::Page(format!("{path}#{heading}")),
                None => Target::Page(path),
            }
        } else {
            Target::Topic(path)
        };
        let tab = query.and_then(|q| param(q, "tab")).and_then(|t| Tab::parse(&t));
        Some(Self { space, target, tab })
    }

    /// The space the link is to.
    pub fn space(&self) -> &str {
        &self.space
    }

    /// The same link in the apps' scheme: `osom://go/<space>/<path>`.
    pub fn app_url(&self) -> String {
        let (path, heading) = match &self.target {
            Target::Today => ("", None),
            Target::Topic(id) => (id.as_str(), None),
            Target::Page(page) => page.split_once('#').map_or((page.as_str(), None), |(p, h)| (p, Some(h))),
        };
        let mut url = format!("{SCHEME}://go/{}", encode(&self.space));
        for segment in path.split('/').filter(|s| !s.is_empty()) {
            url.push('/');
            url.push_str(&encode(segment));
        }
        if let Some(tab) = self.tab {
            url.push_str("?tab=");
            url.push_str(tab.name());
        }
        if let Some(heading) = heading {
            url.push('#');
            url.push_str(&encode(heading));
        }
        url
    }

    /// Where the link opens in `ws`, its space: a page under the topic
    /// that holds it, else under Today.
    pub(crate) fn destination(&self, ws: &Workspace) -> (Place, Tab, Pane) {
        let tab = self.tab.unwrap_or(Tab::Overview);
        match &self.target {
            Target::Today => (Place::Today, tab, Pane::Tab),
            Target::Topic(id) => (Place::Topic(id.clone()), tab, Pane::Tab),
            Target::Page(page) => {
                let file = page.split('#').next().unwrap_or_default();
                // The Mac's disk ignores case: so does the link.
                let under = |folder: &str| file.get(..folder.len()).is_some_and(|start| start.eq_ignore_ascii_case(folder));
                let place = ws
                    .all()
                    .filter(|t| {
                        t.vault_path.eq_ignore_ascii_case(file)
                            || (t.vault_path.ends_with('/') && under(&t.vault_path))
                            || t.notes.iter().any(|n| n.path.eq_ignore_ascii_case(file))
                    })
                    .max_by_key(|t| t.vault_path.len())
                    .map_or(Place::Today, |t| Place::Topic(t.id.clone()));
                (place, tab, Pane::Doc(page.clone()))
            }
        }
    }
}

/// Open `url`, an `osom:` link, in the app. `always`: this browser hands
/// the next links to the app too. Only a browser does anything.
pub(crate) fn open_in_app(url: &str, always: bool) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        if always && let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(IN_APP_KEY, "app");
        }
        let _ = window.location().set_href(url);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (url, always);
}

/// Percent-encoding of everything but the unreserved characters.
fn encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Percent-decoding; in a query `+` is a space too.
fn decode(input: &str, plus_is_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (hex(bytes.get(i + 1)), hex(bytes.get(i + 2)))
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' && plus_is_space { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn param(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| decode(v, true))
        .filter(|v| !v.is_empty())
}

impl Ui {
    /// Open the waiting link: switch to its space when another is shown,
    /// then, once the space is read, go where the link points.
    pub(crate) fn follow_link(mut self) {
        let Some(link) = self.link.peek().clone() else { return };
        let Some(live) = self.live() else { return };
        if live.endpoints.space != link.space() {
            let target = self.spaces.peek().iter().find(|s| s.enabled && s.id == link.space()).cloned();
            match target {
                Some(target) => {
                    self.switch_space(target);
                    if self.live.peek().as_ref().is_none_or(|l| l.endpoints.space != link.space()) {
                        self.link.set(None);
                    }
                }
                // The list of spaces is not read yet.
                None if self.spaces.peek().is_empty() => {}
                None => {
                    self.link.set(None);
                    self.link_error.set(Some(format!(
                        "This link is to the space “{}”, which this gateway does not have.",
                        link.space()
                    )));
                }
            }
            return;
        }
        let Some((place, tab, pane)) = self.ws.peek().as_ref().map(|ws| link.destination(ws)) else {
            return;
        };
        self.link.set(None);
        self.link_error.set(None);
        // The page the link opens shows, whatever was open over the window.
        self.close_spaces();
        self.close_connection();
        self.status_menu_open.set(false);
        self.new_topic_modal.set(false);
        self.go(place);
        self.tab.set(tab);
        if pane != Pane::Tab {
            self.open(pane);
        }
    }
}

/// In a browser opened by a link: open it in the Osom app instead, once or
/// from now on (`link::open_in_app`).
#[component]
pub(super) fn OpenInApp() -> Element {
    let mut ui = use_context::<Ui>();
    let Some(url) = ui.app_link.read().clone() else { return rsx! {} };
    let always = url.clone();
    rsx! {
        Banner { id: "osom-open-in-app", text: "This link also opens in the Osom app.", tone: Tone::Info,
            actions: rsx! {
                Button { id: "osom-open-in-app-once", label: "Open this link in the Osom app", text: "Open in Osom", variant: Variant::Primary,
                    onclick: move |_| { ui.app_link.set(None); link::open_in_app(&url, false) } }
                Button { id: "osom-open-in-app-always", label: "Open links in the Osom app on this device from now on", text: "Always on this device",
                    onclick: move |_| { ui.app_link.set(None); link::open_in_app(&always, true) } }
                Button { id: "osom-open-in-app-dismiss", label: "Stay in the browser", text: "Not now", variant: Variant::Ghost,
                    onclick: move |_| ui.app_link.set(None) }
            } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(url: &str) -> Option<(String, Target, Option<Tab>)> {
        Link::parse(url).map(|l| (l.space, l.target, l.tab))
    }

    #[test]
    fn a_link_names_a_space_and_a_topic_or_a_page() {
        assert_eq!(
            target("https://osom.example.ts.net/go/personal/car"),
            Some(("personal".into(), Target::Topic("car".into()), None))
        );
        assert_eq!(
            target("https://osom.example.ts.net/go/personal/people/nikki/?tab=Questions"),
            Some(("personal".into(), Target::Topic("people/nikki".into()), Some(Tab::Questions)))
        );
        assert_eq!(
            target("https://osom.example.ts.net/go/personal/car/My%20log.md#2026-04"),
            Some(("personal".into(), Target::Page("car/My log.md#2026-04".into()), None))
        );
        assert_eq!(
            target("https://osom.example.ts.net/go/family"),
            Some(("family".into(), Target::Today, None))
        );
    }

    #[test]
    fn the_apps_scheme_and_a_path_alone_are_the_same_link() {
        let https = target("https://osom.example.ts.net/go/personal/car/log.md");
        assert!(https.is_some());
        assert_eq!(target("osom://go/personal/car/log.md"), https);
        assert_eq!(target("OSOM://go/personal/car/log.md"), https);
        assert_eq!(target("/go/personal/car/log.md"), https);
    }

    #[test]
    fn anything_else_is_not_a_link() {
        for url in [
            "https://osom.example.ts.net/",
            "https://osom.example.ts.net/go",
            "https://osom.example.ts.net/go/",
            "https://osom.example.ts.net/assets/app.wasm",
            "osom://open/personal",
            "mailto:me@example.com",
            "ftp://osom.example.ts.net/go/personal",
            "https://osom.example.ts.net/go/personal/../secrets.md",
            "https://osom.example.ts.net/go/personal/car%2F..%2F..%2Fx.md",
        ] {
            assert_eq!(Link::parse(url), None, "{url}");
        }
    }

    #[test]
    fn a_page_opens_under_the_topic_that_holds_it() {
        let topic = |id: &str, vault_path: &str, children: Vec<TopicView>| TopicView {
            id: id.into(),
            vault_path: vault_path.into(),
            children,
            ..Default::default()
        };
        let ws = Workspace {
            topics: vec![
                topic("car", "car/", vec![topic("car/insurance", "car/insurance/", vec![])]),
                TopicView {
                    notes: vec![NoteRow { path: "people/nikki/notes/2026-11-30-1000-gift.md".into(), ..Default::default() }],
                    ..topic("people/nikki", "people/nikki.md", vec![])
                },
            ],
            ..Default::default()
        };
        let open = |url: &str| Link::parse(url).expect("a link").destination(&ws);
        assert_eq!(
            open("/go/home/car/insurance/policy.md#renewal"),
            (Place::Topic("car/insurance".into()), Tab::Overview, Pane::Doc("car/insurance/policy.md#renewal".into()))
        );
        assert_eq!(
            open("/go/home/car/log.md"),
            (Place::Topic("car".into()), Tab::Overview, Pane::Doc("car/log.md".into()))
        );
        assert_eq!(
            open("/go/home/people/nikki.md"),
            (Place::Topic("people/nikki".into()), Tab::Overview, Pane::Doc("people/nikki.md".into()))
        );
        assert_eq!(
            open("/go/home/people/nikki/notes/2026-11-30-1000-gift.md?tab=notes"),
            (Place::Topic("people/nikki".into()), Tab::Notes, Pane::Doc("people/nikki/notes/2026-11-30-1000-gift.md".into())),
            "a person's note, under the person"
        );
        assert_eq!(
            open("/go/home/People/Nikki/Notes/2026-11-30-1000-gift.md").0,
            Place::Topic("people/nikki".into()),
            "a link in another case, as the Mac's disk allows"
        );
        assert_eq!(open("/go/home/Car/Insurance/policy.md").0, Place::Topic("car/insurance".into()));
        assert_eq!(open("/go/home/reminders.md"), (Place::Today, Tab::Overview, Pane::Doc("reminders.md".into())));
        assert_eq!(
            open("/go/home/car?tab=lists"),
            (Place::Topic("car".into()), Tab::Lists, Pane::Tab)
        );
        assert_eq!(open("/go/home"), (Place::Today, Tab::Overview, Pane::Tab));
    }

    #[test]
    fn the_app_gets_the_same_link_in_its_scheme() {
        for (url, app) in [
            ("https://osom.example.ts.net/go/family", "osom://go/family"),
            ("https://osom.example.ts.net/go/personal/people/nikki?tab=questions", "osom://go/personal/people/nikki?tab=questions"),
            ("https://osom.example.ts.net/go/personal/R%26D/My+log%20(1).md#2026-04", "osom://go/personal/R%26D/My%2Blog%20%281%29.md#2026-04"),
        ] {
            let link = Link::parse(url).expect("a link");
            assert_eq!(link.app_url(), app);
            assert_eq!(Link::parse(app), Some(link), "{app}");
        }
    }

    #[test]
    fn a_plus_is_a_plus_in_a_path_and_a_space_in_a_query() {
        assert_eq!(decode("a+b%2Bc", false), "a+b+c");
        assert_eq!(decode("a+b%2Bc", true), "a b+c");
        assert_eq!(decode("100%", false), "100%");
    }
}
