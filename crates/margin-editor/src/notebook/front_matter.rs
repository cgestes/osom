//! A note's front matter in Rich and Live view: a small block above the
//! title naming the properties it holds, which opens to show them. No field
//! holds it (`document::front_end`); Source edits it.
use crate::prelude::*;
use crate::ui::{self, Icon, icon};

/// `text` is the front matter, its `---` lines included. `onedit` opens it
/// in Source; a read-only note has none.
#[component]
pub(super) fn FrontMatter(text: String, onedit: Option<EventHandler<()>>) -> Element {
    let mut open = use_signal(|| false);
    let lines: Vec<&str> = text.lines().skip(1).filter(|l| !matches!(l.trim_end(), "---" | "...")).collect();
    let keys: Vec<&str> = lines
        .iter()
        .filter(|l| !l.starts_with([' ', '\t', '-', '#']))
        .filter_map(|l| l.split_once(':').map(|(key, _)| key.trim()))
        .collect();
    let keys = keys.join(" · ");
    rsx! {
        div { id: "front-matter", class: "mb-3",
            button { id: "front-matter-toggle", r#type: "button",
                class: "inline-flex items-center gap-1.5 max-w-full h-6 m-0 -ml-1.5 px-1.5 border-0 rounded-md bg-transparent text-muted type-hint cursor-pointer select-none hover:bg-pale hover:text-accent-deep [&_.i]:w-3 [&_.i]:h-3 [&_.i]:flex-none [.notebook.phone_&]:h-8 [.notebook.phone_&]:!text-body",
                aria_expanded: if open() { "true" } else { "false" },
                aria_label: "Properties",
                onclick: move |_| open.toggle(),
                {icon(if open() { Icon::ChevronDown } else { Icon::ChevronRight })}
                span { class: "font-medium", "Properties" }
                if !keys.is_empty() { span { class: "min-w-0 overflow-hidden whitespace-nowrap text-faint", "{keys}" } }
            }
            if open() {
                div { id: "front-matter-lines", class: "flex flex-col gap-0.5 mt-1 py-2 px-3 border border-solid border-line rounded-md bg-rail font-mono text-small text-muted [.notebook.phone_&]:text-body [.notebook.phone_&_.ui-btn]:!text-body",
                    for (i, line) in lines.iter().enumerate() {
                        match line.split_once(':').filter(|_| !line.starts_with([' ', '\t', '-', '#'])) {
                            Some((key, value)) => rsx! { div { key: "{i}", class: "whitespace-pre-wrap [overflow-wrap:anywhere]", span { class: "text-faint", "{key}:" } span { class: "text-ink", "{value}" } } },
                            None => rsx! { div { key: "{i}", class: "whitespace-pre-wrap [overflow-wrap:anywhere]", "{line}" } },
                        }
                    }
                    if let Some(edit) = onedit {
                        div { class: "flex justify-end mt-1",
                            ui::Button { id: "front-matter-edit", label: "Edit in Source", variant: ui::Variant::Link, onclick: move |_| edit.call(()) }
                        }
                    }
                }
            }
        }
    }
}
