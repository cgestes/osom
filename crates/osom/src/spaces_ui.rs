//! Space Switcher (sidebar header) and Space Management dialog overlay:
//! switch active space cleanly with zero cross-space bleed, rename, archive
//! (non-destructive), restore archived spaces, and create one with the
//! new-space wizard.
use super::*;
use crate::new_space::{NewSpace, WIZARD_SIZING};
use crate::space_settings::SpaceSettings;
use osom_hub::{SpaceInfo, SpaceRegistry};

/// Whether `space` is the one shown (`shown`, the window's space id). Ids
/// are compared ignoring case: the Mac's disk ignores it and the server's
/// does not.
pub(super) fn is_shown(space: &SpaceInfo, shown: &str) -> bool {
    space.id.eq_ignore_ascii_case(shown)
}

/// A space's line under its name: its agent, or its id when it has none.
pub(super) fn space_hint(space: &SpaceInfo) -> String {
    if space.agent.is_empty() { space.id.clone() } else { format!("@{}", space.agent) }
}

/// The space `step` places from the one shown (`shown`) in `spaces`, going
/// round from the last to the first and back: what the switcher's ‹ and ›
/// open. None with fewer than two spaces. With none shown, › opens the
/// first and ‹ the last.
pub(super) fn space_beside(spaces: &[SpaceInfo], shown: &str, step: isize) -> Option<SpaceInfo> {
    if spaces.len() < 2 {
        return None;
    }
    let n = spaces.len() as isize;
    let at = match spaces.iter().position(|s| is_shown(s, shown)) {
        Some(i) => i as isize + step,
        None if step > 0 => 0,
        None => n - 1,
    };
    Some(spaces[at.rem_euclid(n) as usize].clone())
}

/// A space's tile: a folder, ochre for the one shown.
pub(super) fn space_tile(shown: bool) -> Element {
    rsx! { Tile { icon: Icon::Folder, hue: if shown { Hue::Ochre } else { Hue::Slate } } }
}

