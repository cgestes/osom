//! Space Switcher (sidebar header) and Space Management dialog overlay:
//! switch active space cleanly with zero cross-space bleed, rename, archive
//! (non-destructive), restore archived spaces, and create one with the
//! new-space wizard.
use super::*;
use crate::new_space::{NewSpace, WIZARD_SIZING};
use crate::space_settings::SpaceSettings;
use osom_hub::{SpaceInfo, SpaceRegistry};

/// Compact space switcher pinned at the top of the sidebar.
#[component]
pub(super) fn SpaceSwitcher() -> Element {
    let ui = use_context::<Ui>();
    let mut open = use_signal(|| false);
    let live = ui.live();
    let spaces = ui.spaces.read();
    let active_id = live.as_ref().map(|l| l.endpoints.space.clone()).unwrap_or_default();
    let active_title = {
        let title = ui.active_space_title();
        if title.is_empty() { "No space".into() } else { title }
    };
    let active_spaces: Vec<SpaceInfo> = spaces.iter().filter(|s| s.enabled).cloned().collect();

    rsx! {
        div { class: "mb-2",
            div { class: "flex items-center",
                Button {
                    label: active_title.clone(),
                    text: active_title,
                    icon: Icon::ChevronDown,
                    variant: Variant::Ghost,
                    class: "w-full min-w-0 !justify-start px-2 font-medium",
                    onclick: move |_| {
                        let next = !open();
                        open.set(next);
                    },
                }
            }
            if open() {
                div { class: "mt-1 p-1 border border-solid border-line rounded-md bg-surface flex flex-col gap-0.5",
                    if active_spaces.is_empty() {
                        div { class: "px-2 py-1.5 text-faint text-small", "No spaces discovered yet." }
                    }
                    for s in active_spaces {
                        {
                            let is_current = s.id == active_id;
                            let title = s.display_title().to_string();
                            let hint = if s.agent.is_empty() { s.id.clone() } else { format!("@{}", s.agent) };
                            let target = s.clone();
                            rsx! {
                                NavItem {
                                    key: "{s.id}",
                                    label: title,
                                    hint,
                                    selected: is_current,
                                    leading: rsx! { Tile { icon: Icon::Folder, hue: if is_current { Hue::Ochre } else { Hue::Slate } } },
                                    onclick: move |_| {
                                        open.set(false);
                                        if !is_current {
                                            ui.switch_space(target.clone());
                                        }
                                    },
                                }
                            }
                        }
                    }
                    div { class: "mt-0.5 pt-1 border-0 border-t border-solid border-line",
                        Button {
                            label: "Manage & create spaces…",
                            text: "Manage & create spaces…",
                            icon: Icon::Sliders,
                            variant: Variant::Ghost,
                            class: "w-full justify-start",
                            onclick: move |_| {
                                open.set(false);
                                ui.open_spaces();
                            },
                        }
                    }
                }
            }
        }
    }
}

pub(super) const SPACE_DIALOG_BODY: &str = "min-h-0 flex-auto overflow-y-auto flex flex-col gap-4 p-3 sm:p-5 max-sm:[&_.ui-btn]:min-h-10";

#[component]
pub(super) fn SpaceDialogHeader(
    crumb: String,
    title: String,
    #[props(default)] description: Option<String>,
    children: Element,
) -> Element {
    rsx! {
        header { class: "flex-none flex items-start justify-between gap-3 px-4 sm:px-5 py-4 border-0 border-b border-solid border-line bg-surface max-sm:[&_.ui-btn]:min-h-10",
            div { class: "min-w-0",
                div { class: "{CRUMB} truncate", title: "{crumb}", "{crumb}" }
                h1 { id: "space-dialog-title", tabindex: "-1", class: "m-0 text-ink type-title break-words focus:outline-none",
                    onmounted: move |e| { spawn(async move { let _ = e.set_focus(true).await; }); },
                    "{title}"
                }
                if let Some(description) = description { div { class: PAGE_META, "{description}" } }
            }
            {children}
        }
    }
}

