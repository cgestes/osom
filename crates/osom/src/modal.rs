//! A dialog over the window: a backdrop, and a panel with a header, a body
//! and a footer. The panel takes the focus when it opens, so Escape reaches
//! it wherever the focus was. Escape and a click outside the panel call
//! `onclose`, which decides whether the dialog may close.
use super::*;

#[component]
pub(super) fn Modal(
    id: &'static str,
    label: String,
    crumb: String,
    title: String,
    meta: String,
    #[props(default = "max-w-[520px]")] width: &'static str,
    onclose: EventHandler<()>,
    footer: Element,
    children: Element,
) -> Element {
    rsx! {
        ModalFrame { id, label, sizing: format!("{width} max-h-[85vh]"), onclose,
            div { class: "flex-none px-5 py-4 border-0 border-b border-solid border-line bg-surface",
                div { class: CRUMB, "{crumb}" }
                h1 { class: "m-0 text-ink font-display text-[22px]/[1.2] font-normal", "{title}" }
                div { class: PAGE_META, "{meta}" }
            }
            div { class: "flex-auto min-h-0 overflow-y-auto p-5 flex flex-col gap-3", {children} }
            div { class: "flex-none flex items-center justify-between gap-3 px-5 py-3 border-0 border-t border-solid border-line bg-surface", {footer} }
        }
    }
}

#[component]
pub(super) fn ModalFrame(
    id: &'static str,
    label: String,
    sizing: String,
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
            class: "fixed top-0 right-0 bottom-0 left-0 z-[50] flex items-center justify-center {inset} bg-[#0f0e0c6b]",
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
                class: "w-full {sizing} flex flex-col border border-solid border-line rounded-lg bg-page shadow-menu overflow-hidden outline-none",
                onmounted: move |e| ui::focus_mounted(&e),
                onclick: move |e| e.stop_propagation(),
                {children}
            }
        }
    }
}
