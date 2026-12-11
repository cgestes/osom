//! A phone's chrome: the bar floating over the top of a screen with its
//! title and the way back (`NavBar`), the tabs floating over its bottom
//! (`TabBar`), their controls in glass (`glass`), and inset grouped lists
//! (`ListSection`, `ListRow`) on the grouped background (`--rail`). Sized for a finger: rows at least 44 px tall, text at
//! `text-phone` (17 px), and a press shows on the row, not on hover.
use super::*;
use crate::prelude::*;

/// The bar across the top of a phone screen, floating over it: no
/// background of its own, its controls in glass. With `back_label`, a round
/// chevron returns to the screen before (`{id}-back`, named "Back to …"); a
/// sheet puts its `leading` action there instead (Cancel). The `title` (and
/// a `subtitle` under it, such as who answers a chat) is centred; leave it
/// empty under a `LargeTitle` until that has scrolled away. `actions` sit
/// at its end (Done, Create). A screen lays it over its content with a
/// fade under it (`float-top`); a sheet puts it on top of its own.
#[component]
pub fn NavBar(
    #[props(default)] title: String,
    #[props(default)] subtitle: String,
    #[props(default)] id: Option<String>,
    #[props(default)] back_label: Option<String>,
    #[props(default)] onback: Option<EventHandler<()>>,
    #[props(default)] leading: Option<Element>,
    #[props(default)] actions: Option<Element>,
) -> Element {
    let back = match (back_label, onback) {
        (Some(label), Some(onback)) => Some(rsx! {
            BarButton { id: id.as_ref().map(|id| format!("{id}-back")), label: "Back to {label}", icon: Icon::ChevronLeft, onclick: onback }
        }),
        _ => None,
    };
    // The ends share what the title leaves, so it stays centred; an end
    // wider than its share keeps its width, and the title moves over and
    // is cut short rather than run under it.
    rsx! {
        header { id, class: "ui-navbar relative z-[2] flex-none flex items-center gap-2 h-14 px-3",
            div { class: "flex-1 basis-0 flex items-center justify-start gap-2", {leading.or(back)} }
            if !title.is_empty() {
                div { class: "flex-[0_1_auto] min-w-0 flex flex-col items-center",
                    span { class: "max-w-full truncate text-phone/[1.2] font-semibold text-ink", "{title}" }
                    if !subtitle.is_empty() {
                        span { class: "max-w-full truncate text-small text-muted", "{subtitle}" }
                    }
                }
            }
            div { class: "flex-1 basis-0 flex items-center justify-end gap-2", {actions} }
        }
    }
}

