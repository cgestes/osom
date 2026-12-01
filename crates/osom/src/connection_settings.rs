//! Focused Connection Settings dialog and first-run onboarding panel:
//! strictly scoped to the ZeroClaw gateway URL, Tailscale discovery, and
//! device pairing (never spaces, agents, or comment agents).
use super::*;
use hub::discovery::{DiscoveredGateway, GatewayKind, TailnetDiscovery, TailscaleState};

const PAIR_COMMAND: &str = "zeroclaw gateway get-paircode --new";

#[derive(Clone, PartialEq)]
enum ScanState {
    Idle,
    Scanning,
    Done(TailnetDiscovery),
}

#[derive(Clone, PartialEq)]
enum VerifyState {
    Idle,
    Checking,
    Ok(DiscoveredGateway),
    Err(String),
}

#[derive(Clone, Copy)]
struct ScanHandles {
    scan: Signal<ScanState>,
    scan_seq: Signal<u64>,
    streamed: Signal<Vec<DiscoveredGateway>>,
    verify: Signal<VerifyState>,
    custom_open: Signal<bool>,
}

/// Readable host name for a gateway URL (resolving same-origin `/_zeroclaw`
/// to the browser's host instead of exposing the raw proxy path).
pub(super) fn gateway_display_host(url: &str) -> String {
    if url.starts_with('/') {
        #[cfg(target_arch = "wasm32")]
        if let Some(h) = hub::browser_origin_host() {
            return h;
        }
        return "This server".into();
    }
    host(url)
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
    let h = gateway_display_host(active_url);
    // The page's own server comes back as the page's whole host: cut it too.
    if active_url.starts_with('/') { host(&h) } else { h }
}

/// How the current gateway's line reads: its URL in mono, cut anywhere;
/// with none, a sentence saying what to do.
fn gateway_url_class(active_url: &str) -> &'static str {
    if active_url.is_empty() { "mt-0.5 text-small text-faint" } else { "mt-0.5 font-mono text-mono text-faint break-all" }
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

/// Whether a row is the gateway at `url`, at any of its addresses.
fn at(url: &str) -> impl Fn(&DiscoveredGateway) -> bool {
    let wanted = Endpoints::new("", url, "");
    move |gw| gw.urls().any(|address| wanted.uses_gateway(address))
}

fn kind_label(kind: GatewayKind) -> Option<&'static str> {
    match kind {
        GatewayKind::Service => Some("Tailscale Service"),
        GatewayKind::Site => Some("This site"),
        GatewayKind::Host | GatewayKind::Saved => None,
    }
}

fn scan_badge(scan: &ScanState, count: usize) -> (String, Tone) {
    match scan {
        ScanState::Scanning => ("Scanning…".into(), Tone::Accent),
        ScanState::Done(d) => match d.state {
            TailscaleState::Stopped => ("Tailscale off".into(), Tone::Warn),
            TailscaleState::Unavailable if count == 0 => ("Unavailable".into(), Tone::Warn),
            _ if count == 1 => ("1 found".into(), Tone::Neutral),
            _ => (format!("{count} found"), Tone::Neutral),
        },
        ScanState::Idle => (
            if cfg!(target_arch = "wasm32") { "Tailnet" } else { "Not scanned" }.into(),
            Tone::Neutral,
        ),
    }
}

/// How the dialog names the device it runs on.
fn device_noun() -> &'static str {
    if cfg!(target_arch = "wasm32") {
        "this browser"
    } else if cfg!(target_os = "ios") {
        "this iPhone"
    } else if cfg!(target_os = "macos") {
        "this Mac"
    } else {
        "this device"
    }
}

fn next_seq(mut seq: Signal<u64>) -> u64 {
    let n = seq.peek().wrapping_add(1);
    seq.set(n);
    n
}

fn copy_command(handle: Option<&ui::ScrollHandle>, text: String) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        handle.is_some_and(|h| ui::copy_native_clipboard(h, text))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = handle;
        hub::copy_to_clipboard(&text)
    }
}

/// Scan for gateways (`discover_stream` asks what this platform can reach)
/// and, at the same time, check the gateway in use for the card: the card
/// describes that address, not the row it may share with others.
fn spawn_scan(ui: Ui, mut h: ScanHandles, draft: String, refresh: bool) {
    let seq = next_seq(h.scan_seq);
    h.scan.set(ScanState::Scanning);
    h.streamed.set(Vec::new());
    let live = ui.live();
    let paired = live.as_ref().filter(|l| l.paired()).map(|l| l.zc.clone());
    // In a browser that is not set up yet, the site serves the gateway.
    let fallback = if cfg!(target_arch = "wasm32") { "/_zeroclaw".to_owned() } else { draft };
    let current = live.map(|l| l.endpoints.zeroclaw).filter(|url| !url.is_empty()).unwrap_or(fallback);
    let mut verify = h.verify;
    spawn(async move {
        let card = async {
            if let Ok(info) = hub::discovery::verify_gateway(&current).await
                && *h.scan_seq.peek() == seq
            {
                verify.set(VerifyState::Ok(info));
            }
        };
        let scan = hub::discovery::discover_stream(&current, paired, refresh, move |gw| {
            if *h.scan_seq.peek() == seq {
                hub::discovery::merge_gateways(&mut h.streamed.write(), [gw]);
            }
        });
        let ((), result) = futures_util::future::join(card, scan).await;
        if *h.scan_seq.peek() != seq {
            return;
        }
        if !cfg!(target_arch = "wasm32") {
            h.custom_open.set(result.gateways.is_empty());
        }
        h.scan.set(ScanState::Done(result));
    });
}

/// Centered modal (desktop) / sheet (narrow viewports) for gateway settings,
/// Tailscale discovery, and inline device pairing.
#[component]
pub(super) fn ConnectionDialog() -> Element {
    let ui = use_context::<Ui>();
    let subtitle = if cfg!(target_arch = "wasm32") {
        "Gateway & tailnet servers"
    } else {
        "ZeroClaw gateway & device pairing"
    };
    let onclose = use_callback(move |()| ui.close_connection());
    let close = rsx! {
        Button {
            id: "osom-connection-close".to_string(),
            label: "Close connection settings",
            icon: Icon::Close,
            variant: Variant::Icon,
            onclick: move |_| ui.close_connection(),
        }
    };
    // On a phone, a sheet whose rows run on the grouped background.
    if (ui.phone)() {
        return rsx! {
            DialogFrame { id: "osom-connection-dialog", label: "Connection settings", onclose,
                margin_ui::DialogHeader { title: "Connection", meta: subtitle, action: close }
                div { class: "flex-auto min-h-0 overflow-y-auto bg-rail", ConnectionBody { onclose } }
            }
        };
    }
    rsx! {
        Dialog {
            id: "osom-connection-dialog",
            label: "Connection settings",
            title: "Connection",
            meta: subtitle,
            width: "max-w-[480px]",
            onclose,
            action: close,
            ConnectionBody { onclose }
        }
    }
}

