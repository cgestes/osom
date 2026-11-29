//! The chat with the agent, and pairing Osom with ZeroClaw.
use super::*;

/// Current UTC timestamp as `YYYY-MM-DD HH:MM`, matching `Turn::at`.
fn now_stamp() -> String {
    let s = dates::rfc3339(dates::now());
    s.get(..16).unwrap_or(&s).replace('T', " ")
}

/// Extract the `YYYY-MM-DD` day prefix from a `Turn::at` timestamp.
fn day_of(at: &str) -> Option<&str> {
    let day = at.get(..10)?;
    dates::parse_date(day)?;
    Some(day)
}

/// Extract `HH:MM` from `YYYY-MM-DD HH:MM` (or keep a non-empty short timestamp).
fn clock_of(at: &str) -> Option<String> {
    let trimmed = at.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() >= 16 && day_of(trimmed).is_some() {
        Some(trimmed[11..16].to_string())
    } else {
        Some(trimmed.to_string())
    }
}

/// Label for a day divider in the chat stream: `Today`, `Yesterday`, or `24 Nov`.
fn day_divider_label(day: &str, today: &str) -> String {
    if day == today {
        return "Today".into();
    }
    if let (Some(d), Some(t)) = (dates::parse_date(day), dates::parse_date(today))
        && t - d == 1
    {
        return "Yesterday".into();
    }
    calendar::day_month(day)
}

/// Send a message in the current place's chat; the reply streams into
/// `Ui::pending` and joins the lines when it is done.
pub(super) fn send(ui: Ui, text: String) {
    let text = text.trim().to_string();
    let (mut chat, mut pending) = (ui.chat, ui.pending);
    if text.is_empty() || pending.peek().is_some() {
        return;
    }
    let Some(live) = ui.live() else {
        return;
    };
    let session = ui.session();
    let (name, context) = ui.topic_brief().unwrap_or_else(|| ("General".into(), String::new()));
    let ask = Ask {
        agent: live.alias(),
        session: session.clone(),
        name: format!("Osom · {name}"),
        content: text.clone(),
        // The agent learns what a fresh topic chat is about before its first message.
        preamble: (!context.is_empty()).then(|| model::preamble(&context)),
    };
    let (mut events, reply) = turn_with_approval(live.agent(), ask);
    {
        let mut c = chat.write();
        c.lines.push(ChatLine {
            from_user: true,
            text,
            at: now_stamp(),
            ..Default::default()
        });
        c.reply = Some(reply);
        c.error = None;
    }
    pending.set(Some(ChatLine::default()));
    spawn(async move {
        while let Some(events) = batch(&mut events).await {
            for e in events {
                match e {
                    ChatEvent::Chunk(s) => {
                        if let Some(p) = pending.write().as_mut() {
                            p.text.push_str(&s);
                        }
                    }
                    ChatEvent::Tool(name) => {
                        if let Some(p) = pending.write().as_mut() {
                            p.tools.push(name);
                        }
                    }
                    ChatEvent::Approval { tool, summary } => chat.write().approval = Some((tool, summary)),
                    ChatEvent::Done(full) => {
                        let streamed = pending.take().unwrap_or_default();
                        let text = if full.trim().is_empty() { streamed.text } else { full };
                        if !text.trim().is_empty() && chat.peek().session == session {
                            chat.write().lines.push(ChatLine {
                                text,
                                at: now_stamp(),
                                tools: streamed.tools,
                                ..Default::default()
                            });
                        }
                    }
                    ChatEvent::Error(e) => {
                        pending.set(None);
                        chat.write().error = Some(e);
                    }
                    _ => {}
                }
            }
        }
        pending.set(None);
        let mut c = chat.write();
        c.approval = None;
        c.reply = None;
        if c.session == session {
            let lines = c.lines.clone();
            drop(c);
            let mut turns = ui.turns;
            turns.write().insert(model::session_key(&session), lines);
        }
    });
}

/// The reply while it streams in: plain text until it is done.
#[component]
pub(super) fn PendingReply(author: String) -> Element {
    let ui = use_context::<Ui>();
    let pending = ui.pending.read();
    let Some(p) = pending.as_ref() else {
        return rsx! {};
    };
    rsx! { Message { author, body: p.text.clone(), ai: true, pending: true, tools: p.tools.clone() } }
}

