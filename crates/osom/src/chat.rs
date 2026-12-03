//! The chat with the agent, and pairing Osom with ZeroClaw.
use super::*;
use futures_util::future::{Either, select};
use std::pin::pin;

/// Current local timestamp as (`YYYY-MM-DD HH:MM`, Unix seconds).
fn now_local_stamp() -> (String, i64) {
    let now = dates::now();
    (hub::local_datetime(now), now)
}

/// Today's local ISO date (`YYYY-MM-DD`).
pub(super) fn local_today() -> String {
    let now = dates::now();
    hub::local_datetime(now)[..10].to_string()
}

/// Format a turn's timestamp in the device's local timezone when Unix seconds
/// are known, falling back to the raw `YYYY-MM-DD HH:MM` string.
pub(super) fn display_at(turn: &ChatLine) -> String {
    match turn.timestamp {
        Some(unix) => hub::local_datetime(unix),
        None => turn.at.clone(),
    }
}

/// Extract the `YYYY-MM-DD` day prefix from a `YYYY-MM-DD HH:MM` timestamp.
pub(super) fn day_of(at: &str) -> Option<&str> {
    let day = at.get(..10)?;
    dates::parse_date(day)?;
    Some(day)
}

/// Extract `HH:MM` from `YYYY-MM-DD HH:MM` (or keep a non-empty short timestamp).
pub(super) fn clock_of(at: &str) -> Option<String> {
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
pub(super) fn day_divider_label(day: &str, today: &str) -> String {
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

/// Normalize a turn's tool list, falling back to bare names when detailed
/// metadata was not recorded (e.g. live streaming).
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

fn push_reply(mut chat: Signal<ChatState>, session: &str, text: String, tools: Vec<String>) {
    let trimmed = text.trim();
    if trimmed.is_empty() || chat.peek().session != session {
        return;
    }
    let (at, ts) = now_local_stamp();
    chat.write().lines.push(ChatLine {
        text: trimmed.to_string(),
        at,
        timestamp: Some(ts),
        tools,
        ..Default::default()
    });
}

/// Send a message in the current place's chat; the reply streams into
/// `Ui::pending` and joins the lines when it is done.
pub(super) fn send(ui: Ui, text: String) {
    margin_runtime::haptic::play(margin_runtime::haptic::Haptic::Tap);
    send_inner(ui, text, true);
}

/// Retry the last failed prompt in the current chat without duplicating the user bubble.
pub(super) fn retry(ui: Ui) {
    if let Some(prompt) = ui.chat.peek().failed_prompt.clone() {
        send_inner(ui, prompt, false);
    }
}

/// Stop the currently streaming agent reply, keeping any partial text received so far.
pub(super) fn stop(ui: Ui) {
    let c = ui.chat.peek();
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
    // While the agent can't be reached, the message waits for it.
    if ui.reach.peek().trouble().is_some() {
        if !append_user {
            // A retried message goes among the waiting ones.
            take_back(chat, &text);
        }
        queue(ui, &live, ask);
        return;
    }
    let undelivered_ask = ask.clone();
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
    // The window's task, not the chat screen's: a phone's chat screen goes
    // when you step back, and the reply must still land and free the chat.
    spawn_forever(async move {
        let mut stopped = false;
        // The agent has the message; an error before then means it never left.
        let mut delivered = false;
        let mut undelivered = None;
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
            if chat.peek().session != session || !ui.is_current(&live) {
                break;
            }
            for e in events {
                match e {
                    ChatEvent::Sent => delivered = true,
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
                        push_reply(chat, &session, text, streamed.tools);
                    }
                    ChatEvent::Error(e) if !delivered => {
                        pending.set(None);
                        undelivered = Some(e);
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
        if let Some(why) = undelivered {
            never_left(ui, live.clone(), undelivered_ask, why);
        }
        // Only finalize UI state if this turn still owns the active session.
        if chat.peek().session != session || !ui.is_current(&live) {
            return;
        }
        if stopped && let Some(partial) = pending.take() {
            push_reply(chat, &session, partial.text, partial.tools);
        }
        pending.set(None);
        let lines = {
            let mut c = chat.write();
            c.approval = None;
            c.reply = None;
            c.cancel = None;
            c.lines.clone()
        };
        let mut turns = ui.turns;
        turns.write().insert(model::session_key(&session), lines);
    });
}

/// Take the last message `text` of yours out of the conversation shown: it
/// waits to be sent instead.
fn take_back(mut chat: Signal<ChatState>, text: &str) {
    let mut c = chat.write();
    if let Some(i) = c.lines.iter().rposition(|l| l.from_user && l.text == text) {
        c.lines.remove(i);
    }
}

/// The messages waiting for the agent of `endpoints`'s space. The tests'
/// windows open over this machine's own setup: theirs are kept in memory,
/// never where the app would find and send them.
pub(super) fn outbox_of(endpoints: &Endpoints) -> hub::ChatOutbox {
    if cfg!(test) { hub::ChatOutbox::default() } else { hub::ChatOutbox::open(endpoints) }
}

/// Keep `ask` for the agent until it can be reached: it shows as waiting at
/// the end of its conversation, and goes once the gateway answers
/// (`send_waiting`). Asked of a gateway the window has left, it waits in
/// that gateway's space.
fn queue(mut ui: Ui, live: &Live, ask: Ask) {
    let waiting = hub::Waiting::new(ask.session, ask.name, ask.content, ask.preamble);
    let kept = if ui.is_current(live) { ui.outbox.write().add(waiting) } else { outbox_of(&live.endpoints).add(waiting) };
    if let Err(e) = kept {
        ui.chat.write().error = Some(e);
    }
}

/// A message that never reached the agent: when the gateway can't be used,
/// it waits for it; otherwise the turn failed, and Retry sends it again.
fn never_left(ui: Ui, live: Live, ask: Ask, why: String) {
    let mut chat = ui.chat;
    spawn_forever(async move {
        let trouble = live.zc.trouble().await;
        let shown = chat.peek().session == ask.session && ui.is_current(&live);
        match trouble {
            Some(trouble) => {
                if shown {
                    take_back(chat, &ask.content);
                    let lines = chat.peek().lines.clone();
                    let mut turns = ui.turns;
                    turns.write().insert(model::session_key(&ask.session), lines);
                }
                if ui.is_current(&live) {
                    ui.went_down(trouble);
                }
                queue(ui, &live, ask);
            }
            None if shown => {
                let mut c = chat.write();
                c.error = Some(why);
                c.failed_prompt = Some(ask.content);
            }
            None => {}
        }
    });
}

/// Send what waits for the agent, oldest first and one at a time, now that
/// it can be reached. Each goes in the background; once answered, its
/// conversation is read again: the one shown at once, another when it next
/// opens. In the background a tool that needs approval is refused, and the
/// agent says so in its answer.
pub(super) fn send_waiting(mut ui: Ui) {
    if ui.sending.peek().is_some() {
        return;
    }
    let Some(live) = ui.live().filter(Live::paired) else { return };
    let Some(first) = ui.outbox.peek().waiting().first().cloned() else { return };
    ui.sending.set(Some(first.id.clone()));
    spawn_forever(async move {
        let mut next = Some(first);
        while let Some(waiting) = next.take() {
            // Not sent: the gateway went again, and the window will ask.
            if !deliver(live.agent(), live.alias(), &waiting).await || !ui.is_current(&live) {
                break;
            }
            reread(ui, &live, &waiting.session).await;
            if let Err(e) = ui.outbox.write().remove(&waiting.id) {
                ui.chat.write().error = Some(e);
            }
            next = ui.outbox.peek().waiting().first().cloned().filter(|_| ui.reach.peek().trouble().is_none());
            ui.sending.set(next.as_ref().map(|w| w.id.clone()));
        }
        ui.sending.set(None);
    });
}

/// Send `waiting` to `agent` (called `alias`) and wait for its answer:
/// whether the agent got the message.
async fn deliver(agent: Arc<dyn hub::AgentChat>, alias: String, waiting: &hub::Waiting) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    let ask = Ask {
        agent: alias,
        session: waiting.session.clone(),
        name: waiting.name.clone(),
        content: waiting.content.clone(),
        preamble: waiting.preamble.clone(),
    };
    let sent = Arc::new(AtomicBool::new(false));
    let on = {
        let sent = sent.clone();
        Box::new(move |e: ChatEvent| {
            if e == ChatEvent::Sent {
                sent.store(true, Ordering::Relaxed);
            }
            true
        })
    };
    let refuse = Box::new(|| -> hub::ChatFuture<bool> { Box::pin(async { false }) });
    agent.chat(ask, on, refuse).await;
    sent.load(Ordering::Relaxed)
}

/// Read conversation `session` into the chat. When it can't be, the window
/// finds out why; while the agent can't be reached the chat says the
/// conversation waits for it (and doesn't ask), and reads it again once it
/// answers (`read_again`).
pub(super) fn read(ui: Ui, live: Live, session: String) {
    let mut chat = ui.chat;
    {
        let mut c = chat.write();
        c.error = None;
        c.unread = ui.reach.peek().trouble().is_some();
        if c.unread {
            return;
        }
        c.loading = true;
    }
    spawn_forever(async move {
        let result = live.zc.messages(&model::session_key(&session)).await;
        if chat.peek().session != session || !ui.is_current(&live) {
            return;
        }
        let mut c = chat.write();
        c.loading = false;
        match result {
            Ok(messages) => c.lines = model::transcript(&messages),
            Err(e) => {
                c.error = Some(e);
                c.unread = true;
                drop(c);
                ui.suspect();
            }
        }
    });
}

/// The agent answers again: read the conversation shown if it couldn't be,
/// unless a reply streams in it.
pub(super) fn read_again(ui: Ui, live: &Live) {
    let session = {
        let c = ui.chat.peek();
        if !c.unread || ui.pending.peek().is_some() {
            return;
        }
        c.session.clone()
    };
    read(ui, live.clone(), session);
}

/// Read conversation `session` again: the one shown into the chat (unless a
/// reply streams in it), another when it next opens.
async fn reread(ui: Ui, live: &Live, session: &str) {
    let (mut chat, mut turns) = (ui.chat, ui.turns);
    let key = model::session_key(session);
    let quiet = |chat: &Signal<ChatState>| chat.peek().session == session && ui.pending.peek().is_none();
    if quiet(&chat)
        && let Ok(messages) = live.zc.messages(&key).await
        && quiet(&chat)
    {
        let lines = model::transcript(&messages);
        chat.write().lines = lines.clone();
        turns.write().insert(key, lines);
        return;
    }
    turns.write().remove(&key);
}

/// Your messages of conversation `session` waiting for the agent, at its
/// end: Cancel takes one back until it goes.
#[component]
fn WaitingMessages(session: String, phone: bool) -> Element {
    let mut ui = use_context::<Ui>();
    let waiting: Vec<hub::Waiting> = ui.outbox.read().waiting().iter().filter(|w| w.session == session).cloned().collect();
    let sending = ui.sending.read().clone();
    rsx! {
        for (i, w) in waiting.into_iter().enumerate() {
            {
                let on_its_way = sending.as_deref() == Some(w.id.as_str());
                let id = w.id.clone();
                rsx! {
                    Message { key: "{w.id}", author: "you", body: w.content.clone(),
                        style: if phone { MessageStyle::Phone } else { MessageStyle::Bubble },
                        div { id: "osom-chat-waiting-{i}", class: "flex items-center gap-2 px-1 text-faint text-small",
                            span { if on_its_way { "Sending…" } else { "Waiting to send" } }
                            if !on_its_way {
                                Button { id: format!("osom-chat-waiting-{i}-cancel"), label: "Don't send this message", text: "Cancel", variant: Variant::Link,
                                    onclick: move |_| {
                                        if let Err(e) = ui.outbox.write().remove(&id) {
                                            ui.chat.write().error = Some(e);
                                        }
                                    } }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The reply while it streams in: plain text until it is done.
#[component]
pub(super) fn PendingReply(author: String, #[props(default)] phone: bool) -> Element {
    let ui = use_context::<Ui>();
    let pending = ui.pending.read();
    let Some(p) = pending.as_ref() else {
        return rsx! {};
    };
    let style = if phone { MessageStyle::Phone } else { MessageStyle::Bubble };
    rsx! { Message { author, body: p.text.clone(), ai: true, pending: true, tools: p.tools.clone(), style } }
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
    let chevron_cls = if is_open {
        "flex items-center text-faint [&>svg]:w-3 [&>svg]:h-3 rotate-180"
    } else {
        "flex items-center text-faint [&>svg]:w-3 [&>svg]:h-3"
    };
    rsx! {
        div { class: "flex flex-col gap-1.5 mt-1",
            div { class: "flex flex-wrap items-center gap-1.5",
                button {
                    id: format!("osom-chat-tools-{index}"),
                    class: "flex items-center gap-1 h-[22px] m-0 px-2 border border-solid border-line rounded-full bg-rail text-muted font-mono text-label cursor-pointer hover:border-line-strong hover:text-ink",
                    aria_expanded: if is_open { "true" } else { "false" },
                    onclick: move |_| expanded.set((!is_open).then_some(index)),
                    "{summary_label}"
                    span { class: chevron_cls, {Icon::ChevronDown.svg("")} }
                }
                for path in doc_paths {
                    {
                        let open_path = path.clone();
                        let label = model::basename(&path).to_string();
                        rsx! {
                            button {
                                key: "{path}",
                                class: "flex items-center gap-1 h-[22px] m-0 px-2 border border-solid border-line rounded-full bg-surface text-accent font-mono text-label cursor-pointer hover:border-accent hover:bg-pale [&_.i]:w-3 [&_.i]:h-3",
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
                    class: "flex flex-col gap-1 py-1.5 px-2.5 border border-solid border-line rounded-md bg-rail font-mono text-mono text-muted",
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
fn ChatHeader(name: String, agent: String, session: String, busy: bool, has_topic: bool) -> Element {
    let mut ui = use_context::<Ui>();
    let live_dot = if busy { "bg-ok" } else { "bg-line-strong" };
    let on_general = (ui.chat_scope)() == ChatScope::General;
    let model = ui.model_of(&agent);
    let subtitle = [(!agent.is_empty()).then(|| format!("@{agent}")), model, Some(session)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    rsx! {
        div { class: "flex-none pt-3.5 px-4 pb-2.5 border-0 border-b border-solid border-line",
            div { class: "flex items-center gap-[7px] font-semibold",
                {ui::icon(Icon::Chat)} "Chat · {name}"
                span { class: "flex items-center gap-[5px] ml-auto text-faint font-mono text-label leading-[normal] font-normal",
                    b { class: "w-1.5 h-1.5 rounded-[3px] {live_dot}" }
                    if busy { "streaming" } else { "idle" }
                }
            }
            div { class: "mt-1.5 flex items-center justify-between gap-2",
                div { class: "min-w-0 text-faint font-mono text-label leading-[normal] font-normal truncate",
                    "{subtitle}"
                }
                if has_topic {
                    Segmented {
                        label: "Chat scope",
                        items: vec![
                            Segment {
                                id: "osom-chat-scope-topic".into(),
                                label: "Topic",
                                tip: Some("Chat in this topic’s session"),
                                selected: !on_general,
                            },
                            Segment {
                                id: "osom-chat-scope-general".into(),
                                label: "General",
                                tip: Some("Switch to General space chat without leaving this page"),
                                selected: on_general,
                            },
                        ],
                        onselect: move |idx| {
                            ui.chat_scope.set(if idx == 1 { ChatScope::General } else { ChatScope::Context });
                        },
                    }
                }
            }
        }
    }
}

/// What the chat shows of the window, memoized once for it, so a reply
/// streaming in re-renders only what follows it.
#[derive(Clone, Copy)]
pub(super) struct ChatView {
    /// The topic's name and its context line; none for the general chat.
    pub brief: Memo<Option<(String, String)>>,
    pub session: Memo<String>,
    /// Whether a reply is on its way, not each chunk of it.
    pub busy: Memo<bool>,
}

/// The window's `ChatView`, for every chat in it (the shell, once).
pub(super) fn use_chat_view(ui: Ui) {
    let brief = use_memo(move || ui.topic_brief());
    let session = use_memo(move || ui.session());
    let busy = use_memo(move || ui.pending.read().is_some());
    use_context_provider(|| ChatView { brief, session, busy });
}

/// The window's chat panel, beside the page: its header, then the
/// conversation (`ChatBody`).
#[component]
pub(super) fn ChatPanel() -> Element {
    let ui = use_context::<Ui>();
    let ChatView { brief, session, busy } = use_context();
    let has_topic = use_memo(move || ui.current_topic_title().is_some());
    let name = brief().map_or_else(|| "General".to_string(), |(name, _)| name);
    let width_px = (ui.chat_width)().round() as i32;
    rsx! {
        section {
            id: "osom-chat",
            class: "relative flex flex-col h-full min-w-0 bg-surface border-0 border-l border-solid border-line",
            style: "flex: 0 0 {width_px}px; width: {width_px}px;",
            ResizeHandle { side: ResizeSide::Chat }
            ChatHeader { name, agent: ui.agent_name(), session: session(), busy: busy(), has_topic: has_topic() }
            ChatBody {}
        }
    }
}

/// The conversation of `ui.session()`: its turns, the agent's reply as it
/// streams, tool approvals, quick prompts and the composer (or pairing). On
/// a `phone` the context reads as a line and the prompts scroll sideways.
#[component]
pub(super) fn ChatBody(#[props(default)] phone: bool) -> Element {
    let ui = use_context::<Ui>();
    let mut scroll = use_signal(|| None::<ui::ScrollHandle>);
    let mut stick_to_bottom = use_signal(|| true);
    let mut last_session = use_signal(String::new);
    let mut copied_idx = use_signal(|| None::<usize>);
    let mut expanded_tools = use_signal(|| None::<usize>);

    // Memoized so streaming chunks only re-render `PendingReply` and the scroll effect.
    let ChatView { brief, session, busy } = use_context();

    let (name, context) = brief().unwrap_or_else(|| ("General".into(), "General · all topics".into()));
    let agent = ui.agent_name();
    let agent_author = if agent.is_empty() { "agent".to_string() } else { agent.clone() };
    let today = local_today();
    let paired = ui.live.read().as_ref().is_some_and(Live::paired);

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
        if (switched || *stick_to_bottom.peek())
            && let Some(handle) = scroll.peek().as_ref()
        {
            ui::scroll_to_bottom(handle);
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
    let waiting = ui.outbox.read().waiting().iter().any(|w| w.session == chat.session);
    // While the window finds out, or knows, why the agent can't be reached,
    // what failed meanwhile says nothing of its own: the line over the
    // composer says why.
    let reach = ui.reach.read().clone();
    let explained = reach != Reach::Up;
    let whom = ui.awaited();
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
    let update_stick = move || {
        if let Some(handle) = scroll.peek().as_ref() {
            ui::check_near_bottom(handle, 40.0, move |near| {
                if *stick_to_bottom.peek() != near {
                    stick_to_bottom.set(near);
                }
            });
        }
    };
    let context_cls = if phone {
        "self-center flex items-center gap-1.5 py-1 px-3 rounded-full bg-rail text-muted text-small [&_.i]:w-[13px] [&_.i]:h-[13px] [&_.i]:text-accent"
    } else {
        "flex items-center gap-[7px] py-[7px] px-2.5 border border-dashed border-line-strong rounded-md text-muted text-small [&_.i]:w-[13px] [&_.i]:h-[13px] [&_.i]:text-accent"
    };
    let prompts_cls = if phone { "flex flex-nowrap flex-none gap-2 px-4 pb-2.5 overflow-x-auto" } else { "flex flex-wrap flex-none gap-1.5 px-4 pb-2.5" };
    rsx! {
            div { class: "relative flex flex-col flex-auto min-h-0",
                div {
                    id: "osom-chat-scroll",
                    class: "flex flex-col gap-3 flex-auto min-h-0 py-3.5 px-4 overflow-y-auto",
                    // On a phone the bar and the composer float over its ends.
                    class: if phone { "!pt-16 !pb-40" },
                    onmounted: move |e| {
                        if let Some(h) = ui::capture_scroll(&e) {
                            ui::scroll_to_bottom(&h);
                            scroll.set(Some(h));
                        }
                    },
                    onscroll: move |_| update_stick(),
                    onwheel: move |_| update_stick(),
                    div { class: context_cls,
                        {ui::icon(Icon::Spark)} if phone { "{context}" } else { "Context — {context}" }
                    }
                    if chat.loading || (chat.unread && reach == Reach::Checking) {
                        div { class: "py-6 text-faint", "Loading the conversation…" }
                    } else if chat.unread && explained {
                        div { id: "osom-chat-unread", class: "py-4 text-faint text-small text-center", "This conversation shows once {whom} answers." }
                    } else if chat.unread {
                        // Its error says why, below.
                    } else if items.is_empty() && !busy() && !waiting && phone {
                        div { class: "flex flex-col gap-1 py-12 px-6 text-center",
                            div { class: "text-phone font-semibold text-ink", "No messages yet" }
                            div { class: "text-heading/[1.4] text-muted", "Ask {agent_author} below or pick a quick prompt." }
                        }
                    } else if items.is_empty() && !busy() && !waiting {
                        div { class: "py-4 text-faint text-small text-center", "No messages yet. Ask {agent_author} below or pick a quick prompt." }
                    }
                    for (divider, local_at, i, l) in items {
                        {
                            let copy_body = l.text.clone();
                            let is_copied = copied_idx() == Some(i);
                            let tools = tool_uses(l);
                            rsx! {
                                Fragment { key: "{i}",
                                    if let Some(day_label) = divider {
                                        if phone {
                                            div { class: "self-center mt-1 text-small font-semibold text-faint", "{day_label}" }
                                        } else {
                                            div { class: "flex items-center gap-2 my-0.5 text-faint font-mono text-label uppercase tracking-[0.06em]",
                                                span { class: "flex-1 h-[1px] bg-line" }
                                                span { "{day_label}" }
                                                span { class: "flex-1 h-[1px] bg-line" }
                                            }
                                        }
                                    }
                                    Message {
                                        author: if l.from_user { "you".to_string() } else { agent_author.clone() },
                                        body: l.text.clone(),
                                        ai: !l.from_user,
                                        at: clock_of(&local_at),
                                        style: if phone { MessageStyle::Phone } else { MessageStyle::Bubble },
                                        rich: rsx! { MarkdownView { text: l.text.clone(), compact: !phone } },
                                        // On a phone, the agent's answers, beside their time.
                                        actions: (!phone || !l.from_user).then(|| rsx! {
                                            Button {
                                                id: format!("osom-chat-copy-{i}"),
                                                label: if is_copied { "Copied" } else { "Copy message" },
                                                icon: if is_copied { Icon::Check } else { Icon::Copy },
                                                variant: Variant::Icon,
                                                class: if phone { "!w-8 !h-8 -my-2 [&_.tool-icon]:w-4 [&_.tool-icon]:h-4 [&_.tool-icon_svg]:w-4 [&_.tool-icon_svg]:h-4" } else { "!w-6 !h-6" },
                                                onclick: move |_| {
                                                    if copy_text(scroll.peek().as_ref(), copy_body.clone()) {
                                                        if phone {
                                                            margin_runtime::haptic::play(margin_runtime::haptic::Haptic::Tap);
                                                        }
                                                        copied_idx.set(Some(i));
                                                    }
                                                },
                                            }
                                        }),
                                        ToolStrip { index: i, tools, expanded: expanded_tools }
                                    }
                                }
                            }
                        }
                    }
                    WaitingMessages { session: chat.session.clone(), phone }
                    PendingReply { author: agent_author, phone }
                    if let Some((tool, summary)) = chat.approval.as_ref() {
                        div { class: "flex flex-col gap-2",
                            Banner { text: if summary.is_empty() { format!("The agent wants to run {tool}.") } else { format!("The agent wants to run {tool}: {summary}") }, tone: Tone::Warn }
                            div { class: "flex gap-2",
                                Button { label: "Approve", variant: Variant::Primary, onclick: decide(true) }
                                Button { label: "Deny", onclick: decide(false) }
                            }
                        }
                    }
                    if let Some(e) = chat.error.clone()
                        && !explained
                    {
                        div { class: "flex flex-col gap-2",
                            Banner { text: e, tone: Tone::Alert }
                            if chat.failed_prompt.is_some() && !busy() {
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
                    div { class: "absolute bottom-2.5 left-0 right-0 flex justify-center pointer-events-none", class: if phone { "!bottom-36 z-[3]" },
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
                // On a phone the quick prompts and the composer float over the
                // conversation's bottom, the page fading out under them.
                div { class: if phone { "float-bottom z-[2] pt-6" } else { "contents" },
                    div { class: prompts_cls,
                        for q in actions.iter().copied() { Chip { label: q, onclick: move |_| send(ui, q.to_string()) } }
                    }
                    if let Some(words) = ui.reach_words() {
                        div { id: "osom-chat-offline", class: "flex-none mx-4 mb-1.5 text-faint text-small",
                            "{words.headline}. What you send waits, and goes once it answers."
                        }
                    }
                    div { class: "flex-none mx-3 mb-3",
                        Composer {
                            placeholder: format!("Ask about {name}…"),
                            multiline: true,
                            touch: phone,
                            field_id: "osom-chat-field".to_string(),
                            send_id: "osom-chat-send".to_string(),
                            busy: busy(),
                            onstop: move |()| stop(ui),
                            onsend: move |text: String| {
                                stick_to_bottom.set(true);
                                send(ui, text);
                            },
                        }
                    }
                }
            } else if ui.live().is_some() {
                Pairing {}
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
            let paired = hub::pair(&l.endpoints, &c).await;
            let Some(current) = ui.live().filter(|now| now.endpoints.zeroclaw == l.endpoints.zeroclaw) else {
                return;
            };
            // Keep the current space if it changed while the code was exchanged.
            match paired.and_then(|_| Live::new(current.endpoints)) {
                Ok(live) => {
                    code.set(String::new());
                    ui.apply_live(live, false);
                }
                Err(e) => chat.write().error = Some(e),
            }
        });
    });
    let device = if cfg!(target_arch = "wasm32") { "this browser" } else { "this device" };
    rsx! {
        div { class: "flex flex-col gap-2 m-3 p-3 border border-solid border-line rounded-lg bg-wash text-control",
            p { class: "m-0 text-muted", "Pair {device} with ZeroClaw to read the agent’s conversations and chat. On the server run " code { "zeroclaw gateway get-paircode --new" } "." }
            Field { value: code, placeholder: "Pairing code", mono: true, onenter: pair }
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

    /// An agent the message never reaches.
    struct Unreachable;

    impl hub::AgentChat for Unreachable {
        fn chat(
            self: Arc<Self>,
            _ask: Ask,
            mut on: Box<dyn FnMut(ChatEvent) -> bool + Send>,
            _decide: Box<dyn FnMut() -> hub::ChatFuture<bool> + Send>,
        ) -> hub::ChatFuture<()> {
            on(ChatEvent::Error("WebSocket connection error".into()));
            Box::pin(async {})
        }
    }

    #[test]
    fn a_waiting_message_counts_as_sent_once_the_agent_has_it() {
        let waiting = hub::Waiting::new("topic-car".into(), "Osom · Car".into(), "When is the MOT?".into(), None);
        let canned = Arc::new(hub::Canned { reply: Box::new(|_| "In June.".into()), pause: None });
        assert!(hub::block_on(deliver(canned, "family".into(), &waiting)));
        assert!(!hub::block_on(deliver(Arc::new(Unreachable), "family".into(), &waiting)));
    }

    #[test]
    fn a_message_that_cant_reach_the_agent_waits_and_can_be_taken_back() {
        use crate::test_support::{serve, window_showing};
        use margin_editor::testing::{has, render, settle, tap, text};
        // `tailscale serve` with nothing behind it: nothing reaches the agent.
        let server = serve(|_, _, _| ("502 Bad Gateway", ""));
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.start_sync.call(None);
            ui.sync.set(hub::Status::default());
            let endpoints = Endpoints::new("", &server.url, "family");
            ui.live.set(Some(Live { zc: Arc::new(hub::ZeroClaw::new(&server.url, Some("tok".into()))), space: None, endpoints }));
            send(ui, "When is the MOT?".into());
        });
        let waiting = |doc: &dioxus_native::DioxusDocument| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().outbox.peek().waiting().len());
        settle(&mut doc, Duration::from_secs(10), |doc| waiting(doc) == 1);
        render(&mut doc);
        assert!(text(&doc, "osom-chat-waiting-0").contains("Waiting to send"));
        let lines = doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().chat.peek().lines.len());
        assert_eq!(lines, 0, "the message waits; it is not in the conversation the agent has");
        assert!(text(&doc, "osom-chat-offline").contains("osom-server isn't running on 127.0.0.1"));
        assert!(!has(&doc, "osom-chat-retry"), "nothing failed: it waits");

        // While the gateway can't be used, a message waits at once.
        doc.vdom.in_scope(ScopeId::APP, || send(consume_context::<Ui>(), "And the tyres?".into()));
        render(&mut doc);
        assert_eq!(waiting(&doc), 2);

        tap(&mut doc, "osom-chat-waiting-0-cancel");
        let left = doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().outbox.peek().waiting().iter().map(|w| w.content.clone()).collect::<Vec<_>>());
        assert_eq!(left, ["And the tyres?"]);
    }

    #[test]
    fn a_conversation_that_cant_be_read_says_why_and_shows_once_the_gateway_answers() {
        use crate::test_support::{serve, window_showing};
        use margin_editor::testing::{has, render, settle, text};
        use std::sync::atomic::{AtomicBool, Ordering};
        let up = Arc::new(AtomicBool::new(false));
        // While down, `tailscale serve` answers for the stopped osom-server.
        let server = serve({
            let up = up.clone();
            move |_, target, _| match target {
                _ if !up.load(Ordering::Relaxed) => ("502 Bad Gateway", ""),
                "/_osom/health" => ("200 OK", "ok"),
                "/health" => ("200 OK", "{}"),
                "/api/spaces" => ("200 OK", "[]"),
                t if t.starts_with("/api/sessions/") && t.ends_with("/messages") => {
                    ("200 OK", r#"{"messages":[{"role":"user","content":"What's due?"},{"role":"assistant","content":"The WOF, on Friday."}]}"#)
                }
                _ => ("404 Not Found", r#"{"error":"no such thing"}"#),
            }
        });
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.start_sync.call(None);
            ui.sync.set(hub::Status::default());
            let endpoints = Endpoints::new("", &server.url, "family");
            let live = Live { zc: Arc::new(hub::ZeroClaw::new(&server.url, Some("tok".into()))), space: None, endpoints };
            ui.live.set(Some(live.clone()));
            read(ui, live, ui.session());
        });
        let reach = |doc: &dioxus_native::DioxusDocument| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().reach.peek().clone());
        settle(&mut doc, Duration::from_secs(10), |doc| reach(doc).trouble().is_some());
        render(&mut doc);
        let chat = text(&doc, "osom-chat");
        assert!(!chat.contains("HTTP 502"), "the raw error stays out of the chat: {chat}");
        assert!(!chat.contains("No messages yet"), "the conversation has messages, unread: {chat}");
        assert!(text(&doc, "osom-chat-unread").contains("This conversation shows once the gateway answers."));
        assert!(text(&doc, "osom-chat-offline").contains("osom-server isn't running on 127.0.0.1"));

        // osom-server is back: the window finds it, and reads the conversation.
        up.store(true, Ordering::Relaxed);
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().check_reach());
        let lines = |doc: &dioxus_native::DioxusDocument| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().chat.peek().lines.len());
        settle(&mut doc, Duration::from_secs(10), |doc| lines(doc) == 2);
        render(&mut doc);
        assert!(text(&doc, "osom-chat").contains("The WOF, on Friday."));
        assert!(!has(&doc, "osom-chat-unread"));
    }
}
