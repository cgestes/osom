//! One turn of a conversation: the topic chat, a transcript, a comment
//! thread; and a tool an agent called during one.
use super::{Avatar, Icon};
use crate::prelude::*;
use crate::{Badge, Disclosure, Tone};

/// Where a message is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MessageStyle {
    /// The chat panel: your words in a bubble, the agent's as text.
    #[default]
    Bubble,
    /// A transcript: each turn on its own card.
    Card,
    /// A comment thread: an avatar and the author above the text.
    Thread,
    /// A phone's chat: your words in a bubble, the agent's as text, both at
    /// the phone's size, with no author line; the time under them.
    Phone,
}

/// A message: who wrote it, its body, and how far along it is. `body` is
/// plain text. A finished message shows `rich` in its place when the caller
/// gives one: the body as the caller draws it (the editor crate's
/// `MarkdownView`, say). While `pending` the plain text is shown (it is
/// still arriving) or "Thinking…"; `failed` shows it as an error. `tools`
/// lists what the agent ran. Children go under the body (a proposed edit,
/// say).
#[component]
pub fn Message(
    author: String,
    body: String,
    #[props(default)] ai: bool,
    #[props(default)] pending: bool,
    #[props(default)] failed: bool,
    #[props(default)] tools: Vec<String>,
    #[props(default)] at: Option<String>,
    #[props(default)] style: MessageStyle,
    #[props(default)] rich: Option<Element>,
    #[props(default)] actions: Option<Element>,
    #[props(default)] children: Element,
) -> Element {
    let tools = match (tools.is_empty(), pending) {
        (true, _) => None,
        (false, true) => Some(format!("{}…", tools.join(", "))),
        (false, false) => Some(format!("used {}", tools.join(", "))),
    };
    let text_color = if pending {
        "text-faint"
    } else if failed {
        "text-alert"
    } else if style == MessageStyle::Bubble && !ai {
        "text-accent-deep"
    } else {
        "text-ink"
    };
    let text_size = match style {
        MessageStyle::Thread => "text-[12px]",
        MessageStyle::Phone => "text-phone",
        _ => "text-[13px]",
    };
    let phone = style == MessageStyle::Phone;
    let text = match rich {
        Some(rich) if !pending && !failed => rich,
        _ => {
            let content = if pending && body.is_empty() { "Thinking…" } else { body.as_str() };
            rsx! {
                div { class: "font-sans {text_size} leading-[1.45] whitespace-pre-wrap [overflow-wrap:anywhere] {text_color}",
                    "{content}"
                }
            }
        }
    };
    if phone {
        let line = [at, tools].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let (wrap, bubble) = if ai {
            ("flex flex-col gap-1 min-w-0", "")
        } else {
            ("self-end flex flex-col items-end gap-1 max-w-[80%] min-w-0", "max-w-full py-2 px-3.5 rounded-[18px_18px_6px_18px] bg-pale")
        };
        return rsx! {
            div { class: "{wrap}",
                div { class: "{bubble}", {text} }
                if !line.is_empty() || actions.is_some() {
                    div { class: "flex items-center gap-1 px-1 text-small text-faint",
                        if !line.is_empty() { span { "{line}" } }
                        {actions}
                    }
                }
                {children}
            }
        };
    }
    let wrap_cls = match (style, ai) {
        (MessageStyle::Bubble, false) => "self-end max-w-[88%] py-2 px-[11px] rounded-[12px_12px_3px_12px] bg-pale",
        (MessageStyle::Bubble, true) => "max-w-[96%]",
        (MessageStyle::Card, false) => "ml-12 py-2.5 px-[14px] border border-solid border-line rounded-lg bg-pale",
        (MessageStyle::Card, true) => "py-2.5 px-[14px] border border-solid border-line rounded-lg bg-surface",
        (MessageStyle::Thread, _) => "[&_.ui-md]:text-[12px]",
        (MessageStyle::Phone, _) => unreachable!("a phone's turn returned above"),
    };
    let author_cls = match (style, ai) {
        (MessageStyle::Thread, _) => "text-ink font-sans text-[11px] leading-none font-semibold tracking-normal normal-case",
        (MessageStyle::Card, false) => "text-accent-deep font-sans text-[10.5px] font-semibold tracking-[0.06em] uppercase",
        _ => "text-accent font-sans text-[10.5px] font-semibold tracking-[0.06em] uppercase",
    };
    let initial = author.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    if style == MessageStyle::Bubble && !ai {
        return rsx! {
            div { class: "group self-end flex flex-col items-end gap-1 max-w-[88%] min-w-0 text-[13px]",
                div { class: "max-w-full py-2 px-[11px] rounded-[12px_12px_3px_12px] bg-pale",
                    {text}
                }
                if at.is_some() || actions.is_some() {
                    div { class: "flex items-center gap-1 px-0.5",
                        if let Some(actions) = actions {
                            div { class: "flex items-center gap-0.5 opacity-0 group-hover:opacity-100 focus-within:opacity-100",
                                {actions}
                            }
                        }
                        if let Some(at) = at {
                            span { class: "text-faint font-mono text-[10px] leading-none font-normal", "{at}" }
                        }
                    }
                }
                {children}
            }
        };
    }
    rsx! {
        div { class: "group flex flex-col gap-[3px] min-w-0 text-[13px] {wrap_cls}",
            div { class: "flex items-center gap-1.5 min-h-[20px] [&>.i]:w-3 [&>.i]:h-3 [&>.i]:text-accent",
                if style == MessageStyle::Thread { Avatar { ai, initial } }
                else if ai { {Icon::Sparkle.svg("i")} }
                span { class: "{author_cls}", "{author}" }
                if let Some(at) = at { span { class: "text-faint font-mono text-[10.5px] font-normal", "{at}" } }
                if let Some(t) = tools { span { class: "text-faint font-mono text-[10.5px] font-normal", "{t}" } }
                if let Some(actions) = actions {
                    div { class: "ml-auto flex items-center gap-0.5 opacity-0 group-hover:opacity-100 focus-within:opacity-100",
                        {actions}
                    }
                }
            }
            {text}
            {children}
        }
    }
}

