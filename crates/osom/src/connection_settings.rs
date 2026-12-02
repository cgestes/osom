//! Focused Connection Settings dialog and first-run onboarding panel:
//! strictly scoped to the ZeroClaw gateway URL, Tailscale discovery, and
//! device pairing (never spaces, agents, or comment agents).
//!
//! `ConnectionBody` holds the state and what it does, and derives what to
//! show once (`view.rs`). The Mac draws that in its dialog (`desk.rs`), a
//! phone in a sheet (`phone/connection.rs`).
mod desk;
mod view;

use super::*;
use desk::DeskConnection;
use hub::discovery::{DiscoveredGateway, GatewayKind, TailnetDiscovery, TailscaleState};
pub(crate) use view::{
    ConnectionActions, ConnectionData, GatewayCard, Link, MORE_COMING, RowAction, TailnetList, TailnetNote, TailnetRow,
    UsedGateway, use_verb,
};
use view::{capitalize, found, kind_label};

const PAIR_COMMAND: &str = "zeroclaw gateway get-paircode --new";

/// What first-run setup asks of the person.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const SETUP_HINT: &str =
    "Pick an Osom gateway on your tailnet or enter its URL, then pair this device. Spaces and agents load from the server.";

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

/// A gateway's short name: `box :8443`, `127.0.0.1 :18845`, or the page's
/// own server's (`osom :8444`).
pub(super) fn gateway_name(url: &str) -> String {
    let h = gateway_display_host(url);
    // The page's own server comes back as the page's whole host: cut it too.
    if url.starts_with('/') { host(&h) } else { h }
}

/// How the dialog names the device it runs on.
pub(super) fn device_noun() -> &'static str {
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

/// Gateway settings, Tailscale discovery and inline device pairing: a
/// centred dialog on a Mac, a sheet on a phone.
#[component]
pub(super) fn ConnectionDialog() -> Element {
    let ui = use_context::<Ui>();
    let onclose = use_callback(move |()| ui.close_connection());
    if (ui.phone)() {
        return rsx! { phone::ConnectionSheet {} };
    }
    rsx! {
        Dialog {
            id: "osom-connection-dialog",
            label: "Connection settings",
            title: "Connection",
            meta: if cfg!(target_arch = "wasm32") { "Gateway & tailnet servers" } else { "ZeroClaw gateway & device pairing" },
            width: "max-w-[480px]",
            onclose,
            action: rsx! {
                Button {
                    id: "osom-connection-close".to_string(),
                    label: "Close connection settings",
                    icon: Icon::Close,
                    variant: Variant::Icon,
                    onclick: move |_| ui.close_connection(),
                }
            },
            ConnectionBody { onclose }
        }
    }
}

/// What a device shows before it has a gateway: a centred card on a Mac,
/// the screen itself on a phone.
#[cfg(not(target_arch = "wasm32"))]
#[component]
pub(super) fn ConnectionOnboarding() -> Element {
    let ui = use_context::<Ui>();
    if (ui.phone)() {
        return rsx! { phone::ConnectionSetup {} };
    }
    rsx! {
        div {
            id: "osom-connection-onboarding",
            class: "w-full max-w-[480px] mx-auto my-6 border border-solid border-line rounded-lg bg-surface p-5 shadow-pop",
            div { class: "mb-4",
                div { class: CRUMB, "Osom · First-time setup" }
                h1 { class: "m-0 text-ink type-title", "Connect to a gateway" }
                div { class: PAGE_META, "{SETUP_HINT}" }
            }
            ConnectionBody { onclose: |_| {} }
        }
    }
}

/// The connection settings' state and what they do. What they show is
/// derived once, for the Mac's dialog or a phone's sheet to draw.
#[component]
pub(crate) fn ConnectionBody(onclose: EventHandler<()>) -> Element {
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
    let rescan = use_callback(move |()| run_scan.call(true));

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

    let copy = use_callback(move |text: String| copy_command(clipboard_handle.peek().as_ref(), text));
    let actions = ConnectionActions { test: test_url, copy, unpair: sign_out, rescan, select: pick, switch: apply_gateway, forget };

    let live = ui.live();
    let paired = live.as_ref().is_some_and(Live::paired);
    let scan = handles.scan.read().clone();
    let found = found(&scan, &handles.streamed.read());
    let data = ConnectionData {
        notice: notice.read().clone(),
        gateway: GatewayCard::of(live.as_ref(), ui.spaces.read().iter().filter(|s| s.enabled).count(), &verify.read()),
        used_before: UsedGateway::list(
            &known.read(),
            live.as_ref().map(|l| &l.endpoints),
            &found,
            matches!(scan, ScanState::Done(_)),
            Endpoints::has_token_for,
        ),
        tailnet: TailnetList::of(&scan, &found, paired),
    };

    let pairing = if let Some(target) = pending.read().clone() {
        Some(rsx! {
            InlinePairingCard {
                key: "{target.zeroclaw}",
                copy,
                target,
                onpaired: move |()| {
                    pending.set(None);
                    notice.set(None);
                    onclose.call(());
                },
                oncancel: move |()| pending.set(None),
            }
        })
    } else if live.is_some() && !paired {
        Some(rsx! {
            InlinePairingCard {
                copy,
                onpaired: move |()| {
                    notice.set(None);
                    onclose.call(());
                },
            }
        })
    } else {
        None
    };
    let manual = rsx! {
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
    };

    let phone = (ui.phone)();
    rsx! {
        div {
            class: if phone { "flex flex-col pb-6" } else { "flex flex-col gap-3.5" },
            onmounted: move |e| {
                if let Some(h) = ui::capture_scroll(&e) {
                    clipboard_handle.set(Some(h));
                }
            },
            if phone {
                phone::PhoneConnection { data, actions, pairing, manual }
            } else {
                DeskConnection { data, actions, pairing, manual }
            }
        }
    }
}

/// Pair this device: with the current gateway, or with `target`, a gateway
/// to switch to once it accepts the code (the current one stays meanwhile).
#[component]
fn InlinePairingCard(
    copy: Callback<String, bool>,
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
                        if copy.call(PAIR_COMMAND.into()) {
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

/// Every address the last scan tried and what it said, behind a disclosure:
/// the answer to "why isn't my server listed?".
#[component]
pub(crate) fn CheckedList(checked: Vec<hub::discovery::Checked>) -> Element {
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