/// Centered onboarding surface shown when launching Osom on a fresh device
/// before any gateway is configured.
#[cfg(not(target_arch = "wasm32"))]
#[component]
pub(super) fn ConnectionOnboarding() -> Element {
    let ui = use_context::<Ui>();
    let onclose = use_callback(move |()| {});
    // On a phone, the screen itself: its title, what to do, then the rows.
    if (ui.phone)() {
        return rsx! {
            div { id: "osom-connection-onboarding", class: "flex flex-col",
                margin_ui::LargeTitle { eyebrow: "First-time setup", title: "Connect" }
                p { class: "m-0 px-5 text-heading text-muted",
                    "Pick an Osom gateway on your tailnet or enter its URL, then pair this device. Spaces and agents load from the server."
                }
                ConnectionBody { onclose }
            }
        };
    }
    rsx! {
        div {
            id: "osom-connection-onboarding",
            // On a phone, the screen itself rather than a card on it.
            class: "w-full max-w-[480px] mx-auto my-6 border border-solid border-line rounded-lg bg-surface p-5 shadow-pop max-sm:my-0 max-sm:p-0 max-sm:border-0 max-sm:rounded-none max-sm:shadow-none max-sm:bg-transparent",
            div { class: "mb-4",
                div { class: CRUMB, "Osom · First-time setup" }
                h1 { class: "m-0 text-ink type-title max-sm:text-phone-title max-sm:font-bold max-sm:tracking-[-0.02em]", "Connect to a gateway" }
                div { class: PAGE_META,
                    "Pick an Osom gateway on your tailnet or enter its URL, then pair this device. Spaces and agents load automatically from the server."
                }
            }
            ConnectionBody { onclose }
        }
    }
}