/// A tool's arguments or output: mono text that wraps, in a scrolling panel.
const TOOL_TEXT: &str = "m-0 py-1.5 px-2 max-h-72 overflow-auto border border-solid border-line rounded-sm bg-surface text-ink font-mono text-mono/[1.5] font-normal whitespace-pre-wrap [overflow-wrap:anywhere]";

/// An output longer than this many lines starts folded.
const FOLDED_LINES: usize = 8;

/// One tool an agent called during a turn: its name, how long it took, its
/// arguments, and what it gave back or why it failed. `output` is `None`
/// when no result came back. A long output starts folded, under a
/// `Disclosure` that says how many lines it has.
#[component]
pub fn ToolCall(
    name: String,
    #[props(default)] arguments: String,
    #[props(default)] output: Option<String>,
    #[props(default)] error: Option<String>,
    #[props(default)] ms: Option<u64>,
    #[props(default)] id: Option<String>,
) -> Element {
    let lines = output.as_deref().map_or(0, |o| o.lines().count());
    let mut open = use_signal(|| lines <= FOLDED_LINES);
    let took = ms.map(|ms| if ms >= 1000 { format!("{:.1} s", ms as f64 / 1000.0) } else { format!("{ms} ms") });
    let mark = match (&error, &output) {
        (Some(_), _) => Some(("failed", Tone::Alert)),
        (None, None) => Some(("no result", Tone::Warn)),
        _ => None,
    };
    rsx! {
        div { id, class: "ui-tool-call flex flex-col gap-1.5 min-w-0 py-2 px-2.5 border border-solid border-line rounded-md bg-wash",
            div { class: "flex items-center gap-2 min-w-0 text-muted",
                {Icon::Code.draw()}
                span { class: "min-w-0 overflow-hidden text-ink font-mono text-mono font-semibold whitespace-nowrap text-ellipsis", "{name}" }
                if let Some(took) = took { span { class: "text-faint type-mono-ui", "{took}" } }
                span { class: "flex-auto" }
                if let Some((text, tone)) = mark { Badge { text, tone } }
            }
            if !arguments.trim().is_empty() { pre { class: TOOL_TEXT, "{arguments}" } }
            if let Some(e) = error.filter(|e| !e.trim().is_empty()) {
                div { class: "text-alert text-small break-words", "{e}" }
            }
            match output {
                Some(o) if o.trim().is_empty() => rsx! { div { class: "text-faint text-small", "No output." } },
                Some(o) => rsx! {
                    if lines > FOLDED_LINES {
                        Disclosure { label: "Output", hint: format!("{lines} lines"), expanded: open(), ontoggle: move |_| open.toggle() }
                    }
                    if open() { pre { class: TOOL_TEXT, "{o}" } }
                },
                None => rsx! {},
            }
        }
    }
}
