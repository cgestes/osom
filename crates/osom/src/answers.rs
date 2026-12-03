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

/// Where an answer stands.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Stage {
    /// It comes in.
    Writing,
    /// The agent waits for you to let it run `tool` (what it would do).
    Asking { tool: String, summary: String },
    /// It ended out of view; its conversation reads it when shown.
    Answered,
    /// It failed out of view, saying why.
    Failed(String),
}

impl Stage {
    /// How much it asks of you, most first: a row says the most pressing.
    fn rank(&self) -> u8 {
        match self {
            Self::Asking { .. } => 0,
            Self::Failed(_) => 1,
            Self::Answered => 2,
            Self::Writing => 3,
        }
    }

    /// What a space's row says of it.
    fn word(&self) -> String {
        match self {
            Self::Asking { tool, .. } => format!("Asks to run {tool}"),
            Self::Failed(_) => "Couldn't answer".into(),
            Self::Answered => "Answered".into(),
            Self::Writing => "Answering…".into(),
        }
    }
}

/// An answer, and what the window keeps to show it, answer it and stop it.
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
    cancel: watch::Sender<bool>,
    /// Who answers, to stop it, and the space it answers in.
    agent: Arc<dyn hub::AgentChat>,
    endpoints: Endpoints,
}

impl Answer {
    /// The agent is still at it.
    pub fn on_its_way(&self) -> bool {
        matches!(self.stage, Stage::Writing | Stage::Asking { .. })
    }

    /// Stop listening, refusing a tool the agent asked to run.
    fn hang_up(&self) {
        self.reply.send(false);
        self.cancel.send_replace(true);
    }
}

impl Ui {
    /// The space shown (`space_key`).
    pub(super) fn shown_space(&self) -> Option<String> {
        self.live.read().as_ref().map(|l| space_key(&l.endpoints))
    }

    /// The key of `space`, of the gateway shown.
    pub(super) fn space_key_of(&self, space: &hub::SpaceInfo) -> Option<String> {
        self.live.read().as_ref().map(|l| space_key(&l.endpoints.with_space(space)))
    }

    /// The conversation `session` of the space shown.
    pub(super) fn convo(&self, session: &str) -> Option<Convo> {
        self.shown_space().map(|space| Convo { space, session: session.to_string() })
    }

    /// The conversation the chat holds.
    pub(super) fn chat_convo(&self) -> Option<Convo> {
        self.convo(&self.chat.read().session)
    }

    /// Whether the agent is answering in conversation `session` of the space shown.
    pub(super) fn answering(&self, session: &str) -> bool {
        self.convo(session).is_some_and(|c| self.answers.peek().get(&c).is_some_and(Answer::on_its_way))
    }

    /// Whether you can see conversation `c`: the chat holds it and shows, on
    /// a phone full screen, elsewhere in the open chat panel.
    pub(super) fn in_view(&self, c: &Convo) -> bool {
        self.chat_convo().as_ref() == Some(c) && if (self.phone)() { (self.pane)() == Pane::Chat(c.session.clone()) } else { (self.chat_open)() }
    }

    /// The transcript the window keeps of conversation `session_key` of
    /// the space shown, if it has read it.
    pub(super) fn transcript(&self, session_key: &str) -> Option<Vec<ChatLine>> {
        let space = self.shown_space().unwrap_or_default();
        self.turns.read().get(&space)?.get(session_key).cloned()
    }

    /// Keep `lines` as the transcript of conversation `c`.
    pub(super) fn keep_transcript(mut self, c: &Convo, lines: Vec<ChatLine>) {
        self.turns.write().entry(c.space.clone()).or_default().insert(model::session_key(&c.session), lines);
    }

    /// Forget the transcript the window keeps of `c`: the next time it opens,
    /// it is read again, with what the agent said meanwhile.
    pub(super) fn forget_transcript(mut self, c: &Convo) {
        if let Some(space) = self.turns.write().get_mut(&c.space) {
            space.remove(&model::session_key(&c.session));
        }
    }
}