#[component]
pub(super) fn ChatPanel() -> Element {
    let mut ui = use_context::<Ui>();
    let brief = use_memo(move || ui.topic_brief());
    let session = use_memo(move || ui.session());
    let (name, context) = brief().unwrap_or_else(|| ("General".into(), "General · all topics".into()));
    let agent = ui
        .ws
        .read()
        .as_ref()
        .map(|w| w.agent.clone())
        .filter(|a| !a.is_empty())
        .or_else(|| ui.live().map(|l| l.endpoints.agent))
        .unwrap_or_default();
    let agent_author = if agent.is_empty() { "agent".to_string() } else { agent.clone() };
    let today = ui
        .ws
        .read()
        .as_ref()
        .map(|w| w.today.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| dates::iso_date(dates::now()));
    let paired = ui.live.read().as_ref().is_some_and(Live::paired);
    let busy = ui.pending.read().is_some();
    let actions: &[&str] = if brief.read().is_some() {
        &["Summarize this week", "Add reminder", "What’s next?"]
    } else {
        &["Plan my week", "What’s overdue?"]
    };
    let decide = move |yes: bool| {
        move |_| {
            let mut chat = ui.chat;
            if let Some(reply) = chat.peek().reply.as_ref() {
                reply.send(yes);
            }
            chat.write().approval = None;
        }
    };
    let chat = ui.chat.read();
    let live_dot = if busy { "bg-ok" } else { "bg-line-strong" };
    let width_px = (ui.chat_width)().round() as i32;
    let is_resizing = matches!((ui.dragging)(), Some(DragEdge::Chat { .. }));
    let mut last_day: Option<&str> = None;
    let mut items: Vec<(Option<String>, usize, &ChatLine)> = Vec::with_capacity(chat.lines.len());
    for (i, line) in chat.lines.iter().enumerate() {
        let divider = day_of(&line.at).and_then(|d| {
            if last_day == Some(d) {
                None
            } else {
                last_day = Some(d);
                Some(day_divider_label(d, &today))
            }
        });
        items.push((divider, i, line));
    }
    rsx! {
        section {
            id: "osom-chat",
            class: "relative flex flex-col h-full min-w-0 bg-surface border-0 border-l border-solid border-line",
            style: "flex: 0 0 {width_px}px; width: {width_px}px;",
            div {
                id: "osom-resize-chat",
                class: "osom-resize-handle absolute top-0 left-[-3px] bottom-0 z-10 w-[7px] cursor-col-resize select-none group",
                title: "Drag to resize chat · double-click to reset",
                onpointerdown: move |e| {
                    e.prevent_default();
                    e.stop_propagation();
                    ui.dragging.set(Some(DragEdge::Chat {
                        start_x: e.client_coordinates().x,
                        start_width: *ui.chat_width.peek(),
                    }));
                },
                ondoubleclick: move |_| {
                    ui.chat_width.set(DEFAULT_CHAT_WIDTH);
                    ui.save_layout();
                },
                div {
                    class: if is_resizing {
                        "mx-auto w-[2px] h-full bg-accent"
                    } else {
                        "mx-auto w-[2px] h-full bg-transparent group-hover:bg-accent/60"
                    },
                }
            }
            div { class: "flex-none pt-3.5 px-4 pb-2.5 border-0 border-b border-solid border-line",
                div { class: "flex items-center gap-[7px] font-semibold", {ui::icon(Icon::Chat)} "Chat · {name}"
                    span { class: "flex items-center gap-[5px] ml-auto text-faint font-mono text-[10.5px] leading-[normal] font-normal",
                        b { class: "w-1.5 h-1.5 rounded-[3px] {live_dot}" }
                        if busy { "streaming" } else { "idle" }
                    }
                }
                div { class: "mt-[3px] text-faint font-mono text-[10.5px] leading-[normal] font-normal truncate",
                    if agent.is_empty() { "{session}" } else { "@{agent} · {session}" }
                }
            }
            div { class: "flex flex-col gap-3 flex-auto min-h-0 py-3.5 px-4 overflow-y-auto",
                div { class: "flex items-center gap-[7px] py-[7px] px-2.5 border border-dashed border-line-strong rounded-md text-muted text-[11.5px] [&_.i]:w-[13px] [&_.i]:h-[13px] [&_.i]:text-accent",
                    {ui::icon(Icon::Spark)} "Context — {context}"
                }
                if chat.loading {
                    div { class: "py-6 text-faint", "Loading the conversation…" }
                } else if items.is_empty() && !busy {
                    div { class: "py-4 text-faint text-[12px] text-center", "No messages yet. Ask {agent_author} below or pick a quick prompt." }
                }
                for (divider, i, l) in items {
                    Fragment { key: "{i}",
                        if let Some(day_label) = divider {
                            div { class: "flex items-center gap-2 my-0.5 text-faint font-mono text-[10px] uppercase tracking-[0.06em]",
                                span { class: "flex-1 h-[1px] bg-line" }
                                span { "{day_label}" }
                                span { class: "flex-1 h-[1px] bg-line" }
                            }
                        }
                        Message {
                            author: if l.from_user { "you".to_string() } else { agent_author.clone() },
                            body: l.text.clone(),
                            ai: !l.from_user,
                            at: clock_of(&l.at),
                            tools: l.tools.clone(),
                            rich: rsx! { MarkdownView { text: l.text.clone(), compact: true } },
                        }
                    }
                }
                PendingReply { author: agent_author }
                if let Some((tool, summary)) = chat.approval.as_ref() {
                    div { class: "flex flex-col gap-2",
                        Banner { text: if summary.is_empty() { format!("The agent wants to run {tool}.") } else { format!("The agent wants to run {tool}: {summary}") }, tone: Tone::Warn }
                        div { class: "flex gap-2",
                            Button { label: "Approve", variant: Variant::Primary, onclick: decide(true) }
                            Button { label: "Deny", onclick: decide(false) }
                        }
                    }
                }
                if let Some(e) = chat.error.clone() { Banner { text: e, tone: Tone::Alert } }
            }
            if paired {
                div { class: "flex flex-wrap flex-none gap-1.5 px-4 pb-2.5",
                    for q in actions.iter().copied() { Chip { label: q, onclick: move |_| send(ui, q.to_string()) } }
                }
                div { class: "flex-none mx-3 mb-3",
                    Composer { placeholder: format!("Ask about {name}…"), multiline: true, onsend: move |text: String| send(ui, text) }
                }
            } else if ui.live().is_some() {
                Pairing {}
            }
        }
    }
}