/// Modal dialog overlay for managing spaces on top of the entire window:
/// switch, rename, archive and restore isolated spaces, and start the
/// new-space wizard (`new_space`).
#[component]
pub(super) fn SpacesDialog() -> Element {
    let ui = use_context::<Ui>();
    let mut configure = use_signal(|| None::<(SpaceInfo, bool)>);
    // The new-space wizard, in place of the list.
    let mut creating = use_signal(|| false);
    let busy = use_signal(|| false);
    let mut notice = use_signal(|| None::<(String, Tone)>);
    let edit = use_callback(move |space: SpaceInfo| {
        notice.set(None);
        configure.set(Some((space, false)));
    });

    // Refresh the full list (including archived spaces) when opening this page.
    use_hook(move || {
        ui.refresh_spaces();
    });

    let live = ui.live();
    let paired = live.as_ref().is_some_and(Live::paired);
    let active_id = live.as_ref().map(|l| l.endpoints.space.clone()).unwrap_or_default();
    let spaces = ui.spaces.read().clone();
    let active_spaces: Vec<SpaceInfo> = spaces.iter().filter(|s| s.enabled).cloned().collect();
    let archived_spaces: Vec<SpaceInfo> = spaces.iter().filter(|s| !s.enabled).cloned().collect();

    let active_gateway = live.as_ref().map(|l| l.endpoints.zeroclaw.clone()).unwrap_or_default();
    let active_count = active_spaces.len();
    let sizing = if creating() && configure.read().is_none() {
        WIZARD_SIZING
    } else {
        "max-w-[740px] max-h-full sm:max-h-[88vh]"
    };

    // A pending write belongs to this dialog and must finish before it closes.
    let close = move |()| {
        if !*busy.peek() {
            ui.close_spaces();
        }
    };
    let back = move |()| {
        if *busy.peek() {
            return;
        }
        if configure.peek().is_some() {
            configure.set(None);
        } else if *creating.peek() {
            creating.set(false);
        } else {
            close(());
        }
    };
    rsx! {
        DialogFrame {
            id: "spaces-dialog",
            label: if configure.read().is_some() { "Edit space" } else if creating() { "New space" } else { "Manage spaces" },
            labelledby: "space-dialog-title", inset: "p-2 sm:p-5",
            sizing: sizing.to_string(), onclose: close, onescape: back,
                if let Some((space, start_bot)) = configure() {
                    SpaceSettings {
                        key: "{active_gateway}/{space.id}/{space.enabled}",
                        space,
                        start_bot, busy,
                        onupdated: move |updated| configure.set(Some((updated, false))),
                        onback: move |message: Option<String>| {
                            configure.set(None);
                            notice.set(message.map(|text| (text, Tone::Info)));
                        },
                    }
                } else if creating() {
                    NewSpace {
                        gateway: ui.live, spaces: ui.spaces, busy,
                        oncreated: move |space: SpaceInfo| {
                            ui.refresh_spaces();
                            // The window behind shows the new space while its connections are set up.
                            ui.switch_space_inner(space, false);
                        },
                        onleave: move |_| creating.set(false),
                        onsettings: move |space: SpaceInfo| {
                            creating.set(false);
                            notice.set(None);
                            configure.set(Some((space, false)));
                        },
                        ondone: move |space: SpaceInfo| {
                            creating.set(false);
                            notice.set(None);
                            ui.switch_space(space);
                        },
                    }
                } else {
                SpaceDialogHeader {
                    title: "Spaces", crumb: "Osom · Isolation",
                    description: "Each space has its own isolated git repository, agent, and read-only review agent.",
                    Button {
                        id: "spaces-dialog-close",
                        label: "Close spaces",
                        icon: Icon::Close,
                        variant: Variant::Icon,
                        disabled: busy(), onclick: move |_| close(()),
                    }
                }
                div { class: SPACE_DIALOG_BODY,

            if let Some((text, tone)) = notice.read().clone() {
                Banner { text, tone }
            }

            if !paired {
                Banner {
                    text: if cfg!(target_arch = "wasm32") {
                        "Pair this browser with ZeroClaw to create, rename, or archive spaces."
                    } else {
                        "Pair this device with ZeroClaw to create, rename, or archive spaces."
                    },
                    tone: Tone::Warn,
                }
            }

            Card {
                div { class: "flex flex-wrap items-center justify-between gap-2 mb-2.5 [&>h3]:mb-0",
                    CardTitle { text: format!("Active spaces ({active_count})") }
                    Button { id: "space-new", label: "Create a new space", text: "New space…", icon: Icon::Plus,
                        disabled: busy(), onclick: move |_| { notice.set(None); creating.set(true); } }
                }
                if active_spaces.is_empty() {
                    div { class: EMPTY_SMALL, "No active spaces found." }
                } else {
                    Rows {
                        for s in active_spaces {
                            {
                                let is_current = s.id == active_id;
                                let id = s.id.clone();
                                let title = s.display_title().to_string();
                                let meta = format!(
                                    "{} · agent @{} · review @{}",
                                    s.id,
                                    s.agent,
                                    s.review_agent_or("scribe")
                                );
                                let switch_target = s.clone();
                                rsx! {
                                    div { key: "{id}", class: "ui-row py-2.5 flex flex-wrap items-center justify-between gap-3 border-0 border-t border-solid border-line",
                                        div { class: "min-w-0 flex-auto",
                                            div { class: "flex items-center gap-2",
                                                Tile { icon: Icon::Folder, hue: if is_current { Hue::Ochre } else { Hue::Slate } }
                                                strong { class: "min-w-0 text-body break-words", "{title}" }
                                                if is_current { Badge { text: "Current", tone: Tone::Accent } }
                                            }
                                            div { class: "mt-0.5 text-small text-faint font-mono", "{meta}" }
                                        }
                                        div { class: "flex items-center gap-1",
                                            if !is_current {
                                                Button { label: "Open", text: "Open", onclick: move |_| ui.switch_space(switch_target.clone()) }
                                            }
                                            if paired {
                                                Button { id: format!("space-edit-{id}"), label: format!("Edit {title}"), text: "Edit", icon: Icon::Sliders,
                                                    disabled: busy(), onclick: move |_| edit.call(s.clone()) }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if !archived_spaces.is_empty() {
                Card {
                    CardTitle { text: format!("Archived spaces ({})", archived_spaces.len()) }
                    Rows {
                        for s in archived_spaces {
                            {
                                let id = s.id.clone();
                                let title = s.display_title().to_string();
                                rsx! {
                                    div { key: "{id}", class: "ui-row py-2 flex items-center justify-between gap-3 border-0 border-t border-solid border-line",
                                        div { class: "min-w-0 flex flex-wrap items-baseline gap-x-2",
                                            span { class: "min-w-0 font-medium text-muted break-words", "{title}" }
                                            span { class: "min-w-0 text-small text-faint font-mono break-all", "{id}" }
                                        }
                                        if paired {
                                            Button { id: format!("space-edit-{id}"), label: format!("Edit {title}"), text: "Edit", icon: Icon::Sliders,
                                                disabled: busy(), onclick: move |_| edit.call(s.clone()) }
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
        }
    }
}

/// Fetch spaces (including archived when online) for `live`, falling back to
/// the local offline cache if unreachable. The boolean is `true` only when the
/// server responded authoritatively.
pub(super) async fn load_spaces_list(live: &Live) -> (Vec<SpaceInfo>, bool) {
    let Ok(reg) = SpaceRegistry::for_endpoints(&live.endpoints) else { return (Vec::new(), false) };
    if !live.zc.paired() {
        return (reg.cached(), false);
    }
    let (list, err) = reg.discover_all(true).await;
    (list, err.is_none())
}
