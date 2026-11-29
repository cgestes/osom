//! The chat with the agent, and pairing Osom with ZeroClaw.
use super::*;
use futures_util::future::{Either, select};
use std::pin::pin;

/// Current local timestamp as (`YYYY-MM-DD HH:MM`, Unix seconds).
fn now_local_stamp() -> (String, i64) {
    let now = dates::now();
    (dates::local_datetime(now, hub::local_tz_offset_secs()), now)
}

/// Format a turn's timestamp in the device's local timezone when Unix seconds
/// are known, falling back to the raw `YYYY-MM-DD HH:MM` string.
pub(super) fn display_at(turn: &ChatLine) -> String {
    match turn.timestamp {
        Some(unix) => dates::local_datetime(unix, hub::local_tz_offset_secs()),
        None => turn.at.clone(),
    }
}

/// Extract the `YYYY-MM-DD` day prefix from a `YYYY-MM-DD HH:MM` timestamp.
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

/// Normalize a tool's `ToolUse` list, falling back to bare tool names when
/// detailed metadata was not recorded (e.g. live streaming).
fn tool_uses(turn: &ChatLine) -> Vec<model::ToolUse> {
    if !turn.tool_calls.is_empty() {
        return turn.tool_calls.clone();
    }
    turn.tools
        .iter()
        .map(|name| model::ToolUse {
            name: name.clone(),
            path: None,
            summary: None,
        })
        .collect()
}

/// Return a space-relative Markdown path when a tool targeted a readable doc.
fn clickable_doc_path(raw: &str) -> Option<String> {
    let clean = raw.trim().trim_start_matches("./").trim_start_matches('/');
    if clean.is_empty() || clean.contains("..") || !clean.ends_with(".md") {
        return None;
    }
    Some(clean.to_string())
}

fn copy_text(scroll: Option<&ui::ScrollHandle>, text: String) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        scroll.is_some_and(|h| ui::copy_native_clipboard(h, text))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = scroll;
        hub::copy_to_clipboard(&text)
    }
}

/// Send a message in the current place's chat; the reply streams into
/// `Ui::pending` and joins the lines when it is done.
pub(super) fn send(ui: Ui, text: String) {
    send_inner(ui, text, true);
}

/// Retry the last failed prompt in the current chat without duplicating the user bubble.
pub(super) fn retry(ui: Ui) {
    let prompt = ui.chat.peek().failed_prompt.clone();
    if let Some(prompt) = prompt {
        send_inner(ui, prompt, false);
    }
}

/// Stop the currently streaming agent reply, keeping any partial text received so far.
pub(super) fn stop(ui: Ui) {
    let mut chat = ui.chat;
    let c = chat.write();
    if let Some(reply) = c.reply.as_ref() {
        reply.send(false);
    }
    if let Some(cancel) = c.cancel.as_ref() {
        cancel.send_replace(true);
    }
}

fn send_inner(ui: Ui, text: String, append_user: bool) {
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
    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    let prompt_for_retry = text.clone();
    {
        let mut c = chat.write();
        let already_last = c.lines.last().is_some_and(|l| l.from_user && l.text == text);
        if append_user || !already_last {
            let (at, ts) = now_local_stamp();
            c.lines.push(ChatLine {
                from_user: true,
                text,
                at,
                timestamp: Some(ts),
                ..Default::default()
            });
        }
        c.reply = Some(reply);
        c.cancel = Some(cancel_tx);
        c.failed_prompt = None;
        c.error = None;
    }
    pending.set(Some(ChatLine::default()));
    spawn(async move {
        let mut stopped = false;
        loop {
            let next = {
                let batch_fut = pin!(batch(&mut events));
                let cancel_fut = pin!(cancel_rx.changed());
                match select(batch_fut, cancel_fut).await {
                    Either::Left((ev, _)) => ev,
                    Either::Right(_) => {
                        stopped = true;
                        None
                    }
                }
            };
            let Some(events) = next else { break };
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
                            let (at, ts) = now_local_stamp();
                            chat.write().lines.push(ChatLine {
                                text,
                                at,
                                timestamp: Some(ts),
                                tools: streamed.tools,
                                ..Default::default()
                            });
                        }
                    }
                    ChatEvent::Error(e) => {
                        pending.set(None);
                        let mut c = chat.write();
                        c.error = Some(e);
                        c.failed_prompt = Some(prompt_for_retry.clone());
                    }
                    _ => {}
                }
            }
        }
        drop(events);
        if stopped && let Some(partial) = pending.take() {
            let text = partial.text.trim().to_string();
            if !text.is_empty() && chat.peek().session == session {
                let (at, ts) = now_local_stamp();
                chat.write().lines.push(ChatLine {
                    text,
                    at,
                    timestamp: Some(ts),
                    tools: partial.tools,
                    ..Default::default()
                });
            }
        }
        pending.set(None);
        let mut c = chat.write();
        c.approval = None;
        c.reply = None;
        c.cancel = None;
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

