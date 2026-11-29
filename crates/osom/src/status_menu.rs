//! Compact status pill and popover menu in the titlebar: shows live Space &
//! ZeroClaw status, manual Refresh, Space management, and Connection Settings
//! on both native desktop and web.
use super::*;
use margin_ui::{MenuItem, MenuSeparator, Popover};

/// Compact status trigger + popover menu for Space/ZeroClaw health, refresh,
/// and connection settings.
#[component]
pub(super) fn StatusMenu() -> Element {
    let mut ui = use_context::<Ui>();
    let mut settings_view = use_signal(|| false);
    let mut space = use_signal(String::new);
    let mut zeroclaw = use_signal(String::new);
    let mut agent = use_signal(String::new);
    let mut comment_agent = use_signal(String::new);

    let open = (ui.status_menu_open)();
    let live = ui.live();
    let sync = ui.sync.read().clone();
    let paired = live.as_ref().is_some_and(Live::paired);

    let (dot_cls, summary) = match live.as_ref() {
        None => ("bg-alert", "Setup".to_string()),
        Some(_) if sync.syncing => ("bg-warn", "Syncing…".to_string()),
        Some(_) if sync.offline.is_some() => (
            "bg-warn",
            if sync.pending > 0 {
                format!("Offline · {}", sync.pending)
            } else {
                "Offline".into()
            },
        ),
        Some(_) if !paired => ("bg-alert", "Unpaired".to_string()),
        Some(_) if sync.pending > 0 => ("bg-warn", format!("{} pending", sync.pending)),
        Some(_) => ("bg-ok", "Synced".to_string()),
    };

    let close = use_callback(move |()| {
        ui.status_menu_open.set(false);
        settings_view.set(false);
    });

    let open_settings = move |_| {
        let current = ui.live().map(|l| l.endpoints).unwrap_or_else(default_endpoints);
        space.set(current.space);
        zeroclaw.set(current.zeroclaw);
        agent.set(current.agent);
        comment_agent.set(current.comment_agent);
        settings_view.set(true);
    };

    let save_settings = move |_| {
        let mut next = Endpoints::new(space.peek().trim(), zeroclaw.peek().trim(), agent.peek().trim());
        let ca = comment_agent.peek().trim().to_string();
        if !ca.is_empty() {
            next.comment_agent = ca;
        }
        if next.space.is_empty() || next.zeroclaw.is_empty() {
            return;
        }
        let _ = next.save();
        match Live::new(next) {
            Ok(next_live) => {
                ui.sync.set(next_live.space.status());
                ui.live.set(Some(next_live));
                ui.error.set(None);
                close.call(());
                ui.refresh.call(());
                ui.refresh_spaces();
            }
            Err(e) => {
                ui.error.set(Some(e));
                close.call(());
            }
        }
    };

    let space_dot = if live.is_none() {
        "bg-alert"
    } else if sync.pending == 0 && sync.offline.is_none() && !sync.syncing {
        "bg-ok"
    } else {
        "bg-warn"
    };
    let space_state = match (live.is_some(), &sync.offline, sync.syncing, sync.pending) {
        (false, _, _, _) => "Not set".to_string(),
        (true, _, true, _) => "Syncing…".to_string(),
        (true, Some(_), _, n @ 1..) => format!("Offline · {n}"),
        (true, Some(_), _, 0) => "Offline".to_string(),
        (true, None, false, n @ 1..) => format!("{n} pending"),
        (true, None, false, 0) => "Synced".to_string(),
    };
    let zc_dot = if paired { "bg-ok" } else { "bg-alert" };
    let trigger_cls = if open {
        "border-line bg-surface text-ink"
    } else {
        "border-transparent bg-transparent text-muted hover:border-line hover:bg-surface hover:text-ink"
    };

    rsx! {
        div { class: "relative flex-none",
            button {
                id: "osom-status-trigger",
                class: "flex items-center gap-1.5 h-7 m-0 px-2 border border-solid rounded-md type-hint whitespace-nowrap cursor-pointer select-none focus-visible:outline-2 focus-visible:outline-accent focus-visible:outline-offset-1 {trigger_cls}",
                aria_label: "Status and settings: {summary}",
                aria_haspopup: "menu",
                aria_expanded: if open { "true" } else { "false" },
                title: "Status, refresh, and settings",
                onpointerdown: move |e| e.stop_propagation(),
                onclick: move |_| {
                    if open {
                        close.call(());
                    } else {
                        settings_view.set(false);
                        ui.status_menu_open.set(true);
                    }
                },
                span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full {dot_cls}" }
                span { class: "font-medium", "{summary}" }
                span { class: "flex items-center text-faint [&>svg]:w-3 [&>svg]:h-3", {Icon::ChevronDown.svg("")} }
            }

            if open {
                Popover {
                    id: "osom-status-menu".to_string(),
                    class: "absolute top-[calc(100%+6px)] right-0 z-[20] w-[272px] p-1.5 gap-0.5 text-ink font-sans text-[12.5px]".to_string(),
                    role: "menu".to_string(),
                    label: "Status and settings".to_string(),
                    keep_focus: false,
                    if !settings_view() {
                        div { class: "flex flex-col gap-1.5 px-2 py-1.5",
                            if let Some(l) = live.as_ref() {
                                div { class: "flex items-center justify-between gap-2",
                                    div { class: "flex items-center gap-2 min-w-0",
                                        span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full {space_dot}" }
                                        span { class: "font-medium text-ink truncate", "Space · {l.endpoints.space}" }
                                    }
                                    span { class: "flex-none font-mono text-[10.5px] text-faint", "{space_state}" }
                                }
                                div { class: "flex flex-col gap-0.5",
                                    div { class: "flex items-center justify-between gap-2",
                                        div { class: "flex items-center gap-2 min-w-0",
                                            span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full {zc_dot}" }
                                            span { class: "font-medium text-ink truncate", "ZeroClaw · @{l.endpoints.agent}" }
                                        }
                                        span { class: "flex-none font-mono text-[10.5px] text-faint",
                                            if paired { "Paired" } else { "Unpaired" }
                                        }
                                    }
                                    div { class: "pl-[15px] font-mono text-[10.5px] text-faint truncate",
                                        "{host(&l.endpoints.zeroclaw)}"
                                    }
                                }
                            } else {
                                div { class: "text-muted text-[12px]", "Not connected to a ZeroClaw gateway yet." }
                            }
                        }
                        MenuSeparator {}
                        MenuItem {
                            id: "osom-menu-refresh".to_string(),
                            label: "Refresh now".to_string(),
                            icon: Icon::Refresh,
                            disabled: live.is_none(),
                            onclick: move |_| {
                                ui.refresh.call(());
                                ui.refresh_spaces();
                                close.call(());
                            },
                        }
                        MenuItem {
                            id: "osom-menu-spaces".to_string(),
                            label: "Manage spaces…".to_string(),
                            icon: Icon::Folder,
                            onclick: move |_| {
                                close.call(());
                                ui.go(Place::Spaces);
                            },
                        }
                        MenuItem {
                            id: "osom-menu-settings".to_string(),
                            label: "Connection settings…".to_string(),
                            icon: Icon::Sliders,
                            onclick: open_settings,
                        }
                        if live.is_some() && !paired {
                            MenuSeparator {}
                            MenuItem {
                                id: "osom-menu-pair".to_string(),
                                label: "Pair this device…".to_string(),
                                icon: Icon::Spark,
                                onclick: move |_| {
                                    close.call(());
                                    ui.chat_open.set(true);
                                    ui.column.set(Column::Chat);
                                    ui.save_layout();
                                },
                            }
                        }
                    } else {
                        div { class: "flex items-center gap-1.5 px-1 pb-1",
                            Button {
                                label: "Back to status",
                                icon: Icon::Back,
                                variant: Variant::Icon,
                                onclick: move |_| settings_view.set(false),
                            }
                            span { class: "font-semibold text-[12.5px] text-ink", "Connection settings" }
                        }
                        MenuSeparator {}
                        div { class: "flex flex-col gap-2 px-1.5 py-1.5",
                            SettingsField { label: "Space", value: space, placeholder: "home" }
                            SettingsField { label: "ZeroClaw URL", value: zeroclaw, placeholder: "https://host.tailnet.ts.net" }
                            SettingsField { label: "Agent alias", value: agent, placeholder: "home" }
                            SettingsField { label: "Comment agent", value: comment_agent, placeholder: "scribe" }
                            div { class: "flex items-center gap-1.5 pt-1",
                                Button { id: "osom-settings-save".to_string(), label: "Save", variant: Variant::Primary, onclick: save_settings }
                                {reset_or_cancel_button(settings_view, space, zeroclaw, agent, comment_agent)}
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SettingsField(label: &'static str, value: Signal<String>, placeholder: &'static str) -> Element {
    rsx! {
        div { class: "flex flex-col gap-0.5",
            span { class: "text-faint type-label uppercase", "{label}" }
            div { class: "flex h-[30px] px-[9px] border border-solid border-line-strong rounded-md bg-surface font-mono text-[12px]/[30px]",
                TextField { value, placeholder }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn default_endpoints() -> Endpoints {
    Endpoints::load().unwrap_or_else(|_| Endpoints::new("home", "", "home"))
}

#[cfg(target_arch = "wasm32")]
fn default_endpoints() -> Endpoints {
    Endpoints::web_defaults()
}

#[cfg(not(target_arch = "wasm32"))]
fn reset_or_cancel_button(
    mut settings_view: Signal<bool>,
    _space: Signal<String>,
    _zeroclaw: Signal<String>,
    _agent: Signal<String>,
    _comment_agent: Signal<String>,
) -> Element {
    rsx! {
        Button {
            label: "Cancel",
            variant: Variant::Ghost,
            onclick: move |_| settings_view.set(false),
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn reset_or_cancel_button(
    mut settings_view: Signal<bool>,
    mut space: Signal<String>,
    mut zeroclaw: Signal<String>,
    mut agent: Signal<String>,
    mut comment_agent: Signal<String>,
) -> Element {
    let mut ui = use_context::<Ui>();
    let reset = move |_| {
        Endpoints::clear_saved();
        ui.status_menu_open.set(false);
        settings_view.set(false);
        spawn(async move {
            if let Ok(e) = Endpoints::load_web().await {
                space.set(e.space.clone());
                zeroclaw.set(e.zeroclaw.clone());
                agent.set(e.agent.clone());
                comment_agent.set(e.comment_agent.clone());
                ui.live.set(Live::new(e).ok());
                ui.refresh.call(());
                ui.refresh_spaces();
            }
        });
    };
    rsx! {
        Button { label: "Reset", variant: Variant::Ghost, onclick: reset }
    }
}
