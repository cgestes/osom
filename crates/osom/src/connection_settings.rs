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
    h.split('.').next().unwrap_or(&h).to_owned()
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

fn kind_label(kind: GatewayKind) -> Option<&'static str> {
    match kind {
        GatewayKind::Service => Some("Tailscale Service"),
        GatewayKind::Site => Some("Same origin"),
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

#[cfg(target_arch = "wasm32")]
fn spawn_scan(ui: Ui, mut h: ScanHandles, _draft: String, refresh: bool) {
    let seq = next_seq(h.scan_seq);
    h.scan.set(ScanState::Scanning);
    h.streamed.set(Vec::new());
    let active_live = ui.live();
    // The card describes the gateway this browser uses, which is not always
    // the site that serves the page.
    let active = active_live
        .as_ref()
        .map(|l| l.endpoints.zeroclaw.clone())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "/_zeroclaw".into());
    spawn(async move {
        if let Ok(info) = hub::discovery::verify_gateway(&active).await
            && *h.scan_seq.peek() == seq
        {
            h.verify.set(VerifyState::Ok(info));
        }
        let result = if let Some(l) = active_live.filter(Live::paired) {
            l.zc.tailnet_gateways(refresh).await.unwrap_or_else(|why| TailnetDiscovery {
                tailnet: None,
                state: TailscaleState::Unavailable,
                message: Some(why),
                gateways: Vec::new(),
            })
        } else {
            TailnetDiscovery::default()
        };
        if *h.scan_seq.peek() == seq {
            h.scan.set(ScanState::Done(result));
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_scan(ui: Ui, mut h: ScanHandles, draft: String, refresh: bool) {
    let seq = next_seq(h.scan_seq);
    h.scan.set(ScanState::Scanning);
    h.streamed.set(Vec::new());
    let current = ui
        .live()
        .map(|l| l.endpoints.zeroclaw)
        .filter(|s| !s.is_empty())
        .unwrap_or(draft);
    let _ = refresh;
    spawn(async move {
        #[allow(unused_mut)]
        let mut result = hub::discovery::discover_stream(&current, move |gw| {
            if *h.scan_seq.peek() != seq {
                return;
            }
            let mut list = h.streamed.write();
            if !list.iter().any(|existing| existing.url == gw.url) {
                list.push(gw);
                hub::discovery::sort_gateways(&mut list);
            }
        })
        .await;
        #[cfg(target_os = "ios")]
        if let Some(l) = ui.live().filter(Live::paired)
            && let Ok(remote) = l.zc.tailnet_gateways(refresh).await
        {
            for gw in remote.gateways {
                if !result.gateways.iter().any(|g| g.url == gw.url) {
                    result.gateways.push(gw);
                }
            }
            hub::discovery::sort_gateways(&mut result.gateways);
        }
        if *h.scan_seq.peek() != seq {
            return;
        }
        if let Some(active) = result.gateways.iter().find(|g| g.url == current) {
            h.verify.set(VerifyState::Ok(active.clone()));
        }
        h.custom_open.set(result.gateways.is_empty());
        h.streamed.set(result.gateways.clone());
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
    rsx! {
        div {
            id: "osom-connection-backdrop",
            class: "fixed top-0 right-0 bottom-0 left-0 z-[50] flex items-center justify-center p-4 bg-[#0f0e0c6b]",
            onclick: move |_| ui.close_connection(),
            onkeydown: move |e| {
                if e.key() == Key::Named(NamedKey::Escape) {
                    e.stop_propagation();
                    ui.close_connection();
                }
            },
            div {
                id: "osom-connection-dialog",
                role: "dialog",
                aria_modal: "true",
                aria_label: "Connection settings",
                class: "w-full max-w-[480px] max-h-[85vh] flex flex-col border border-solid border-line rounded-lg bg-page shadow-menu overflow-hidden",
                onclick: move |e| e.stop_propagation(),
                div { class: "flex-none flex items-start justify-between gap-3 px-4 py-3 border-0 border-b border-solid border-line bg-surface",
                    div { class: "min-w-0",
                        h1 { class: "m-0 text-ink font-display text-[17px]/[1.25] font-semibold", "Connection" }
                        div { class: "mt-0.5 text-faint text-[11.5px]", "{subtitle}" }
                    }
                    Button {
                        id: "osom-connection-close".to_string(),
                        label: "Close",
                        text: "Close",
                        variant: Variant::Ghost,
                        onclick: move |_| ui.close_connection(),
                    }
                }
                div { class: "flex-auto min-h-0 overflow-y-auto p-4",
                    ConnectionBody { onclose }
                }
            }
        }
    }
}

/// Centered onboarding surface shown when launching Osom on a fresh device
/// before any gateway is configured.
#[cfg(not(target_arch = "wasm32"))]
#[component]
pub(super) fn ConnectionOnboarding() -> Element {
    let onclose = use_callback(move |()| {});
    rsx! {
        div {
            id: "osom-connection-onboarding",
            class: "w-full max-w-[480px] mx-auto my-6 border border-solid border-line rounded-lg bg-surface p-5 shadow-pop",
            div { class: "mb-4",
                div { class: CRUMB, "Osom · First-time setup" }
                h1 { class: "m-0 text-ink font-display text-[22px]/[1.2] font-normal", "Connect to a gateway" }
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
        let result = current
            .as_ref()
            .unwrap_or(&initial_for_apply)
            .with_gateway(&target_url)
            .and_then(|next| {
                let changed = current.as_ref() != Some(&next);
                let is_paired = if changed {
                    let live = Live::new(next.clone())?;
                    next.save()?;
                    let paired = live.paired();
                    ui.apply_live(live, true);
                    paired
                } else {
                    ui.live().as_ref().is_some_and(Live::paired)
                };
                Ok((changed, is_paired, next.zeroclaw))
            });
        match result {
            Ok((changed, is_paired, normalized)) => {
                gateway.set(normalized);
                error.set(None);
                let _ = next_seq(verify_seq);
                verify.set(VerifyState::Idle);
                if is_paired {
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
                        "This session uses ZEROCLAW_TOKEN from the environment; unset it to sign out.".into(),
                        Tone::Warn,
                    )));
                } else {
                    notice.set(Some((
                        "Signed out on this device. Local offline copies were kept.".into(),
                        Tone::Info,
                    )));
                }
            }
            Err(why) => error.set(Some(why)),
        }
    });

    let live = ui.live();
    let paired = live.as_ref().is_some_and(Live::paired);
    let active_url = live.as_ref().map(|l| l.endpoints.zeroclaw.clone()).unwrap_or_default();
    let scan_state = handles.scan.read().clone();
    let tailnet_rows: Vec<DiscoveredGateway> = match &scan_state {
        ScanState::Done(d) => d.gateways.clone(),
        ScanState::Scanning | ScanState::Idle => handles.streamed.read().clone(),
    }
    .into_iter()
    .filter(|g| !cfg!(target_arch = "wasm32") || !g.is_self)
    .collect();

    rsx! {
        div {
            class: "flex flex-col gap-3.5",
            onmounted: move |e| {
                if let Some(h) = ui::capture_scroll(&e) {
                    clipboard_handle.set(Some(h));
                }
            },

            if let Some((msg, tone)) = notice.read().clone() {
                Banner { text: msg, tone }
            }

            CurrentGatewayCard {
                configured: live.is_some(),
                paired,
                active_url: active_url.clone(),
                verify: verify.read().clone(),
                ontest: move |url| test_url.call(url),
                onsignout: sign_out,
            }

            if live.is_some() && !paired {
                InlinePairingCard {
                    clipboard_handle,
                    onpaired: move |()| {
                        notice.set(None);
                        onclose.call(());
                    },
                }
            }

            TailscaleSection {
                scan_state,
                rows: tailnet_rows,
                active_url,
                paired,
                onrescan: move |()| run_scan.call(true),
                onselect: apply_gateway,
            }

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

#[component]
fn CurrentGatewayCard(
    configured: bool,
    paired: bool,
    active_url: String,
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
    let checking = verify == VerifyState::Checking;

    rsx! {
        div { class: "flex flex-col gap-1.5",
            div { class: "flex items-center justify-between gap-2",
                span { class: "text-faint type-label uppercase",
                    if cfg!(target_arch = "wasm32") { "This server" } else { "Current gateway" }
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
                            span { class: "font-semibold text-[13.5px] text-ink", "{name}" }
                            if cfg!(target_arch = "wasm32") && active_url.starts_with('/') {
                                Badge { text: "Same origin".to_string(), tone: Tone::Neutral }
                            }
                        }
                        div { class: "mt-0.5 font-mono text-[11px] text-faint break-all", "{url_text}" }
                    }
                    if let Some(ms) = verified_info.and_then(|v| v.latency_ms) {
                        span { class: "flex-none font-mono text-[11px] text-faint", "{ms} ms" }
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
                        if paired {
                            Button {
                                id: "osom-connection-signout".to_string(),
                                label: "Sign out",
                                text: "Sign out",
                                variant: Variant::Ghost,
                                danger: true,
                                onclick: move |_| onsignout.call(()),
                            }
                        }
                    }
                }
                match verify {
                    VerifyState::Ok(info) => rsx! {
                        div { class: "text-[11.5px] text-ok",
                            "Reachable · {info.name}"
                            if let Some(ms) = info.latency_ms { " ({ms} ms)" }
                        }
                    },
                    VerifyState::Err(why) => rsx! {
                        div { role: "alert", class: "text-[11.5px] text-alert", "{why}" }
                    },
                    _ => rsx! {},
                }
            }
        }
    }
}

#[component]
fn InlinePairingCard(
    clipboard_handle: Signal<Option<ui::ScrollHandle>>,
    onpaired: EventHandler<()>,
) -> Element {
    let ui = use_context::<Ui>();
    let mut code = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut copied = use_signal(|| false);

    let submit = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        let Some(l) = ui.live() else {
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
        spawn(async move {
            let result = hub::pair(&l.endpoints, &raw).await;
            busy.set(false);
            let Some(current) = ui
                .live()
                .filter(|now| now.endpoints.zeroclaw == l.endpoints.zeroclaw)
            else {
                return;
            };
            match result.and_then(|_| Live::new(current.endpoints)) {
                Ok(next_live) => {
                    code.set(String::new());
                    error.set(None);
                    ui.apply_live(next_live, false);
                    onpaired.call(());
                }
                Err(why) => error.set(Some(why)),
            }
        });
    });

    let device_noun = if cfg!(target_arch = "wasm32") { "this browser" } else { "this device" };

    rsx! {
        div {
            id: "osom-inline-pairing",
            class: "p-3 border border-solid border-accent-soft rounded-lg bg-wash flex flex-col gap-2",
            span { class: "text-accent-deep type-label uppercase", "Pair {device_noun}" }
            p { class: "m-0 text-muted text-[12px]",
                "Run this on your ZeroClaw host to generate a one-time pairing code:"
            }
            div { class: "flex items-center justify-between gap-2 px-2.5 py-1.5 border border-solid border-line rounded-md bg-surface font-mono text-[11px] text-ink",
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
                div { class: "flex-auto flex h-[30px] px-[9px] overflow-hidden border border-solid border-line-strong rounded-md bg-surface font-mono text-[12.5px]/[30px] focus-within:border-accent",
                    TextField {
                        id: "osom-pair-code".to_string(),
                        value: code,
                        placeholder: "Pairing code",
                        onenter: submit,
                    }
                }
                Button {
                    id: "osom-pair-submit".to_string(),
                    label: "Pair",
                    text: if busy() { "Pairing…" } else { "Pair" },
                    variant: Variant::Primary,
                    disabled: busy(),
                    onclick: move |_| submit.call(()),
                }
            }
            if let Some(why) = error.read().as_ref() {
                div { role: "alert", class: "text-alert text-[11.5px]", "{why}" }
            }
        }
    }
}

#[component]
fn TailscaleSection(
    scan_state: ScanState,
    rows: Vec<DiscoveredGateway>,
    active_url: String,
    paired: bool,
    onrescan: EventHandler<()>,
    onselect: EventHandler<String>,
) -> Element {
    let searching = scan_state == ScanState::Scanning;
    let (badge_text, badge_tone) = scan_badge(&scan_state, rows.len());
    let title = if cfg!(target_arch = "wasm32") { "Other gateways on your tailnet" } else { "Available on Tailscale" };
    let rescan_label = if cfg!(target_arch = "wasm32") { "Check tailnet" } else { "Find on Tailscale" };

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

            if cfg!(target_arch = "wasm32") && !paired {
                div { class: "p-3 border border-solid border-line rounded-lg bg-surface text-muted text-[12px]",
                    "Pair this browser above to discover other Osom gateways on your tailnet."
                }
            } else {
                if let ScanState::Done(ref d) = scan_state {
                    if let Some(ref msg) = d.message
                        && rows.is_empty()
                    {
                        Banner {
                            text: msg.clone(),
                            tone: if cfg!(target_arch = "wasm32") { Tone::Neutral } else { Tone::Warn },
                        }
                    } else if rows.is_empty() {
                        div { class: "p-3 border border-dashed border-line-strong rounded-lg text-faint text-[12px]",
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

                if !rows.is_empty() {
                    div { class: "flex flex-col border border-solid border-line rounded-lg bg-surface overflow-hidden max-h-[220px] overflow-y-auto",
                        for gw in rows {
                            GatewayRow {
                                key: "{gw.url}",
                                is_active: !active_url.is_empty() && active_url == gw.url,
                                active_paired: paired,
                                gw,
                                onselect,
                            }
                        }
                        if searching {
                            div { class: "px-3 py-2 text-faint text-[11.5px]",
                                "Checking remaining online peers on Tailscale…"
                            }
                        }
                    }
                } else if searching {
                    div { class: "p-3 border border-solid border-line rounded-lg bg-surface text-faint text-[12px]",
                        "Scanning Tailscale peers and services…"
                    }
                }
            }
        }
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
                    span { class: "font-semibold text-[12.5px] text-ink truncate", "{gw.name}" }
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
                div { class: "mt-0.5 flex items-center gap-1.5 flex-wrap text-[11px] text-faint",
                    span { class: "font-mono break-all", "{gw.url}" }
                    if let Some(ref os) = gw.os { span { "· {os}" } }
                    if let Some(ms) = gw.latency_ms { span { "· {ms} ms" } }
                }
            }
            div { class: "flex-none",
                {gateway_row_action(&gw.name, url, gw.paired, is_active, active_paired, onselect)}
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn gateway_row_action(
    name: &str,
    url: String,
    _paired: bool,
    _is_active: bool,
    _active_paired: bool,
    _onselect: EventHandler<String>,
) -> Element {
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
    url: String,
    paired: bool,
    is_active: bool,
    active_paired: bool,
    onselect: EventHandler<String>,
) -> Element {
    if is_active && active_paired {
        return rsx! { span { class: "text-accent font-semibold text-[12px] px-1.5", "✓" } };
    }
    if is_active {
        return rsx! { span { class: "text-faint text-[11px] px-1", "Selected" } };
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
    let toggle_text = match (open(), cfg!(target_arch = "wasm32")) {
        (true, true) => "▾ Advanced: custom gateway URL",
        (false, true) => "▸ Advanced: custom gateway URL",
        (true, false) => "▾ Enter a gateway URL manually",
        (false, false) => "▸ Enter a gateway URL manually",
    };

    rsx! {
        div { class: "pt-2 border-0 border-t border-solid border-line flex flex-col gap-2",
            div { class: "flex items-center justify-between gap-2",
                Button {
                    id: "osom-custom-url-toggle".to_string(),
                    label: "Enter a gateway URL manually",
                    text: toggle_text,
                    variant: Variant::Ghost,
                    onclick: move |_| open.toggle(),
                }
                {site_reset(onclose, error)}
            }

            if open() {
                div { class: "flex flex-col gap-2",
                    label { r#for: "osom-gateway-url", class: "text-ink type-label", "Gateway URL" }
                    div { class: "flex h-[30px] px-[9px] overflow-hidden whitespace-nowrap border border-solid border-line-strong rounded-md bg-surface font-mono text-[12px]/[30px] focus-within:border-accent",
                        TextField {
                            id: "osom-gateway-url".to_string(),
                            value: gateway,
                            placeholder: if cfg!(target_arch = "wasm32") { "/_zeroclaw or https://osom.tailnet.ts.net" } else { "https://osom.tailnet.ts.net" },
                            onenter: onsave,
                            onescape: onclose,
                        }
                    }
                    if let Some(why) = error.read().as_ref() {
                        div { id: "osom-settings-error", role: "alert", class: "text-alert text-[11.5px]", "{why}" }
                    }
                    {gateway_recovery(ui, &initial, &gateway.read(), onclose, error)}
                    if cfg!(target_arch = "wasm32") {
                        div { class: "text-faint text-[11px]",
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
            div { class: "flex flex-col gap-1.5 p-2.5 border border-solid border-warn-line rounded-md bg-warn-wash text-warn-ink text-[11.5px]",
                p { class: "m-0 break-all", "Older data exists for this host, but {url} already has its own offline copy. Osom keeps both rather than choose. Earlier copy: {earlier}. This URL's copy: {own}." }
            }
        };
    }
    rsx! {
        div { class: "flex flex-col gap-1.5 p-2.5 border border-solid border-warn-line rounded-md bg-warn-wash text-warn-ink text-[11.5px]",
            p { class: "m-0 break-all", "Older data exists for this host. Recover its pairing and queued edits only if {url} is the original gateway URL." }
            div { class: "flex",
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
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn site_reset(_: EventHandler<()>, _: Signal<Option<String>>) -> Element {
    rsx! {}
}

#[cfg(target_arch = "wasm32")]
fn site_reset(onclose: EventHandler<()>, mut error: Signal<Option<String>>) -> Element {
    let ui = use_context::<Ui>();
    if Endpoints::load_saved().is_none() {
        return rsx! {};
    }
    rsx! {
        Button {
            label: "Use this server",
            text: "Use this server",
            tip: "Restore this site's gateway".to_string(),
            variant: Variant::Ghost,
            onclick: move |_| {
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
            },
        }
    }
}