/// Compact space switcher pinned at the top of the sidebar.
#[component]
pub(super) fn SpaceSwitcher() -> Element {
    let ui = use_context::<Ui>();
    let mut open = use_signal(|| false);
    let words = answers::use_space_words(ui);
    let live = ui.live();
    let spaces = ui.spaces.read();
    let active_id = live.as_ref().map(|l| l.endpoints.space.clone()).unwrap_or_default();
    let active_title = {
        let title = ui.active_space_title();
        if title.is_empty() { "No space".into() } else { title }
    };
    let active_spaces: Vec<SpaceInfo> = spaces.iter().filter(|s| s.enabled).cloned().collect();
    let previous = space_beside(&active_spaces, &active_id, -1);
    let next = space_beside(&active_spaces, &active_id, 1);

    rsx! {
        div { class: "mb-2",
            div { class: "flex items-center gap-0.5",
                Button {
                    label: active_title.clone(),
                    text: active_title,
                    icon: Icon::ChevronDown,
                    variant: Variant::Ghost,
                    class: "!flex-auto min-w-0 !justify-start px-2 font-medium",
                    onclick: move |_| {
                        let next = !open();
                        open.set(next);
                    },
                }
                // One click to the space before or after this one in the list.
                if let (Some(previous), Some(next)) = (previous, next) {
                    {
                        let (before, after) = (previous.display_title().to_string(), next.display_title().to_string());
                        rsx! {
                            Button {
                                id: "space-previous",
                                label: format!("Previous space: {before}"),
                                tip: Some(format!("Previous space: {before}")),
                                icon: Icon::ChevronLeft,
                                variant: Variant::Icon,
                                class: "flex-none",
                                onclick: move |_| {
                                    open.set(false);
                                    ui.switch_space(previous.clone());
                                },
                            }
                            Button {
                                id: "space-next",
                                label: format!("Next space: {after}"),
                                tip: Some(format!("Next space: {after}")),
                                icon: Icon::ChevronRight,
                                variant: Variant::Icon,
                                class: "flex-none",
                                onclick: move |_| {
                                    open.set(false);
                                    ui.switch_space(next.clone());
                                },
                            }
                        }
                    }
                }
            }
            if open() {
                div { class: "mt-1 p-1 border border-solid border-line rounded-md bg-surface flex flex-col gap-0.5",
                    if active_spaces.is_empty() {
                        div { class: "px-2 py-1.5 text-faint text-small", "No spaces discovered yet." }
                    }
                    for s in active_spaces {
                        {
                            let is_current = is_shown(&s, &active_id);
                            let title = s.display_title().to_string();
                            // What its agent is at: answering, answered, asking.
                            let word = ui.space_key_of(&s).and_then(|k| words.read().get(&k).cloned());
                            let hint = word.map_or_else(|| space_hint(&s), |w| format!("{} · {w}", space_hint(&s)));
                            let target = s.clone();
                            rsx! {
                                NavItem {
                                    key: "{s.id}",
                                    label: title,
                                    hint,
                                    selected: is_current,
                                    leading: space_tile(is_current),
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

pub(super) const SPACE_DIALOG_BODY: &str = "min-h-0 flex-auto overflow-y-auto flex flex-col gap-4 p-3 sm:p-5 phone:[&_.ui-btn]:min-h-10";

/// The title of each page of the Spaces dialog (the list, a space's
/// settings, the new-space wizard, the Telegram bot guide): what the dialog
/// is labelled by. Each page's `DialogHeader` focuses it.
pub(super) const SPACE_DIALOG_TITLE: &str = "space-dialog-title";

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
            labelledby: SPACE_DIALOG_TITLE, inset: "p-2 sm:p-5",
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
                ui::DialogHeader {
                    title: "Spaces", crumb: "Osom · Isolation", title_id: SPACE_DIALOG_TITLE.to_string(), focus: true,
                    meta: "Each space has its own isolated git repository, agent, and read-only review agent.",
                    action: rsx! {
                        Button {
                            id: "spaces-dialog-close",
                            label: "Close spaces",
                            icon: Icon::Close,
                            variant: Variant::Icon,
                            disabled: busy(), onclick: move |_| close(()),
                        }
                    },
                }
                // On a phone, the rows on the grouped background, edge to edge.
                {
                    let banners = rsx! {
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
                    };
                    if (ui.phone)() {
                        // Rows: a tap edits a space (or, unpaired, opens it).
                        rsx! { margin_ui::GroupedBody {
                            {banners}
                            margin_ui::ListSection { title: format!("Active ({active_count})"),
                                if active_spaces.is_empty() { margin_ui::ListRow { title: "No active spaces found." } }
                                for s in active_spaces.clone() {
                                    {
                                        let is_current = is_shown(&s, &active_id);
                                        let subtitle = format!("@{} · reviews by @{}{}", s.agent, s.review_agent_or("scribe"), if is_current { " · current" } else { "" });
                                        let leading = space_tile(is_current);
                                        let target = s.clone();
                                        rsx! {
                                            margin_ui::ListRow { key: "{s.id}", id: format!("space-row-{}", s.id), title: s.display_title().to_string(), subtitle, leading,
                                                onclick: move |_| {
                                                    if paired {
                                                        edit.call(target.clone());
                                                    } else if !is_current {
                                                        ui.switch_space(target.clone());
                                                    }
                                                } }
                                        }
                                    }
                                }
                                margin_ui::ListRow { id: "space-new", title: "New space…", tone: Tone::Accent, chevron: false,
                                    onclick: move |_| { notice.set(None); creating.set(true); } }
                            }
                            if !archived_spaces.is_empty() {
                                margin_ui::ListSection { title: "Archived",
                                    for s in archived_spaces.clone() {
                                        {
                                            let target = s.clone();
                                            rsx! {
                                                margin_ui::ListRow { key: "{s.id}", title: s.display_title().to_string(), subtitle: s.id.clone(),
                                                    onclick: move |_| if paired { edit.call(target.clone()) } }
                                            }
                                        }
                                    }
                                }
                            }
                        } }
                    } else {
                        rsx! { div { class: SPACE_DIALOG_BODY,
                            {banners}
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
                                                let is_current = is_shown(&s, &active_id);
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
                        } }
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::test_support::{healthy, in_app, live_space, serve, space_info, window_showing};
    use margin_editor::testing::{render, tap};

    fn ids(spaces: &[SpaceInfo], shown: &str) -> (Option<String>, Option<String>) {
        (space_beside(spaces, shown, -1).map(|s| s.id), space_beside(spaces, shown, 1).map(|s| s.id))
    }

    #[test]
    fn the_spaces_beside_go_round_the_list() {
        let spaces = [space_info("family", ""), space_info("personal", ""), space_info("work", "")];
        let some = |a: &str, b: &str| (Some(a.to_string()), Some(b.to_string()));
        assert_eq!(ids(&spaces, "personal"), some("family", "work"));
        assert_eq!(ids(&spaces, "family"), some("work", "personal"), "before the first is the last");
        assert_eq!(ids(&spaces, "Work"), some("personal", "family"), "ids ignore case; after the last is the first");
        assert_eq!(ids(&spaces, "gone"), some("work", "family"));
        assert_eq!(ids(&spaces[..1], "family"), (None, None), "one space has none beside it");
    }

    /// ‹ and › beside the switcher open the space before and after the one
    /// shown, in one click.
    #[test]
    fn the_arrows_beside_the_switcher_open_the_next_and_previous_space() {
        let server = serve(|_, target, _| healthy(target));
        let tmp = tempfile::tempdir().unwrap();
        let family = live_space(tmp.path(), &server.url, "family");
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        // Each switch reads the gateway's list, which this stand-in leaves
        // empty: the window is given three spaces after each.
        let three = |doc: &mut dioxus_native::DioxusDocument| {
            render(doc);
            in_app(doc, |mut ui| {
                ui.spaces.set(vec![space_info("family", "Family"), space_info("personal", "Personal"), space_info("work", "Work")]);
            });
            render(doc);
        };
        let shown = |doc: &dioxus_native::DioxusDocument| in_app(doc, |ui| ui.live.peek().as_ref().map(|l| l.endpoints.space.clone()));
        in_app(&doc, |ui| ui.bind_live(family.clone()));
        three(&mut doc);

        tap(&mut doc, "space-next");
        assert_eq!(shown(&doc).as_deref(), Some("personal"));
        three(&mut doc);
        tap(&mut doc, "space-previous");
        three(&mut doc);
        tap(&mut doc, "space-previous");
        assert_eq!(shown(&doc).as_deref(), Some("work"), "back past the first space to the last");
    }
}
