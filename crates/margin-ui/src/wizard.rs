//! Guided tasks: a task done rarely, one decision per step (a new space).
use super::{Button, Icon, Variant};
use crate::prelude::*;

/// Where one step of a guided task stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StepState {
    /// Finished.
    Done,
    /// An optional step left for later.
    Skipped,
    /// The step shown.
    Current,
    /// Still ahead.
    #[default]
    Todo,
}

/// One step of a guided task: its short name and where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct StepItem {
    pub label: String,
    pub state: StepState,
}

impl StepItem {
    pub fn new(label: impl Into<String>, state: StepState) -> Self {
        Self { label: label.into(), state }
    }
}

/// How far along a guided task is: one bar per step, filled in the accent
/// up to the step shown, with each step's name under its bar. A step left
/// for later keeps a grey bar. On a phone-width window only the bars show,
/// so the title should say which step it is.
#[component]
pub fn Steps(label: String, items: Vec<StepItem>, #[props(default)] id: Option<String>) -> Element {
    rsx! {
        ol { id, class: "ui-steps flex gap-1 m-0 p-0 list-none min-w-0", aria_label: "{label}",
            for (i, step) in items.into_iter().enumerate() {
                {
                    let (bar, text, state) = match step.state {
                        StepState::Done => ("bg-accent", "text-muted", "done"),
                        StepState::Current => ("bg-accent", "text-ink font-semibold", "current"),
                        StepState::Skipped => ("bg-line-strong", "text-faint", "left for later"),
                        StepState::Todo => ("bg-line", "text-faint", "to do"),
                    };
                    rsx! {
                        li {
                            key: "{i}",
                            class: "flex-1 min-w-0 flex flex-col gap-1",
                            aria_current: (step.state == StepState::Current).then_some("step"),
                            aria_label: "{step.label}: {state}",
                            title: "{step.label}",
                            span { class: "block h-1 rounded-full {bar}" }
                            span { class: "max-sm:hidden flex items-center gap-1 min-w-0 type-hint whitespace-nowrap overflow-hidden {text}",
                                if step.state == StepState::Done { {Icon::Check.svg("flex-none w-3 h-3")} }
                                span { class: "min-w-0 overflow-hidden text-ellipsis", "{step.label}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One of a few exclusive options, as a card with a line saying what
/// choosing it means (start a space empty, or from a Git repository). Put
/// the options in a `role="radiogroup"` element.
#[component]
pub fn Choice(
    label: String,
    selected: bool,
    #[props(default)] hint: Option<String>,
    #[props(default)] icon: Option<Icon>,
    #[props(default)] id: Option<String>,
    #[props(default)] disabled: bool,
    onclick: EventHandler<()>,
) -> Element {
    let (card, mark) = if selected {
        ("border-accent bg-pale hover:border-accent hover:bg-pale", "border-accent")
    } else {
        ("border-line bg-surface hover:border-line-strong hover:bg-surface", "border-line-strong")
    };
    rsx! {
        button {
            id, disabled,
            class: "flex items-start justify-start gap-3 w-full h-auto min-h-11 m-0 p-3 border border-solid rounded-lg text-ink text-left cursor-pointer disabled:cursor-default disabled:opacity-60 focus-visible:outline-2 focus-visible:outline-accent focus-visible:outline-offset-1 {card}",
            role: "radio",
            aria_checked: if selected { "true" } else { "false" },
            onclick: move |_| onclick.call(()),
            span { class: "flex flex-none items-center justify-center w-4 h-4 mt-0.5 border border-solid rounded-full bg-surface {mark}", aria_hidden: "true",
                if selected { span { class: "block w-2 h-2 rounded-full bg-accent" } }
            }
            span { class: "flex flex-col gap-0.5 min-w-0",
                span { class: "flex items-center gap-1.5 type-control text-ink [&_.i]:w-[14px] [&_.i]:h-[14px] [&_.i]:text-muted",
                    if let Some(i) = icon { {super::icon(i)} }
                    "{label}"
                }
                if let Some(hint) = hint {
                    span { class: "type-hint text-muted", "{hint}" }
                }
            }
        }
    }
}

/// A guided task laid out in a dialog's panel, one decision per step: a
/// header with the step's title, what the step is for (`intro`) and an
/// `action` at its end (Cancel), the `Steps` under it, a body that scrolls,
/// and a footer with Back at its start (when `onback` is given) and the
/// step's own `actions` at its end (Later, Next). The title takes the focus
/// when a step opens, so Escape reaches the caller's handler around it.
#[component]
pub fn Wizard(
    title: String,
    steps: Vec<StepItem>,
    id: String,
    #[props(default)] crumb: String,
    #[props(default)] intro: String,
    /// The title's id, for the dialog's `aria-labelledby`.
    #[props(default)] title_id: Option<String>,
    #[props(default)] action: Option<Element>,
    #[props(default)] onback: Option<EventHandler<()>>,
    #[props(default)] back_disabled: bool,
    #[props(default)] actions: Option<Element>,
    children: Element,
) -> Element {
    rsx! {
        div { id: "{id}", class: "ui-wizard min-h-0 flex-auto flex flex-col",
            header { class: "flex-none flex flex-col gap-3 px-4 sm:px-5 pt-4 pb-3 border-0 border-b border-solid border-line bg-surface",
                div { class: "flex items-start justify-between gap-3",
                    div { class: "min-w-0",
                        if !crumb.is_empty() {
                            div { class: "mb-1 text-faint type-hint", "{crumb}" }
                        }
                        // Keyed, so that each step mounts its own title.
                        for title in [title.clone()] {
                            WizardTitle { key: "{title}", title, id: title_id.clone() }
                        }
                        if !intro.is_empty() {
                            p { class: "m-0 mt-1 text-muted type-ui", "{intro}" }
                        }
                    }
                    if let Some(action) = action {
                        div { class: "flex-none", {action} }
                    }
                }
                Steps { label: "Steps", items: steps }
            }
            div { class: "min-h-0 flex-auto overflow-y-auto flex flex-col gap-4 p-4 sm:p-5", {children} }
            footer { class: "flex-none flex flex-wrap items-center gap-2 px-4 sm:px-5 py-3 border-0 border-t border-solid border-line bg-surface",
                if let Some(back) = onback {
                    Button { id: "{id}-back", label: "Previous step", text: "Back", icon: Icon::Back, variant: Variant::Ghost,
                        disabled: back_disabled, onclick: move |_| back.call(()) }
                }
                div { class: "ml-auto flex flex-wrap items-center justify-end gap-2",
                    {actions}
                }
            }
        }
    }
}

/// A step's title, mounted again for each step so that it takes the focus.
/// It asks for the focus once mounting is done, after the dialog around it
/// took it.
#[component]
fn WizardTitle(title: String, id: Option<String>) -> Element {
    rsx! {
        h1 { id, tabindex: "-1", class: "m-0 text-ink type-title break-words focus:outline-none",
            onmounted: move |e| {
                spawn(async move {
                    let _ = e.set_focus(true).await;
                });
            },
            "{title}"
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use blitz_dom::Document;
    use dioxus_native::DioxusDocument;

    #[test]
    fn the_steps_say_where_each_one_stands() {
        fn app() -> Element {
            rsx! { div { id: "root",
                Wizard { id: "w", title: "Name the space", crumb: "Step 2 of 3",
                    steps: vec![
                        StepItem::new("Start", StepState::Done),
                        StepItem::new("Name", StepState::Current),
                        StepItem::new("Telegram", StepState::Skipped),
                    ],
                    Choice { id: "empty", label: "Start empty", selected: true, onclick: |_| {} }
                }
            } }
        }
        let mut doc = DioxusDocument::new(VirtualDom::new(app), Default::default());
        doc.initial_build();
        doc.poll(None);
        let dom = doc.inner.borrow();
        let html = dom.get_node(dom.get_element_by_id("root").unwrap()).unwrap().outer_html();
        for wanted in ["aria-label=\"Start: done\"", "aria-current=\"step\"", "aria-label=\"Telegram: left for later\"", "role=\"radio\"", "aria-checked=\"true\""] {
            assert!(html.contains(wanted), "{wanted} in {html}");
        }
        assert!(!html.contains("w-back"), "no Back without onback");
    }
}
