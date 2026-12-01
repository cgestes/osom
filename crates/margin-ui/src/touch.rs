//! A phone's chrome: the bar across the top of a screen with its title and
//! the way back (`NavBar`), the tabs along the bottom (`TabBar`), and inset
//! grouped lists (`ListSection`, `ListRow`) on the grouped background
//! (`--rail`). Sized for a finger: rows at least 44 px tall, text at
//! `text-phone` (17 px), and a press shows on the row, not on hover.
use super::*;
use crate::prelude::*;

/// The bar across the top of a phone screen. With `back_label`, a chevron
/// and the screen before's title return to it (`{id}-back`); a sheet puts
/// its `leading` action there instead (Cancel). The `title` (and a
/// `subtitle` under it, such as who answers a chat) is centred; leave it
/// empty under a `LargeTitle` until that has scrolled away. `actions` sit
/// at its end (Done, Create). `edge` rules it off from a page scrolled
/// under it.
#[component]
pub fn NavBar(
    #[props(default)] title: String,
    #[props(default)] subtitle: String,
    #[props(default)] id: Option<String>,
    #[props(default)] back_label: Option<String>,
    #[props(default)] onback: Option<EventHandler<()>>,
    #[props(default)] leading: Option<Element>,
    #[props(default)] actions: Option<Element>,
    #[props(default)] edge: bool,
) -> Element {
    let back_id = id.as_ref().map(|id| format!("{id}-back"));
    rsx! {
        header { id, class: "ui-navbar relative z-[2] flex-none flex items-center justify-between h-11 pl-1 pr-2 bg-page border-0 border-b border-solid",
            class: if edge { "border-line" } else { "border-transparent" },
            if let Some(leading) = leading {
                div { class: "relative z-[1] flex items-center", {leading} }
            } else if let (Some(label), Some(onback)) = (back_label.clone(), onback) {
                button { id: back_id, aria_label: "Back to {label}",
                    class: "relative z-[1] flex items-center gap-0.5 h-11 min-w-11 max-w-[40%] m-0 p-0 pr-2 border-0 bg-transparent text-accent text-phone cursor-pointer active:opacity-40",
                    onclick: move |_| onback.call(()),
                    span { class: "flex-none flex [&>svg]:w-6 [&>svg]:h-6", {Icon::ChevronLeft.svg("")} }
                    span { class: "truncate", "{label}" }
                }
            } else {
                span {}
            }
            if !title.is_empty() {
                div { class: "absolute left-24 right-24 top-0 h-11 flex flex-col items-center justify-center pointer-events-none",
                    span { class: "max-w-full truncate text-phone/[1.2] font-semibold text-ink", "{title}" }
                    if !subtitle.is_empty() {
                        span { class: "max-w-full truncate text-small text-faint", "{subtitle}" }
                    }
                }
            }
            div { class: "relative z-[1] flex items-center text-accent", {actions} }
        }
    }
}

/// A phone screen's title as its first line, scrolling with it: bold, 34 px,
/// with an optional `eyebrow` above it (today's date). With `onclick` it is
/// a button and a chevron says it opens a choice (the space).
#[component]
pub fn LargeTitle(
    title: String,
    #[props(default)] eyebrow: String,
    #[props(default)] id: Option<String>,
    #[props(default)] onclick: Option<EventHandler<()>>,
) -> Element {
    let text = rsx! {
        h1 { class: "m-0 flex items-center gap-1.5 min-w-0 text-display/[1.2] font-bold tracking-[-0.02em] text-ink",
            span { class: "truncate", "{title}" }
            if onclick.is_some() { span { class: "flex-none flex text-faint [&>svg]:w-6 [&>svg]:h-6", {Icon::ChevronDown.svg("")} } }
        }
    };
    rsx! {
        div { class: "px-5 pt-1 pb-1",
            if !eyebrow.is_empty() {
                div { class: "text-body font-semibold uppercase tracking-[0.02em] text-faint", "{eyebrow}" }
            }
            match onclick {
                Some(f) => rsx! {
                    button { id, aria_haspopup: "true", class: "max-w-full m-0 p-0 border-0 bg-transparent text-left cursor-pointer active:opacity-40",
                        onclick: move |_| f.call(()), {text} }
                },
                None => rsx! { div { id, {text} } },
            }
        }
    }
}

