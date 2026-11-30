//! Link to Telegram: the groups the agent's bot is in, by their names in
//! Telegram, each with the topics it is linked to and one action; under
//! them, asking the bot for a new group.
//!
//! ZeroClaw's sessions carry a group's chat id but not its name, so the
//! dialog asks the server, which asks Telegram with the space's bots
//! (`ZeroClaw::telegram_chats`). Until it answers, or when it can't, a group
//! is named as the channel map names it.
use super::*;
use crate::remembered::{Remembered, SpaceKey, space_key};
use osom_hub::TelegramChat;

/// What Telegram said of each group, by space and chat id, kept for the
/// window so that the dialog opens with it. An opening asks only about the
/// groups it lacks, or learnt more than a few minutes ago.
pub(super) static NAMES: GlobalSignal<Remembered<TelegramChat>> = Signal::global(Remembered::default);

/// Keep what Telegram said of the groups in `found`, asked for `space` at
/// `now`. An answer that is neither a title nor "left" means Telegram
/// couldn't say: the group keeps what was known, and is asked about again.
fn learn(names: &mut Remembered<TelegramChat>, space: &SpaceKey, found: Vec<TelegramChat>, now: u64) {
    for chat in found.into_iter().filter(|c| c.title.is_some() || c.left) {
        names.keep(space, chat.chat_id.clone(), chat, now);
    }
}

/// A group the dialog lists, as one topic sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct GroupChoice {
    pub chat_id: String,
    /// Its name in Telegram, else in the channel map; `None` when neither
    /// knows it.
    pub name: Option<String>,
    /// Linked to this topic.
    pub here: bool,
    /// The other topics it is linked to, by title.
    pub elsewhere: Vec<String>,
    /// When the bot last saw a message there (`3 h`).
    pub when: String,
    /// The last thing said there.
    pub snippet: String,
    /// Telegram says the bot isn't in it any more.
    pub left: bool,
}

impl GroupChoice {
    fn title(&self) -> &str {
        self.name.as_deref().unwrap_or(model::UNNAMED_GROUP)
    }

    /// What linking it writes in the channel map's Chat column.
    fn label(&self) -> String {
        model::group_label(self.name.as_deref().unwrap_or_default())
    }
}

fn is_group(chat_id: &str) -> bool {
    chat_id.starts_with('-')
}

/// The groups topic `topic`, linked to `links`, can list: those linked
/// here first, then those the bot talks in, most recent first, then those
/// other topics link that the bot hasn't talked in. A group no bot is in
/// any more stays only while a topic links it, at the end. `names` are
/// Telegram's.
pub(super) fn group_choices(
    ws: &Workspace,
    topic: &str,
    links: &[TelegramLink],
    names: &HashMap<String, TelegramChat>,
) -> Vec<GroupChoice> {
    let titles: HashMap<&str, &str> = ws.all().map(|t| (t.id.as_str(), t.title.as_str())).collect();
    // Every group a topic links: (chat, the name its label gives, topics).
    let mut routed: Vec<(String, Option<String>, Vec<String>)> = Vec::new();
    let here = links.iter().map(|l| (topic, l));
    let others = ws.all().flat_map(|t| t.telegram.iter().map(move |l| (t.id.as_str(), l)));
    for (target, link) in here.chain(others).filter(|(_, l)| is_group(&l.chat_id)) {
        let i = match routed.iter().position(|(chat, ..)| *chat == link.chat_id) {
            Some(i) => i,
            None => {
                routed.push((link.chat_id.clone(), None, Vec::new()));
                routed.len() - 1
            }
        };
        let (_, name, topics) = &mut routed[i];
        if name.is_none() {
            *name = model::group_label_name(&link.label);
        }
        if !topics.iter().any(|t| t == target) {
            topics.push(target.to_string());
        }
    }
    let mut out: Vec<GroupChoice> = Vec::new();
    // `label` and `topics` are what the bot's sessions add to the links:
    // the channel map's rows for folders that aren't topics.
    let mut add = |chat: &str, label: &str, topics: &[String]| {
        if !is_group(chat) || out.iter().any(|c| c.chat_id == chat) {
            return;
        }
        let talked = ws.telegram_groups.iter().find(|g| g.chat_id == chat);
        let route = routed.iter().find(|(c, ..)| c == chat);
        let mut targets: Vec<String> = route.map(|(_, _, t)| t.clone()).unwrap_or_default();
        for t in topics {
            if !targets.contains(t) {
                targets.push(t.clone());
            }
        }
        let looked = names.get(chat);
        out.push(GroupChoice {
            chat_id: chat.to_string(),
            name: looked
                .and_then(|c| c.title.clone())
                .or_else(|| route.and_then(|(_, name, _)| name.clone()))
                .or_else(|| model::group_label_name(label)),
            here: targets.iter().any(|t| t == topic),
            elsewhere: targets.iter().filter(|t| *t != topic).map(|t| titles.get(t.as_str()).copied().unwrap_or(t.as_str()).to_string()).collect(),
            when: talked.map(|g| g.when.clone()).unwrap_or_default(),
            snippet: talked.map(|g| g.snippet.clone()).unwrap_or_default(),
            left: looked.is_some_and(|c| c.left),
        });
    };
    for link in links {
        add(&link.chat_id, "", &[]);
    }
    for g in &ws.telegram_groups {
        add(&g.chat_id, &g.label, &g.topics);
    }
    for (chat, ..) in &routed {
        add(chat, "", &[]);
    }
    out.retain(|c| !c.left || c.here || !c.elsewhere.is_empty());
    out.sort_by_key(|c| (!c.here, c.left));
    out
}

