//! Compact status pill and popover menu in the titlebar: shows live Space &
//! ZeroClaw status, manual Refresh, Space management, and opens the Connection
//! dialog on both native (macOS/iOS) and web.
use super::*;
use crate::connection_settings::gateway_display_host;
use margin_ui::{MenuItem, MenuSeparator, Popover};

/// Derived health dots and labels for the trigger pill and status menu rows.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ConnectionView {
    trigger_dot: &'static str,
    summary: String,
    space_dot: &'static str,
    space_state: String,
    zc_dot: &'static str,
}

impl ConnectionView {
    fn build(configured: bool, has_space: bool, paired: bool, sync: &hub::Status) -> Self {
        if !configured {
            return Self {
                trigger_dot: "bg-alert",
                summary: "Setup".into(),
                space_dot: "bg-alert",
                space_state: "Not set".into(),
                zc_dot: "bg-alert",
            };
        }
        let (space_dot, space_state) = if !has_space {
            ("bg-line-strong", "No space".into())
        } else {
            match (&sync.offline, sync.syncing, sync.pending) {
                (_, true, _) => ("bg-warn", "Syncing…".into()),
                (Some(_), false, n @ 1..) => ("bg-warn", format!("Offline · {n}")),
                (Some(_), false, 0) => ("bg-warn", "Offline".into()),
                (None, false, n @ 1..) => ("bg-warn", format!("{n} pending")),
                (None, false, 0) => ("bg-ok", "Synced".into()),
            }
        };
        let zc_dot = if paired { "bg-ok" } else { "bg-alert" };
        let (trigger_dot, summary) = if has_space && (sync.syncing || sync.offline.is_some()) {
            (space_dot, space_state.clone())
        } else if !paired {
            ("bg-alert", "Unpaired".into())
        } else {
            (space_dot, space_state.clone())
        };
        Self {
            trigger_dot,
            summary,
            space_dot,
            space_state,
            zc_dot,
        }
    }
}

/// Compact status trigger + popover menu for Space/ZeroClaw health, refresh,
/// spaces, and connection settings.
#[component]
pub(super) fn StatusMenu() -> Element {
    let mut ui = use_context::<Ui>();
    let open = (ui.status_menu_open)();
    let live = ui.live();
    let sync = ui.sync.read().clone();
    let paired = live.as_ref().is_some_and(Live::paired);
    let has_space = live
        .as_ref()
        .is_some_and(|l| l.space.is_some() && !l.endpoints.space.is_empty());
    let view = ConnectionView::build(live.is_some(), has_space, paired, &sync);

    let close = use_callback(move |()| {
        ui.status_menu_open.set(false);
    });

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
                aria_label: "Status and settings: {view.summary}",
                aria_haspopup: "menu",
                aria_expanded: if open { "true" } else { "false" },
                title: "Status, refresh, and settings",
                onpointerdown: move |e| e.stop_propagation(),
                onclick: move |_| {
                    if open {
                        close.call(());
                    } else {
                        ui.status_menu_open.set(true);
                    }
                },
                span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full {view.trigger_dot}" }
                span { class: "font-medium", "{view.summary}" }
                span { class: "flex items-center text-faint [&>svg]:w-3 [&>svg]:h-3", {Icon::ChevronDown.svg("")} }
            }

            if open {
                Popover {
                    id: "osom-status-menu".to_string(),
                    class: "absolute top-[calc(100%+6px)] right-0 z-[20] w-[272px] p-1.5 gap-0.5 text-ink font-sans text-control".to_string(),
                    role: "menu".to_string(),
                    label: "Status and settings".to_string(),
                    keep_focus: false,
                    div { class: "flex flex-col gap-1.5 px-2 py-1.5",
                        if let Some(l) = live.as_ref() {
                            {
                                // The space and its agent, then the gateway that serves them.
                                let host = gateway_display_host(&l.endpoints.zeroclaw);
                                let gateway_name = host.split('.').next().unwrap_or(&host).to_owned();
                                let space_title = ui.active_space_title();
                                let space_name = if l.endpoints.space.is_empty() {
                                    "No space".to_string()
                                } else if space_title.is_empty() {
                                    l.endpoints.space.clone()
                                } else {
                                    space_title
                                };
                                rsx! {
                                    div { id: "osom-status-space", class: "flex flex-col gap-0.5",
                                        div { class: "flex items-center justify-between gap-2",
                                            div { class: "flex items-center gap-2 min-w-0",
                                                span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full {view.space_dot}" }
                                                span { class: "font-medium text-ink truncate", "{space_name}" }
                                            }
                                            span { class: "flex-none font-mono text-label text-faint", "{view.space_state}" }
                                        }
                                        if !l.endpoints.agent.is_empty() {
                                            div { class: "pl-[15px] font-mono text-label text-faint truncate",
                                                "Space · @{l.endpoints.agent}"
                                                if let Some(model) = ui.model_of(&l.endpoints.agent) { " · {model}" }
                                            }
                                        }
                                    }
                                    div { id: "osom-status-gateway", class: "flex flex-col gap-0.5",
                                        div { class: "flex items-center justify-between gap-2",
                                            div { class: "flex items-center gap-2 min-w-0",
                                                span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full {view.zc_dot}" }
                                                span { class: "font-medium text-ink truncate", "{gateway_name}" }
                                            }
                                            span { class: "flex-none font-mono text-label text-faint",
                                                if paired { "Paired" } else { "Unpaired" }
                                            }
                                        }
                                        div { class: "pl-[15px] font-mono text-label text-faint truncate", "Gateway · {host}" }
                                    }
                                }
                            }
                        } else {
                            div { class: "text-muted text-small", "Not connected to a ZeroClaw gateway yet." }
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
                            ui.refresh_agent_model();
                            close.call(());
                        },
                    }
                    MenuItem {
                        id: "osom-menu-spaces".to_string(),
                        label: "Manage spaces…".to_string(),
                        icon: Icon::Folder,
                        onclick: move |_| {
                            close.call(());
                            ui.open_spaces();
                        },
                    }
                    MenuItem {
                        id: "osom-menu-settings".to_string(),
                        label: "Connection…".to_string(),
                        icon: Icon::Sliders,
                        onclick: move |_| {
                            close.call(());
                            ui.open_connection();
                        },
                    }
                    MenuSeparator {}
                    appearance::ThemeSwitch {}
                    if live.is_some() && !paired {
                        MenuSeparator {}
                        MenuItem {
                            id: "osom-menu-pair".to_string(),
                            label: "Pair this device…".to_string(),
                            icon: Icon::Spark,
                            onclick: move |_| {
                                close.call(());
                                ui.open_connection();
                            },
                        }
                    }
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn connection_view_derives_consistent_dots_and_summaries() {
        let ok = hub::Status::default();
        assert_eq!(ConnectionView::build(false, false, false, &ok).summary, "Setup");
        assert_eq!(ConnectionView::build(true, true, true, &ok).summary, "Synced");
        assert_eq!(ConnectionView::build(true, false, true, &ok).summary, "No space");
        assert_eq!(ConnectionView::build(true, true, false, &ok).summary, "Unpaired");

        let syncing = hub::Status { syncing: true, ..Default::default() };
        assert_eq!(ConnectionView::build(true, true, true, &syncing).summary, "Syncing…");

        let offline_pending = hub::Status {
            offline: Some("timeout".into()),
            pending: 3,
            ..Default::default()
        };
        let v = ConnectionView::build(true, true, true, &offline_pending);
        assert_eq!(v.summary, "Offline · 3");
        assert_eq!(v.space_dot, "bg-warn");
    }
}
