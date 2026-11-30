//! Space Switcher (sidebar header) and Space Management dialog overlay:
//! create isolated spaces, switch active space cleanly with zero cross-space
//! bleed, rename, archive (non-destructive), and restore archived spaces.
use super::*;
use crate::space_settings::{GoogleChoices, SpaceSettings, summary};
use osom_hub::{
    CreateSpaceRequest, SpaceInfo, SpaceRegistry, default_agent_alias,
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
/// create, switch, rename, archive, and restore isolated spaces.
/// After a space is created with connections: what is done and what is
/// left. Each step opens its setup in Space settings and comes back here,
/// ticked once the gateway reports it connected.
#[component]
fn FinishSetup(
    space: SpaceInfo,
    choices: hub::ConnectionChoices,
    onsetup: EventHandler<bool>,
    ondone: EventHandler<SpaceInfo>,
) -> Element {
    let ui = use_context::<Ui>();
    let id = space.id.clone();
    let status = use_resource(move || {
        let live = ui.live();
        let id = id.clone();
        async move { live?.zc.space_connections(&id).await.ok() }
    });
    let (google_done, telegram_done) = match &*status.read() {
        Some(Some(c)) => (c.google.is_some(), !c.telegram.is_empty()),
        _ => (false, false),
    };
    let agents = format!("{} · @{} · @{}", space.id, space.agent, space.review_agent_or("scribe"));
    let done = |ok: bool| ok.then(|| "Done".to_string());
    let title = format!("{} is ready", space.display_title());
    let opened = space.clone();
    rsx! {
        SpaceDialogHeader { crumb: "New space", title,
            Button { id: "space-finish-open", label: "Open the space", text: "Open space", variant: Variant::Ghost,
                onclick: move |_| ondone.call(opened.clone()) }
        }
        div { id: "space-finish", class: SPACE_DIALOG_BODY,
            p { class: "m-0 type-ui text-muted", "Finish the connections you chose. Each takes a minute or two, and either can wait." }
            Card {
                Rows {
                    Row { title: "Space and agents", sub: rsx! { SubItem { text: agents } }, trailing: "Done".to_string() }
                    if choices.google.any() {
                        Row { title: "Google", sub: rsx! { SubItem { text: summary(choices.google) } }, trailing: done(google_done),
                            if !google_done {
                                div { class: "mt-1.5", Button { id: "space-finish-google", label: "Set up Google", variant: Variant::Primary,
                                    onclick: move |_| onsetup.call(false) } }
                            }
                        }
                    }
                    if choices.telegram {
                        Row { title: "Telegram bot", sub: rsx! { SubItem { text: "Create it in BotFather, then paste its token" } }, trailing: done(telegram_done),
                            if !telegram_done {
                                div { class: "mt-1.5", Button { id: "space-finish-telegram", label: "Set up bot", variant: Variant::Primary,
                                    onclick: move |_| onsetup.call(true) } }
                            }
                        }
                    }
                }
            }
            div { class: PAGE_META, "Unfinished connections stay in Spaces → Edit." }
        }
    }
}

#[component]
pub(super) fn SpacesDialog() -> Element {
    let ui = use_context::<Ui>();
    let mut configure = use_signal(|| None::<(SpaceInfo, bool)>);
    // A space just created with connections to finish: its checklist.
    let mut finishing = use_signal(|| None::<(SpaceInfo, hub::ConnectionChoices)>);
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
                    let msg = if importing {
                        format!("Imported space \"{}\" (@{}).", created.display_title(), created.agent)
                    } else {
                        format!("Created isolated space \"{}\" (@{}).", created.display_title(), created.agent)
                    };
                    notice.set(Some((msg, Tone::Ok)));
                    ui.refresh_spaces();
                    if needs_setup {
                        finishing.set(Some((created.clone(), connections)));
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
        } else if finishing.peek().is_some() {
            finishing.set(None);
        } else {
            close(());
        }
    };
    rsx! {
        DialogFrame {
            id: "spaces-dialog", label: if configure.read().is_some() { "Edit space" } else { "Manage spaces" },
            labelledby: "space-dialog-title", inset: "p-2 sm:p-5",
            sizing: "max-w-[740px] max-h-full sm:max-h-[88vh]", onclose: close, onescape: back,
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
                } else if let Some((space, choices)) = finishing() {
                    FinishSetup {
                        key: "{space.id}",
                        space: space.clone(),
                        choices,
                        onsetup: move |telegram: bool| configure.set(Some((space.clone(), telegram))),
                        ondone: move |space: SpaceInfo| {
                            finishing.set(None);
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
                div { class: "flex items-center justify-between gap-2 mb-2.5",
                    h3 { class: "m-0 text-faint type-label uppercase",
                        if is_import { "Import a space from Git" } else { "Create a new space" }
                    }
                    ui::Segmented {
                        label: "Space creation mode",
                        items: vec![
                            ui::Segment { id: "space-mode-new".into(), label: "New", tip: None, selected: !is_import },
                            ui::Segment { id: "space-mode-git".into(), label: "From Git", tip: None, selected: is_import },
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
                            Field {
                                value: git_url_input,
                                placeholder: "Git repository URL (git@github.com:org/repo.git or https://…)",
                                mono: true,
                                class: "flex-auto",
                                onenter: on_create,
                                onescape: close,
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
                        Field {
                            value: title_input,
                            placeholder: if suggested_repo.is_empty() {
                                "Space name (optional)".to_string()
                            } else {
                                format!("Space name (optional, defaults to {suggested_repo})")
                            },
                            onenter: on_create,
                            onescape: close,
                        }
                    } else {
                        div { class: "flex items-center gap-2",
                            Field {
                                value: title_input,
                                placeholder: "Space name (e.g. Family, Climbing, Project A)",
                                class: "flex-auto",
                                onenter: on_create,
                                onescape: close,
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
                    div { class: "flex items-center justify-between text-small text-faint font-mono",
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
                    div { id: "space-connections", class: "pt-2.5 flex flex-col gap-2 border-0 border-t border-solid border-line",
                        div { class: "flex flex-wrap items-baseline gap-x-2",
                            span { class: "text-faint type-label uppercase", "Connections" }
                            span { class: "type-hint text-faint", "Optional. You can change them later." }
                        }
                        CheckOption {
                            id: "space-add-telegram",
                            label: "Telegram bot",
                            hint: "Chat with this space’s agent from Telegram. About two minutes with BotFather.".to_string(),
                            checked: add_bot(),
                            onclick: move |_| add_bot.toggle(),
                        }
                        span { class: "mt-1 type-control text-ink", "Google account" }
                        GoogleChoices { access }
                        div { class: PAGE_META, "After Create, Osom lists what is left to finish." }
                    }
                    if show_advanced() {
                        div { class: if is_import { "grid grid-cols-2 gap-2 pt-1" } else { "grid grid-cols-3 gap-2 pt-1" },
                            Field { value: custom_id, placeholder: "Custom slug id (optional)", onescape: close }
                            Field { value: custom_agent, placeholder: "Agent alias (default: id, _ for -)", onescape: close }
                            Field { value: custom_review, placeholder: "Review agent (default: scribe_<id>)", onescape: close }
                            if is_import {
                                Field { value: git_branch, placeholder: "Branch (default: repo default)", onescape: close }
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