/// The line beside Ask the bot for a group.
fn ask_hint(paired: bool, dm: bool, requested: bool) -> &'static str {
    if requested {
        "The bot is waiting for the group you choose in Telegram."
    } else if dm {
        "Need a new group? The bot sends you a button in Telegram that makes one."
    } else if paired {
        "Message the agent's Telegram bot once, so it can send you a button for a new group."
    } else {
        "Pair Osom with ZeroClaw to ask its bot for a group."
    }
}

/// Link a topic to Telegram: link a group the bot is in, or ask the bot
/// for a new one.
#[component]
pub(super) fn LinkTelegramDialog(id: String, title: String, links: Vec<TelegramLink>, requested: bool, onclose: EventHandler<()>) -> Element {
    let ui = use_context::<Ui>();
    let busy = use_signal(|| false);
    let notice = use_signal(|| None::<String>);
    let mut working = use_signal(|| None::<String>);
    let mut looking = use_signal(|| false);
    let mut unnamed = use_signal(|| None::<String>);
    let paired = ui.live().is_some_and(|l| l.paired());
    let dm = ui.telegram_dm();
    let space = space_key(ui.live().as_ref());
    let names = NAMES.read().of(&space);
    let choices = ui.ws.read().as_ref().map(|ws| group_choices(ws, &id, &links, &names)).unwrap_or_default();
    {
        // When it opens, ask Telegram about the groups listed that this
        // space hasn't heard of lately.
        let chats: Vec<String> = choices.iter().map(|c| c.chat_id.clone()).collect();
        use_hook(move || {
            let Some(live) = ui.live().filter(|l| l.paired()) else { return };
            let chats = NAMES.peek().stale(&space, chats, dates::now_ms());
            if chats.is_empty() {
                return;
            }
            looking.set(true);
            spawn(async move {
                match live.zc.telegram_chats(&live.endpoints.space, &chats).await {
                    Ok(found) => learn(&mut NAMES.write(), &space, found, dates::now_ms()),
                    Err(e) => unnamed.set(Some(e)),
                }
                looking.set(false);
            });
        });
    }
    // Leaving mid-save would drop the task that finishes it.
    let close = move |()| {
        if !*busy.peek() {
            onclose.call(());
        }
    };
    let ask = {
        let (id, title, dm) = (id.clone(), title.clone(), dm.clone());
        move |_| {
            let (Some(space), Some(dm)) = (ui.live().and_then(|l| l.space), dm.clone()) else { return };
            let (id, title) = (id.clone(), title.clone());
            act(busy, notice, async move { ask_for_group(ui, &space, &id, &title, &dm).await }, move || onclose.call(()));
        }
    };
    let link = use_callback({
        let topic = id.clone();
        move |c: GroupChoice| {
            let (topic, chat, label) = (topic.clone(), c.chat_id.clone(), c.label());
            working.set(Some(chat.clone()));
            change_readme(ui, busy, notice, move |text| Some(model::add_route(text, &label, &chat, &topic)), move || onclose.call(()));
        }
    });
    let unlink = use_callback({
        let topic = id.clone();
        move |c: GroupChoice| {
            let (topic, chat) = (topic.clone(), c.chat_id.clone());
            working.set(Some(chat.clone()));
            change_readme(ui, busy, notice, move |text| model::unlink(text, &topic, &chat), || {});
        }
    });
    let empty = choices.is_empty();
    let unnamed = unnamed().map(|e| format!("Group names unavailable: {e}"));
    rsx! {
        Dialog {
            id: "link-telegram-dialog",
            label: "Link to Telegram",
            crumb: title.clone(),
            title: "Link to Telegram",
            meta: format!("Conversations in a linked group file under {title}."),
            onclose: close,
            action: rsx! {
                Button { label: "Close", id: "link-telegram-close", icon: Icon::Close, variant: Variant::Icon, disabled: busy(), onclick: move |_| close(()) }
            },
            footer: rsx! {
                div { id: "link-telegram-new", class: "flex flex-wrap items-center justify-between gap-x-3 gap-y-2 w-full",
                    div { class: "flex-[1_1_200px] min-w-0 text-faint text-small/[1.45]", "{ask_hint(paired, dm.is_some(), requested)}" }
                    Button {
                        label: "Ask the bot for a group",
                        id: "link-telegram-ask",
                        icon: Icon::Plus,
                        text: "Ask the bot for a group",
                        // The one thing left to do when the bot is in no group.
                        variant: if empty { Variant::Primary } else { Variant::Default },
                        // Only one request at a time: a second one would wait
                        // for a group the user may never choose.
                        disabled: busy() || dm.is_none() || requested,
                        onclick: ask,
                    }
                }
            },
            if let Some(text) = notice.read().clone() {
                Banner { text, tone: Tone::Alert }
            }
            if empty {
                div { id: "link-telegram-empty", class: "flex flex-col items-center gap-2 py-6 px-4 border border-dashed border-line-strong rounded-lg text-center",
                    ChannelGlyph { channel: Channel::Telegram }
                    div { class: "text-ink font-semibold type-ui", "The bot isn't in a group yet" }
                    div { class: "max-w-[340px] text-faint text-small/[1.45]",
                        "Add it to a group in Telegram and send a message there: the group shows up here. Or ask it for a new group."
                    }
                }
            } else {
                div { class: "flex items-baseline justify-between gap-2",
                    h3 { class: "m-0 text-faint type-label uppercase", "Groups the bot is in" }
                    if looking() {
                        span { class: "text-faint text-small", "Looking up names…" }
                    }
                }
                div { id: "link-telegram-groups",
                    Rows {
                        for c in choices {
                            GroupRow { key: "{c.chat_id}", working: busy() && working() == Some(c.chat_id.clone()), choice: c.clone(),
                                busy: busy(), onlink: link, onunlink: unlink }
                        }
                    }
                }
                div { class: "flex flex-col gap-1 text-faint text-small/[1.45]",
                    if let Some(text) = unnamed {
                        span { id: "link-telegram-unnamed", "{text}" }
                    }
                    span { "A group shows up here once the bot has seen a message in it." }
                }
            }
        }
    }
}

