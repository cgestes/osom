//! Containers, list rows and the small marks inside them.
use super::{Button, Hue, Icon, Tone, Variant, icon};
use crate::prelude::*;

/// A surface that groups one kind of content. `onclick` makes the whole
/// card a target (a comment thread becomes the active one).
#[component]
pub fn Card(
    #[props(default)] class: String,
    #[props(default)] id: Option<String>,
    #[props(default)] onclick: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    let action_cls = if onclick.is_some() {
        "cursor-pointer hover:border-line-strong"
    } else {
        ""
    };
    rsx! {
        section {
            id,
            class: "ui-card min-w-0 py-[14px] px-4 border border-solid border-line rounded-lg bg-surface [&>.ui-row:first-child]:pt-0.5 [&>.ui-row:first-child]:border-t-0 {action_cls} {class}",
            onclick: move |_| if let Some(f) = onclick { f.call(()) },
            {children}
        }
    }
}

/// A card's heading: icon, small caps title, then a quiet note or an action
/// at the end ("All 3 →").
#[component]
pub fn CardTitle(
    text: String,
    #[props(default)] icon: Option<Icon>,
    #[props(default)] note: Option<String>,
    #[props(default)] action: Option<String>,
    #[props(default)] onaction: Option<EventHandler<()>>,
) -> Element {
    rsx! {
        h3 { class: "flex items-center gap-[7px] m-0 mb-2.5 text-faint type-label uppercase [&_.i]:w-[14px] [&_.i]:h-[14px]",
            if let Some(i) = icon { {super::icon(i)} }
            span { "{text}" }
            if let Some(note) = note {
                span { class: "ml-auto text-faint font-mono text-[10.5px] font-normal tracking-normal normal-case", "{note}" }
            }
            if let (Some(label), Some(act)) = (action, onaction) {
                Button { label, variant: Variant::Link, class: "ml-auto", onclick: move |_| act.call(()) }
            }
        }
    }
}

/// Rows stacked with rules between them.
#[component]
pub fn Rows(children: Element) -> Element {
    rsx! { div { class: "flex flex-col [&>.ui-row:first-child]:pt-0.5 [&>.ui-row:first-child]:border-t-0", {children} } }
}

/// A list item: something at the start (a date, a glyph, a tile), a title,
/// an optional one-line snippet, a line of small facts (`sub`), and a quiet
/// value at the end. With `onclick` the whole row is a button, and with
/// `chevron` it says it opens a page of its own. Children go under the text
/// (an expanded conversation, say). `accessory` is what sits at its end
/// without being a control, centred on it (a `Badge` saying how the item
/// stands). `action` is a control at the row's very end (Link, Unlink),
/// centred on it; a row with one has no `onclick`.
#[component]
pub fn Row(
    title: String,
    #[props(default)] id: Option<String>,
    #[props(default)] leading: Option<Element>,
    #[props(default)] snippet: Option<String>,
    #[props(default)] sub: Option<Element>,
    #[props(default)] trailing: Option<String>,
    #[props(default)] accessory: Option<Element>,
    #[props(default)] action: Option<Element>,
    #[props(default)] onclick: Option<EventHandler<()>>,
    #[props(default)] chevron: bool,
    #[props(default)] dot: bool,
    #[props(default)] children: Element,
) -> Element {
    let row_base = "ui-row flex items-start justify-start gap-[11px] w-full h-auto m-0 py-2 px-0 border-0 border-t border-solid border-line rounded-none bg-transparent text-ink font-sans text-[13px] leading-[1.45] font-normal text-left";
    let body = rsx! {
        {leading}
        div { class: "flex flex-col flex-auto min-w-0",
            div { class: "ui-row-title flex items-center gap-1.5 font-semibold group-hover:text-accent-deep",
                "{title}"
                if dot { span { class: "flex-none w-[7px] h-[7px] rounded-full bg-accent" } }
            }
            if let Some(s) = snippet {
                div { class: "overflow-hidden text-muted text-[12.5px] whitespace-nowrap text-ellipsis", "{s}" }
            }
            if let Some(sub) = sub {
                div { class: "flex flex-wrap gap-y-1 gap-x-2.5 mt-0.5 text-faint font-mono text-[11px] font-normal", {sub} }
            }
            {children}
        }
        if let Some(t) = trailing {
            span { class: "flex-none text-faint font-mono text-[11px] font-normal whitespace-nowrap", "{t}" }
        }
        if let Some(accessory) = accessory {
            div { class: "flex-none self-center flex items-center", {accessory} }
        }
        if let Some(action) = action {
            div { class: "flex-none self-center flex items-center gap-1.5", {action} }
        }
        if chevron {
            span { class: "flex-none self-center flex text-line-strong [&>svg]:w-4 [&>svg]:h-4", {Icon::ChevronRight.svg("")} }
        }
    };
    match onclick {
        Some(f) => rsx! {
            button {
                id,
                class: "{row_base} group cursor-pointer hover:bg-transparent hover:text-ink",
                onclick: move |_| f.call(()),
                {body}
            }
        },
        None => rsx! { div { id, class: "{row_base}", {body} } },
    }
}

