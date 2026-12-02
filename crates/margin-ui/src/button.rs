//! Buttons and the controls built from them: chips, segmented switches, tabs.
use super::Icon;
use crate::prelude::*;

/// How a button looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    /// A bordered surface button: secondary actions.
    #[default]
    Default,
    /// The one main action of a place: filled with the accent.
    Primary,
    /// No border until hovered: toolbars and quiet actions.
    Ghost,
    /// A square icon-only button.
    Icon,
    /// Text in the accent colour: "All →", "Open in editor →".
    Link,
    /// A rounded pill: filters and quick replies (see `Chip`).
    Chip,
    /// One option of a `Segmented` switch.
    Segment,
    /// A finger-sized pill on a phone: an answer under a row (File in House).
    Touch,
    /// No look of its own; the caller's class styles it (editor internals).
    Bare,
}

const BTN_BASE: &str = "ui-btn flex items-center justify-center gap-1.5 flex-none m-0 rounded-md whitespace-nowrap text-center cursor-pointer select-none focus-visible:outline-2 focus-visible:outline-accent focus-visible:outline-offset-1 disabled:opacity-45 disabled:cursor-default";

impl Variant {
    fn classes(self) -> (&'static str, &'static str) {
        match self {
            Self::Default => (BTN_BASE, "h-[30px] px-[11px] border border-solid border-line bg-surface text-ink type-control hover:border-line-strong hover:bg-surface hover:text-ink"),
            Self::Primary => (BTN_BASE, "primary h-[30px] px-[11px] border border-solid border-accent bg-accent text-on-accent type-control hover:border-accent-deep hover:bg-accent-deep hover:text-on-accent"),
            Self::Ghost => (BTN_BASE, "ghost h-[30px] px-[11px] border border-solid border-transparent bg-transparent text-muted type-ui hover:bg-pale hover:text-accent-deep [&.selected]:bg-pale [&.selected]:text-accent-deep"),
            Self::Icon => (BTN_BASE, "icon w-7 h-7 p-0 border border-solid border-transparent bg-transparent text-muted type-control hover:border-transparent hover:bg-pale hover:text-accent-deep [&.selected]:border-transparent [&.selected]:bg-pale [&.selected]:text-accent-deep"),
            Self::Link => (BTN_BASE, "link h-auto p-0 border-0 bg-transparent text-accent font-sans text-[11.5px] font-semibold tracking-normal normal-case hover:bg-transparent hover:text-accent-deep"),
            Self::Chip => ("ui-chip flex items-center justify-center gap-[5px] flex-none h-[26px] m-0 px-2.5 phone:h-8 phone:px-3.5 phone:text-heading border border-solid border-line rounded-full bg-surface text-muted type-ui whitespace-nowrap cursor-pointer hover:border-line-strong hover:bg-surface hover:text-ink [&.selected]:border-ink [&.selected]:bg-ink [&.selected]:text-page [&.selected:hover]:border-ink [&.selected:hover]:bg-ink [&.selected:hover]:text-page focus-visible:outline-2 focus-visible:outline-accent focus-visible:outline-offset-1 [&_.tool-icon]:w-[13px] [&_.tool-icon]:h-[13px] [&_.tool-icon_svg]:w-[13px] [&_.tool-icon_svg]:h-[13px]", ""),
            Self::Segment => ("ui-segment flex items-center justify-center h-[22px] min-w-10 m-0 px-[7px] phone:h-8 phone:px-3 phone:text-body border border-solid border-transparent rounded-[5px] bg-transparent text-muted type-hint cursor-pointer select-none hover:bg-pale hover:text-accent-deep [&.selected]:border-line [&.selected]:bg-surface [&.selected]:text-accent-deep [&.selected]:font-semibold [&.selected:hover]:border-line [&.selected:hover]:bg-surface [&.selected:hover]:text-accent-deep focus-visible:outline-2 focus-visible:outline-accent focus-visible:outline-offset-1", ""),
            Self::Touch => ("ui-touch flex items-center justify-center gap-1.5 flex-none h-9 m-0 px-4 border-0 rounded-full bg-pale text-accent-deep text-heading font-semibold whitespace-nowrap cursor-pointer select-none active:bg-accent-soft disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-accent focus-visible:outline-offset-1", ""),
            Self::Bare => ("", ""),
        }
    }
}

