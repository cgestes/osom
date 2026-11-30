//! Dialogs over the window.
use super::focus_mounted;
use crate::prelude::*;

/// A dialog over the window: a backdrop, and a panel that takes the focus
/// when it opens, so Escape reaches it wherever the focus was. Escape and a
/// click outside the panel call `onclose` (`onescape`, when given, takes
/// Escape), which decides whether the dialog may close. `sizing` bounds the
/// panel; `inset` is the room left around it. On a phone-width window the
/// panel fills the screen as a sheet and its buttons grow to 44 px touch
/// targets. The panel lays out its own children: `Dialog` gives it a header,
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
            class: "fixed top-0 right-0 bottom-0 left-0 z-[50] flex items-center justify-center {inset} max-sm:p-0 bg-scrim",
            onclick: move |_| onclose.call(()),
            onkeydown: move |e| {
                if e.key() == Key::Named(NamedKey::Escape) {
                    e.stop_propagation();
                    escape.call(());
                }
            },
            div {
                id,
                role: "dialog",
                aria_modal: "true",
                aria_label: "{label}", aria_labelledby: labelledby,
                tabindex: "-1",
                class: "w-full {sizing} flex flex-col border border-solid border-line rounded-lg bg-page shadow-menu overflow-hidden outline-none max-sm:max-w-none max-sm:max-h-none max-sm:h-full max-sm:rounded-none max-sm:border-0 max-sm:[&_button]:min-h-11",
                onmounted: move |e| focus_mounted(&e),
                onclick: move |e| e.stop_propagation(),
                {children}
            }
        }
    }
}

/// A dialog with a header, a body that scrolls, and a footer. The header has
/// the title, an optional `crumb` above it, an optional `meta` line below it
/// and an optional `action` at its end (a Close button). Without `footer`
/// the body runs to the bottom.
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
            div { class: "flex-none flex items-start justify-between gap-3 px-5 py-4 border-0 border-b border-solid border-line bg-surface",
                div { class: "min-w-0",
                    if !crumb.is_empty() {
                        div { class: "mb-1 text-faint type-hint", "{crumb}" }
                    }
                    h1 { class: "m-0 text-ink type-title", "{title}" }
                    if !meta.is_empty() {
                        div { class: "mt-1 text-faint type-hint", "{meta}" }
                    }
                }
                if let Some(action) = action {
                    div { class: "flex-none", {action} }
                }
            }
            div { class: "flex-auto min-h-0 overflow-y-auto p-5 flex flex-col gap-3", {children} }
            if let Some(footer) = footer {
                div { class: "flex-none flex items-center justify-between gap-3 px-5 py-3 border-0 border-t border-solid border-line bg-surface", {footer} }
            }
        }
    }
}
