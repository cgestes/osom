//! The agent's answers on their way. Each belongs to its conversation in
//! its space, not to what the window shows: leaving the conversation or
//! the space lets it go on, a tool it asks to run waits for you there, and
//! only Stop ends it, on the server too. One that ends or asks out of view
//! stays here, for the window to say so, until its conversation is shown.
use super::*;
use futures_util::future::{Either, select};
use std::pin::pin;

/// A conversation of a space: the space (`space_key`) and the session.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Convo {
    pub space: String,
    pub session: String,
}

impl Convo {
    pub fn of(live: &Live, session: &str) -> Self {
        Self { space: space_key(&live.endpoints), session: session.to_string() }
    }
}

/// Which space `endpoints` shows, whatever the case of its id: one gateway's
/// spaces are told apart by id, two gateways' by address.
pub(super) fn space_key(endpoints: &Endpoints) -> String {
    format!("{}\n{}", endpoints.zeroclaw, endpoints.space.to_ascii_lowercase())
}

/// Where an answer stands.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Stage {
    /// It comes in.
    Writing,
    /// The agent waits for you to let it run `tool` (what it would do).
    Asking { tool: String, summary: String },
    /// It ended out of view; its conversation reads it when shown.
    Answered,
    /// It failed out of view: why, and your message, to send again.
    Failed { why: String, prompt: String },
}

/// An answer, and what the window keeps to show it, answer it and stop it.
#[derive(Clone)]
pub(super) struct Answer {
    /// The space's and the conversation's titles, for a word about it elsewhere.
    pub space_title: String,
    pub title: String,
    /// Your message it answers.
    pub asked: ChatLine,
    /// What has come in so far.
    pub line: ChatLine,
    pub stage: Stage,
    reply: ApprovalReply,
    cancel: Arc<watch::Sender<bool>>,
    live: Live,
}

impl Answer {
    /// The agent is still at it.
    pub fn on_its_way(&self) -> bool {
        matches!(self.stage, Stage::Writing | Stage::Asking { .. })
    }
}

/// How an answer ended.
enum End {
    Answered(ChatLine),
    /// You stopped it: what had come in stays.
    Stopped(ChatLine),
    Failed(String),
}

impl Ui {
    /// The conversation `session` of the space shown.
    pub(super) fn convo(&self, session: &str) -> Option<Convo> {
        self.live.peek().as_ref().map(|l| Convo::of(l, session))
    }

    /// The conversation the chat holds.
    pub(super) fn chat_convo(&self) -> Option<Convo> {
        self.convo(&self.chat.peek().session)
    }

    /// Whether the agent is answering in conversation `session` of the space shown.
    pub(super) fn answering(&self, session: &str) -> bool {
        self.convo(session).is_some_and(|c| self.answers.peek().get(&c).is_some_and(Answer::on_its_way))
    }

    /// Whether you can see conversation `c`: on a phone, open full screen;
    /// elsewhere, in the open chat panel.
    pub(super) fn in_view(&self, c: &Convo) -> bool {
        if self.convo(&c.session).as_ref() != Some(c) || self.chat.peek().session != c.session {
            return false;
        }
        if *self.phone.peek() { *self.pane.peek() == Pane::Chat(c.session.clone()) } else { *self.chat_open.peek() }
    }

    /// Forget the transcript the window keeps of `c`: the next time it opens,
    /// it is read again, with what the agent said meanwhile.
    fn forget_transcript(mut self, c: &Convo) {
        let key = model::session_key(&c.session);
        if self.convo(&c.session).as_ref() == Some(c) {
            self.turns.write().remove(&key);
        } else if let Some(p) = self.parked.write().get_mut(&c.space) {
            p.turns().remove(&key);
        }
    }
}