#[component]
fn ConnectionBody(onclose: EventHandler<()>) -> Element {
    let ui = use_context::<Ui>();
    let initial = use_hook(move || {
        if let Some(live) = ui.live() {
            return live.endpoints;
        }
        #[cfg(not(target_arch = "wasm32"))]
        return Endpoints::load().unwrap_or_default();
        #[cfg(target_arch = "wasm32")]
        return Endpoints::load_saved().unwrap_or_else(Endpoints::web_defaults);
    });

    let mut gateway = use_signal(|| initial.zeroclaw.clone());
    // A new gateway waiting for its pairing code; the current one stays
    // connected until the code is accepted.
    let mut pending = use_signal(|| None::<Endpoints>);
    // A pairing made before the device kept its list joins it here.
    use_hook(move || {
        if let Some(l) = ui.live() {
            let _ = l.endpoints.remember();
        }
    });
    let mut known = use_signal(Endpoints::known_gateways);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<(String, Tone)>);
    let mut verify = use_signal(|| VerifyState::Idle);
    let verify_seq = use_signal(|| 0u64);
    let mut clipboard_handle = use_signal(|| None::<ui::ScrollHandle>);
    let handles = ScanHandles {
        scan: use_signal(|| ScanState::Idle),
        scan_seq: use_signal(|| 0u64),
        streamed: use_signal(Vec::new),
        verify,
        custom_open: use_signal(|| {
            #[cfg(target_arch = "wasm32")]
            {
                Endpoints::load_saved().is_some()
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                true
            }
        }),
    };

    let run_scan = use_callback(move |refresh: bool| {
        if *handles.scan.peek() != ScanState::Scanning {
            spawn_scan(ui, handles, gateway.peek().clone(), refresh);
        }
    });

    // Auto-discover on mount (skipped in headless tests so tests never shell out to Tailscale).
    #[cfg(not(test))]
    use_hook(move || run_scan.call(false));

    let initial_for_apply = initial.clone();
    let apply_gateway = use_callback(move |target_url: String| {
        let current = ui.live().map(|l| l.endpoints);
        let current_paired = ui.live().as_ref().is_some_and(Live::paired);
        let result = current
            .as_ref()
            .unwrap_or(&initial_for_apply)
            .with_gateway(&target_url)
            .and_then(|next| {
                let changed = current.as_ref() != Some(&next);
                let is_paired = if changed {
                    let live = Live::new(next.clone())?;
                    let paired = live.paired();
                    if current_paired && !paired {
                        // Leave a working gateway only once the new one is paired.
                        pending.set(Some(next.clone()));
                        return Ok((false, false, next.zeroclaw));
                    }
                    next.save()?;
                    ui.apply_live(live, true);
                    paired
                } else {
                    ui.live().as_ref().is_some_and(Live::paired)
                };
                pending.set(None);
                Ok((changed, is_paired, next.zeroclaw))
            });
        match result {
            Ok((changed, is_paired, normalized)) => {
                gateway.set(normalized);
                error.set(None);
                let _ = next_seq(verify_seq);
                verify.set(VerifyState::Idle);
                if pending.peek().is_some() {
                    notice.set(None);
                } else if is_paired {
                    notice.set(None);
                    onclose.call(());
                } else if changed {
                    notice.set(Some((
                        "Gateway saved. Pair this device below to load your spaces.".into(),
                        Tone::Info,
                    )));
                }
            }
            Err(why) => error.set(Some(why)),
        }
    });

    let test_url = use_callback(move |target: String| {
        let target = target.trim().to_owned();
        if target.is_empty() {
            verify.set(VerifyState::Err("Enter a gateway URL first.".into()));
            return;
        }
        let seq = next_seq(verify_seq);
        verify.set(VerifyState::Checking);
        spawn(async move {
            let outcome = match hub::discovery::verify_gateway(&target).await {
                Ok(info) => VerifyState::Ok(info),
                Err(why) => VerifyState::Err(why),
            };
            if *verify_seq.peek() == seq {
                verify.set(outcome);
            }
        });
    });

    let sign_out = use_callback(move |()| {
        let Some(l) = ui.live() else { return };
        match l.endpoints.clear_token().and_then(|()| Live::new(l.endpoints.clone())) {
            Ok(unpaired) => {
                let _ = next_seq(verify_seq);
                verify.set(VerifyState::Idle);
                let still_paired = unpaired.paired();
                ui.apply_live(unpaired, false);
                if still_paired {
                    notice.set(Some((
                        "This session uses ZEROCLAW_TOKEN from the environment; unset it to unpair.".into(),
                        Tone::Warn,
                    )));
                } else {
                    notice.set(Some((
                        format!("Unpaired {}. Its offline copies were kept.", device_noun()),
                        Tone::Info,
                    )));
                }
            }
            Err(why) => error.set(Some(why)),
        }
    });

    let forget = use_callback(move |url: String| match Endpoints::forget_gateway(&url) {
        Ok(()) => {
            known.set(Endpoints::known_gateways());
            notice.set(Some((
                format!("Forgot {}. Its offline copies stay on {}.", gateway_display_host(&url), device_noun()),
                Tone::Info,
            )));
        }
        Err(why) => error.set(Some(why)),
    });

    // A row switches gateways. On the web the only row used in place is
    // this site's own gateway; the others open in their own site.
    #[cfg(target_arch = "wasm32")]
    let pick = use_callback(move |_site: String| use_site_gateway(ui, onclose, error));
    #[cfg(not(target_arch = "wasm32"))]
    let pick = apply_gateway;

    let live = ui.live();
    let paired = live.as_ref().is_some_and(Live::paired);
    let active_url = live.as_ref().map(|l| l.endpoints.zeroclaw.clone()).unwrap_or_default();
    let scan_state = handles.scan.read().clone();
    let site = match &scan_state {
        ScanState::Done(d) => d.site.clone(),
        ScanState::Scanning | ScanState::Idle => None,
    };
    let tailnet_rows: Vec<DiscoveredGateway> = match &scan_state {
        ScanState::Done(d) => d.gateways.clone(),
        ScanState::Scanning | ScanState::Idle => handles.streamed.read().clone(),
    }
    .into_iter()
    // The web shows the gateway in use only in the card above.
    .filter(|g| !cfg!(target_arch = "wasm32") || !g.in_use)
    .collect();
    // Paired before, not current, and not among the gateways that answered.
    let used_before: Vec<String> = known
        .read()
        .iter()
        .filter(|url| !live.as_ref().is_some_and(|l| l.endpoints.uses_gateway(url)))
        .filter(|url| !tailnet_rows.iter().any(at(url)))
        .cloned()
        .collect();
    let scanned = matches!(scan_state, ScanState::Done(_));
    // On a phone, the lists are inset groups and the rest sits inset beside them.
    let phone = (ui.phone)();
    let inset = if phone { "mx-4 mt-4" } else { "" };

    rsx! {
        div {
            class: if phone { "flex flex-col pb-6" } else { "flex flex-col gap-3.5" },
            onmounted: move |e| {
                if let Some(h) = ui::capture_scroll(&e) {
                    clipboard_handle.set(Some(h));
                }
            },

            if let Some((msg, tone)) = notice.read().clone() {
                div { class: inset, Banner { text: msg, tone } }
            }

            CurrentGatewayCard {
                configured: live.is_some(),
                paired,
                active_url: active_url.clone(),
                spaces: ui.spaces.read().iter().filter(|s| s.enabled).count(),
                clipboard_handle,
                verify: verify.read().clone(),
                ontest: move |url| test_url.call(url),
                onsignout: sign_out,
            }

            if let Some(target) = pending.read().clone() {
                div { class: inset,
                    InlinePairingCard {
                        key: "{target.zeroclaw}",
                        clipboard_handle,
                        target,
                        onpaired: move |()| {
                            pending.set(None);
                            notice.set(None);
                            onclose.call(());
                        },
                        oncancel: move |()| pending.set(None),
                    }
                }
            } else if live.is_some() && !paired {
                div { class: inset,
                    InlinePairingCard {
                        clipboard_handle,
                        onpaired: move |()| {
                            notice.set(None);
                            onclose.call(());
                        },
                    }
                }
            }

            TailscaleSection {
                scan_state,
                site,
                rows: tailnet_rows,
                paired,
                onrescan: move |()| run_scan.call(true),
                onselect: pick,
            }

            if !used_before.is_empty() {
                UsedBefore { gateways: used_before, scanned, onselect: apply_gateway, onforget: forget }
            }

            div { class: inset,
                ManualGatewaySection {
                    initial,
                    gateway,
                    error,
                    open: handles.custom_open,
                    checking: *verify.read() == VerifyState::Checking,
                    onsave: move |()| {
                        let draft = gateway.peek().clone();
                        apply_gateway.call(draft);
                    },
                    ontest: move |()| {
                        let draft = gateway.peek().clone();
                        test_url.call(draft);
                    },
                    onclose,
                }
            }
        }
    }
}