/// An entry of a side navigation: a mark, a label with an optional hint
/// under it, then a count or an unread dot. `selected` marks where you are;
/// `indent` (or `depth`) nests it under the entry above. When `expanded` is
/// `Some`, a trailing disclosure button toggles its folded state without
/// activating the entry itself. The hint keeps to one line and ends in "…"
/// where the entry's edge cuts it (callers that keep its end, a date, shorten
/// it first), and an entry never shrinks below its text: a long list scrolls
/// rather than stacking entries on top of each other.
#[component]
pub fn NavItem(
    label: String,
    #[props(default)] id: Option<String>,
    #[props(default)] hint: String,
    #[props(default)] leading: Option<Element>,
    #[props(default)] count: Option<(usize, Tone)>,
    #[props(default)] dot: bool,
    #[props(default)] selected: bool,
    #[props(default)] indent: bool,
    #[props(default)] depth: usize,
    #[props(default)] expanded: Option<bool>,
    #[props(default)] toggle_id: Option<String>,
    #[props(default)] ontoggle: Option<EventHandler<()>>,
    onclick: EventHandler<()>,
) -> Element {
    let state_cls = if selected {
        "border-line bg-surface hover:border-line hover:bg-surface"
    } else {
        "border-transparent bg-transparent hover:bg-pale"
    };
    let level = if depth > 0 { depth } else { usize::from(indent) };
    let pad_l = match level {
        0 => "pl-2",
        1 => "pl-6",
        2 => "pl-10",
        _ => "pl-14",
    };
    let tile_cls = if level > 0 {
        "[&_.ui-tile]:basis-5 [&_.ui-tile]:w-5 [&_.ui-tile]:h-5 [&_.ui-tile]:rounded-[6px] [&_.ui-tile_.i]:w-[13px] [&_.ui-tile_.i]:h-[13px]"
    } else {
        ""
    };
    const NAV_BTN_BASE: &str = "flex items-center justify-start gap-[9px] h-auto m-0 py-[5px] rounded-md text-ink hover:text-ink font-sans text-[13px] leading-[1.3] font-normal text-left cursor-pointer";
    let body = rsx! {
        {leading}
        span { class: "flex flex-col flex-auto min-w-0",
            "{label}"
            if !hint.is_empty() {
                small { class: "overflow-hidden text-ellipsis text-faint font-mono text-[10.5px] leading-[1.3] font-normal whitespace-nowrap", "{hint}" }
            }
        }
        if let Some((n, tone)) = count { if n > 0 { Badge { text: n.to_string(), tone } } }
        if dot { span { class: "flex-none w-[7px] h-[7px] rounded-full bg-accent" } }
    };
    match expanded {
        Some(is_expanded) => {
            let toggle_label = if is_expanded { format!("Fold {label}") } else { format!("Unfold {label}") };
            let toggle_hover = if selected { "hover:bg-pale" } else { "hover:bg-surface" };
            rsx! {
                div {
                    class: "ui-nav box-border flex flex-none items-center w-full h-auto min-h-8 m-0 border border-solid rounded-md {state_cls}",
                    button {
                        id,
                        class: "{NAV_BTN_BASE} flex-auto min-w-0 min-h-[30px] pr-1 border-0 bg-transparent focus-visible:outline-2 focus-visible:outline-accent focus-visible:outline-offset-1 {pad_l} {tile_cls}",
                        aria_current: selected.then_some("page"),
                        onclick: move |_| onclick.call(()),
                        {body}
                    }
                    Button {
                        id: toggle_id,
                        label: toggle_label,
                        icon: if is_expanded { Icon::ChevronDown } else { Icon::ChevronRight },
                        variant: Variant::Bare,
                        expanded: Some(is_expanded),
                        stop: true,
                        class: "ui-nav-toggle flex items-center justify-center flex-none w-6 h-6 phone:w-9 phone:h-9 mr-1 p-0 border-0 rounded-sm bg-transparent text-faint cursor-pointer select-none hover:text-accent-deep focus-visible:outline-2 focus-visible:outline-accent focus-visible:outline-offset-1 {toggle_hover}",
                        onclick: move |_| if let Some(f) = ontoggle { f.call(()) },
                    }
                }
            }
        }
        None => rsx! {
            button {
                id,
                class: "ui-nav box-border {NAV_BTN_BASE} flex-none w-full min-h-8 pr-2 border border-solid {state_cls} {pad_l} {tile_cls}",
                aria_current: selected.then_some("page"),
                onclick: move |_| onclick.call(()),
                {body}
            }
        },
    }
}