/// Start answering `ask` in conversation `convo`, your message being `asked`.
pub(super) fn start(mut ui: Ui, live: Live, convo: Convo, ask: Ask, asked: ChatLine, title: String) {
    let undelivered_ask = ask.clone();
    let (mut events, reply) = turn_with_approval(live.agent(), ask);
    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    let answer = Answer {
        space_title: ui.active_space_title(),
        title,
        asked,
        line: ChatLine::default(),
        stage: Stage::Writing,
        reply,
        cancel: Arc::new(cancel_tx),
        live: live.clone(),
    };
    ui.answers.write().insert(convo.clone(), answer);
    // The window's task, not the chat's: the answer must land wherever the
    // window has gone meanwhile.
    spawn_forever(async move {
        let mut stopped = false;
        // The agent has the message; an error before then means it never left.
        let mut delivered = false;
        let mut undelivered = None;
        let mut end = None;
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
            let mut answers = ui.answers.write();
            let Some(a) = answers.get_mut(&convo) else { break };
            for e in events {
                match e {
                    ChatEvent::Sent => delivered = true,
                    ChatEvent::Chunk(s) => a.line.text.push_str(&s),
                    ChatEvent::Tool(name) => a.line.tools.push(name),
                    ChatEvent::Approval { tool, summary } => a.stage = Stage::Asking { tool, summary },
                    ChatEvent::Done(full) => {
                        let mut line = std::mem::take(&mut a.line);
                        if !full.trim().is_empty() {
                            line.text = full;
                        }
                        end = Some(End::Answered(line));
                    }
                    ChatEvent::Error(e) if !delivered => undelivered = Some(e),
                    ChatEvent::Error(e) => end = Some(End::Failed(e)),
                    _ => {}
                }
            }
        }
        drop(events);
        if let Some(why) = undelivered {
            ui.answers.write().remove(&convo);
            never_left(ui, live, undelivered_ask, why);
            return;
        }
        let end = match end {
            Some(end) => end,
            None => End::Stopped(ui.answers.peek().get(&convo).map(|a| a.line.clone()).unwrap_or_default()),
        };
        finish(ui, &convo, if stopped { End::Stopped(take_line(end)) } else { end });
    });
}

/// What had come in of an answer stopped, however it ended.
fn take_line(end: End) -> ChatLine {
    match end {
        End::Answered(line) | End::Stopped(line) => line,
        End::Failed(_) => ChatLine::default(),
    }
}

/// An answer ended. The conversation the chat holds takes it at once;
/// another reads it when it next opens. Out of view, the answer stays for
/// the window to say so (`Stage::Answered`, `Stage::Failed`), unless you
/// stopped it.
fn finish(mut ui: Ui, convo: &Convo, end: End) {
    let held = ui.chat_convo().as_ref() == Some(convo);
    let stopped = matches!(end, End::Stopped(_));
    let mut chat = ui.chat;
    let prompt = ui.answers.peek().get(convo).map(|a| a.asked.text.clone()).unwrap_or_default();
    let stage = match end {
        End::Answered(line) | End::Stopped(line) if held => {
            push_reply(chat, &convo.session, line.text, line.tools);
            let lines = chat.peek().lines.clone();
            ui.turns.write().insert(model::session_key(&convo.session), lines);
            Stage::Answered
        }
        End::Answered(_) | End::Stopped(_) => {
            ui.forget_transcript(convo);
            Stage::Answered
        }
        End::Failed(why) => {
            if held {
                let mut c = chat.write();
                c.error = Some(why.clone());
                c.failed_prompt = Some(prompt.clone());
            }
            Stage::Failed { why, prompt }
        }
    };
    let seen = stopped || ui.in_view(convo);
    let mut answers = ui.answers.write();
    if seen {
        answers.remove(convo);
    } else if let Some(a) = answers.get_mut(convo) {
        a.stage = stage;
    }
}