#[component]
fn CurrentGatewayCard(
    configured: bool,
    paired: bool,
    active_url: String,
    /// The gateway's active spaces this device knows of.
    spaces: usize,
    clipboard_handle: Signal<Option<ui::ScrollHandle>>,
    verify: VerifyState,
    ontest: EventHandler<String>,
    onsignout: EventHandler<()>,
) -> Element {
    let verified_info = match &verify {
        VerifyState::Ok(info) => Some(info),
        _ => None,
    };
    let name = display_gateway_name(&active_url, verified_info);
    let url_text = display_gateway_url(&active_url);
    let url_class = gateway_url_class(&active_url);
    let checking = verify == VerifyState::Checking;
    let mut confirming = use_signal(|| false);
    let mut copied = use_signal(|| false);
    let device = device_noun();
    let address = active_url.clone();
    let unpair_label = format!("Unpair {device}");

    // On a phone: the gateway as a row, then a row for each thing to do.
    if (use_context::<Ui>().phone)() {
        let status = if !configured { "Not set" } else if paired { "Paired" } else { "Not paired" };
        let detail = if paired && spaces > 0 { format!("{url_text} · {spaces} space{}", if spaces == 1 { "" } else { "s" }) } else { url_text };
        let footer = match &verify {
            VerifyState::Ok(info) => info.latency_ms.map_or_else(|| format!("Reachable · {}", info.name), |ms| format!("Reachable · {} ({ms} ms)", info.name)),
            _ => String::new(),
        };
        return rsx! {
            margin_ui::ListSection { title: "Gateway", footer,
                margin_ui::ListRow { id: "osom-gateway-row", title: name.clone(), subtitle: detail, trailing: status, wrap: !configured }
                if configured {
                    margin_ui::ListRow { id: "osom-connection-test", title: if checking { "Checking…" } else { "Test connection" }, tone: Tone::Accent, chevron: false,
                        onclick: move |_| if !checking { ontest.call(active_url.clone()) } }
                    if !address.starts_with('/') {
                        margin_ui::ListRow { id: "osom-connection-copy", title: if copied() { "Copied" } else { "Copy address" }, tone: Tone::Accent, chevron: false,
                            onclick: move |_| {
                                if copy_command(clipboard_handle.peek().as_ref(), address.clone()) {
                                    copied.set(true);
                                }
                            } }
                    }
                    if paired && !confirming() {
                        margin_ui::ListRow { id: "osom-connection-signout", title: unpair_label.clone(), tone: Tone::Alert, chevron: false, onclick: move |_| confirming.set(true) }
                    }
                }
            }
            if paired && confirming() {
                div { class: "mx-4 mt-2",
                    Banner {
                        text: format!("Unpair {device} from {name}? Connecting again takes a new pairing code. Offline copies stay on {device}."),
                        tone: Tone::Warn,
                        actions: rsx! {
                            Button { id: "osom-connection-signout-confirm".to_string(), label: unpair_label.clone(), text: "Unpair", danger: true,
                                onclick: move |_| { confirming.set(false); onsignout.call(()); } }
                            Button { label: "Keep pairing", variant: Variant::Ghost, onclick: move |_| confirming.set(false) }
                        },
                    }
                }
            }
            if let VerifyState::Err(why) = verify {
                div { role: "alert", class: "mx-8 mt-1.5 text-body text-alert", "{why}" }
            }
        };
    }

    rsx! {
        div { class: "flex flex-col gap-1.5",
            div { class: "flex items-center justify-between gap-2",
                span { class: "text-faint type-label uppercase",
                    "Current gateway"
                }
                if !configured {
                    Badge { text: "Not configured".to_string(), tone: Tone::Warn }
                } else if paired {
                    Badge { text: "Connected & paired".to_string(), tone: Tone::Ok }
                } else {
                    Badge { text: "Not paired".to_string(), tone: Tone::Alert }
                }
            }
            div { class: "p-3 border border-solid border-line rounded-lg bg-surface flex flex-col gap-2",
                div { class: "flex items-start justify-between gap-2",
                    div { class: "min-w-0",
                        div { class: "flex items-center gap-1.5 flex-wrap",
                            span { class: "font-semibold text-body text-ink", "{name}" }
                            if cfg!(target_arch = "wasm32") && active_url.starts_with('/') {
                                Badge { text: kind_label(GatewayKind::Site).unwrap_or_default().to_string(), tone: Tone::Neutral }
                            }
                        }
                        div { id: "osom-gateway-url-line", class: url_class, "{url_text}" }
                        if paired && spaces > 0 {
                            div { id: "osom-connection-spaces", class: "mt-0.5 text-small text-muted",
                                if spaces == 1 { "1 space" } else { "{spaces} spaces" }
                            }
                        }
                    }
                    if let Some(ms) = verified_info.and_then(|v| v.latency_ms) {
                        span { class: "flex-none font-mono text-mono text-faint", "{ms} ms" }
                    }
                }
                if configured {
                    div { class: "flex items-center gap-1.5 flex-wrap",
                        Button {
                            id: "osom-connection-test".to_string(),
                            label: "Test connection",
                            text: if checking { "Checking…" } else { "Test connection" },
                            variant: Variant::Ghost,
                            disabled: checking,
                            onclick: move |_| ontest.call(active_url.clone()),
                        }
                        if !address.starts_with('/') {
                            Button {
                                id: "osom-connection-copy".to_string(),
                                label: "Copy the gateway address",
                                text: if copied() { "Copied" } else { "Copy address" },
                                icon: if copied() { Icon::Check } else { Icon::Copy },
                                variant: Variant::Ghost,
                                onclick: move |_| {
                                    if copy_command(clipboard_handle.peek().as_ref(), address.clone()) {
                                        copied.set(true);
                                    }
                                },
                            }
                        }
                        if paired && !confirming() {
                            Button {
                                id: "osom-connection-signout".to_string(),
                                label: unpair_label.clone(),
                                variant: Variant::Ghost,
                                danger: true,
                                onclick: move |_| confirming.set(true),
                            }
                        }
                    }
                }
                if paired && confirming() {
                    Banner {
                        text: format!("Unpair {device} from {name}? Connecting again takes a new pairing code. Offline copies stay on {device}."),
                        tone: Tone::Warn,
                        actions: rsx! {
                            Button {
                                id: "osom-connection-signout-confirm".to_string(),
                                label: unpair_label.clone(),
                                text: "Unpair",
                                danger: true,
                                onclick: move |_| {
                                    confirming.set(false);
                                    onsignout.call(());
                                },
                            }
                            Button { label: "Keep pairing", variant: Variant::Ghost, onclick: move |_| confirming.set(false) }
                        },
                    }
                }
                match verify {
                    VerifyState::Ok(info) => rsx! {
                        div { class: "text-small text-ok",
                            "Reachable · {info.name}"
                            if let Some(ms) = info.latency_ms { " ({ms} ms)" }
                        }
                    },
                    VerifyState::Err(why) => rsx! {
                        div { role: "alert", class: "text-small text-alert", "{why}" }
                    },
                    _ => rsx! {},
                }
            }
        }
    }
}