/// One fact on a row's `sub` line: an optional icon and some text.
#[component]
pub fn SubItem(text: String, #[props(default)] icon: Option<Icon>) -> Element {
    rsx! {
        span { class: "flex items-center gap-1 [&_.i]:w-3 [&_.i]:h-3",
            if let Some(i) = icon { {super::icon(i)} }
            "{text}"
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TileSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// An icon on a tinted square: a topic's mark.
#[component]
pub fn Tile(icon: Icon, hue: Hue, #[props(default)] size: TileSize) -> Element {
    let size_cls = match size {
        TileSize::Small => "basis-4 w-4 h-4 rounded-sm [&_.i]:w-[11px] [&_.i]:h-[11px]",
        TileSize::Medium => "basis-6 w-6 h-6 rounded-md [&_.i]:w-[15px] [&_.i]:h-[15px]",
        TileSize::Large => "basis-10 w-10 h-10 rounded-[11px] [&_.i]:w-[22px] [&_.i]:h-[22px]",
    };
    let hue_cls = match hue {
        Hue::Slate => "bg-hue-slate-wash text-hue-slate",
        Hue::Rose => "bg-hue-rose-wash text-hue-rose",
        Hue::Clay => "bg-hue-clay-wash text-hue-clay",
        Hue::Ochre => "bg-hue-ochre-wash text-hue-ochre",
        Hue::Plum => "bg-hue-plum-wash text-hue-plum",
        Hue::Pine => "bg-hue-pine-wash text-hue-pine",
    };
    rsx! {
        span { class: "ui-tile flex items-center justify-center shrink-0 grow-0 {size_cls} {hue_cls}",
            {super::icon(icon)}
        }
    }
}

/// Text shown as it is, in mono: code, a prompt, a command, a tool's
/// arguments or output. Long lines wrap, unless `nowrap` (code keeps its
/// lines and scrolls sideways). `compact` is the smaller panel nested in
/// another surface (a `ToolCall`), which scrolls past a few hundred pixels.
#[component]
pub fn CodeBlock(text: String, #[props(default)] id: Option<String>, #[props(default)] nowrap: bool, #[props(default)] compact: bool) -> Element {
    let size = if compact {
        "py-1.5 px-2 max-h-72 overflow-auto rounded-sm bg-surface text-mono/[1.5]"
    } else {
        "py-3 px-3.5 overflow-x-auto rounded-md bg-wash text-small/[1.55]"
    };
    let lines = if nowrap { "whitespace-pre" } else { "whitespace-pre-wrap [overflow-wrap:anywhere]" };
    rsx! {
        pre { id, class: "m-0 border border-solid border-line text-ink font-mono font-normal {size} {lines}", "{text}" }
    }
}

/// Facts about one thing, a label and its value on each line: a job's
/// schedule, a run's status.
#[component]
pub fn Facts(rows: Vec<(&'static str, String)>, #[props(default)] id: Option<String>) -> Element {
    rsx! {
        div { id, class: "flex flex-col gap-1.5",
            for (label, value) in rows {
                div { key: "{label}", class: "flex items-baseline gap-3 min-w-0",
                    span { class: "flex-none w-20 text-faint type-label uppercase", "{label}" }
                    span { class: "flex-auto min-w-0 text-ink text-body break-words", "{value}" }
                }
            }
        }
    }
}

/// A short label: a count, a kind (`PDF`), an id (`Q1`).
#[component]
pub fn Badge(text: String, #[props(default)] tone: Tone) -> Element {
    let tone_cls = match tone {
        Tone::Neutral => "bg-rail text-muted",
        Tone::Accent => "bg-pale text-accent-deep",
        Tone::Ok => "bg-pale text-ok",
        Tone::Info => "bg-info-wash text-info",
        Tone::Warn => "bg-warn-wash text-warn-ink",
        Tone::Alert => "bg-alert-wash text-alert",
    };
    rsx! {
        span { class: "flex-none py-[1px] px-1.5 rounded-sm font-mono text-[10.5px] leading-[1.5] font-semibold whitespace-nowrap {tone_cls}",
            "{text}"
        }
    }
}

/// A message across the top of a place: an error, a note. `actions`, at its
/// end, are the buttons that answer it; they wrap under the text when the
/// place is narrow.
#[component]
pub fn Banner(
    text: String,
    #[props(default)] tone: Tone,
    #[props(default)] id: Option<String>,
    #[props(default)] actions: Option<Element>,
) -> Element {
    let tone_cls = match tone {
        Tone::Alert => "border-alert-line bg-alert-wash text-alert",
        Tone::Warn => "border-warn-line bg-warn-wash text-warn-ink",
        Tone::Info => "border-info-wash bg-info-wash text-info",
        Tone::Neutral | Tone::Accent | Tone::Ok => "border-line bg-wash text-muted",
    };
    rsx! {
        div {
            id,
            class: "ui-banner flex flex-wrap items-center gap-2 py-2.5 px-3 border border-solid rounded-md font-sans text-control leading-[1.45] font-normal break-words {tone_cls}",
            role: if tone == Tone::Alert { "alert" } else { "status" },
            span { class: "flex-auto min-w-0", "{text}" }
            if let Some(actions) = actions {
                span { class: "flex flex-wrap items-center gap-2", {actions} }
            }
        }
    }
}

/// A QR code for `text`, a link to open on a phone: ink squares on a white
/// panel, with the quiet margin scanners need. `label` names it for screen
/// readers ("Scan to open BotFather").
#[component]
pub fn QrCode(text: String, label: String, #[props(default = 136)] size: u32) -> Element {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else {
        return rsx! {};
    };
    let width = code.width();
    let mut modules = String::new();
    for (i, color) in code.to_colors().iter().enumerate() {
        if *color == qrcode::Color::Dark {
            modules.push_str(&format!("M{} {}h1v1h-1z", i % width, i / width));
        }
    }
    let view = width + 4;
    rsx! {
        span { class: "inline-flex flex-none p-1.5 rounded-md bg-qr-surface border border-solid border-line text-qr-ink",
            svg { "role": "img", "aria-label": "{label}", width: "{size}", height: "{size}", view_box: "-2 -2 {view} {view}",
                shape_rendering: "crispEdges", fill: "currentColor",
                path { d: "{modules}" }
            }
        }
    }
}

/// A pill naming one thing, with one action at its end: a linked chat and
/// its Unlink. `tip` shows on hover (the chat's id); `detail` is a quiet
/// fact after the name that stays visible (a person's Telegram ID). A long
/// name is cut short rather than widening the pill past its row.
#[component]
pub fn Tag(
    label: String,
    #[props(default)] tip: Option<String>,
    #[props(default)] detail: Option<String>,
    #[props(default)] action: Option<Element>,
) -> Element {
    let pad = if action.is_some() { "pl-2.5 pr-0.5" } else { "px-2.5" };
    rsx! {
        span { class: "inline-flex items-center gap-1 max-w-full min-w-0 {pad} h-7 border border-solid border-line rounded-full bg-surface text-ink type-ui",
            span { class: "min-w-0 truncate", title: tip, "{label}" }
            if let Some(detail) = detail {
                span { class: "flex-none text-faint type-mono-ui", "{detail}" }
            }
            if let Some(action) = action {
                {action}
            }
        }
    }
}

/// A calendar chip: weekday or month above the day (`THU` / `26`).
#[component]
pub fn DateBox(top: String, day: String) -> Element {
    rsx! {
        span { class: "flex flex-col items-center flex-none w-10 pt-[3px] pb-1 border border-solid border-line rounded-md leading-[1.1]",
            small { class: "text-alert font-sans text-[9.5px] font-semibold tracking-[0.08em] uppercase", "{top}" }
            b { class: "font-mono text-[16px] font-semibold", "{day}" }
        }
    }
}

/// Where a conversation comes from, as the design system draws it. The app
/// maps its own idea of a source onto one of these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channel {
    Telegram,
    Slack,
    Chat,
    #[default]
    Other,
}

/// Where a conversation comes from, as a round glyph.
#[component]
pub fn ChannelGlyph(channel: Channel) -> Element {
    let tone_cls = match channel {
        Channel::Telegram => "bg-telegram-wash text-telegram",
        Channel::Slack => "bg-slack-wash text-slack",
        Channel::Chat => "bg-chat-wash text-chat",
        Channel::Other => "bg-rail text-muted",
    };
    rsx! {
        span { class: "flex items-center justify-center flex-none w-[26px] h-[26px] rounded-full [&_.i]:w-[14px] [&_.i]:h-[14px] {tone_cls}",
            {icon(Icon::for_channel(channel))}
        }
    }
}

/// Who wrote a message: the agent's sparkle, or a person's initial.
#[component]
pub fn Avatar(#[props(default)] ai: bool, #[props(default)] initial: String) -> Element {
    let bg = if ai { "bg-accent" } else { "bg-muted" };
    rsx! {
        span { class: "flex items-center justify-center flex-none w-4 h-4 rounded-full text-surface font-sans text-[9px] leading-none font-semibold [&_.i]:w-2.5 [&_.i]:h-2.5 [&_.i]:text-surface {bg}",
            if ai { {Icon::Sparkle.svg("i")} } else { "{initial}" }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use blitz_dom::Document;
    use dioxus_native::DioxusDocument;

    #[test]
    fn a_qr_code_draws_its_modules_for_the_link() {
        fn app() -> Element {
            rsx! { div { id: "qr", QrCode { text: "https://t.me/family_osom_bot?start=abc", label: "Scan" } } }
        }
        let mut doc = DioxusDocument::new(VirtualDom::new(app), Default::default());
        doc.initial_build();
        doc.poll(None);
        let dom = doc.inner.borrow();
        let html = dom.get_node(dom.get_element_by_id("qr").unwrap()).unwrap().outer_html();
        assert!(html.contains("aria-label=\"Scan\""), "{html}");
        assert!(html.matches("h1v1h-1z").count() > 100, "a version 3+ code has hundreds of dark modules");
    }

    #[test]
    fn a_foldable_nav_item_exposes_separate_entry_and_disclosure_buttons() {
        fn app() -> Element {
            rsx! {
                div { id: "nav",
                    NavItem {
                        id: "nav-house".to_string(),
                        toggle_id: "nav-house-toggle".to_string(),
                        label: "House",
                        expanded: Some(true),
                        ontoggle: move |_| {},
                        onclick: move |_| {},
                    }
                    NavItem {
                        id: "nav-people".to_string(),
                        toggle_id: "nav-people-toggle".to_string(),
                        label: "People",
                        count: (4, Tone::Neutral),
                        expanded: Some(false),
                        ontoggle: move |_| {},
                        onclick: move |_| {},
                    }
                }
            }
        }
        let mut doc = DioxusDocument::new(VirtualDom::new(app), Default::default());
        doc.initial_build();
        doc.poll(None);
        let dom = doc.inner.borrow();
        let house_toggle = dom.get_node(dom.get_element_by_id("nav-house-toggle").unwrap()).unwrap().outer_html();
        let people_toggle = dom.get_node(dom.get_element_by_id("nav-people-toggle").unwrap()).unwrap().outer_html();
        assert!(house_toggle.contains("aria-expanded=\"true\""), "{house_toggle}");
        assert!(house_toggle.contains("aria-label=\"Fold House\""), "{house_toggle}");
        assert!(people_toggle.contains("aria-expanded=\"false\""), "{people_toggle}");
        assert!(people_toggle.contains("aria-label=\"Unfold People\""), "{people_toggle}");
    }
}