/// Answer the tool the agent asks to run in conversation `c`.
pub(super) fn decide(mut ui: Ui, c: &Convo, yes: bool) {
    if let Some(a) = ui.answers.write().get_mut(c) {
        a.reply.send(yes);
        if matches!(a.stage, Stage::Asking { .. }) {
            a.stage = Stage::Writing;
        }
    }
}

/// Stop the answer in conversation `c`: the agent stops on the server, and
/// what had come in stays. A tool it asked to run is refused.
pub(super) fn stop(ui: Ui, c: &Convo) {
    let Some(a) = ui.answers.peek().get(c).cloned() else { return };
    a.reply.send(false);
    let key = model::session_key(&c.session);
    let c = c.clone();
    spawn_forever(async move {
        let stopped = a.live.zc.abort(&key).await;
        if let Err(e) = stopped
            && ui.chat_convo().as_ref() == Some(&c)
        {
            let mut chat = ui.chat;
            chat.write().error = Some(format!("The agent may still be answering: {e}"));
        }
    });
    a.cancel.send_replace(true);
}

/// What the chat shows of conversation `c` as it opens: your message
/// under an answer on its way, even when the transcript read does not have
/// it yet (ZeroClaw keeps a turn once it is done).
pub(super) fn with_question(ui: &Ui, c: &Convo, lines: &mut Vec<ChatLine>) {
    let answers = ui.answers.peek();
    let Some(a) = answers.get(c).filter(|a| a.on_its_way()) else { return };
    if !lines.iter().rev().find(|l| l.from_user).is_some_and(|l| l.text == a.asked.text) {
        lines.push(a.asked.clone());
    }
}

/// An answer that ended out of view is seen once its conversation is: it
/// goes, and a failure says so in the chat, with Retry.
pub(super) fn use_seen(mut ui: Ui) {
    use_effect(move || {
        let _ = (ui.pane.read(), ui.chat_open.read(), ui.live.read());
        let session = ui.chat.read().session.clone();
        let Some(c) = ui.convo(&session) else { return };
        let Some(stage) = ui.answers.read().get(&c).filter(|a| !a.on_its_way()).map(|a| a.stage.clone()) else { return };
        if !ui.in_view(&c) {
            return;
        }
        if let Stage::Failed { why, prompt } = stage {
            let mut chat = ui.chat;
            let mut s = chat.write();
            s.error = Some(why);
            s.failed_prompt = Some(prompt);
        }
        ui.answers.write().remove(&c);
    });
}

/// What the agent of space `key` is at, in a word for its row: asking
/// first, as it waits for you, then what ended, then what comes in.
pub(super) fn space_word(ui: &Ui, key: &str) -> Option<String> {
    let answers = ui.answers.read();
    let here: Vec<&Answer> = answers.iter().filter(|(c, _)| c.space == key).map(|(_, a)| a).collect();
    let asking = here.iter().find_map(|a| match &a.stage {
        Stage::Asking { tool, .. } => Some(format!("Asks to run {tool}")),
        _ => None,
    });
    let word = |stage: fn(&Stage) -> bool, word: &str| here.iter().any(|a| stage(&a.stage)).then(|| word.to_string());
    asking
        .or_else(|| word(|s| matches!(s, Stage::Failed { .. }), "Couldn't answer"))
        .or_else(|| word(|s| *s == Stage::Answered, "Answered"))
        .or_else(|| word(|s| *s == Stage::Writing, "Answering…"))
}

/// Show conversation `c`: in its space, which the window switches to, on
/// a phone full screen, elsewhere in the chat panel.
pub(super) fn open(ui: Ui, c: &Convo) {
    let Some(live) = ui.live() else { return };
    if space_key(&live.endpoints) != c.space {
        let Some(a) = ui.answers.peek().get(c).map(|a| a.live.endpoints.clone()) else { return };
        let known = ui.spaces.peek().iter().find(|s| space_key(&live.endpoints.with_space(s)) == c.space).cloned();
        let space = known.unwrap_or_else(|| hub::SpaceInfo { id: a.space, agent: a.agent, enabled: true, ..Default::default() });
        ui.switch_space(space);
    }
    ui.show_conversation(&c.session);
}