/// Start answering `ask` in conversation `convo`, your message being `asked`.
pub(super) fn start(mut ui: Ui, live: Live, convo: Convo, ask: Ask, asked: ChatLine, title: String) {
    let undelivered_ask = ask.clone();
    let (mut events, reply) = turn_with_approval(live.agent(), ask);
    let (cancel, mut cancelled) = watch::channel(false);
    let answer = Answer {
        space_title: ui.active_space_title(),
        title,
        asked,
        line: ChatLine::default(),
        stage: Stage::Writing,
        reply,
        cancel,
        agent: live.agent(),
        endpoints: live.endpoints.clone(),
    };
    ui.answers.write().insert(convo.clone(), answer);
    // The window's task, not the chat's: the answer must land wherever the
    // window has gone meanwhile.
    spawn_forever(async move {
        let mut stopped = false;
        // The agent has the message; an error before then means it never left.
        let mut delivered = false;
        let (mut undelivered, mut failed, mut done) = (None, None, false);
        loop {
            let next = {
                let batch_fut = pin!(batch(&mut events));
                let cancel_fut = pin!(cancelled.changed());
                match select(batch_fut, cancel_fut).await {
                    Either::Left((ev, _)) => ev,
                    Either::Right(_) => {
                        stopped = true;
                        None
                    }
                }
            };
            let Some(events) = next else { break };
            delivered |= events.contains(&ChatEvent::Sent);
            // A quiet tick changes nothing anyone sees.
            if events.iter().all(|e| matches!(e, ChatEvent::Sent | ChatEvent::Tick)) {
                continue;
            }
            let mut answers = ui.answers.write();
            let Some(a) = answers.get_mut(&convo) else { break };
            for e in events {
                match e {
                    ChatEvent::Chunk(s) => a.line.text.push_str(&s),
                    ChatEvent::Tool(name) => a.line.tools.push(name),
                    ChatEvent::Approval { tool, summary } => a.stage = Stage::Asking { tool, summary },
                    ChatEvent::Done(full) => {
                        if !full.trim().is_empty() {
                            a.line.text = full;
                        }
                        done = true;
                    }
                    ChatEvent::Error(e) if !delivered => undelivered = Some(e),
                    ChatEvent::Error(e) => failed = Some(e),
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
        // Stopped, or cut off without a word: what had come in stays.
        let stopped = stopped || (!done && failed.is_none());
        finish(ui, &convo, failed.filter(|_| !stopped), stopped);
    });
}

/// An answer ended. The conversation the chat holds takes it at once;
/// another reads it when it next opens. The answer stays for the window to
/// say so until its conversation shows (`use_seen`), unless you stopped it.
fn finish(mut ui: Ui, convo: &Convo, failed: Option<String>, stopped: bool) {
    if failed.is_none() {
        if ui.chat_convo().as_ref() == Some(convo) {
            let line = ui.answers.peek().get(convo).map(|a| a.line.clone()).unwrap_or_default();
            push_reply(ui.chat, &convo.session, line.text, line.tools);
            let lines = ui.chat.peek().lines.clone();
            ui.keep_transcript(convo, lines);
        } else {
            ui.forget_transcript(convo);
        }
    }
    let mut answers = ui.answers.write();
    if stopped {
        answers.remove(convo);
    } else if let Some(a) = answers.get_mut(convo) {
        a.stage = failed.map_or(Stage::Answered, Stage::Failed);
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
    let agent = {
        let answers = ui.answers.peek();
        let Some(a) = answers.get(c) else { return };
        a.hang_up();
        a.agent.clone()
    };
    let c = c.clone();
    spawn_forever(async move {
        if let Err(e) = agent.stop(&c.session).await
            && ui.chat_convo().as_ref() == Some(&c)
        {
            let mut chat = ui.chat;
            chat.write().error = Some(format!("The agent may still be answering: {e}"));
        }
    });
}

/// Let go of the answers of gateways other than `gateway`, which the window
/// has left: each stops listening, a tool it asked to run refused.
pub(super) fn let_go_of_others(mut ui: Ui, gateway: &str) {
    ui.answers.write().retain(|_, a| {
        let ours = a.endpoints.zeroclaw == gateway;
        if !ours {
            a.hang_up();
        }
        ours
    });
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
        let Some(c) = ui.chat_convo().filter(|c| ui.in_view(c)) else { return };
        if !ui.answers.read().get(&c).is_some_and(|a| !a.on_its_way()) {
            return;
        }
        let Some(a) = ui.answers.write().remove(&c) else { return };
        if let Stage::Failed(why) = a.stage {
            let mut chat = ui.chat;
            let mut s = chat.write();
            s.error = Some(why);
            s.failed_prompt = Some(a.asked.text);
        }
    });
}

/// What the agent of each space is at, in a word for its row, by space
/// key (`Stage::word`): what asks the most of you.
pub(super) fn use_space_words(ui: Ui) -> Memo<BTreeMap<String, String>> {
    use_memo(move || {
        let answers = ui.answers.read();
        let mut most: BTreeMap<&str, &Stage> = BTreeMap::new();
        for (c, a) in answers.iter() {
            let at = most.entry(&c.space).or_insert(&a.stage);
            if a.stage.rank() < at.rank() {
                *at = &a.stage;
            }
        }
        most.into_iter().map(|(space, stage)| (space.to_string(), stage.word())).collect()
    })
}

/// Show conversation `c`: in its space, which the window switches to, on
/// a phone full screen, elsewhere in the chat panel.
pub(super) fn open(ui: Ui, c: &Convo) {
    if ui.shown_space().as_ref() != Some(&c.space) {
        let Some(a) = ui.answers.peek().get(c).map(|a| a.endpoints.clone()) else { return };
        let known = ui.spaces.peek().iter().find(|s| ui.space_key_of(s).as_ref() == Some(&c.space)).cloned();
        let space = known.unwrap_or_else(|| hub::SpaceInfo { id: a.space, agent: a.agent, enabled: true, ..Default::default() });
        ui.switch_space(space);
    }
    ui.show_conversation(&c.session);
}

impl Ui {
    /// Show conversation `session` of the space shown.
    fn show_conversation(self, session: &str) {
        if model::origin(session) == model::Origin::General {
            self.open_general_chat();
            return;
        }
        let topic = self.ws.peek().as_ref().and_then(|w| w.find_by_session(session).map(|t| t.id.clone()));
        if let Some(id) = topic {
            self.open_topic_chat(&id);
        }
    }

    /// Open the space's general conversation: on a phone full screen, on
    /// its Chat tab; elsewhere in the chat panel.
    pub(super) fn open_general_chat(mut self) {
        let session = self.general_session();
        if *self.phone.peek() {
            if self.phone_tab() != PhoneTab::Chat {
                self.select_tab(PhoneTab::Chat);
            }
            if *self.pane.peek() != Pane::Chat(session.clone()) {
                self.navigate(Route { pane: Pane::Chat(session), ..PhoneTab::Chat.root() });
            }
            return;
        }
        if !*self.chat_open.peek() {
            self.toggle_chat();
        }
        self.chat_scope.set(ChatScope::General);
    }

    /// Open topic `id`'s conversation: on a phone full screen over the
    /// topic, back leading to it; elsewhere in the chat panel beside it.
    pub(super) fn open_topic_chat(mut self, id: &str) {
        let place = Place::Topic(id.to_string());
        if *self.phone.peek() {
            self.navigate(Route { pane: Pane::Chat(self.topic_session(id)), ..Route::of(place) });
            return;
        }
        if !*self.chat_open.peek() {
            self.toggle_chat();
        }
        // At the topic already, whichever of its tabs shows: its chat only.
        if *self.place.peek() == place {
            self.chat_scope.set(ChatScope::Context);
        } else {
            self.go(place);
        }
    }
}

/// An answer the window says something of: one that ended, or asks, in a
/// conversation out of view.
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
        let shown = ui.shown_space();
        ui.answers
            .read()
            .iter()
            .filter(|(c, a)| a.stage != Stage::Writing && !ui.in_view(c))
            .map(|(c, a)| Notice {
                convo: c.clone(),
                place: if shown.as_ref() == Some(&c.space) { a.title.clone() } else { format!("{} · {}", a.space_title, a.title) },
                stage: a.stage.clone(),
            })
            .collect::<Vec<_>>()
    });
    rsx! {
        for (i, n) in notices().into_iter().enumerate() {
            {
                let (text, tone) = match &n.stage {
                    Stage::Asking { tool, .. } => (format!("{}: the agent asks to run {tool}.", n.place), Tone::Warn),
                    Stage::Failed(_) => (format!("{}: the agent couldn't answer.", n.place), Tone::Alert),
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
    use crate::test_support::{Held, KEPT, answered_by, healthy, in_app, live_space, serve, window_showing};
    use margin_editor::testing::{render, settle, tap, text};

    fn stage(doc: &dioxus_native::DioxusDocument, live: &Live) -> Option<Stage> {
        in_app(doc, |ui| ui.answers.peek().get(&Convo::of(live, &model::general_chat("family"))).map(|a| a.stage.clone()))
    }

    #[test]
    fn an_answer_goes_on_while_another_conversation_shows_and_lands_in_its_own() {
        let server = serve(|method, target, _| match (method, target) {
            ("GET", "/api/sessions/gw_osom.family.general/messages") => ("200 OK", KEPT),
            _ => healthy(target),
        });
        let (agent, go) = Held::answering(false);
        let tmp = tempfile::tempdir().unwrap();
        let family = answered_by(live_space(tmp.path(), &server.url, "family"), &agent);
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        in_app(&doc, |mut ui| ui.live.set(Some(family.clone())));
        render(&mut doc);
        // The space's own general chat, apart from every other space's.
        assert_eq!(in_app(&doc, |ui| ui.session()), "osom.family.general");
        in_app(&doc, |ui| send(ui, "When is the MOT?".into()));
        settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "osom-chat").contains("Let me look."));

        // Another conversation: the answer goes on in its own.
        in_app(&doc, |ui| ui.go(Place::Topic("car".into())));
        render(&mut doc);
        assert!(!text(&doc, "osom-chat").contains("Let me look."), "the car's chat shows");
        assert_eq!(stage(&doc, &family), Some(Stage::Writing));
        go.send(()).unwrap();
        settle(&mut doc, Duration::from_secs(5), |doc| in_app(doc, |ui| !ui.answering(&model::general_chat("family"))));
        assert_eq!(stage(&doc, &family), Some(Stage::Answered), "it ended out of view");
        render(&mut doc);
        assert!(text(&doc, "osom-notice-0").contains("General: the agent answered."), "{}", text(&doc, "osom-notice-0"));

        in_app(&doc, |ui| ui.go(Place::Today));
        settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "osom-chat").contains("In June."));
        let general = Convo::of(&family, &model::general_chat("family"));
        settle(&mut doc, Duration::from_secs(5), |doc| in_app(doc, |ui| ui.answers.peek().get(&general).is_none()));
        assert_eq!(stage(&doc, &family), None, "seen");
    }

    /// An agent whose answer fails once it has the message.
    struct Failing;

    impl hub::AgentChat for Failing {
        fn chat(
            self: Arc<Self>,
            _ask: Ask,
            mut on: Box<dyn FnMut(ChatEvent) -> bool + Send>,
            _decide: Box<dyn FnMut() -> hub::ChatFuture<bool> + Send>,
        ) -> hub::ChatFuture<()> {
            on(ChatEvent::Sent);
            on(ChatEvent::Error("The agent stopped answering".into()));
            Box::pin(async {})
        }
    }

    /// Retry sends again what failed. It read the chat while it wrote it,
    /// and panicked (on an iPhone the app aborted).
    #[test]
    fn retry_sends_again_what_failed() {
        let server = serve(|_, target, _| healthy(target));
        let tmp = tempfile::tempdir().unwrap();
        let family = Live { agent: Arc::new(Failing), ..live_space(tmp.path(), &server.url, "family") };
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        in_app(&doc, |mut ui| ui.live.set(Some(family.clone())));
        render(&mut doc);
        in_app(&doc, |ui| send(ui, "When is the MOT?".into()));
        settle(&mut doc, Duration::from_secs(5), |doc| margin_editor::testing::has(doc, "osom-chat-retry"));
        tap(&mut doc, "osom-chat-retry");
        settle(&mut doc, Duration::from_secs(5), |doc| margin_editor::testing::has(doc, "osom-chat-retry"));
        let asked = in_app(&doc, |ui| ui.chat.peek().lines.iter().filter(|l| l.from_user).count());
        assert_eq!(asked, 1, "the message once, sent again");
    }

    #[test]
    fn a_transcript_stays_with_its_space() {
        let tmp = tempfile::tempdir().unwrap();
        let (family, personal) = (live_space(tmp.path(), "http://127.0.0.1:1", "family"), live_space(tmp.path(), "http://127.0.0.1:1", "personal"));
        let doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        let key = model::session_key("s");
        let said = vec![ChatLine { from_user: true, text: "When is the MOT?".into(), ..Default::default() }];
        in_app(&doc, |mut ui| {
            ui.live.set(Some(family.clone()));
            ui.keep_transcript(&Convo::of(&family, "s"), said.clone());
            ui.live.set(Some(personal.clone()));
            assert_eq!(ui.transcript(&key), None, "another space's");
            ui.live.set(Some(family.clone()));
            assert_eq!(ui.transcript(&key), Some(said.clone()));
        });
    }

    #[test]
    fn stop_stops_the_agent_and_keeps_what_it_wrote() {
        let server = serve(|_, target, _| healthy(target));
        let (agent, _go) = Held::answering(false);
        let tmp = tempfile::tempdir().unwrap();
        let family = answered_by(live_space(tmp.path(), &server.url, "family"), &agent);
        let mut doc = window_showing(Start::new(Some("today"), None, None), (1320, 860), Workspace::default());
        in_app(&doc, |mut ui| ui.live.set(Some(family.clone())));
        render(&mut doc);
        in_app(&doc, |ui| send(ui, "When is the MOT?".into()));
        settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "osom-chat").contains("Let me look."));

        // Stop asks the agent to stop (ZeroClaw: `POST …/abort`, osom-hub's tests).
        tap(&mut doc, "osom-chat-send");
        settle(&mut doc, Duration::from_secs(5), |_| !agent.stopped().is_empty());
        assert_eq!(agent.stopped(), ["osom.family.general"]);
        assert_eq!(stage(&doc, &family), None);
        let last = in_app(&doc, |ui| ui.chat.peek().lines.last().cloned()).unwrap();
        assert!(!last.from_user && last.text == "Let me look.", "{last:?}");
    }
}
