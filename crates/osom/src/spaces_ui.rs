//! Space Switcher (sidebar header) and Space Management dialog overlay:
//! create isolated spaces, switch active space cleanly with zero cross-space
//! bleed, rename, archive (non-destructive), and restore archived spaces.
use super::*;
use crate::space_connections::{GooglePermissions, SpaceConnections};
use osom_hub::{
    CreateSpaceRequest, SpaceInfo, SpaceRegistry, UpdateSpaceRequest, default_agent_alias,
    repo_name_from_git_url, slugify_space_id,
};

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
                        div { class: "px-2 py-1.5 text-faint text-[11.5px]", "No spaces discovered yet." }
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

/// Modal dialog overlay for managing spaces on top of the entire window:
/// create, switch, rename, archive, and restore isolated spaces.
#[component]
pub(super) fn SpacesDialog() -> Element {
    let ui = use_context::<Ui>();
    let mut configure = use_signal(|| None::<SpaceInfo>);
    let mut optional = use_signal(|| false);
    let mut add_bot = use_signal(|| false);
    let mut access = use_signal(hub::GoogleAccess::default);
    let mut import_mode = use_signal(|| false);
    let mut git_url_input = use_signal(String::new);
    let mut git_branch = use_signal(String::new);
    let mut title_input = use_signal(String::new);
    let mut custom_id = use_signal(String::new);
    let mut custom_agent = use_signal(String::new);
    let mut custom_review = use_signal(String::new);
    let mut show_advanced = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut notice = use_signal(|| None::<(String, Tone)>);
    // Single top-level signal pair for inline rename (never allocate hooks inside loops).
    let mut renaming_id = use_signal(|| None::<String>);
    let mut edit_title = use_signal(String::new);

    let on_rename_save = use_callback(move |target_id: String| {
        let Some(live) = ui.live() else { return };
        let new_title = edit_title.peek().trim().to_string();
        if new_title.is_empty() {
            return;
        }
        busy.set(true);
        spawn(async move {
            let req = UpdateSpaceRequest { title: Some(new_title), ..Default::default() };
            let res = live.zc.update_space(&target_id, &req).await;
            busy.set(false);
            match res {
                Ok(updated) => {
                    renaming_id.set(None);
                    notice.set(Some((format!("Renamed space to \"{}\".", updated.display_title()), Tone::Ok)));
                    ui.refresh_spaces();
                }
                Err(e) => notice.set(Some((e, Tone::Alert))),
            }
        });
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

    let is_import = import_mode();
    let suggested_repo = if is_import {
        repo_name_from_git_url(&git_url_input.read())
    } else {
        String::new()
    };
    let effective_id = {
        let manual = custom_id.read().trim().to_string();
        if !manual.is_empty() {
            manual
        } else {
            let from_title = slugify_space_id(&title_input.read());
            if !from_title.is_empty() {
                from_title
            } else if is_import {
                slugify_space_id(&suggested_repo)
            } else {
                String::new()
            }
        }
    };
    let has_git_url = !git_url_input.read().trim().is_empty();
    let can_create = paired && !busy() && !effective_id.is_empty() && (!is_import || has_git_url);

    let on_create = use_callback(move |()| {
        // Enter in a field fires even while the button is disabled.
        if *busy.peek() {
            return;
        }
        let Some(live) = ui.live() else {
            notice.set(Some(("Osom is not configured yet.".into(), Tone::Alert)));
            return;
        };
        let importing = *import_mode.peek();
        let git_url = if importing {
            let v = git_url_input.peek().trim().to_string();
            if v.is_empty() {
                notice.set(Some(("Enter a git repository URL first.".into(), Tone::Warn)));
                return;
            }
            Some(v)
        } else {
            None
        };
        let branch = if importing {
            let v = git_branch.peek().trim().to_string();
            (!v.is_empty()).then_some(v)
        } else {
            None
        };
        let title_raw = title_input.peek().trim().to_string();
        let fallback_repo = git_url.as_deref().map(repo_name_from_git_url).unwrap_or_default();
        let id = {
            let manual = custom_id.peek().trim().to_string();
            if !manual.is_empty() {
                manual
            } else {
                let from_title = slugify_space_id(&title_raw);
                if !from_title.is_empty() {
                    from_title
                } else {
                    slugify_space_id(&fallback_repo)
                }
            }
        };
        if id.is_empty() {
            notice.set(Some(("Enter a space name or lowercase id first.".into(), Tone::Warn)));
            return;
        }
        let agent = {
            let v = custom_agent.peek().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        let review_agent = {
            let v = custom_review.peek().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        let title = if !title_raw.is_empty() {
            Some(title_raw)
        } else if !fallback_repo.is_empty() {
            Some(fallback_repo)
        } else {
            None
        };
        let connections = hub::ConnectionChoices {
            telegram: *add_bot.peek(),
            google: *access.peek(),
        };
        let needs_setup = !connections.empty();
        let req = CreateSpaceRequest {
            connections,
            id: id.clone(),
            title,
            agent,
            review_agent,
            path: None,
            git_url,
            branch,
        };
        busy.set(true);
        notice.set(None);
        spawn(async move {
            let result = live.zc.create_space(&req).await;
            busy.set(false);
            match result {
                Ok(created) => {
                    title_input.set(String::new());
                    git_url_input.set(String::new());
                    git_branch.set(String::new());
                    custom_id.set(String::new());
                    custom_agent.set(String::new());
                    custom_review.set(String::new());
                    access.set(Default::default());
                    add_bot.set(false);
                    optional.set(false);
                    let msg = if importing {
                        format!("Imported space \"{}\" (@{}).", created.display_title(), created.agent)
                    } else {
                        format!("Created isolated space \"{}\" (@{}).", created.display_title(), created.agent)
                    };
                    notice.set(Some((msg, Tone::Ok)));
                    ui.refresh_spaces();
                    if needs_setup {
                        configure.set(Some(created.clone()));
                        ui.switch_space_inner(created, false);
                    } else {
                        ui.switch_space(created);
                    }
                }
                Err(e) => notice.set(Some((e, Tone::Alert))),
            }
        });
    });

    let active_gateway = live.as_ref().map(|l| l.endpoints.zeroclaw.clone()).unwrap_or_default();
    let active_count = active_spaces.len();
    // Leaving mid-save would drop the task that finishes it.
    let close = move |()| {
        if !*busy.peek() {
            ui.close_spaces();
        }
    };

    if let Some(space) = configure() {
        return rsx! {
            ModalFrame {
                id: "spaces-dialog", label: "Space connections", sizing: "max-w-[740px] max-h-[85vh]", onclose: close,
                SpaceConnections { key: "{active_gateway}/{space.id}", space, onback: move |_| configure.set(None) }
            }
        };
    }

    rsx! {
        Modal {
            id: "spaces-dialog",
            label: "Manage spaces",
            crumb: "Osom · Isolation",
            title: "Spaces",
            meta: "Each space has its own isolated git repository, agent, and read-only review agent.",
            width: "max-w-[740px]",
            onclose: close,
            footer: rsx! {
                span {}
                Button { label: "Close", text: "Close", variant: Variant::Ghost, disabled: busy(), onclick: move |_| close(()) }
            },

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
                div { class: "flex items-center justify-between gap-2 mb-2.5",
                    h3 { class: "m-0 text-faint type-label uppercase",
                        if is_import { "Import a space from Git" } else { "Create a new space" }
                    }
                    ui::Segmented {
                        label: "Space creation mode",
                        items: vec![
                            ui::Segment { id: "space-mode-new", label: "New", tip: None, selected: !is_import },
                            ui::Segment { id: "space-mode-git", label: "From Git", tip: None, selected: is_import },
                        ],
                        onselect: move |idx| {
                            import_mode.set(idx == 1);
                            notice.set(None);
                        },
                    }
                }
                div { class: "flex flex-col gap-2.5",
                    if is_import {
                        div { class: "flex items-center gap-2",
                            div { class: "flex-auto h-8 px-2.5 border border-solid border-line-strong rounded-md bg-surface flex items-center",
                                TextField {
                                    value: git_url_input,
                                    placeholder: "Git repository URL (git@github.com:org/repo.git or https://…)",
                                    onenter: on_create,
                                    onescape: close,
                                }
                            }
                            Button {
                                label: if busy() { "Importing…" } else { "Import space" },
                                text: if busy() { "Importing…" } else { "Import space" },
                                icon: Icon::Plus,
                                variant: Variant::Primary,
                                disabled: !can_create,
                                onclick: move |_| on_create.call(()),
                            }
                        }
                        div { class: "h-8 px-2.5 border border-solid border-line rounded-md bg-surface flex items-center",
                            TextField {
                                value: title_input,
                                placeholder: if suggested_repo.is_empty() {
                                    "Space name (optional)".to_string()
                                } else {
                                    format!("Space name (optional, defaults to {suggested_repo})")
                                },
                                onenter: on_create,
                                onescape: close,
                            }
                        }
                    } else {
                        div { class: "flex items-center gap-2",
                            div { class: "flex-auto h-8 px-2.5 border border-solid border-line-strong rounded-md bg-surface flex items-center",
                                TextField {
                                    value: title_input,
                                    placeholder: "Space name (e.g. Family, Climbing, Project A)",
                                    onenter: on_create,
                                    onescape: close,
                                }
                            }
                            Button {
                                label: if busy() { "Creating…" } else { "Create space" },
                                text: if busy() { "Creating…" } else { "Create space" },
                                icon: Icon::Plus,
                                variant: Variant::Primary,
                                disabled: !can_create,
                                onclick: move |_| on_create.call(()),
                            }
                        }
                    }
                    div { class: "flex items-center justify-between text-[11.5px] text-faint font-mono",
                        span {
                            if effective_id.is_empty() {
                                if is_import {
                                    "Clones the remote repo on the server using its SSH keys or git credentials."
                                } else {
                                    "Will scaffold an isolated git repo and dedicated agent."
                                }
                            } else {
                                {format!("id: {effective_id} · agent: {} · review: {}",
                                    if custom_agent.read().trim().is_empty() { default_agent_alias(&effective_id) } else { custom_agent.read().trim().to_string() },
                                    if custom_review.read().trim().is_empty() { format!("scribe_{}", default_agent_alias(&effective_id)) } else { custom_review.read().trim().to_string() }
                                )}
                            }
                        }
                        Button {
                            label: if show_advanced() { "Hide options" } else { "Advanced…" },
                            text: if show_advanced() { "Hide options" } else { "Advanced…" },
                            variant: Variant::Ghost,
                            onclick: move |_| show_advanced.set(!show_advanced()),
                        }
                    }
                    div { class: "pt-2 border-0 border-t border-solid border-line",
                        Button {
                            id: "space-connection-options",
                            label: "Optional connections",
                            text: "Optional connections", icon: Icon::Link,
                            expanded: Some(optional()), variant: Variant::Ghost,
                            onclick: move |_| optional.toggle(),
                        }
                        if optional() {
                            div { class: "flex flex-col gap-2 pt-2",
                                Button { label: "Set up a Telegram bot", selected: Some(add_bot()), variant: Variant::Default,
                                    onclick: move |_| add_bot.toggle() }
                                GooglePermissions { access }
                                div { class: PAGE_META, "After creating the space, finish the connections you select here." }
                            }
                        }
                    }
                    if show_advanced() {
                        div { class: if is_import { "grid grid-cols-2 gap-2 pt-1" } else { "grid grid-cols-3 gap-2 pt-1" },
                            div { class: "h-8 px-2.5 border border-solid border-line rounded-md bg-surface flex items-center",
                                TextField { value: custom_id, placeholder: "Custom slug id (optional)", onescape: close }
                            }
                            div { class: "h-8 px-2.5 border border-solid border-line rounded-md bg-surface flex items-center",
                                TextField { value: custom_agent, placeholder: "Agent alias (default: id, _ for -)", onescape: close }
                            }
                            div { class: "h-8 px-2.5 border border-solid border-line rounded-md bg-surface flex items-center",
                                TextField { value: custom_review, placeholder: "Review agent (default: scribe_<id>)", onescape: close }
                            }
                            if is_import {
                                div { class: "h-8 px-2.5 border border-solid border-line rounded-md bg-surface flex items-center",
                                    TextField { value: git_branch, placeholder: "Branch (default: repo default)", onescape: close }
                                }
                            }
                        }
                    }
                }
            }

            Card {
                CardTitle { text: format!("Active spaces ({active_count})") }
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
                                let is_editing = renaming_id.read().as_deref() == Some(id.as_str());
                                let switch_target = s.clone();
                                let settings_target = s.clone();
                                let id_for_edit = id.clone();
                                let title_for_edit = title.clone();
                                let id_for_save = id.clone();
                                let id_for_enter = id.clone();
                                let id_for_archive = id.clone();
                                let fallback_space = spaces
                                    .iter()
                                    .find(|other| other.enabled && other.id != id)
                                    .cloned();
                                rsx! {
                                    div { key: "{id}", class: "ui-row py-2.5 flex flex-wrap items-center justify-between gap-3 border-0 border-t border-solid border-line",
                                        div { class: "min-w-0 flex-auto",
                                            if is_editing {
                                                div { class: "flex items-center gap-2",
                                                    div { class: "flex-auto h-8 px-2.5 border border-solid border-line-strong rounded-md bg-surface flex items-center",
                                                        TextField {
                                                            value: edit_title,
                                                            placeholder: "Space title",
                                                            onenter: move |()| on_rename_save.call(id_for_enter.clone()),
                                                            onescape: move |()| renaming_id.set(None),
                                                        }
                                                    }
                                                    Button {
                                                        label: "Save",
                                                        text: "Save",
                                                        variant: Variant::Primary,
                                                        disabled: busy(),
                                                        onclick: move |_| on_rename_save.call(id_for_save.clone()),
                                                    }
                                                    Button {
                                                        label: "Cancel",
                                                        text: "Cancel",
                                                        variant: Variant::Ghost,
                                                        onclick: move |_| renaming_id.set(None),
                                                    }
                                                }
                                            } else {
                                                div { class: "flex items-center gap-2",
                                                    Tile { icon: Icon::Folder, hue: if is_current { Hue::Ochre } else { Hue::Slate } }
                                                    strong { class: "text-[13.5px]", "{title}" }
                                                    if is_current {
                                                        Badge { text: "Current", tone: Tone::Accent }
                                                    }
                                                }
                                                div { class: "mt-0.5 text-[11.5px] text-faint font-mono", "{meta}" }
                                            }
                                        }
                                        if !is_editing {
                                            div { class: "flex items-center gap-1 flex-none",
                                                if !is_current {
                                                    Button {
                                                        label: "Open",
                                                        text: "Open",
                                                        variant: Variant::Default,
                                                        onclick: move |_| ui.switch_space(switch_target.clone()),
                                                    }
                                                }
                                                if paired {
                                                    Button {
                                                        label: format!("Connections for {title}"),
                                                        text: "Connections",
                                                        variant: Variant::Default,
                                                        disabled: busy(),
                                                        onclick: move |_| configure.set(Some(settings_target.clone())),

                                                    }
                                                    Button {
                                                        label: "Rename",
                                                        icon: Icon::Pencil,
                                                        variant: Variant::Ghost,
                                                        disabled: busy(),
                                                        onclick: move |_| {
                                                            edit_title.set(title_for_edit.clone());
                                                            renaming_id.set(Some(id_for_edit.clone()));
                                                        },
                                                    }
                                                    Button {
                                                        label: "Archive",
                                                        icon: Icon::Trash,
                                                        variant: Variant::Ghost,
                                                        disabled: busy() || active_count <= 1,
                                                        onclick: move |_| {
                                                            let Some(live) = ui.live() else { return };
                                                            let target_id = id_for_archive.clone();
                                                            let switch_after = if is_current { fallback_space.clone() } else { None };
                                                            busy.set(true);
                                                            spawn(async move {
                                                                let res = live.zc.archive_space(&target_id).await;
                                                                busy.set(false);
                                                                match res {
                                                                    Ok(()) => {
                                                                        notice.set(Some((
                                                                            format!("Archived space \"{target_id}\". Its git repository is preserved on disk."),
                                                                            Tone::Info,
                                                                        )));
                                                                        ui.refresh_spaces();
                                                                        if let Some(next) = switch_after {
                                                                            ui.switch_space(next);
                                                                        }
                                                                    }
                                                                    Err(e) => notice.set(Some((e, Tone::Alert))),
                                                                }
                                                            });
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
            }

            if !archived_spaces.is_empty() {
                Card {
                    CardTitle { text: format!("Archived spaces ({})", archived_spaces.len()) }
                    Rows {
                        for s in archived_spaces {
                            {
                                let id = s.id.clone();
                                let title = s.display_title().to_string();
                                let id_restore = id.clone();
                                rsx! {
                                    div { key: "{id}", class: "ui-row py-2 flex items-center justify-between gap-3 border-0 border-t border-solid border-line",
                                        div { class: "min-w-0 flex items-baseline gap-2",
                                            span { class: "font-medium text-muted", "{title}" }
                                            span { class: "text-[11.5px] text-faint font-mono", "{id}" }
                                        }
                                        if paired {
                                            Button {
                                                label: "Restore",
                                                text: "Restore",
                                                variant: Variant::Default,
                                                disabled: busy(),
                                                onclick: move |_| {
                                                    let Some(live) = ui.live() else { return };
                                                    let target_id = id_restore.clone();
                                                    busy.set(true);
                                                    spawn(async move {
                                                        let req = UpdateSpaceRequest { enabled: Some(true), ..Default::default() };
                                                        let res = live.zc.update_space(&target_id, &req).await;
                                                        busy.set(false);
                                                        match res {
                                                            Ok(restored) => {
                                                                notice.set(Some((
                                                                    format!("Restored space \"{}\".", restored.display_title()),
                                                                    Tone::Ok,
                                                                )));
                                                                ui.refresh_spaces();
                                                            }
                                                            Err(e) => notice.set(Some((e, Tone::Alert))),
                                                        }
                                                    });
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