impl Ui {
    /// Show conversation `session` of the space shown.
    fn show_conversation(mut self, session: &str) {
        if *self.phone.peek() {
            if self.phone_tab() != PhoneTab::Chat {
                self.select_tab(PhoneTab::Chat);
            }
            if *self.pane.peek() != Pane::Chat(session.to_string()) {
                self.navigate(Route { pane: Pane::Chat(session.to_string()), ..PhoneTab::Chat.root() });
            }
            return;
        }
        if !*self.chat_open.peek() {
            self.toggle_chat();
        }
        if session == model::GENERAL_CHAT {
            self.chat_scope.set(ChatScope::General);
            return;
        }
        let topic = self.ws.peek().as_ref().and_then(|w| w.all().find(|t| model::chat_session(&t.id) == session).map(|t| t.id.clone()));
        if let Some(id) = topic {
            self.go(Place::Topic(id));
        }
    }
}

/// An answer the window says something of: one that ended, or asks, in a
/// conversation out of view, of the gateway shown.
#[derive(Clone, Debug, PartialEq)]
struct Notice {
    convo: Convo,
    /// Where: the conversation, after its space when it is another.
    place: String,
    stage: Stage,
}

/// The answers that ended or ask out of view, each with Open, which goes
/// there; one that ended also has Dismiss.
#[component]
pub(super) fn Notices() -> Element {
    let ui = use_context::<Ui>();
    let notices = use_memo(move || {
        let _ = (ui.pane.read(), ui.chat.read(), ui.chat_open.read());
        let Some(live) = ui.live.read().clone() else { return Vec::new() };
        let shown = space_key(&live.endpoints);
        ui.answers
            .read()
            .iter()
            .filter(|(c, a)| !matches!(a.stage, Stage::Writing) && a.live.endpoints.zeroclaw == live.endpoints.zeroclaw && !ui.in_view(c))
            .map(|(c, a)| Notice {
                convo: c.clone(),
                place: if c.space == shown { a.title.clone() } else { format!("{} · {}", a.space_title, a.title) },
                stage: a.stage.clone(),
            })
            .collect::<Vec<_>>()
    });
    rsx! {
        for (i, n) in notices().into_iter().enumerate() {
            {
                let (text, tone) = match &n.stage {
                    Stage::Asking { tool, .. } => (format!("{}: the agent asks to run {tool}.", n.place), Tone::Warn),
                    Stage::Failed { .. } => (format!("{}: the agent couldn't answer.", n.place), Tone::Alert),
                    _ => (format!("{}: the agent answered.", n.place), Tone::Info),
                };
                let asking = matches!(n.stage, Stage::Asking { .. });
                let variant = if (ui.phone)() { Variant::Touch } else { Variant::Default };
                let (open_c, gone_c) = (n.convo.clone(), n.convo.clone());
                rsx! {
                    Banner { key: "{n.convo.space}/{n.convo.session}", id: format!("osom-notice-{i}"), text, tone,
                        actions: rsx! {
                            Button { id: format!("osom-notice-{i}-open"), label: "Open", variant, onclick: move |_| open(ui, &open_c) }
                            if !asking {
                                Button { id: format!("osom-notice-{i}-dismiss"), label: "Dismiss", variant,
                                    onclick: move |_| {
                                        let mut answers = ui.answers;
                                        answers.write().remove(&gone_c);
                                    } }
                            }
                        } }
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::test_support::{Held, healthy, live_space, serve, window_showing};
    use margin_editor::testing::{render, settle, tap, text};
    use std::sync::Mutex;

    /// What ZeroClaw keeps of the general conversation once the turn is done.
    const KEPT: &str = r#"{"messages":[{"role":"user","content":"When is the MOT?"},{"role":"assistant","content":"Let me look. In June."}]}"#;

    fn in_app<T>(doc: &mut dioxus_native::DioxusDocument, f: impl FnOnce(Ui) -> T) -> T {
        doc.vdom.in_scope(ScopeId::APP, || f(consume_context::<Ui>()))
    }

    fn stage(doc: &mut dioxus_native::DioxusDocument, live: &Live) -> Option<Stage> {
        in_app(doc, |ui| ui.answers.peek().get(&Convo::of(live, model::GENERAL_CHAT)).map(|a| a.stage.clone()))
    }

    #[test]
    fn an_answer_goes_on_while_another_conversation_shows_and_lands_in_its_own() {
        let server = serve(|method, target, _| match (method, target) {
            ("GET", "/api/sessions/gw_margin-general/messages") => ("200 OK", KEPT),
            _ => healthy(target).unwrap_or(("404 Not Found", "")),
        });
        let (_agent, go) = Held::answering(false);
        let tmp = tempfile::tempdir().unwrap();
        let family = live_space(tmp.path(), &server.url, "family");
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        in_app(&mut doc, |mut ui| ui.live.set(Some(family.clone())));
        render(&mut doc);
        in_app(&mut doc, |ui| send(ui, "When is the MOT?".into()));
        settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "osom-chat").contains("Let me look."));

        // Another conversation: the answer goes on in its own.
        in_app(&mut doc, |ui| ui.go(Place::Topic("car".into())));
        render(&mut doc);
        assert!(!text(&doc, "osom-chat").contains("Let me look."), "the car's chat shows");
        assert_eq!(stage(&mut doc, &family), Some(Stage::Writing));
        go.send(()).unwrap();
        settle(&mut doc, Duration::from_secs(5), |doc| doc.vdom.in_scope(ScopeId::APP, || !consume_context::<Ui>().answering(model::GENERAL_CHAT)));
        assert_eq!(stage(&mut doc, &family), Some(Stage::Answered), "it ended out of view");
        render(&mut doc);
        assert!(text(&doc, "osom-notice-0").contains("General: the agent answered."), "{}", text(&doc, "osom-notice-0"));

        in_app(&mut doc, |ui| ui.go(Place::Today));
        settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "osom-chat").contains("In June."));
        let general = Convo::of(&family, model::GENERAL_CHAT);
        settle(&mut doc, Duration::from_secs(5), |doc| doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().answers.peek().get(&general).is_none()));
        assert_eq!(stage(&mut doc, &family), None, "seen");
    }

    #[test]
    fn stop_stops_the_agent_and_keeps_what_it_wrote() {
        let aborted = Arc::new(Mutex::new(Vec::new()));
        let server = serve({
            let aborted = aborted.clone();
            move |method, target, _| {
                if method == "POST" {
                    aborted.lock().unwrap().push(target.to_string());
                    return ("200 OK", r#"{"status":"aborted"}"#);
                }
                healthy(target).unwrap_or(("404 Not Found", ""))
            }
        });
        let (_agent, _go) = Held::answering(false);
        let tmp = tempfile::tempdir().unwrap();
        let family = live_space(tmp.path(), &server.url, "family");
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        in_app(&mut doc, |mut ui| ui.live.set(Some(family.clone())));
        render(&mut doc);
        in_app(&mut doc, |ui| send(ui, "When is the MOT?".into()));
        settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "osom-chat").contains("Let me look."));

        tap(&mut doc, "osom-chat-send");
        settle(&mut doc, Duration::from_secs(5), |_| !aborted.lock().unwrap().is_empty());
        assert_eq!(*aborted.lock().unwrap(), ["/api/sessions/gw_margin-general/abort"]);
        assert_eq!(stage(&mut doc, &family), None);
        let last = in_app(&mut doc, |ui| ui.chat.peek().lines.last().cloned()).unwrap();
        assert!(!last.from_user && last.text == "Let me look.", "{last:?}");
    }
}
