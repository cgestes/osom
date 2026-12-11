//! Dialogs over the window.
use super::focus_mounted;
use crate::prelude::*;

/// A dialog over the window: a backdrop, and a panel that takes the focus
/// when it opens, so Escape reaches it wherever the focus was. Escape and a
/// click outside the panel call `onclose` (`onescape`, when given, takes
/// Escape), which decides whether the dialog may close. The window's ⌘ and
/// Ctrl shortcuts don't reach past it: they would act behind it. `sizing` bounds the
/// panel; `inset` is the room left around it. On a phone (`phone:`: a
/// narrow window, or an app laid out for one) the panel fills the screen as
/// a sheet and its buttons grow to 44 px touch targets. The panel lays out its own children: `Dialog` gives it a header,
/// a body and a footer.
#[component]
pub fn DialogFrame(
    id: &'static str,
    label: String,
    #[props(default = "max-w-[520px] max-h-[85vh]".to_string())] sizing: String,
    #[props(default = "p-5")] inset: &'static str,
    #[props(default)] labelledby: Option<&'static str>,
    onclose: EventHandler<()>,
    #[props(default)] onescape: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    let escape = onescape.unwrap_or(onclose);
    rsx! {
        div {
            id: "{id}-backdrop",
            class: "fixed top-0 right-0 bottom-0 left-0 z-[50] flex items-center justify-center {inset} phone:p-0 bg-scrim",
            onclick: move |_| onclose.call(()),
            onkeydown: move |e| {
                if e.key() == Key::Named(NamedKey::Escape) {
                    e.stop_propagation();
                    escape.call(());
                } else if e.modifiers().intersects(Modifiers::META | Modifiers::CONTROL) {
                    e.stop_propagation();
                }
            },
            div {
                id,
                role: "dialog",
                aria_modal: "true",
                aria_label: "{label}", aria_labelledby: labelledby,
                tabindex: "-1",
                class: "w-full {sizing} flex flex-col border border-solid border-line rounded-lg bg-page shadow-menu overflow-hidden outline-none phone:max-w-none phone:max-h-none phone:h-full phone:rounded-none phone:border-0 phone:[&_button]:min-h-11",
                onmounted: move |e| focus_mounted(&e),
                onclick: move |e| e.stop_propagation(),
                {children}
            }
        }
    }
}

/// The header of a dialog's panel, the one look of every dialog and guided
/// task: an optional `crumb` above the title (where it is), the title in
/// `type-title`, an optional `meta` line under it (what the dialog or step
/// is for), an `action` at its end (Close, Cancel), and the `children`
/// across its bottom (a guided task's `Steps`). `title_id` names the title
/// for the panel's `aria-labelledby`. With `focus` the title takes the
/// focus when it mounts, after the panel took it, and again each time it
/// changes (a guided task's next step, a dialog's next page), so Escape
/// reaches the handlers around it. On a
/// phone (`phone:`) it is a sheet's bar: the title centred at the phone's
/// size, the meta line small under it, the crumb left out.
#[component]
pub fn DialogHeader(
    title: String,
    #[props(default)] crumb: String,
    #[props(default)] meta: String,
    #[props(default)] title_id: Option<String>,
    #[props(default)] focus: bool,
    #[props(default)] action: Option<Element>,
    #[props(default)] children: Element,
) -> Element {
    rsx! {
        header { class: "flex-none flex flex-col gap-3 px-4 sm:px-5 py-4 phone:gap-2 phone:px-2 phone:pt-1 phone:pb-2.5 border-0 border-b border-solid border-line bg-surface phone:bg-page",
            div { class: "relative flex items-start justify-between gap-3 phone:items-center phone:justify-center phone:min-h-11",
                div { class: "min-w-0 phone:w-full phone:text-center",
                    if !crumb.is_empty() {
                        div { class: "mb-1 text-faint type-hint truncate phone:hidden", title: "{crumb}", "{crumb}" }
                    }
                    // Keyed by its text, so a new title mounts and takes the focus.
                    for title in [title] {
                        h1 { key: "{title}", id: title_id.clone(), tabindex: focus.then_some("-1"),
                            class: "m-0 text-ink type-title break-words focus:outline-none phone:min-h-11 phone:flex phone:items-center phone:justify-center phone:px-20 phone:text-phone phone:font-semibold",
                            onmounted: move |e| {
                                if focus {
                                    spawn(async move {
                                        let _ = e.set_focus(true).await;
                                    });
                                }
                            },
                            "{title}"
                        }
                    }
                    if !meta.is_empty() {
                        p { class: "m-0 mt-1 text-muted type-ui phone:mt-0 phone:px-3 phone:text-small", "{meta}" }
                    }
                }
                if let Some(action) = action {
                    div { class: "flex-none flex items-center gap-1 phone:absolute phone:right-0 phone:top-0 phone:h-11", {action} }
                }
            }
            {children}
        }
    }
}

/// A dialog with a [`DialogHeader`], a body that scrolls, and a footer.
/// The header has the title, an optional `crumb` above it, an optional
/// `meta` line below it and an optional `action` at its end (a Close
/// button). Without `footer` the body runs to the bottom.
#[component]
pub fn Dialog(
    id: &'static str,
    label: String,
    title: String,
    #[props(default)] crumb: String,
    #[props(default)] meta: String,
    #[props(default = "max-w-[520px]")] width: &'static str,
    #[props(default)] action: Option<Element>,
    #[props(default)] footer: Option<Element>,
    onclose: EventHandler<()>,
    children: Element,
) -> Element {
    rsx! {
        DialogFrame { id, label, sizing: format!("{width} max-h-[85vh]"), onclose,
            DialogHeader { title, crumb, meta, action }
            div { class: "flex-auto min-h-0 overflow-y-auto p-5 flex flex-col gap-3", {children} }
            if let Some(footer) = footer {
                div { class: "flex-none flex items-center justify-between gap-3 px-5 py-3 border-0 border-t border-solid border-line bg-surface", {footer} }
            }
        }
    }
}