/// A button that also activates from the keyboard (Enter on press, Space on
/// release), with an accessible name and tooltip.
///
/// `label` is the accessible name; it is also the visible text unless `text`
/// or an `icon` is given. `stop` keeps the click from reaching the parent.
#[component]
pub fn Button(
    label: String,
    #[props(default)] text: Option<String>,
    #[props(default)] icon: Option<Icon>,
    #[props(default)] variant: Variant,
    #[props(default)] class: String,
    #[props(default)] id: Option<String>,
    #[props(default)] tip: Option<String>,
    #[props(default)] selected: Option<bool>,
    #[props(default)] expanded: Option<bool>,
    /// ID of the element this button controls.
    #[props(default)] controls: Option<String>,
    #[props(default)] disabled: bool,
    #[props(default)] stop: bool,
    /// A short text mark before the caption when there is no icon (`H1`, `↑`).
    #[props(default)] badge: Option<String>,
    /// Trailing text in mono: a shortcut, a count.
    #[props(default)] hint: Option<String>,
    /// Destructive: alert colours on hover.
    #[props(default)] danger: bool,
    /// ARIA role, for menu items and list options.
    #[props(default)] role: Option<String>,
    /// Pointer entered (menus move their keyboard highlight with the mouse).
    #[props(default)] onhover: Option<EventHandler<()>>,
    /// Pressing does not take focus from the text being edited.
    #[props(default)] keep_focus: bool,
    /// `Some(false)` leaves the button out of the Tab order.
    #[props(default)] focusable: Option<bool>,
    onclick: EventHandler<()>,
) -> Element {
    let mut space_down = use_signal(|| false);
    let caption = text.or_else(|| (icon.is_none() && badge.is_none()).then(|| label.clone()));
    let title = tip.unwrap_or_else(|| label.clone());
    let option = role.as_deref() == Some("option");
    let (base_cls, variant_cls) = variant.classes();
    rsx! {
        button {
            id, disabled, aria_disabled: disabled.then_some("true"), aria_label: "{label}", title: "{title}", role,
            class: "{base_cls} {variant_cls} {class}",
            class: if selected == Some(true) { "selected" },
            class: if danger { "danger hover:border-transparent hover:bg-alert-wash hover:text-alert focus-visible:border-transparent focus-visible:bg-alert-wash focus-visible:text-alert" },
            aria_expanded: expanded.map(|s| if s { "true" } else { "false" }),
            aria_controls: controls,
            aria_pressed: (!option).then_some(selected).flatten().map(|s| if s { "true" } else { "false" }),
            aria_selected: option.then(|| if selected == Some(true) { "true" } else { "false" }),
            tabindex: (focusable == Some(false)).then_some("-1"),
            onpointerdown: move |e| {
                if keep_focus {
                    e.prevent_default();
                }
            },
            onpointerenter: move |_| {
                if let Some(h) = onhover {
                    h.call(());
                }
            },
            onclick: move |e| {
                if stop {
                    e.stop_propagation();
                }
                onclick.call(());
            },
            onkeydown: move |event| {
                if event.is_composing() || event.modifiers().intersects(Modifiers::CONTROL | Modifiers::META | Modifiers::ALT) {
                    return;
                }
                match event.key() {
                    Key::Named(NamedKey::Enter) => {
                        event.prevent_default();
                        if !event.is_auto_repeating() {
                            onclick.call(());
                        }
                    }
                    Key::Character(s) if s == " " => {
                        event.prevent_default();
                        if !event.is_auto_repeating() {
                            space_down.set(true);
                        }
                    }
                    _ => {}
                }
            },
            onkeyup: move |event| {
                if matches!(event.key(), Key::Character(s) if s == " ") && *space_down.peek() {
                    event.prevent_default();
                    space_down.set(false);
                    onclick.call(());
                }
            },
            onblur: move |_| space_down.set(false),
            if let Some(icon) = icon { {icon.draw()} } else if let Some(b) = badge { span { class: "ui-badge-glyph flex items-center justify-center flex-[0_0_16px] min-w-4 text-muted type-label pointer-events-none", "{b}" } }
            if let Some(text) = caption { span { class: "tool-caption", "{text}" } }
            if let Some(h) = hint { span { class: "ui-btn-hint ml-auto pl-3 text-faint type-mono-ui pointer-events-none", "{h}" } }
        }
    }
}