/// Link and Unlink are as wide, so the times beside them line up.
const ACTION: &str = "min-w-[72px] justify-center";

/// One group: its name, what it is linked to, and Link, or Unlink when it
/// is linked here.
#[component]
fn GroupRow(choice: GroupChoice, busy: bool, working: bool, onlink: EventHandler<GroupChoice>, onunlink: EventHandler<GroupChoice>) -> Element {
    let name = choice.title().to_string();
    let chat = choice.chat_id.clone();
    let has_sub = choice.here || choice.left || choice.name.is_none() || !choice.elsewhere.is_empty();
    let action = if choice.here {
        let c = choice.clone();
        rsx! {
            Button { id: "link-telegram-unlink{chat}", label: format!("Unlink {name}"), class: ACTION,
                text: if working { "Unlinking…" } else { "Unlink" },
                variant: Variant::Ghost, danger: true, disabled: busy, onclick: move |_| onunlink.call(c.clone()) }
        }
    } else if choice.left {
        rsx! {}
    } else {
        let c = choice.clone();
        rsx! {
            Button { id: "link-telegram-link{chat}", label: format!("Link {name}"), class: ACTION,
                text: if working { "Linking…" } else { "Link" },
                disabled: busy, onclick: move |_| onlink.call(c.clone()) }
        }
    };
    rsx! {
        Row {
            title: name.clone(),
            leading: rsx! { ChannelGlyph { channel: Channel::Telegram } },
            trailing: (!choice.when.is_empty()).then(|| choice.when.clone()),
            // Without a name, what was said there tells the group apart.
            snippet: (choice.name.is_none() && !choice.snippet.is_empty()).then(|| choice.snippet.clone()),
            sub: has_sub.then(|| rsx! {
                if choice.here {
                    SubItem { icon: Icon::Check, text: "Linked here" }
                }
                if !choice.elsewhere.is_empty() {
                    SubItem { icon: Icon::Folder, text: format!("Linked to {}", choice.elsewhere.join(", ")) }
                }
                if choice.left {
                    SubItem { icon: Icon::AlertTriangle, text: "The bot isn't in it any more" }
                }
                if choice.name.is_none() {
                    SubItem { text: choice.chat_id.clone() }
                }
            }),
            action,
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use margin_editor::testing::{attribute, bounds, has, render, tap, text};

    fn link(chat: &str, label: &str) -> TelegramLink {
        TelegramLink { chat_id: chat.into(), label: label.into() }
    }

    fn named(chat: &str, title: &str) -> (String, TelegramChat) {
        (chat.into(), TelegramChat { chat_id: chat.into(), title: Some(title.into()), left: false })
    }

    /// Car links its group and the bot's private chat; Wedding links a
    /// group Osom couldn't name and one the bot hasn't talked in. The bot
    /// talks in three groups, and was removed from a fourth.
    fn space() -> Workspace {
        let topic = |id: &str, title: &str, telegram: Vec<TelegramLink>| TopicView {
            id: id.into(),
            title: title.into(),
            vault_path: format!("{id}/"),
            telegram,
            ..Default::default()
        };
        let group = |chat: &str, label: &str, topics: &[&str], when: &str| TelegramGroupRow {
            chat_id: chat.into(),
            label: label.into(),
            topics: topics.iter().map(|t| t.to_string()).collect(),
            when: when.into(),
            ..Default::default()
        };
        Workspace {
            topics: vec![
                topic("car", "Car", vec![link("-1001", "Telegram · Car"), link("8123", "Telegram · DM")]),
                topic("wedding", "Wedding", vec![link("-1003", "Telegram group"), link("-1006", "Telegram · Hen party")]),
            ],
            telegram_groups: vec![
                group("-1002", "Telegram group", &[], "3 h"),
                group("-1003", "Telegram group", &["wedding"], "Yesterday"),
                group("-1001", "Telegram · Car", &["car"], "24 Nov"),
                group("-1004", "Telegram group", &[], "20 Nov"),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn groups_are_named_by_telegram_with_what_they_are_linked_to() {
        let ws = space();
        let car = ws.find("car").unwrap().telegram.clone();
        let mut names: HashMap<String, TelegramChat> = [named("-1002", "Book club"), named("-1003", "Wedding planning")].into();
        names.insert("-1004".into(), TelegramChat { chat_id: "-1004".into(), title: None, left: true });
        let choice = |chat: &str, name: Option<&str>, here, elsewhere: &[&str], when: &str| GroupChoice {
            chat_id: chat.into(),
            name: name.map(Into::into),
            here,
            elsewhere: elsewhere.iter().map(|t| t.to_string()).collect(),
            when: when.into(),
            ..Default::default()
        };
        assert_eq!(
            group_choices(&ws, "car", &car, &names),
            [
                choice("-1001", Some("Car"), true, &[], "24 Nov"),
                choice("-1002", Some("Book club"), false, &[], "3 h"),
                choice("-1003", Some("Wedding planning"), false, &["Wedding"], "Yesterday"),
                choice("-1006", Some("Hen party"), false, &["Wedding"], ""),
            ],
            "linked here first, then by activity; no private chat, and not the group the bot left"
        );
        let wedding = ws.find("wedding").unwrap().telegram.clone();
        let unnamed = group_choices(&ws, "wedding", &wedding, &HashMap::new());
        assert_eq!(unnamed[0], choice("-1003", None, true, &[], "Yesterday"), "Osom's own label names nothing");
        assert_eq!(unnamed.iter().find(|c| c.chat_id == "-1001").and_then(|c| c.name.as_deref()), Some("Car"));
        names.insert("-1006".into(), TelegramChat { chat_id: "-1006".into(), title: None, left: true });
        let left = group_choices(&ws, "car", &car, &names);
        assert_eq!(left.last().map(|c| (c.chat_id.as_str(), c.left)), Some(("-1006", true)), "a linked group the bot left stays, last");
        assert_eq!(choice("-1002", Some("Book club"), false, &[], "").label(), "Telegram · Book club");
        assert_eq!(choice("-1002", None, false, &[], "").label(), "Telegram group");
    }

    /// The window `width` wide, showing Car with `ws` and Telegram's `names`.
    fn window(width: u32, ws: Workspace, names: Vec<(String, TelegramChat)>) -> DioxusDocument {
        let viewport = Viewport { window_size: (width, 860), ..Default::default() };
        let dom = VirtualDom::new_with_props(Shell, ShellProps { start: Start::new(Some("car"), None, None) });
        let mut doc = DioxusDocument::new(dom, DocumentConfig {
            font_ctx: Some(margin_ui::typefaces::fonts()),
            viewport: Some(viewport),
            ..Default::default()
        });
        doc.initial_build();
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.live.set(None);
            ui.error.set(None);
            ui.ws.set(Some(ws));
            let space = space_key(None);
            learn(&mut NAMES.write(), &space, names.into_iter().map(|(_, c)| c).collect(), dates::now_ms());
        });
        render(&mut doc);
        doc
    }

    #[test]
    fn what_telegram_said_is_kept_for_its_space_and_an_unsure_answer_changes_nothing() {
        let (family, work) = (("gw".to_string(), "family".to_string()), ("gw".to_string(), "work".to_string()));
        let mut names = Remembered::default();
        let left = TelegramChat { chat_id: "-1004".into(), title: None, left: true };
        learn(&mut names, &family, vec![named("-1001", "Car family").1, left.clone()], 1_000);
        assert_eq!(names.get(&family, "-1004"), Some(&left));
        assert_eq!(names.get(&work, "-1004"), None, "another space's bot may still be in it");
        let unsure = TelegramChat { chat_id: "-1001".into(), title: None, left: false };
        let later = 2_000 + crate::remembered::FRESH_MS;
        learn(&mut names, &family, vec![unsure], later);
        assert_eq!(names.get(&family, "-1001").and_then(|c| c.title.as_deref()), Some("Car family"), "Telegram couldn't say: the name stays");
        assert_eq!(names.stale(&family, ["-1001".to_string()], later), ["-1001"], "and is asked about again");
    }

    #[test]
    fn link_to_telegram_shows_only_what_its_own_space_learnt() {
        let mut doc = window(1320, space(), vec![named("-1001", "Car family")]);
        doc.vdom.in_scope(ScopeId::APP, || {
            let work = ("https://gw.example".to_string(), "work".to_string());
            let found = vec![named("-1002", "Work drinks").1, TelegramChat { chat_id: "-1004".into(), title: None, left: true }];
            learn(&mut NAMES.write(), &work, found, dates::now_ms());
        });
        render(&mut doc);
        tap(&mut doc, "topic-telegram");
        tap(&mut doc, "topic-telegram-link");
        let groups = text(&doc, "link-telegram-groups");
        assert!(groups.contains("Car family") && !groups.contains("Work drinks"), "{groups}");
        assert!(groups.contains("-1004"), "a group another space's bot left is still listed: {groups}");
        assert!(!groups.contains("isn't in it any more"), "{groups}");
    }

    #[test]
    fn link_to_telegram_lists_groups_by_name_with_one_action_each() {
        let mut doc = window(1320, space(), vec![named("-1001", "Car family"), named("-1002", "Book club")]);
        tap(&mut doc, "topic-telegram");
        tap(&mut doc, "topic-telegram-link");
        let groups = text(&doc, "link-telegram-groups");
        for name in ["Car family", "Book club", "Hen party", "Linked here", "Linked to Wedding"] {
            assert!(groups.contains(name), "{name} in {groups}");
        }
        assert!(!groups.contains("-1001") && !groups.contains("-1002"), "a named group hides its chat id: {groups}");
        assert!(groups.contains("Telegram group") && groups.contains("-1003"), "an unnamed group shows it: {groups}");
        assert!(groups.find("Car family") < groups.find("Book club"), "the group linked here comes first");
        assert!(has(&doc, "link-telegram-unlink-1001") && !has(&doc, "link-telegram-link-1001"), "linked here: Unlink only");
        assert!(has(&doc, "link-telegram-link-1002") && !has(&doc, "link-telegram-unlink-1002"));
        assert_eq!(attribute(&doc, "link-telegram-link-1002", "aria-label").as_deref(), Some("Link Book club"));
        let new = text(&doc, "link-telegram-new");
        assert!(new.contains("Ask the bot for a group") && new.contains("Pair Osom"), "{new}");
        assert!(attribute(&doc, "link-telegram-ask", "disabled").is_some(), "no bot to ask while unpaired");
        tap(&mut doc, "link-telegram-close");
        assert!(!has(&doc, "link-telegram-dialog"));
    }

    #[test]
    fn link_to_telegram_without_groups_says_how_to_get_one() {
        let car = TopicView { id: "car".into(), title: "Car".into(), vault_path: "car/".into(), ..Default::default() };
        let mut doc = window(1320, Workspace { topics: vec![car], ..Default::default() }, Vec::new());
        tap(&mut doc, "topic-telegram");
        tap(&mut doc, "topic-telegram-link");
        assert!(!has(&doc, "link-telegram-groups"));
        let empty = text(&doc, "link-telegram-empty");
        assert!(empty.contains("The bot isn't in a group yet") && empty.contains("Add it to a group"), "{empty}");
    }

    /// Paint Link to Telegram, on a Mac and on a phone, into
    /// `target/topics-shots` with the other views.
    #[test]
    #[ignore = "writes screenshots"]
    fn topics_shots_link_telegram() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().join("target/topics-shots");
        std::fs::create_dir_all(&dir).unwrap();
        let names = || vec![named("-1001", "Car family"), named("-1002", "Book club"), named("-1003", "Wedding planning")];
        let car = TopicView { id: "car".into(), title: "Car".into(), vault_path: "car/".into(), ..Default::default() };
        let empty = Workspace { topics: vec![car], ..Default::default() };
        for (name, w, ws) in [("link-telegram", 1320, space()), ("link-telegram-phone", 390, space()), ("link-telegram-empty", 1320, empty)] {
            let h = 860;
            let mut doc = window(w, ws, names());
            tap(&mut doc, "topic-telegram");
            tap(&mut doc, "topic-telegram-link");
            doc.inner.borrow_mut().resolve(0.0);
            let pixels = anyrender::render_to_buffer::<anyrender_vello_cpu::VelloCpuImageRenderer, _>(
                |scene| blitz_paint::paint_scene(scene, &mut doc.inner.borrow_mut(), 1.0, w, h, 0, 0),
                w,
                h,
            );
            let path = dir.join(format!("{name}.png"));
            let mut enc = png::Encoder::new(std::fs::File::create(&path).unwrap(), w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&pixels).unwrap();
            println!("{}", path.display());
        }
    }

    #[test]
    fn link_to_telegram_fits_a_phone() {
        let width = 390;
        let mut doc = window(width, space(), vec![named("-1002", "Our book club, the one that meets on Thursdays")]);
        tap(&mut doc, "topic-telegram");
        tap(&mut doc, "topic-telegram-link");
        for id in ["link-telegram-link-1002", "link-telegram-unlink-1001", "link-telegram-ask", "link-telegram-close"] {
            let [x, _, w, h] = bounds(&doc, id);
            assert!(x >= 0.0 && x + w <= f64::from(width), "{id} at {x} + {w} leaves a {width} px screen");
            assert!(h >= 44.0, "{id} is a touch target: {h} px");
        }
    }
}
