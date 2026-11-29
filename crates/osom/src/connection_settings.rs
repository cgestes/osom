//! The gateway draft and discovery results live only while this form is open.
use super::*;
use margin_ui::MenuSeparator;

#[derive(Clone, PartialEq)]
enum Lookup {
    Idle,
    Searching,
    Finished(Result<Vec<String>, String>),
}

#[component]
pub(super) fn ConnectionSettings(onback: EventHandler<()>, onclose: EventHandler<()>) -> Element {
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
    let mut lookup = use_signal(|| Lookup::Idle);
    let search = move |_| {
        if *lookup.peek() == Lookup::Searching {
            return;
        }
        let current = gateway.peek().clone();
        lookup.set(Lookup::Searching);
        spawn(async move {
            lookup.set(Lookup::Finished(
                hub::discovery::find_gateways(&current).await,
            ));
        });
    };
    let save = use_callback(move |()| {
        let current = ui.live().map(|l| l.endpoints);
        let result = current
            .as_ref()
            .unwrap_or(&initial)
            .with_gateway(&gateway.peek())
            .and_then(|next| {
                if current.as_ref() != Some(&next) {
                    let live = Live::new(next.clone())?;
                    next.save()?;
                    ui.apply_live(live, true);
                }
                Ok(())
            });
        match result {
            Ok(()) => onclose.call(()),
            Err(why) => error.set(Some(why)),
        }
    });

    let state = lookup.read().clone();
    let searching = state == Lookup::Searching;
    let search_label = if cfg!(target_arch = "wasm32") {
        "Check this site"
    } else {
        "Find on Tailscale"
    };
    let empty = if cfg!(target_arch = "wasm32") {
        "This site did not answer as an Osom gateway."
    } else if cfg!(target_os = "ios") {
        "No Osom gateway answered at the known Tailscale addresses."
    } else {
        "No Osom gateway answered on this tailnet."
    };
    rsx! {
        div { class: "flex items-center gap-1.5 px-1 pb-1",
            Button { label: "Back to status", icon: Icon::Back, variant: Variant::Icon, onclick: onback }
            span { class: "font-semibold text-[12.5px] text-ink", "Connection settings" }
        }
        MenuSeparator {}
        div { class: "flex flex-col gap-2 px-1.5 py-1.5",
            label { r#for: "osom-gateway-url", class: "text-ink type-label", "Gateway URL" }
            div { class: "flex h-[30px] px-[9px] overflow-hidden whitespace-nowrap border border-solid border-line-strong rounded-md bg-surface font-mono text-[12px]/[30px] focus-within:border-accent",
                TextField {
                    id: "osom-gateway-url".to_string(), value: gateway, placeholder: "https://osom.tailnet.ts.net",
                    onenter: save, onescape: onback,
                }
            }
            if let Some(why) = error.read().as_ref() {
                div { id: "osom-settings-error", role: "alert", class: "text-alert text-[11.5px]", "{why}" }
            }
            {gateway_recovery(ui, &initial, &gateway.read(), onclose, error)}
            div { class: "flex",
                Button {
                    id: "osom-find-gateways".to_string(), label: search_label, icon: Icon::Search,
                    text: if searching { "Checking…".to_string() } else { search_label.to_string() },
                    disabled: searching, onclick: search,
                }
            }
            if cfg!(target_os = "ios") && state == Lookup::Idle {
                div { class: "text-muted text-[11.5px]", "Checks osom in MagicDNS and the hosts from your Mac install." }
            }
            if let Lookup::Finished(result) = state {
                div { role: "status", class: "text-muted text-[11.5px]",
                    match result {
                        Err(why) => rsx! { "{why}" },
                        Ok(urls) if urls.is_empty() => rsx! { "{empty}" },
                        Ok(urls) => rsx! {
                            div { class: "mb-1 font-medium text-ink",
                                if urls.len() == 1 { "1 gateway found" } else { "{urls.len()} gateways found" }
                            }
                            div { class: "flex flex-col gap-1 max-h-[210px] overflow-y-auto",
                                for url in urls {
                                    button {
                                        key: "{url}", type: "button",
                                        class: "text-left text-accent font-mono text-[11.5px] break-all p-2 border border-solid border-line rounded-md bg-surface hover:bg-pale cursor-pointer focus-visible:outline-accent",
                                        aria_label: "Use {url}", aria_pressed: *gateway.read() == url,
                                        onclick: { let url = url.clone(); move |_| { gateway.set(url.clone()); error.set(None); } },
                                        if *gateway.read() == url { "✓ " }
                                        "{url}"
                                    }
                                }
                            }
                        },
                    }
                }
            }
        }
        MenuSeparator {}
        div { class: "flex items-center gap-1.5 px-1.5 py-1",
            Button { id: "osom-settings-save".to_string(), label: "Save", variant: Variant::Primary, onclick: save }
            Button { label: "Cancel", variant: Variant::Ghost, onclick: onback }
            {site_reset(onclose, error)}
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn gateway_recovery(ui: Ui, initial: &Endpoints, draft: &str, onclose: EventHandler<()>, mut error: Signal<Option<String>>) -> Element {
    let Ok(mut next) = initial.with_gateway(draft) else { return rsx! {} };
    // A v1 filename can contain the original hostname spelling or an explicit default port.
    next.zeroclaw = draft.trim().trim_end_matches('/').to_string();
    if !next.can_recover_gateway().unwrap_or(false) { return rsx! {}; }
    let url = next.account().unwrap_or_default();
    rsx! {
        div { class: "flex flex-col gap-1 text-muted text-[11.5px]",
            p { class: "m-0 break-all", "Older data exists for this host. Recover its pairing and queued edits only if {url} is the original gateway URL." }
            Button {
                id: "osom-recover-gateway".to_string(), label: "Recover for this URL",
                onclick: move |_| match next.recover_gateway().and_then(Live::new) {
                    Ok(live) => { ui.apply_live(live, false); onclose.call(()); }
                    Err(why) => error.set(Some(why)),
                },
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn gateway_recovery(_: Ui, _: &Endpoints, _: &str, _: EventHandler<()>, _: Signal<Option<String>>) -> Element {
    rsx! {}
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
            label: "Site default", tip: "Restore this site's gateway".to_string(), variant: Variant::Ghost,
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