/// A 44 px button in a phone bar: an icon (`+`, a pencil), a short mark
/// such as a space's initial, or a word (`text`: Cancel; Done and Create,
/// the bar's `primary` action, in bold).
#[component]
pub fn BarButton(
    label: String,
    #[props(default)] id: Option<String>,
    #[props(default)] icon: Option<Icon>,
    #[props(default)] mark: String,
    #[props(default)] text: String,
    #[props(default)] primary: bool,
    #[props(default)] disabled: bool,
    onclick: EventHandler<()>,
) -> Element {
    rsx! {
        button { id, disabled, aria_label: "{label}", title: "{label}",
            class: "flex items-center justify-center min-w-11 h-11 m-0 px-0 border-0 bg-transparent text-accent cursor-pointer active:opacity-40 disabled:text-faint disabled:cursor-default [&>svg]:w-6 [&>svg]:h-6",
            class: if !text.is_empty() { "px-2 text-phone" },
            class: if primary { "font-semibold" },
            onclick: move |_| onclick.call(()),
            if !text.is_empty() { "{text}" }
            if let Some(icon) = icon { {icon.svg("")} }
            if !mark.is_empty() {
                span { class: "flex items-center justify-center w-8 h-8 rounded-full bg-pale text-accent-deep text-heading font-semibold", "{mark}" }
            }
        }
    }
}

/// One tab of a `TabBar`.
#[derive(Clone, Debug, PartialEq)]
pub struct TabBarItem {
    pub id: String,
    pub label: &'static str,
    pub icon: Icon,
    pub selected: bool,
    /// A count on the tab's icon; 0 shows none.
    pub badge: usize,
}

/// The tabs along the bottom of a phone screen: an icon over a label, the
/// selected one in the accent. Like the other bars, it stacks over the page
/// scrolling under it, so a press on it never reaches a row out of view.
#[component]
pub fn TabBar(label: String, items: Vec<TabBarItem>, onselect: EventHandler<usize>) -> Element {
    rsx! {
        nav { aria_label: "{label}", role: "tablist",
            class: "ui-tabbar relative z-[2] flex-none flex items-stretch h-[50px] px-2 bg-page border-0 border-t border-solid border-line",
            for (i, item) in items.into_iter().enumerate() {
                button { key: "{item.id}", id: "{item.id}", role: "tab",
                    aria_selected: if item.selected { "true" } else { "false" },
                    class: "flex-1 flex flex-col items-center justify-center gap-0.5 m-0 p-0 border-0 bg-transparent cursor-pointer text-label font-medium active:opacity-60",
                    class: if item.selected { "text-accent" } else { "text-faint" },
                    onclick: move |_| onselect.call(i),
                    span { class: "relative flex [&>svg]:w-[26px] [&>svg]:h-[26px]",
                        {item.icon.svg("")}
                        if item.badge > 0 {
                            span { class: "absolute -top-1 -right-2.5 min-w-[18px] h-[18px] px-1 rounded-full bg-alert text-on-accent text-small leading-[18px] font-semibold text-center", "{item.badge}" }
                        }
                    }
                    "{item.label}"
                }
            }
        }
    }
}

/// An inset group of rows on a phone screen: an optional header (`title`,
/// with an action at its end such as See all), the rows on a rounded
/// surface, divided by rules that start where their text starts, and an
/// optional `footer` saying what they are for.
#[component]
pub fn ListSection(
    #[props(default)] title: String,
    #[props(default)] id: Option<String>,
    #[props(default)] action_label: String,
    #[props(default)] action_id: Option<String>,
    #[props(default)] onaction: Option<EventHandler<()>>,
    #[props(default)] footer: String,
    children: Element,
) -> Element {
    rsx! {
        section { id, class: "ui-list-section flex flex-col",
            if !title.is_empty() {
                div { class: "flex items-baseline justify-between gap-3 px-5 pt-6 pb-2",
                    h2 { class: "m-0 min-w-0 truncate text-title font-semibold tracking-[-0.01em] text-ink", "{title}" }
                    if let Some(f) = onaction {
                        button { id: action_id, class: "flex-none m-0 p-0 border-0 bg-transparent text-accent text-heading cursor-pointer active:opacity-40",
                            onclick: move |_| f.call(()), "{action_label}" }
                    }
                }
            } else {
                div { class: "h-5" }
            }
            div { class: "mx-4 overflow-hidden rounded-[12px] bg-surface [&>.ui-list-row+.ui-list-row>.ui-list-body]:border-t-line",
                {children}
            }
            if !footer.is_empty() {
                p { class: "m-0 px-8 pt-1.5 text-body/[1.4] text-muted", "{footer}" }
            }
        }
    }
}