/// Pair this device: with the current gateway, or with `target`, a gateway
/// to switch to once it accepts the code (the current one stays meanwhile).
#[component]
fn InlinePairingCard(
    clipboard_handle: Signal<Option<ui::ScrollHandle>>,
    #[props(default)] target: Option<Endpoints>,
    onpaired: EventHandler<()>,
    #[props(default)] oncancel: Option<EventHandler<()>>,
) -> Element {
    let ui = use_context::<Ui>();
    let mut code = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut copied = use_signal(|| false);
    let switching_to = target.clone();

    let submit = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        let Some(endpoints) = switching_to.clone().or_else(|| ui.live().map(|l| l.endpoints)) else {
            error.set(Some("Save or select a gateway first.".into()));
            return;
        };
        let raw = code.peek().trim().to_string();
        if raw.is_empty() {
            error.set(Some("Enter the pairing code from the server.".into()));
            return;
        }
        busy.set(true);
        error.set(None);
        let switching = switching_to.is_some();
        spawn(async move {
            let result = hub::pair(&endpoints, &raw).await;
            busy.set(false);
            let next = if switching {
                // The new gateway is paired: now leave the current one for it.
                result.and_then(|_| Live::new(endpoints.clone())).and_then(|live| endpoints.save().map(|()| (live, true)))
            } else {
                let Some(current) = ui.live().filter(|now| now.endpoints.zeroclaw == endpoints.zeroclaw) else {
                    return;
                };
                result.and_then(|_| Live::new(current.endpoints)).map(|live| (live, false))
            };
            match next {
                Ok((next_live, go_today)) => {
                    code.set(String::new());
                    error.set(None);
                    ui.apply_live(next_live, go_today);
                    onpaired.call(());
                }
                Err(why) => error.set(Some(why)),
            }
        });
    });

    let device_noun = device_noun();
    let heading = match &target {
        Some(t) => format!("Pair {device_noun} with {}", gateway_display_host(&t.zeroclaw)),
        None => format!("Pair {device_noun}"),
    };

    rsx! {
        div {
            id: "osom-inline-pairing",
            class: "p-3 border border-solid border-accent-soft rounded-lg bg-wash flex flex-col gap-2",
            span { class: "text-accent-deep type-label uppercase", "{heading}" }
            if target.is_some() {
                p { class: "m-0 text-muted text-small",
                    "The current gateway stays connected until this one accepts the code."
                }
            }
            p { class: "m-0 text-muted text-small",
                "Run this on your ZeroClaw host to generate a one-time pairing code:"
            }
            div { class: "flex items-center justify-between gap-2 px-2.5 py-1.5 border border-solid border-line rounded-md bg-surface font-mono text-mono text-ink",
                span { class: "truncate", "{PAIR_COMMAND}" }
                Button {
                    id: "osom-pair-copy-cmd".to_string(),
                    label: "Copy paircode command",
                    text: if copied() { "Copied" } else { "Copy" },
                    icon: if copied() { Icon::Check } else { Icon::Copy },
                    variant: Variant::Ghost,
                    onclick: move |_| {
                        if copy_command(clipboard_handle.peek().as_ref(), PAIR_COMMAND.into()) {
                            copied.set(true);
                        }
                    },
                }
            }
            div { class: "flex items-center gap-2",
                Field {
                    id: "osom-pair-code".to_string(),
                    value: code,
                    placeholder: "Pairing code",
                    mono: true,
                    class: "flex-auto",
                    onenter: submit,
                }
                Button {
                    id: "osom-pair-submit".to_string(),
                    label: if target.is_some() { "Pair and switch" } else { "Pair" },
                    text: if busy() { "Pairing…" } else if target.is_some() { "Pair and switch" } else { "Pair" },
                    variant: Variant::Primary,
                    disabled: busy(),
                    onclick: move |_| submit.call(()),
                }
                if let Some(cancel) = oncancel {
                    Button { id: "osom-pair-cancel".to_string(), label: "Cancel", variant: Variant::Ghost, disabled: busy(),
                        onclick: move |_| cancel.call(()) }
                }
            }
            if let Some(why) = error.read().as_ref() {
                div { role: "alert", class: "text-alert text-small", "{why}" }
            }
        }
    }
}

