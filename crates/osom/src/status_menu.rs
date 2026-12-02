//! Compact status pill and popover menu in the titlebar: shows live Space &
//! ZeroClaw status, manual Refresh, Space management, and opens the Connection
//! dialog on both native (macOS/iOS) and web.
use super::*;
use crate::connection_settings::{gateway_display_host, gateway_name};
use hub::reach::Trouble;
use margin_ui::{Align, MenuButton, MenuItem, MenuSeparator};

/// Derived health dots and labels for the trigger pill and status menu rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ConnectionView {
    pub(super) trigger_dot: &'static str,
    pub(super) summary: String,
    pub(super) space_dot: &'static str,
    pub(super) space_state: String,
    pub(super) zc_dot: &'static str,
    pub(super) zc_state: &'static str,
}

impl ConnectionView {
    /// The window's connection to `live`, as the status menu and a phone's
    /// Settings show it.
    pub(super) fn of(ui: &Ui, live: Option<&Live>) -> Self {
        let paired = live.is_some_and(Live::paired);
        let has_space = live.is_some_and(|l| l.space.is_some() && !l.endpoints.space.is_empty());
        Self::build(live.is_some(), has_space, paired, &ui.sync.read(), &ui.reach.read(), (ui.back)())
    }

    /// `back`: the gateway has just answered again.
    pub(super) fn build(configured: bool, has_space: bool, paired: bool, sync: &hub::Status, reach: &Reach, back: bool) -> Self {
        if !configured {
            return Self {
                trigger_dot: "bg-alert",
                summary: "Setup".into(),
                space_dot: "bg-alert",
                space_state: "Not set".into(),
                zc_dot: "bg-alert",
                zc_state: "Not set",
            };
        }
        let trouble = reach.trouble().filter(|_| paired);
        let unpaired = !paired || trouble == Some(&Trouble::Unpaired);
        // Down, the space waits whatever its last sync said; with only the
        // agent away, it syncs as usual.
        let space_down = trouble.is_some_and(|t| *t != Trouble::AgentDown);
        let waiting = |n: usize| if n > 0 { format!("Offline · {n}") } else { "Offline".into() };
        let (space_dot, space_state) = if !has_space {
            ("bg-line-strong", "No space".into())
        } else if space_down {
            ("bg-warn", waiting(sync.pending))
        } else {
            match (&sync.offline, sync.syncing, sync.pending) {
                (_, true, _) => ("bg-warn", "Syncing…".into()),
                (Some(_), false, n) if *reach == Reach::Checking => ("bg-warn", waiting(n)),
                (Some(_), false, _) => ("bg-alert", "Not synced".into()),
                (None, false, n @ 1..) => ("bg-warn", format!("{n} pending")),
                (None, false, 0) => ("bg-ok", "Synced".into()),
            }
        };
        let (zc_dot, zc_state) = match (unpaired, trouble, reach) {
            (true, ..) => ("bg-alert", "Unpaired"),
            (false, Some(Trouble::AgentDown), _) => ("bg-warn", "Agent down"),
            (false, Some(_), _) => ("bg-warn", "Unreachable"),
            (false, None, Reach::Checking) => ("bg-line-strong", "Checking…"),
            (false, None, _) => ("bg-ok", "Connected"),
        };
        let (trigger_dot, summary) = if unpaired {
            ("bg-alert", "Unpaired".into())
        } else if trouble == Some(&Trouble::AgentDown) && !sync.syncing && sync.offline.is_none() {
            ("bg-warn", "Agent down".into())
        } else if back && trouble.is_none() && !sync.syncing {
            ("bg-ok", "Back online".into())
        } else if !has_space && trouble.is_some() {
            ("bg-warn", "Offline".into())
        } else {
            (space_dot, space_state.clone())
        };
        Self {
            trigger_dot,
            summary,
            space_dot,
            space_state,
            zc_dot,
            zc_state,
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
    let paired = live.as_ref().is_some_and(Live::paired);
    let view = ConnectionView::of(&ui, live.as_ref());

    let close = use_callback(move |()| {
        ui.status_menu_open.set(false);
    });

    let trigger_cls = if open {
        "border-line bg-surface text-ink"
    } else {
        "border-transparent bg-transparent text-muted hover:border-line hover:bg-surface hover:text-ink"
    };

    rsx! {
        MenuButton {
            open: ui.status_menu_open,
            id: "osom-status-menu",
            width: 272.0,
            align: Align::End,
            class: "p-1.5 gap-0.5 text-ink font-sans text-control",
            role: "menu",
            label: "Status and settings",
            trigger: rsx! {
                button {
                    id: "osom-status-trigger",
                    class: "flex items-center gap-1.5 h-7 m-0 px-2 border border-solid rounded-md type-hint whitespace-nowrap cursor-pointer select-none focus-visible:outline-2 focus-visible:outline-accent focus-visible:outline-offset-1 {trigger_cls}",
                    aria_label: "Status and settings: {view.summary}",
                    aria_haspopup: "menu",
                    aria_expanded: if open { "true" } else { "false" },
                    title: ui.reach_words().map_or_else(|| "Status, refresh, and settings".to_string(), |w| w.headline),
                    // Not a drag of the window by its title bar.
                    onpointerdown: move |e| e.stop_propagation(),
                    onclick: move |_| ui.status_menu_open.toggle(),
                    span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full {view.trigger_dot}" }
                    span { class: "font-medium", "{view.summary}" }
                    span { class: "flex items-center text-faint [&>svg]:w-3 [&>svg]:h-3", {Icon::ChevronDown.svg("")} }
                }
            },
            if ui.reach.read().trouble().is_some() && paired {
                div { class: "px-2 py-1.5", ReachCard {} }
                MenuSeparator {}
            }
            div { class: "flex flex-col gap-1.5 px-2 py-1.5",
                if let Some(l) = live.as_ref() {
                    {
                        // The space and its agent, then the gateway that serves them.
                        let host = gateway_display_host(&l.endpoints.zeroclaw);
                        let gateway_name = gateway_name(&l.endpoints.zeroclaw);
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
                                    span { class: "flex-none font-mono text-label text-faint", "{view.zc_state}" }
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
                    ui.refresh_all();
                    ui.check_reach();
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn view(sync: &hub::Status, reach: &Reach) -> ConnectionView {
        ConnectionView::build(true, true, true, sync, reach, false)
    }

    fn down(trouble: Trouble) -> Reach {
        Reach::Down { trouble, since: 0 }
    }

    #[test]
    fn connection_view_derives_consistent_dots_and_summaries() {
        let ok = hub::Status::default();
        assert_eq!(ConnectionView::build(false, false, false, &ok, &Reach::Up, false).summary, "Setup");
        assert_eq!(view(&ok, &Reach::Up).summary, "Synced");
        assert_eq!(ConnectionView::build(true, false, true, &ok, &Reach::Up, false).summary, "No space");
        assert_eq!(ConnectionView::build(true, true, false, &ok, &Reach::Up, false).summary, "Unpaired");

        let syncing = hub::Status { syncing: true, ..Default::default() };
        assert_eq!(view(&syncing, &Reach::Up).summary, "Syncing…");

        let offline_pending = hub::Status {
            offline: Some("timeout".into()),
            pending: 3,
            ..Default::default()
        };
        let v = view(&offline_pending, &down(Trouble::NoNetwork));
        assert_eq!(v.summary, "Offline · 3");
        assert_eq!((v.space_dot, v.zc_state), ("bg-warn", "Unreachable"));
    }

    #[test]
    fn a_paired_gateway_that_does_not_answer_is_not_shown_as_fine() {
        let offline = hub::Status { offline: Some("timeout".into()), ..Default::default() };
        // Finding out why: no verdict yet.
        let checking = view(&offline, &Reach::Checking);
        assert_eq!((checking.summary.as_str(), checking.zc_state), ("Offline", "Checking…"));
        // A sync that fails while the gateway answers is the space's own trouble.
        let failing = view(&offline, &Reach::Up);
        assert_eq!((failing.summary.as_str(), failing.space_dot, failing.zc_state), ("Not synced", "bg-alert", "Connected"));
        // Only the agent is away: the space syncs as usual.
        let agent = view(&hub::Status::default(), &down(Trouble::AgentDown));
        assert_eq!((agent.summary.as_str(), agent.space_state.as_str(), agent.zc_state), ("Agent down", "Synced", "Agent down"));
        // The pairing was taken back.
        let refused = view(&offline, &down(Trouble::Unpaired));
        assert_eq!((refused.summary.as_str(), refused.zc_dot), ("Unpaired", "bg-alert"));
        // It answers again.
        let back = ConnectionView::build(true, true, true, &hub::Status::default(), &Reach::Up, true);
        assert_eq!((back.summary.as_str(), back.trigger_dot), ("Back online", "bg-ok"));
    }
}