/// One row of a `ListSection`: an optional `leading` mark (a tile, a date, a
/// source), the title, a `subtitle` line under it, a `trailing` word (a
/// time, a count, a value) and, when it opens something (`onclick`), a
/// chevron. `dot` marks it unread; `accessory` is a control at its end (a
/// switch, a checkmark); `children` go under the text (buttons that answer
/// it). `tone` colours an action row's title (`Accent`, `Alert`).
#[component]
pub fn ListRow(
    title: String,
    #[props(default)] id: Option<String>,
    #[props(default)] leading: Option<Element>,
    #[props(default)] subtitle: String,
    #[props(default)] wrap: bool,
    #[props(default)] trailing: String,
    #[props(default)] dot: bool,
    #[props(default)] accessory: Option<Element>,
    #[props(default)] tone: Tone,
    #[props(default = true)] chevron: bool,
    #[props(default)] onclick: Option<EventHandler<()>>,
    #[props(default)] children: Element,
) -> Element {
    let title_tone = match tone {
        Tone::Accent => "text-accent",
        Tone::Alert => "text-alert",
        _ => "text-ink",
    };
    let one_line = if wrap { "" } else { "truncate" };
    let body = rsx! {
        if let Some(leading) = leading {
            div { class: if wrap { "flex-none flex items-start pt-3 pr-3" } else { "flex-none flex items-center py-2 pr-3" }, {leading} }
        }
        div { class: "ui-list-body flex-auto min-w-0 flex items-center gap-2 min-h-11 py-2.5 pr-4 border-0 border-t border-solid border-transparent",
            div { class: "flex-auto min-w-0 flex flex-col",
                div { class: "flex items-baseline gap-2 min-w-0",
                    span { class: "flex-auto min-w-0 {one_line} text-phone/[1.3] {title_tone}", "{title}" }
                    if dot { span { class: "flex-none self-center w-[9px] h-[9px] rounded-full bg-accent", aria_label: "unread" } }
                    if !trailing.is_empty() { span { class: "flex-none text-heading text-faint whitespace-nowrap", "{trailing}" } }
                }
                if !subtitle.is_empty() {
                    span { class: "{one_line} mt-0.5 text-heading/[1.35] text-muted", "{subtitle}" }
                }
                {children}
            }
            if let Some(accessory) = accessory { div { class: "flex-none flex items-center", {accessory} } }
            if onclick.is_some() && chevron {
                span { class: "flex-none flex text-line-strong [&>svg]:w-4 [&>svg]:h-4", {Icon::ChevronRight.svg("")} }
            }
        }
    };
    let row = "ui-list-row flex items-stretch w-full m-0 p-0 pl-4 border-0 bg-transparent text-left font-sans";
    match onclick {
        Some(f) => rsx! {
            button { id, class: "{row} cursor-pointer active:bg-wash", onclick: move |_| f.call(()), {body} }
        },
        None => rsx! { div { id, class: row, {body} } },
    }
}

/// One of a row of big buttons under a phone screen's title, an icon over a
/// word (Note, Page, Chat): the place's main actions, within a thumb's reach.
#[component]
pub fn ActionTile(label: String, icon: Icon, #[props(default)] id: Option<String>, #[props(default)] disabled: bool, onclick: EventHandler<()>) -> Element {
    rsx! {
        button { id, disabled, aria_label: "{label}",
            class: "flex-1 flex flex-col items-center justify-center gap-1 h-[58px] m-0 p-0 border-0 rounded-[12px] bg-surface text-accent text-small font-medium cursor-pointer active:bg-wash disabled:opacity-45 disabled:cursor-default [&>svg]:w-[22px] [&>svg]:h-[22px]",
            onclick: move |_| onclick.call(()),
            {icon.svg("")}
            "{label}"
        }
    }
}

/// The bar at the bottom of a phone screen that starts a conversation about
/// it: a pill that reads like a field ("Ask about Mazda…") and opens the
/// chat, where the real field is.
#[component]
pub fn AskBar(label: String, #[props(default)] id: Option<String>, onclick: EventHandler<()>) -> Element {
    rsx! {
        div { class: "relative z-[2] flex-none px-3 py-2 bg-page border-0 border-t border-solid border-line",
            button { id,
                class: "flex items-center gap-2.5 w-full h-11 m-0 pl-4 pr-1.5 border border-solid border-line-strong rounded-full bg-surface text-faint text-phone text-left cursor-pointer active:bg-wash",
                onclick: move |_| onclick.call(()),
                span { class: "flex-none flex text-accent [&>svg]:w-5 [&>svg]:h-5", {Icon::Spark.svg("")} }
                span { class: "flex-auto min-w-0 truncate", "{label}" }
                span { class: "flex-none flex items-center justify-center w-8 h-8 rounded-full bg-rail text-faint [&>svg]:w-4 [&>svg]:h-4", {Icon::Send.svg("")} }
            }
        }
    }
}