#[component]
fn TailscaleSection(
    scan_state: ScanState,
    /// In a browser using another gateway, the site's own.
    site: Option<DiscoveredGateway>,
    rows: Vec<DiscoveredGateway>,
    paired: bool,
    onrescan: EventHandler<()>,
    onselect: EventHandler<String>,
) -> Element {
    let searching = scan_state == ScanState::Scanning;
    let searches_tailnet = hub::discovery::searches_tailnet(paired);
    let tailnet_searching = searching && searches_tailnet;
    let (badge_text, badge_tone) = scan_badge(&scan_state, rows.len());
    let tailnet_empty = rows.is_empty();
    let listed: Vec<DiscoveredGateway> = site.into_iter().chain(rows).collect();
    let title = if cfg!(target_arch = "wasm32") { "Other gateways on your tailnet" } else { "Available on Tailscale" };
    let rescan_label = if cfg!(target_arch = "wasm32") { "Check tailnet" } else { "Find on Tailscale" };

    // On a phone: the gateways as rows, Rescan in the section's header.
    if (use_context::<Ui>().phone)() {
        let empty = match &scan_state {
            _ if !searches_tailnet => Some("Pair this browser above to discover other Osom gateways on your tailnet.".to_string()),
            ScanState::Done(d) if tailnet_empty && listed.is_empty() => Some(d.message.clone().unwrap_or_else(|| "No Osom gateway answered on this tailnet.".into())),
            _ if tailnet_searching && listed.is_empty() => Some("Scanning Tailscale peers and services…".into()),
            ScanState::Idle if listed.is_empty() => Some("Rescan to look for Osom gateways on your tailnet.".into()),
            _ => None,
        };
        let checked = match &scan_state {
            ScanState::Done(d) if searches_tailnet && !d.checked.is_empty() => d.checked.clone(),
            _ => Vec::new(),
        };
        return rsx! {
            margin_ui::ListSection { title, action_label: if searching { "Scanning…" } else { "Rescan" }, action_id: "osom-find-gateways",
                onaction: move |_| if !searching { onrescan.call(()) },
                if let Some(text) = empty { margin_ui::ListRow { title: text, wrap: true } }
                for gw in listed {
                    PhoneGatewayRow { key: "{gw.url}", is_active: gw.in_use, gw, onselect }
                }
                if tailnet_searching && !tailnet_empty {
                    margin_ui::ListRow { title: "Checking the other online peers…" }
                }
            }
            if !checked.is_empty() {
                div { class: "mx-4 mt-2", CheckedList { checked } }
            }
        };
    }

    rsx! {
        div { class: "flex flex-col gap-1.5",
            div { class: "flex items-center justify-between gap-2",
                span { class: "text-faint type-label uppercase", "{title}" }
                div { class: "flex items-center gap-1.5",
                    Badge { text: badge_text, tone: badge_tone }
                    Button {
                        id: "osom-find-gateways".to_string(),
                        label: rescan_label,
                        icon: Icon::Refresh,
                        text: if searching { "Scanning…" } else { "Rescan" },
                        variant: Variant::Ghost,
                        disabled: searching,
                        onclick: move |_| onrescan.call(()),
                    }
                }
            }

            if !searches_tailnet {
                div { class: "p-3 border border-solid border-line rounded-lg bg-surface text-muted text-small",
                    "Pair this browser above to discover other Osom gateways on your tailnet."
                }
            } else {
                if let ScanState::Done(ref d) = scan_state {
                    if let Some(ref msg) = d.message
                        && tailnet_empty
                    {
                        Banner {
                            text: msg.clone(),
                            tone: if cfg!(target_arch = "wasm32") { Tone::Neutral } else { Tone::Warn },
                        }
                    } else if tailnet_empty {
                        div { class: "p-3 border border-dashed border-line-strong rounded-lg text-faint text-small",
                            if cfg!(target_arch = "wasm32") {
                                "No other Osom gateways answered on this tailnet."
                            } else if cfg!(target_os = "ios") {
                                "No Osom gateway answered at the known Tailscale addresses. Checks osom in MagicDNS, cached tailnet peers, and Mac install hosts."
                            } else {
                                "No Osom gateway answered on this tailnet."
                            }
                        }
                    }
                }

                if let ScanState::Done(ref d) = scan_state
                    && !d.checked.is_empty()
                {
                    CheckedList { checked: d.checked.clone() }
                }
            }

            if !listed.is_empty() {
                div { class: "flex flex-col border border-solid border-line rounded-lg bg-surface overflow-hidden max-h-[220px] overflow-y-auto",
                    for gw in listed {
                        GatewayRow {
                            key: "{gw.url}",
                            is_active: gw.in_use,
                            active_paired: paired,
                            gw,
                            onselect,
                        }
                    }
                    if tailnet_searching {
                        div { class: "px-3 py-2 text-faint text-small",
                            "Checking remaining online peers on Tailscale…"
                        }
                    }
                }
            } else if tailnet_searching {
                div { class: "p-3 border border-solid border-line rounded-lg bg-surface text-faint text-small",
                    "Scanning Tailscale peers and services…"
                }
            }
        }
    }
}

