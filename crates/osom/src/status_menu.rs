//! Compact status pill and popover menu in the titlebar: shows live Space &
//! ZeroClaw status, manual Refresh, Space management, and Connection Settings
//! on both native desktop and web.
use super::*;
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

/// Validate a user-entered ZeroClaw gateway URL (either `http(s)://…` or a same-origin `/…` path).
fn validate_gateway_url(raw: &str) -> Result<String, &'static str> {
    let url = raw.trim().trim_end_matches('/');
    if url.is_empty() {
        return Err("Enter a ZeroClaw gateway URL.");
    }
    if url.starts_with("https://") || url.starts_with("http://") || url.starts_with('/') {
        return Ok(url.to_string());
    }
    Err("Gateway URL must start with https://, http://, or /.")
}

/// Compact status trigger + popover menu for Space/ZeroClaw health, refresh,
/// and connection settings.
#[component]
pub(super) fn StatusMenu() -> Element {
    let mut ui = use_context::<Ui>();
    let mut settings_view = use_signal(|| false);
    let mut form_error = use_signal(|| None::<String>);
    let mut space = use_signal(String::new);
    let mut zeroclaw = use_signal(String::new);
    let mut agent = use_signal(String::new);
    let mut comment_agent = use_signal(String::new);

    let open = (ui.status_menu_open)();
    let live = ui.live();
    let sync = ui.sync.read().clone();
    let paired = live.as_ref().is_some_and(Live::paired);
    let has_space = live.as_ref().is_some_and(|l| l.space.is_some() && !l.endpoints.space.is_empty());
    let view = ConnectionView::build(live.is_some(), has_space, paired, &sync);

    let close = use_callback(move |()| {
        ui.status_menu_open.set(false);
        settings_view.set(false);
        form_error.set(None);
    });

    let open_settings = move |_| {
        let current = ui.live().map(|l| l.endpoints).unwrap_or_else(default_endpoints);
        space.set(current.space);
        zeroclaw.set(current.zeroclaw);
        agent.set(current.agent);
        comment_agent.set(current.comment_agent);
        form_error.set(None);
        settings_view.set(true);
    };

    let save_settings = move |_| {
        let url = match validate_gateway_url(&zeroclaw.peek()) {
            Ok(u) => u,
            Err(msg) => {
                form_error.set(Some(msg.into()));
                return;
            }
        };
        let mut next = Endpoints::new(space.peek().trim(), &url, agent.peek().trim());
        let ca = comment_agent.peek().trim().to_string();
        if !ca.is_empty() {
            next.comment_agent = ca;
        }
        if let Err(e) = next.save() {
            form_error.set(Some(format!("Could not save settings: {e}")));
            return;
        }
        match Live::new(next) {
            Ok(next_live) => {
                close.call(());
                ui.apply_live(next_live, false);
            }
            Err(e) => form_error.set(Some(e)),
        }
    };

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
                        settings_view.set(false);
                        form_error.set(None);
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
                    class: "absolute top-[calc(100%+6px)] right-0 z-[20] w-[272px] p-1.5 gap-0.5 text-ink font-sans text-[12.5px]".to_string(),
                    role: "menu".to_string(),
                    label: "Status and settings".to_string(),
                    keep_focus: false,
                    if !settings_view() {
                        div { class: "flex flex-col gap-1.5 px-2 py-1.5",
                            if let Some(l) = live.as_ref() {
                                div { class: "flex items-center justify-between gap-2",
                                    div { class: "flex items-center gap-2 min-w-0",
                                        span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full {view.space_dot}" }
                                        span { class: "font-medium text-ink truncate",
                                            if l.endpoints.space.is_empty() {
                                                "Space · none"
                                            } else {
                                                "Space · {l.endpoints.space}"
                                            }
                                        }
                                    }
                                    span { class: "flex-none font-mono text-[10.5px] text-faint", "{view.space_state}" }
                                }
                                div { class: "flex flex-col gap-0.5",
                                    div { class: "flex items-center justify-between gap-2",
                                        div { class: "flex items-center gap-2 min-w-0",
                                            span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full {view.zc_dot}" }
                                            span { class: "font-medium text-ink truncate",
                                                if l.endpoints.agent.is_empty() {
                                                    "ZeroClaw"
                                                } else {
                                                    "ZeroClaw · @{l.endpoints.agent}"
                                                }
                                            }
                                        }
                                        span { class: "flex-none font-mono text-[10.5px] text-faint",
                                            if paired { "Paired" } else { "Unpaired" }
                                        }
                                    }
                                    div { class: "pl-[15px] font-mono text-[10.5px] text-faint truncate",
                                        "{host(&l.endpoints.zeroclaw)}"
                                        if let Some(model) = ui.model_of(&l.endpoints.agent) { " · {model}" }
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
                                onclick: move |_| {
                                    form_error.set(None);
                                    settings_view.set(false);
                                },
                            }
                            span { class: "font-semibold text-[12.5px] text-ink", "Connection settings" }
                        }
                        MenuSeparator {}
                        div { class: "flex flex-col gap-2 px-1.5 py-1.5",
                            if let Some(err) = form_error.read().clone() {
                                div { id: "osom-settings-error", class: "text-alert text-[11.5px]", "{err}" }
                            }
                            SettingsField { label: "Space", value: space, placeholder: "home" }
                            SettingsField { label: "ZeroClaw URL", value: zeroclaw, placeholder: "https://host.tailnet.ts.net" }
                            SettingsField { label: "Agent alias", value: agent, placeholder: "home" }
                            SettingsField { label: "Comment agent", value: comment_agent, placeholder: "scribe" }
                            div { class: "flex items-center gap-1.5 pt-1",
                                Button { id: "osom-settings-save".to_string(), label: "Save", variant: Variant::Primary, onclick: save_settings }
                                {reset_or_cancel_button(settings_view, form_error, space, zeroclaw, agent, comment_agent)}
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
    mut form_error: Signal<Option<String>>,
    _space: Signal<String>,
    _zeroclaw: Signal<String>,
    _agent: Signal<String>,
    _comment_agent: Signal<String>,
) -> Element {
    rsx! {
        Button {
            label: "Cancel",
            variant: Variant::Ghost,
            onclick: move |_| {
                form_error.set(None);
                settings_view.set(false);
            },
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn reset_or_cancel_button(
    mut settings_view: Signal<bool>,
    mut form_error: Signal<Option<String>>,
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
        form_error.set(None);
        spawn(async move {
            if let Ok(e) = Endpoints::load_web().await {
                space.set(e.space.clone());
                zeroclaw.set(e.zeroclaw.clone());
                agent.set(e.agent.clone());
                comment_agent.set(e.comment_agent.clone());
                if let Ok(next_live) = Live::new(e) {
                    ui.apply_live(next_live, false);
                }
            }
        });
    };
    rsx! {
        Button { label: "Reset", variant: Variant::Ghost, onclick: reset }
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

    #[test]
    fn gateway_url_validation_accepts_http_https_and_relative_paths() {
        assert_eq!(validate_gateway_url("https://box.ts.net/"), Ok("https://box.ts.net".into()));
        assert_eq!(validate_gateway_url("http://127.0.0.1:42617"), Ok("http://127.0.0.1:42617".into()));
        assert_eq!(validate_gateway_url("/_zeroclaw/"), Ok("/_zeroclaw".into()));
        assert!(validate_gateway_url("").is_err());
        assert!(validate_gateway_url("javascript:alert(1)").is_err());
        assert!(validate_gateway_url("box.ts.net").is_err());
    }
}