/// A rounded toggle: a filter, a quick reply.
#[component]
pub fn Chip(
    label: String,
    #[props(default)] icon: Option<Icon>,
    #[props(default)] selected: bool,
    #[props(default)] id: Option<String>,
    #[props(default)] stop: bool,
    onclick: EventHandler<()>,
) -> Element {
    rsx! {
        Button { label: label.clone(), text: label, icon, variant: Variant::Chip, id, stop,
            selected: selected.then_some(true), onclick }
    }
}

/// Shows or hides the part below it ("Space details", "Find an existing
/// bot token"). Its chevron points down while open and right while closed.
/// `hint` is a short note at its end; `controls` names the element it shows.
#[component]
pub fn Disclosure(
    label: String,
    expanded: bool,
    ontoggle: EventHandler<()>,
    #[props(default)] id: Option<String>,
    #[props(default)] hint: Option<String>,
    #[props(default)] controls: Option<String>,
) -> Element {
    rsx! {
        Button { id, label: label.clone(), text: label, icon: Icon::ChevronDown, hint, controls,
            variant: Variant::Ghost, expanded: Some(expanded),
            class: "w-full justify-start phone:min-h-11 [&[aria-expanded=false]_.tool-icon]:-rotate-90 [&_.ui-btn-hint]:font-sans",
            onclick: move |_| ontoggle.call(()) }
    }
}

/// One option of a `Segmented` switch.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub id: String,
    pub label: &'static str,
    pub tip: Option<&'static str>,
    pub selected: bool,
}

/// Mutually exclusive modes side by side (Rich · Live · Source).
#[component]
pub fn Segmented(label: &'static str, items: Vec<Segment>, onselect: EventHandler<usize>) -> Element {
    rsx! {
        div { class: "flex items-center gap-[1px] p-0.5 border border-solid border-line rounded-md bg-rail", role: "group", aria_label: label,
            for (i, s) in items.into_iter().enumerate() {
                Button { key: "{s.id}", id: s.id, label: s.label.to_string(), tip: s.tip.map(String::from), class: "whitespace-nowrap",
                    variant: Variant::Segment, selected: Some(s.selected), onclick: move |_| onselect.call(i) }
            }
        }
    }
}

/// One tab: its label and an optional count.
#[derive(Clone, Debug, PartialEq)]
pub struct TabItem {
    pub label: String,
    pub count: usize,
}

/// Views of one place, underlined when chosen.
#[component]
pub fn Tabs(items: Vec<TabItem>, selected: usize, onselect: EventHandler<usize>) -> Element {
    rsx! {
        div { class: "flex gap-0.5 overflow-x-auto border-0 border-b border-solid border-line", role: "tablist",
            for (i, t) in items.into_iter().enumerate() {
                {
                    let on_cls = if i == selected {
                        "border-b-accent text-ink font-semibold"
                    } else {
                        "border-b-transparent text-muted hover:text-ink"
                    };
                    rsx! {
                        button {
                            key: "{i}",
                            class: "flex items-center justify-center gap-1.5 h-auto m-0 -mb-[1px] pt-2 px-2.5 pb-[9px] border-0 border-b-2 border-solid rounded-none bg-transparent type-ui whitespace-nowrap cursor-pointer hover:bg-transparent focus-visible:outline-2 focus-visible:outline-accent focus-visible:outline-offset-1 {on_cls}",
                            role: "tab",
                            aria_selected: if i == selected { "true" } else { "false" },
                            onclick: move |_| onselect.call(i),
                            "{t.label}"
                            if t.count > 0 { span { class: "text-faint type-mono-ui", "{t.count}" } }
                        }
                    }
                }
            }
        }
    }
}