#[component]
pub(super) fn Pairing() -> Element {
    let ui = use_context::<Ui>();
    let mut code = use_signal(String::new);
    let pair = use_callback(move |()| {
        let Some(l) = ui.live() else { return };
        let c = code.peek().trim().to_string();
        if c.is_empty() {
            return;
        }
        let mut chat = ui.chat;
        chat.write().error = Some("Pairing…".into());
        spawn(async move {
            let endpoints = l.endpoints.clone();
            // Opened again, the space and the agent read the new token.
            match hub::pair(&endpoints, &c).await.and_then(|_| Live::new(endpoints)) {
                Ok(live) => {
                    let mut live_sig = ui.live;
                    live_sig.set(Some(live));
                    chat.set(ChatState::default());
                    code.set(String::new());
                    ui.refresh.call(());
                }
                Err(e) => chat.write().error = Some(e),
            }
        });
    });
    let device = if cfg!(target_arch = "wasm32") { "this browser" } else { "this device" };
    rsx! {
        div { class: "flex flex-col gap-2 m-3 p-3 border border-solid border-line rounded-lg bg-wash text-[12.5px]",
            p { class: "m-0 text-muted", "Pair {device} with ZeroClaw to read the agent’s conversations and chat. On the server run " code { "zeroclaw gateway get-paircode --new" } "." }
            div { class: "flex h-[30px] px-[9px] border border-solid border-line-strong rounded-md bg-surface font-mono text-[13px]/[30px] font-normal", TextField { value: code, placeholder: "Pairing code", onenter: pair } }
            Button { label: "Pair", variant: Variant::Primary, onclick: move |_| pair(()) }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn chat_timestamps_format_clock_and_day_dividers() {
        assert_eq!(day_of("2026-11-29 03:11"), Some("2026-11-29"));
        assert_eq!(day_of(""), None);
        assert_eq!(clock_of("2026-11-29 03:11").as_deref(), Some("03:11"));
        assert_eq!(clock_of("03:11").as_deref(), Some("03:11"));
        assert_eq!(clock_of("  "), None);
        assert_eq!(day_divider_label("2026-11-29", "2026-11-29"), "Today");
        assert_eq!(day_divider_label("2026-11-28", "2026-11-29"), "Yesterday");
        assert_eq!(day_divider_label("2026-11-24", "2026-11-29"), "24 Nov");
    }
}