/// Gateways this device has paired with that are not current and did not
/// answer the last scan. Switching still works: their offline copies open,
/// and they sync once the gateway answers. Forget asks first.
#[component]
fn UsedBefore(gateways: Vec<String>, scanned: bool, onselect: EventHandler<String>, onforget: EventHandler<String>) -> Element {
    let mut confirming = use_signal(|| None::<String>);
    // On a phone: a row each, with Switch and Forget… under it.
    if (use_context::<Ui>().phone)() {
        return rsx! {
            margin_ui::ListSection { id: "osom-used-before", title: "Used before",
                for url in gateways {
                    {
                        let host = gateway_display_host(&url);
                        let name = host.split('.').next().unwrap_or(&host).to_owned();
                        let paired = Endpoints::has_token_for(&url);
                        let asking = confirming.read().as_deref() == Some(url.as_str());
                        let (switch_url, forget_url, ask_url) = (url.clone(), url.clone(), url.clone());
                        let state = [paired.then_some("Paired"), scanned.then_some("not answering")].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                        rsx! {
                            margin_ui::ListRow { key: "{url}", title: name.clone(), subtitle: url.clone(), trailing: state, chevron: false,
                                div { class: "flex flex-wrap gap-2 mt-2.5",
                                    if asking {
                                        Button { label: format!("Forget {name}"), text: "Forget", variant: Variant::Touch, danger: true,
                                            onclick: move |_| { confirming.set(None); onforget.call(forget_url.clone()); } }
                                        Button { label: "Keep", variant: Variant::Touch, onclick: move |_| confirming.set(None) }
                                    } else {
                                        Button { label: format!("Use {url}"), text: if paired { "Switch" } else { "Connect" }, variant: Variant::Touch,
                                            onclick: move |_| onselect.call(switch_url.clone()) }
                                        Button { label: format!("Forget {name}"), text: "Forget…", variant: Variant::Touch,
                                            onclick: move |_| confirming.set(Some(ask_url.clone())) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        };
    }
    rsx! {
        div { id: "osom-used-before", class: "flex flex-col gap-1.5",
            span { class: "text-faint type-label uppercase", "Used before" }
            div { class: "flex flex-col border border-solid border-line rounded-lg bg-surface overflow-hidden",
                for url in gateways {
                    {
                        let host = gateway_display_host(&url);
                        let name = host.split('.').next().unwrap_or(&host).to_owned();
                        let paired = Endpoints::has_token_for(&url);
                        let asking = confirming.read().as_deref() == Some(url.as_str());
                        let (switch_url, forget_url) = (url.clone(), url.clone());
                        rsx! {
                            div { key: "{url}", class: "flex flex-col gap-2 px-3 py-2.5 border-0 border-b last:border-b-0 border-solid border-line",
                                div { class: "flex items-center justify-between gap-2.5",
                                    div { class: "min-w-0 flex-1",
                                        div { class: "flex items-center gap-1.5 flex-wrap",
                                            span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full border border-solid border-line-strong" }
                                            span { class: "font-semibold text-control text-ink truncate", "{name}" }
                                            if paired {
                                                Badge { text: "Paired".to_string(), tone: Tone::Neutral }
                                            }
                                            if scanned {
                                                span { class: "text-small text-faint", "Not answering" }
                                            }
                                        }
                                        div { class: "mt-0.5 font-mono text-mono text-faint break-all", "{url}" }
                                    }
                                    if !asking {
                                        div { class: "flex-none flex items-center gap-1",
                                            Button {
                                                label: format!("Use {url}"),
                                                text: if paired { "Switch" } else { "Connect" },
                                                onclick: move |_| onselect.call(switch_url.clone()),
                                            }
                                            Button {
                                                label: format!("Forget {name}"),
                                                text: "Forget…",
                                                variant: Variant::Ghost,
                                                onclick: { let url = url.clone(); move |_| confirming.set(Some(url.clone())) },
                                            }
                                        }
                                    }
                                }
                                if asking {
                                    Banner {
                                        text: format!("Forget {name}? This removes its pairing from {}. Its offline copies stay.", device_noun()),
                                        tone: Tone::Warn,
                                        actions: rsx! {
                                            Button { label: format!("Forget {name}"), text: "Forget", danger: true,
                                                onclick: move |_| { confirming.set(None); onforget.call(forget_url.clone()); } }
                                            Button { label: "Keep", variant: Variant::Ghost, onclick: move |_| confirming.set(None) }
                                        },
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Every address the last scan tried and what it said, behind a disclosure:
/// the answer to "why isn't my server listed?".
#[component]
fn CheckedList(checked: Vec<hub::discovery::Checked>) -> Element {
    let mut open = use_signal(|| false);
    let answered = checked.iter().filter(|c| c.miss.is_none()).count();
    let summary = format!("{answered} of {} addresses answered as Osom", checked.len());
    rsx! {
        div { class: "flex flex-col",
            Disclosure { id: "osom-checked-toggle".to_string(), label: "What was checked", hint: summary,
                controls: "osom-checked".to_string(), expanded: open(), ontoggle: move |_| open.toggle() }
            if open() {
                div { id: "osom-checked", class: "flex flex-col border border-solid border-line rounded-lg bg-surface max-h-[220px] overflow-y-auto",
                    for c in checked {
                        div { key: "{c.url}", class: "flex items-center justify-between gap-3 px-3 py-1.5 border-0 border-b last:border-b-0 border-solid border-line",
                            span { class: "min-w-0 font-mono text-mono text-ink break-all", "{c.url}" }
                            span {
                                class: "flex-none text-small",
                                class: if c.miss.is_none() { "text-ok" } else { "text-faint" },
                                {c.miss.map_or_else(|| "Osom".to_string(), |m| capitalize(&m.describe()))}
                            }
                        }
                    }
                }
            }
        }
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A gateway as a phone's row: its name, its address, whether it is the one
/// in use or paired; a tap uses it (in a browser, another one opens in its
/// own site).
#[component]
fn PhoneGatewayRow(gw: DiscoveredGateway, is_active: bool, onselect: EventHandler<String>) -> Element {
    let url = gw.url.clone();
    let address = if gw.kind == GatewayKind::Site { gateway_display_host(&gw.url) } else { gw.url.clone() };
    let detail = [Some(address), gw.os.clone(), gw.latency_ms.map(|ms| format!("{ms} ms"))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let state = if is_active { "In use" } else if gw.paired { "Paired" } else if cfg!(target_arch = "wasm32") { "" } else { "Needs pairing" };
    let dot = rsx! { span { class: "inline-block w-2 h-2 rounded-full", class: if gw.paired { "bg-ok" } else { "bg-line-strong" } } };
    if is_active {
        return rsx! { margin_ui::ListRow { title: gw.name.clone(), subtitle: detail, trailing: state, leading: dot } };
    }
    rsx! {
        margin_ui::ListRow { title: gw.name.clone(), subtitle: detail, trailing: state, leading: dot,
            onclick: move |_| {
                #[cfg(target_arch = "wasm32")]
                if gw.kind != GatewayKind::Site {
                    let _ = hub::navigate_to_url(&url);
                    return;
                }
                onselect.call(url.clone())
            } }
    }
}

#[component]
fn GatewayRow(
    gw: DiscoveredGateway,
    is_active: bool,
    active_paired: bool,
    onselect: EventHandler<String>,
) -> Element {
    let row_kind = kind_label(gw.kind);
    let url = gw.url.clone();
    rsx! {
        div {
            class: "flex items-center justify-between gap-2.5 px-3 py-2.5 border-0 border-b last:border-b-0 border-solid border-line",
            class: if is_active { "bg-wash" },
            div { class: "min-w-0 flex-1",
                div { class: "flex items-center gap-1.5 flex-wrap",
                    span {
                        class: "inline-block w-[7px] h-[7px] flex-none rounded-full",
                        class: if gw.paired { "bg-ok" } else { "bg-line-strong" },
                    }
                    span { class: "font-semibold text-control text-ink truncate", "{gw.name}" }
                    if is_active {
                        Badge { text: "Active".to_string(), tone: Tone::Ok }
                    } else if gw.paired {
                        Badge { text: "Paired".to_string(), tone: Tone::Neutral }
                    } else if !cfg!(target_arch = "wasm32") {
                        Badge { text: "Needs pairing".to_string(), tone: Tone::Warn }
                    }
                    if let Some(k) = row_kind {
                        Badge { text: k.to_string(), tone: Tone::Accent }
                    }
                }
                div { class: "mt-0.5 flex items-center gap-1.5 flex-wrap text-mono text-faint",
                    span { class: "font-mono break-all",
                        if gw.kind == GatewayKind::Site { "{gateway_display_host(&gw.url)}" } else { "{gw.url}" }
                    }
                    if let Some(ref os) = gw.os { span { "· {os}" } }
                    if let Some(ms) = gw.latency_ms { span { "· {ms} ms" } }
                }
                // The same server answered at other addresses too.
                if !gw.also.is_empty() {
                    div { class: "mt-0.5 text-small text-faint break-all", "Also at {gw.also.join(\", \")}" }
                }
            }
            div { class: "flex-none",
                {gateway_row_action(&gw.name, gw.kind, url, gw.paired, is_active, active_paired, onselect)}
            }
        }
    }
}

/// On the web, another gateway opens in its own site; this site's own
/// gateway is used in place, through `onselect`.
#[cfg(target_arch = "wasm32")]
fn gateway_row_action(
    name: &str,
    kind: GatewayKind,
    url: String,
    _paired: bool,
    _is_active: bool,
    _active_paired: bool,
    onselect: EventHandler<String>,
) -> Element {
    if kind == GatewayKind::Site {
        return rsx! {
            Button {
                id: "osom-use-site".to_string(),
                label: "Use this site",
                tip: "Use the gateway of the site serving this page".to_string(),
                onclick: move |_| onselect.call(url.clone()),
            }
        };
    }
    rsx! {
        Button {
            label: format!("Open {name}"),
            text: "Open ↗",
            variant: Variant::Default,
            onclick: move |_| { let _ = hub::navigate_to_url(&url); },
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn gateway_row_action(
    _name: &str,
    _kind: GatewayKind,
    url: String,
    paired: bool,
    is_active: bool,
    active_paired: bool,
    onselect: EventHandler<String>,
) -> Element {
    if is_active && active_paired {
        return rsx! { span { class: "text-accent font-semibold text-small px-1.5", "✓" } };
    }
    if is_active {
        return rsx! { span { class: "text-faint text-mono px-1", "Selected" } };
    }
    rsx! {
        Button {
            label: format!("Use {url}"),
            text: if paired { "Switch" } else { "Connect" },
            variant: if paired { Variant::Default } else { Variant::Primary },
            onclick: move |_| onselect.call(url.clone()),
        }
    }
}

#[component]
fn ManualGatewaySection(
    initial: Endpoints,
    gateway: Signal<String>,
    error: Signal<Option<String>>,
    mut open: Signal<bool>,
    checking: bool,
    onsave: EventHandler<()>,
    ontest: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let ui = use_context::<Ui>();
    let toggle_text = if cfg!(target_arch = "wasm32") { "Advanced: custom gateway URL" } else { "Enter a gateway URL manually" };

    rsx! {
        div { class: "pt-2 border-0 border-t border-solid border-line flex flex-col gap-2",
            Disclosure {
                id: "osom-custom-url-toggle".to_string(),
                label: toggle_text,
                expanded: open(),
                ontoggle: move |_| open.toggle(),
            }

            if open() {
                div { class: "flex flex-col gap-2",
                    label { r#for: "osom-gateway-url", class: "text-ink type-label", "Gateway URL" }
                    Field {
                        id: "osom-gateway-url".to_string(),
                        value: gateway,
                        placeholder: if cfg!(target_arch = "wasm32") { "/_zeroclaw or https://osom.tailnet.ts.net" } else { "https://osom.tailnet.ts.net" },
                        mono: true,
                        onenter: onsave,
                        onescape: onclose,
                    }
                    if let Some(why) = error.read().as_ref() {
                        div { id: "osom-settings-error", role: "alert", class: "text-alert text-small", "{why}" }
                    }
                    {gateway_recovery(ui, &initial, &gateway.read(), onclose, error)}
                    if cfg!(target_arch = "wasm32") {
                        div { class: "text-faint text-mono",
                            "Cross-origin gateways require CORS. Prefer Open ↗ above to switch between tailnet servers cleanly."
                        }
                    }
                    div { class: "flex items-center gap-1.5",
                        Button {
                            id: "osom-settings-save".to_string(),
                            label: "Save",
                            variant: Variant::Primary,
                            onclick: move |_| onsave.call(()),
                        }
                        Button {
                            id: "osom-gateway-test".to_string(),
                            label: "Test URL",
                            text: "Test URL",
                            variant: Variant::Default,
                            disabled: checking,
                            onclick: move |_| ontest.call(()),
                        }
                    }
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn gateway_recovery(_: Ui, _: &Endpoints, _: &str, _: EventHandler<()>, _: Signal<Option<String>>) -> Element {
    rsx! {}
}

#[cfg(not(target_arch = "wasm32"))]
fn gateway_recovery(
    ui: Ui,
    initial: &Endpoints,
    draft: &str,
    onclose: EventHandler<()>,
    mut error: Signal<Option<String>>,
) -> Element {
    let Ok(mut next) = initial.with_gateway(draft) else {
        return rsx! {};
    };
    // A v1 filename can contain the original hostname spelling or an explicit default port.
    next.zeroclaw = draft.trim().trim_end_matches('/').to_string();
    if !next.can_recover_gateway().unwrap_or(false) {
        return rsx! {};
    }
    let url = next.account().unwrap_or_default();
    if let Ok(Some((earlier, own))) = next.gateway_recovery_conflict() {
        let (earlier, own) = (earlier.display().to_string(), own.display().to_string());
        return rsx! {
            Banner {
                text: format!("Older data exists for this host, but {url} already has its own offline copy. Osom keeps both rather than choose. Earlier copy: {earlier}. This URL's copy: {own}."),
                tone: Tone::Warn,
            }
        };
    }
    rsx! {
        Banner {
            text: format!("Older data exists for this host. Recover its pairing and queued edits only if {url} is the original gateway URL."),
            tone: Tone::Warn,
            actions: rsx! {
                Button {
                    id: "osom-recover-gateway".to_string(),
                    label: "Recover for this URL",
                    onclick: move |_| match next.recover_gateway().and_then(Live::new) {
                        Ok(live) => {
                            ui.apply_live(live, false);
                            onclose.call(());
                        }
                        Err(why) => error.set(Some(why)),
                    },
                }
            },
        }
    }
}

/// Go back to the gateway of the site serving this page, and forget the
/// address this browser saved instead.
#[cfg(target_arch = "wasm32")]
fn use_site_gateway(ui: Ui, onclose: EventHandler<()>, mut error: Signal<Option<String>>) {
    spawn(async move {
        let site = Endpoints::site_defaults().await;
        let current = ui.live().map(|live| live.endpoints);
        let result = if let Some(active) = current.filter(|e| e.uses_gateway(&site.zeroclaw)) {
            active.use_site_gateway()
        } else {
            Live::new(site.clone()).and_then(|live| {
                site.use_site_gateway()?;
                ui.apply_live(live, true);
                Ok(())
            })
        };
        match result {
            Ok(()) => onclose.call(()),
            Err(why) => error.set(Some(why)),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_gateway_the_line_is_a_sentence_and_a_url_is_mono() {
        assert!(!gateway_url_class("").contains("font-mono"), "the hint reads as words");
        assert!(display_gateway_url("").starts_with("Choose a gateway"));
        assert!(gateway_url_class("https://box.tail0.ts.net:8444").contains("font-mono"));
    }

    #[test]
    fn an_unverified_gateway_is_named_by_its_machine_or_its_whole_address() {
        assert_eq!(display_gateway_name("https://box.tail0.ts.net:8444", None), "box :8444");
        assert_eq!(display_gateway_name("http://127.0.0.1:18845", None), "127.0.0.1 :18845");
        assert_eq!(display_gateway_name("", None), "Not connected");
    }
}