/// A phone's sheet: a task over the screen that fills it, its `NavBar` on
/// top (`leading`: Cancel, or `back_label` and `onback`; the `title`;
/// `actions`: Done, Create) and what it holds scrolling under it on the
/// grouped background. It is a `DialogFrame`: it takes the focus, Escape
/// calls `onclose`, and the window's shortcuts stop at it. The bar is
/// `{id}-bar`, its back button `{id}-bar-back`.
#[component]
pub fn Sheet(
    id: &'static str,
    label: String,
    title: String,
    onclose: EventHandler<()>,
    #[props(default)] leading: Option<Element>,
    #[props(default)] back_label: Option<String>,
    #[props(default)] onback: Option<EventHandler<()>>,
    #[props(default)] actions: Option<Element>,
    children: Element,
) -> Element {
    rsx! {
        DialogFrame { id, label, onclose, inset: "p-0", sizing: "h-full max-w-none max-h-none !rounded-none !border-0",
            NavBar { id: format!("{id}-bar"), title, leading, back_label, onback, actions }
            div { class: "flex-auto min-h-0 overflow-y-auto pb-10 bg-rail", {children} }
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

/// A 44 px glass button in a phone bar: round with an icon (`+`, a pencil)
/// or a short mark such as a space's initial, or a capsule with a word
/// (`text`: Cancel), cut short past 9 rem, and with `icon` the icon after
/// it (the space shown, `⌄`). The bar's `primary` action (Done, Create) is
/// filled with the accent while it can be done.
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
    let shape = match (text.is_empty(), icon.is_some()) {
        (true, _) => "w-11",
        // A word and its icon after it, the word cut short past 9 rem.
        (false, true) => "gap-1 pl-4 pr-3 text-phone [&>svg]:!w-4 [&>svg]:!h-4",
        (false, false) => "px-4 text-phone",
    };
    rsx! {
        button { id, disabled, aria_label: "{label}", title: "{label}",
            class: "glass flex-none flex items-center justify-center h-11 m-0 p-0 rounded-full text-ink cursor-pointer active:opacity-60 disabled:opacity-45 disabled:cursor-default [&>svg]:w-[22px] [&>svg]:h-[22px] {shape}",
            class: if primary { "font-semibold" },
            class: if primary && !disabled { "!bg-accent !text-on-accent !border-transparent" },
            onclick: move |_| onclick.call(()),
            if !text.is_empty() { span { class: "max-w-36 truncate", "{text}" } }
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

/// The tabs of a phone, a glass capsule floating over the bottom of the
/// screen: an icon over a label, the selected one in the accent on a lens.
/// The shell lays it over the content with a fade under it
/// (`float-bottom`); like the other bars it stacks over the page, so a
/// press on it never reaches a row out of view.
#[component]
pub fn TabBar(label: String, items: Vec<TabBarItem>, onselect: EventHandler<usize>) -> Element {
    rsx! {
        nav { aria_label: "{label}", role: "tablist",
            class: "ui-tabbar glass relative z-[2] flex items-stretch h-[62px] p-1 rounded-full",
            for (i, item) in items.into_iter().enumerate() {
                button { key: "{item.id}", id: "{item.id}", role: "tab",
                    aria_selected: if item.selected { "true" } else { "false" },
                    class: "flex-1 flex flex-col items-center justify-center gap-0.5 m-0 p-0 border-0 rounded-full bg-transparent cursor-pointer text-label font-semibold active:opacity-60",
                    class: if item.selected { "bg-glass-lens text-accent" } else { "text-ink" },
                    onclick: move |_| onselect.call(i),
                    span { class: "relative flex [&>svg]:w-6 [&>svg]:h-6",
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

/// What a phone page holds, scrolling on the grouped background (`--rail`):
/// its `ListSection`s edge to edge, and anything else (a banner, a
/// disclosure) inset to line up with their rows, a little apart.
#[component]
pub fn GroupedBody(#[props(default)] id: Option<String>, children: Element) -> Element {
    rsx! {
        div { id, class: "min-h-0 flex-auto overflow-y-auto flex flex-col pb-10 bg-rail [&>:not(.ui-list-section)]:mx-4 [&>:not(.ui-list-section)]:mt-4",
            {children}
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
/// chevron. `dot` marks it unread; `checked` ticks it, the one chosen in a
/// list of choices; `accessory` is a control at its end (a switch);
/// `children` go under the text (buttons that answer it), or are the row
/// alone with an empty `title` (a line of Markdown). `tone` colours an
/// action row's title (`Accent`, `Alert`).
#[component]
pub fn ListRow(
    title: String,
    #[props(default)] id: Option<String>,
    #[props(default)] leading: Option<Element>,
    #[props(default)] subtitle: String,
    #[props(default)] wrap: bool,
    #[props(default)] trailing: String,
    #[props(default)] dot: bool,
    #[props(default)] checked: bool,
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
                // A row of `children` alone (a line of Markdown) has no title line.
                if !title.is_empty() || dot || !trailing.is_empty() {
                    div { class: "flex items-baseline gap-2 min-w-0",
                        span { class: "flex-auto min-w-0 {one_line} text-phone/[1.3] {title_tone}", "{title}" }
                        if dot { span { class: "flex-none self-center w-[9px] h-[9px] rounded-full bg-accent", aria_label: "unread" } }
                        if !trailing.is_empty() { span { class: "flex-none text-heading text-faint whitespace-nowrap", "{trailing}" } }
                    }
                }
                if !subtitle.is_empty() {
                    span { class: "{one_line} mt-0.5 text-heading/[1.35] text-muted", "{subtitle}" }
                }
                {children}
            }
            if checked { span { class: "flex-none flex text-accent [&>svg]:w-5 [&>svg]:h-5", aria_label: "chosen", {Icon::Check.svg("")} } }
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

/// What starts a conversation about a phone screen: a glass capsule that
/// reads like a field ("Ask about Mazda…") and opens the chat, where the real
/// field is. The screen floats it over its bottom, above the tab bar.
#[component]
pub fn AskBar(label: String, #[props(default)] id: Option<String>, onclick: EventHandler<()>) -> Element {
    rsx! {
        button { id,
            class: "glass relative z-[2] flex items-center gap-2.5 w-full h-12 m-0 pl-4 pr-1.5 rounded-full text-faint text-phone text-left cursor-pointer active:opacity-80",
            onclick: move |_| onclick.call(()),
            span { class: "flex-none flex text-accent [&>svg]:w-5 [&>svg]:h-5", {Icon::Spark.svg("")} }
            span { class: "flex-auto min-w-0 truncate", "{label}" }
            span { class: "flex-none flex items-center justify-center w-9 h-9 rounded-full bg-glass-lens text-faint [&>svg]:w-4 [&>svg]:h-4", {Icon::Send.svg("")} }
        }
    }
}