/// Interactive tool-call strip under an agent reply: clickable doc links and
/// an expandable list of every tool call & argument summary.
#[component]
fn ToolStrip(index: usize, tools: Vec<model::ToolUse>, expanded: Signal<Option<usize>>) -> Element {
    let ui = use_context::<Ui>();
    let mut expanded = expanded;
    if tools.is_empty() {
        return rsx! {};
    }
    let is_open = expanded() == Some(index);
    let mut doc_paths: Vec<String> = Vec::new();
    for t in &tools {
        if let Some(p) = t.path.as_deref().and_then(clickable_doc_path)
            && !doc_paths.contains(&p)
        {
            doc_paths.push(p);
        }
    }
    let summary_label = if tools.len() == 1 {
        format!("used {}", tools[0].name)
    } else {
        format!("used {} tools", tools.len())
    };
    rsx! {
        div { class: "flex flex-col gap-1.5 mt-1",
            div { class: "flex flex-wrap items-center gap-1.5",
                button {
                    id: format!("osom-chat-tools-{index}"),
                    class: "flex items-center gap-1 h-[22px] m-0 px-2 border border-solid border-line rounded-full bg-rail text-muted font-mono text-[10.5px] cursor-pointer hover:border-line-strong hover:text-ink",
                    aria_expanded: if is_open { "true" } else { "false" },
                    onclick: move |_| expanded.set((!is_open).then_some(index)),
                    "{summary_label}"
                    span {
                        class: if is_open {
                            "flex items-center text-faint [&>svg]:w-3 [&>svg]:h-3 rotate-180"
                        } else {
                            "flex items-center text-faint [&>svg]:w-3 [&>svg]:h-3"
                        },
                        {Icon::ChevronDown.svg("")}
                    }
                }
                for path in doc_paths {
                    {
                        let open_path = path.clone();
                        let label = model::basename(&path).to_string();
                        rsx! {
                            button {
                                key: "{path}",
                                class: "flex items-center gap-1 h-[22px] m-0 px-2 border border-solid border-line rounded-full bg-surface text-accent font-mono text-[10.5px] cursor-pointer hover:border-accent hover:bg-pale [&_.i]:w-3 [&_.i]:h-3",
                                title: "Open {path}",
                                onclick: move |_| ui.open(Pane::Doc(open_path.clone())),
                                {ui::icon(Icon::File)}
                                "{label}"
                            }
                        }
                    }
                }
            }
            if is_open {
                div {
                    id: format!("osom-chat-tools-detail-{index}"),
                    class: "flex flex-col gap-1 py-1.5 px-2.5 border border-solid border-line rounded-md bg-rail font-mono text-[11px] text-muted",
                    for (j, tool) in tools.iter().enumerate() {
                        {
                            let doc = tool.path.as_deref().and_then(clickable_doc_path);
                            rsx! {
                                div { key: "{j}", class: "flex items-center gap-2 min-w-0",
                                    span { class: "flex-none text-ink font-semibold", "{tool.name}" }
                                    if let Some(summary) = tool.summary.as_ref() {
                                        span { class: "min-w-0 flex-auto text-faint truncate", "{summary}" }
                                    }
                                    if let Some(path) = doc {
                                        Button {
                                            label: format!("Open {path}"),
                                            text: "Open →".to_string(),
                                            variant: Variant::Link,
                                            onclick: move |_| ui.open(Pane::Doc(path.clone())),
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn ChatPanel() -> Element {
    let mut ui = use_context::<Ui>();
    let mut scroll = use_signal(|| None::<ui::ScrollHandle>);
    let mut stick_to_bottom = use_signal(|| true);
    let mut last_session = use_signal(String::new);
    let mut copied_idx = use_signal(|| None::<usize>);
    let mut expanded_tools = use_signal(|| None::<usize>);

    let brief = use_memo(move || ui.topic_brief());
    let session = use_memo(move || ui.session());
    let topic_title = use_memo(move || ui.current_topic_title());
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
    let today = {
        let local_day = dates::local_datetime(dates::now(), hub::local_tz_offset_secs());
        local_day.get(..10).map(String::from).unwrap_or_else(|| {
            ui.ws
                .read()
                .as_ref()
                .map(|w| w.today.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| dates::iso_date(dates::now()))
        })
    };
    let paired = ui.live.read().as_ref().is_some_and(Live::paired);
    let busy = ui.pending.read().is_some();
    let pending_len = ui.pending.read().as_ref().map_or(0, |p| p.text.len() + p.tools.len());
    let lines_len = ui.chat.read().lines.len();

    // Keep the chat scrolled to the bottom when switching sessions, adding
    // turns, or streaming chunks while the user hasn't scrolled up.
    use_effect(move || {
        let cur_session = session();
        let _count = ui.chat.read().lines.len();
        let _stream = ui.pending.read().as_ref().map_or(0, |p| p.text.len() + p.tools.len());
        let switched = *last_session.peek() != cur_session;
        if switched {
            last_session.set(cur_session);
            stick_to_bottom.set(true);
            copied_idx.set(None);
            expanded_tools.set(None);
        }
        if switched || *stick_to_bottom.peek() {
            if let Some(handle) = scroll.peek().as_ref() {
                ui::scroll_to_bottom(handle);
            }
        }
    });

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
    let mut last_day: Option<String> = None;
    let mut items: Vec<(Option<String>, String, usize, &ChatLine)> = Vec::with_capacity(chat.lines.len());
    for (i, line) in chat.lines.iter().enumerate() {
        let local_at = display_at(line);
        let divider = day_of(&local_at).and_then(|d| {
            if last_day.as_deref() == Some(d) {
                None
            } else {
                last_day = Some(d.to_string());
                Some(day_divider_label(d, &today))
            }
        });
        items.push((divider, local_at, i, line));
    }
    let scope_items = topic_title().map(|_| {
        let on_general = (ui.chat_scope)() == ChatScope::General;
        vec![
            Segment {
                id: "osom-chat-scope-topic",
                label: "Topic",
                tip: Some("Chat in this topic’s session"),
                selected: !on_general,
            },
            Segment {
                id: "osom-chat-scope-general",
                label: "General",
                tip: Some("Switch to General space chat without leaving this page"),
                selected: on_general,
            },
        ]
    });
    let _ = (lines_len, pending_len);
    let update_stick = move || {
        if let Some(handle) = scroll.peek().as_ref() {
            ui::check_near_bottom(handle, 40.0, move |near| {
                if *stick_to_bottom.peek() != near {
                    stick_to_bottom.set(near);
                }
            });
        }
    };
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
                div { class: "mt-1.5 flex items-center justify-between gap-2",
                    div { class: "min-w-0 text-faint font-mono text-[10.5px] leading-[normal] font-normal truncate",
                        if agent.is_empty() { "{session}" } else { "@{agent} · {session}" }
                    }
                    if let Some(segments) = scope_items {
                        Segmented {
                            label: "Chat scope",
                            items: segments,
                            onselect: move |idx| {
                                ui.chat_scope.set(if idx == 1 { ChatScope::General } else { ChatScope::Context });
                            },
                        }
                    }
                }
            }
            div { class: "relative flex flex-col flex-auto min-h-0",
                div {
                    id: "osom-chat-scroll",
                    class: "flex flex-col gap-3 flex-auto min-h-0 py-3.5 px-4 overflow-y-auto",
                    onmounted: move |e| {
                        if let Some(h) = ui::capture_scroll(&e) {
                            ui::scroll_to_bottom(&h);
                            scroll.set(Some(h));
                        }
                    },
                    onscroll: move |_| update_stick(),
                    onwheel: move |_| update_stick(),
                    div { class: "flex items-center gap-[7px] py-[7px] px-2.5 border border-dashed border-line-strong rounded-md text-muted text-[11.5px] [&_.i]:w-[13px] [&_.i]:h-[13px] [&_.i]:text-accent",
                        {ui::icon(Icon::Spark)} "Context — {context}"
                    }
                    if chat.loading {
                        div { class: "py-6 text-faint", "Loading the conversation…" }
                    } else if items.is_empty() && !busy {
                        div { class: "py-4 text-faint text-[12px] text-center", "No messages yet. Ask {agent_author} below or pick a quick prompt." }
                    }
                    for (divider, local_at, i, l) in items {
                        {
                            let copy_body = l.text.clone();
                            let is_copied = copied_idx() == Some(i);
                            let tools = tool_uses(l);
                            rsx! {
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
                                        at: clock_of(&local_at),
                                        rich: rsx! { MarkdownView { text: l.text.clone(), compact: true } },
                                        actions: rsx! {
                                            Button {
                                                id: format!("osom-chat-copy-{i}"),
                                                label: if is_copied { "Copied" } else { "Copy message" },
                                                icon: if is_copied { Icon::Check } else { Icon::Copy },
                                                variant: Variant::Icon,
                                                class: "!w-6 !h-6",
                                                onclick: move |_| {
                                                    if copy_text(scroll.peek().as_ref(), copy_body.clone()) {
                                                        copied_idx.set(Some(i));
                                                    }
                                                },
                                            }
                                        },
                                        ToolStrip { index: i, tools, expanded: expanded_tools }
                                    }
                                }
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
                    if let Some(e) = chat.error.clone() {
                        div { class: "flex flex-col gap-2",
                            Banner { text: e, tone: Tone::Alert }
                            if chat.failed_prompt.is_some() && !busy {
                                div { class: "flex items-center",
                                    Button {
                                        id: "osom-chat-retry",
                                        label: "Retry last message",
                                        text: "Retry".to_string(),
                                        icon: Icon::Refresh,
                                        variant: Variant::Default,
                                        onclick: move |_| retry(ui),
                                    }
                                }
                            }
                        }
                    }
                }
                if !stick_to_bottom() {
                    div { class: "absolute bottom-2.5 left-0 right-0 flex justify-center pointer-events-none",
                        button {
                            id: "osom-chat-jump-bottom",
                            class: "pointer-events-auto flex items-center gap-1.5 h-7 m-0 px-3 border border-solid border-line rounded-full bg-surface text-ink type-hint font-medium shadow-pop cursor-pointer hover:border-accent hover:text-accent-deep [&_.i]:w-3.5 [&_.i]:h-3.5",
                            onclick: move |_| {
                                stick_to_bottom.set(true);
                                if let Some(handle) = scroll.peek().as_ref() {
                                    ui::scroll_to_bottom(handle);
                                }
                            },
                            {ui::icon(Icon::ArrowDown)}
                            "Jump to latest"
                        }
                    }
                }
            }
            if paired {
                div { class: "flex flex-wrap flex-none gap-1.5 px-4 pb-2.5",
                    for q in actions.iter().copied() { Chip { label: q, onclick: move |_| send(ui, q.to_string()) } }
                }
                div { class: "flex-none mx-3 mb-3",
                    Composer {
                        placeholder: format!("Ask about {name}…"),
                        multiline: true,
                        send_id: "osom-chat-send".to_string(),
                        busy,
                        onstop: move |()| stop(ui),
                        onsend: move |text: String| {
                            stick_to_bottom.set(true);
                            send(ui, text);
                        },
                    }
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
        assert_eq!(clickable_doc_path("./car/maintenance.md").as_deref(), Some("car/maintenance.md"));
        assert_eq!(clickable_doc_path("../secret.md"), None);
        assert_eq!(clickable_doc_path("car/photo.png"), None);
    }
}
