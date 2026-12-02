//! A topic's Telegram chats: the button in its header whose menu lists them,
//! each with Open in Telegram, Send test and Unlink, and the dialog that
//! links one. A link is a row of the space README's channel map
//! (`osom_topics::routes`). A new group goes through the agent's bot
//! (`osom_topics::telegram`), and `live::link_groups` finishes it. Under
//! **Reminders go to**, the menu picks the chat the topic's reminders are
//! sent to: Automatic, or a chat of its own, a row of the README's
//! "Reminders → chat" table (`osom_topics::delivery`).
use super::*;
use margin_ui::{Align, MenuButton, MenuItem, MenuSection, MenuSeparator};
use std::future::Future;

/// A message for the agent in a topic's chat. The chat panel sends it once
/// it shows that chat, so the turn belongs to the window, not to the dialog
/// that asked.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct QueuedAsk {
    pub session: String,
    pub text: String,
}

/// Change the space README and save it on the version read; `edit` returns
/// `None` when there is nothing to change.
async fn edit_readme(space: &hub::Space, edit: impl FnOnce(&str) -> Option<String>) -> Result<(), String> {
    let page = space.read_optional("README.md").await?;
    let (text, etag) = page.map(|p| (p.text, p.etag)).unwrap_or_default();
    if let Some(changed) = edit(&text) {
        space.write("README.md", &changed, etag.as_deref()).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Run `job` for a dialog or row: `busy` while it runs, then `done`, or its
/// error in `notice`.
pub(super) fn act(
    mut busy: Signal<bool>,
    mut notice: Signal<Option<String>>,
    job: impl Future<Output = Result<(), String>> + 'static,
    done: impl FnOnce() + 'static,
) {
    busy.set(true);
    notice.set(None);
    spawn(async move {
        let result = job.await;
        busy.set(false);
        match result {
            Ok(()) => done(),
            Err(e) => notice.set(Some(e)),
        }
    });
}

/// Change the space README as `act` runs a job. The window rereads the
/// README once it is saved.
pub(crate) fn change_readme(
    ui: Ui,
    busy: Signal<bool>,
    notice: Signal<Option<String>>,
    change: impl FnOnce(&str) -> Option<String> + 'static,
    done: impl FnOnce() + 'static,
) {
    let Some(space) = ui.live().and_then(|l| l.space) else { return };
    act(busy, notice, async move { edit_readme(&space, change).await }, done);
}

/// Ask the agent for a Telegram group for topic `id`, titled `title`: a
/// request row in the channel map, then the ask in the topic's chat, which
/// the window opens.
pub(super) async fn ask_for_group(mut ui: Ui, space: &hub::Space, id: &str, title: &str, dm: &model::TelegramDm) -> Result<(), String> {
    let session = model::chat_session(id);
    if ui.chat.peek().session == session && ui.pending.peek().is_some() {
        return Err("The agent is still answering in this topic's chat. Try again once it's done.".into());
    }
    let request = model::request_id(dates::now_ms());
    edit_readme(space, |text| Some(model::request_group(text, id, dates::now(), &dm.channel, request))).await?;
    let text = model::group_ask(title, &format!("{id}/README.md"), dm, request);
    ui.queued_ask.set(Some(QueuedAsk { session, text }));
    // The agent may ask before it runs the bot's tool.
    ui.chat_open.set(true);
    ui.chat_scope.set(ChatScope::Context);
    let place = Place::Topic(id.to_string());
    if *ui.place.peek() != place {
        ui.go(place);
    }
    Ok(())
}

/// The hint under the option to ask the bot for a group.
pub(super) fn group_hint(paired: bool, dm: Option<&model::TelegramDm>) -> &'static str {
    match dm {
        Some(_) => "The bot sends you a button in Telegram that creates the group, or picks one of yours, with the bot as an admin and Topics on. Osom links it to this topic once you've chosen it.",
        None if paired => "Message the agent's Telegram bot once, so it knows where to send you the button.",
        None => "Pair Osom with ZeroClaw to ask its bot for a group.",
    }
}

/// What a test message to a chat came to: the bot that posted it
/// (`@family_bot`), or why none could.
type Tested = Result<String, String>;

/// The tip of a topic's Telegram button.
fn telegram_tip(links: usize, requested: bool) -> String {
    let linked = match links {
        0 => "No Telegram chat linked to this topic".to_string(),
        1 => "1 Telegram chat linked to this topic".to_string(),
        n => format!("{n} Telegram chats linked to this topic"),
    };
    if requested { format!("{linked}, waiting for the group you choose in Telegram") } else { linked }
}

/// In a topic's header: a Telegram button with the number of chats linked
/// to the topic. Its menu lists them, each with Open in Telegram, Send test
/// and Unlink, then a pending group request with Cancel, and Link Telegram….
#[component]
pub(super) fn TopicTelegram(
    id: String,
    title: String,
    links: Vec<TelegramLink>,
    requested: bool,
    #[props(default)] reminders: Option<ReminderChats>,
    /// The space's chats its reminders can go to.
    #[props(default)] choices: Vec<model::ChatChoice>,
    /// On a phone, one of the topic's action tiles.
    #[props(default)] tile: bool,
) -> Element {
    let ui = use_context::<Ui>();
    let busy = use_signal(|| false);
    let notice = use_signal(|| None::<String>);
    let mut linking = use_signal(|| false);
    let mut open = use_signal(|| false);
    // The chat a test message is on its way to, and how each test went.
    let mut testing = use_signal(|| None::<String>);
    let mut tested = use_signal(HashMap::<String, Tested>::new);
    let test = use_callback({
        let title = title.clone();
        move |chat: String| {
            if testing.peek().is_some() {
                return;
            }
            let Some(live) = ui.live() else {
                tested.write().insert(chat, Err("Connect Osom to the gateway to send a test message.".into()));
                return;
            };
            let topic = title.clone();
            testing.set(Some(chat.clone()));
            tested.write().remove(&chat);
            spawn(async move {
                let result = live.zc.test_telegram_chat(&live.endpoints.space, &chat, &topic).await;
                tested.write().insert(chat, result);
                testing.set(None);
            });
        }
    });
    let count = (!links.is_empty()).then(|| links.len().to_string()).or_else(|| requested.then(|| "waiting".to_string()));
    // On a phone, one of the topic's action tiles.
    let trigger = if tile {
        rsx! {
            margin_ui::ActionTile { id: "topic-telegram", icon: Icon::Telegram,
                label: count.as_ref().map_or_else(|| "Telegram".to_string(), |n| format!("Telegram · {n}")),
                onclick: move |_| open.toggle() }
        }
    } else {
        rsx! {
            Button {
                id: "topic-telegram",
                label: "Telegram chats",
                text: "Telegram",
                icon: Icon::Telegram,
                hint: count,
                tip: telegram_tip(links.len(), requested),
                variant: Variant::Ghost,
                // A phone-width window shows the glyph and the count.
                class: "phone:[&_.tool-caption]:hidden phone:[&_.ui-btn-hint]:pl-0",
                selected: Some(open()),
                expanded: Some(open()),
                controls: "topic-telegram-menu",
                onclick: move |_| open.toggle(),
            }
        }
    };
    rsx! {
        MenuButton {
            open,
            id: "topic-telegram-menu",
            width: 340.0,
            align: Align::End,
            class: "p-1.5",
            role: "dialog",
            label: "Telegram chats",
            trigger,
            MenuSection { label: "Telegram chats" }
            div { class: "flex flex-col px-2 pb-1",
                Rows {
                    for link in links.iter() {
                        TelegramChatRow {
                            key: "{link.chat_id}",
                            link: link.clone(),
                            testing: testing().is_some(),
                            sending: testing().as_deref() == Some(link.chat_id.as_str()),
                            tested: tested.read().get(&link.chat_id).cloned(),
                            busy: busy(),
                            ontest: move |chat| test.call(chat),
                            onunlink: {
                                let id = id.clone();
                                move |chat: String| {
                                    let id = id.clone();
                                    change_readme(ui, busy, notice, move |text| model::unlink(text, &id, &chat), || {});
                                }
                            },
                        }
                    }
                    if requested {
                        Row { title: "Waiting for the group you choose in Telegram",
                            snippet: "The bot sent you a button in Telegram.".to_string(),
                            div { class: "flex mt-1",
                                Button {
                                    id: "topic-telegram-cancel",
                                    label: "Cancel the group request",
                                    text: "Cancel",
                                    variant: Variant::Ghost,
                                    disabled: busy(),
                                    onclick: {
                                        let id = id.clone();
                                        move |_| {
                                            let id = id.clone();
                                            change_readme(ui, busy, notice, move |text| model::cancel_request(text, &id), || {});
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
                if links.is_empty() && !requested {
                    div { class: "py-1.5 text-faint text-small", "No Telegram chat yet. A linked chat's conversations are filed under this topic." }
                }
                if let Some(text) = notice.read().clone() {
                    div { class: "mt-1.5", Banner { text, tone: Tone::Alert } }
                }
            }
            MenuSeparator {}
            MenuItem {
                id: "topic-telegram-link",
                label: "Link Telegram…",
                icon: Icon::Plus,
                disabled: busy(),
                onclick: move |_| {
                    open.set(false);
                    linking.set(true);
                },
            }
            if let Some(reminders) = reminders {
                MenuSeparator {}
                RemindersTo { reminders, choices, busy: busy(),
                    onchoose: {
                        let topic = id.clone();
                        move |to: Option<model::ChatChoice>| {
                            let topic = topic.clone();
                            change_readme(ui, busy, notice, move |text| {
                                model::set_reminder_chat(text, &topic, to.as_ref().map(|c| (c.label.as_str(), c.chat.as_str())))
                            }, || {});
                        }
                    },
                }
            }
        }
        if linking() {
            LinkTelegramDialog { id, title, links, requested, onclose: move |()| linking.set(false) }
        }
    }
}

/// The chat a topic's reminders go to, in its Telegram menu: Automatic (its
/// linked chat, a parent's, or the space's default), or one of the chats
/// it can choose. The chosen one has a check.
#[component]
fn RemindersTo(
    reminders: ReminderChats,
    choices: Vec<model::ChatChoice>,
    busy: bool,
    /// The chat chosen; `None` for Automatic.
    onchoose: EventHandler<Option<model::ChatChoice>>,
) -> Element {
    let automatic = reminders.chosen.is_none();
    let mark = |chosen: bool| chosen.then_some(Icon::Check);
    rsx! {
        MenuSection { label: "Reminders go to" }
        div { id: "topic-reminders-to", role: "listbox", aria_label: "Where this topic's reminders go",
            MenuItem { id: "topic-reminders-automatic", label: format!("Automatic · {}", reminders.automatic),
                icon: mark(automatic), option: true, selected: automatic, disabled: busy,
                onclick: move |_| if !automatic { onchoose.call(None) } }
            for choice in choices {
                {
                    let chosen = reminders.chosen.as_deref() == Some(choice.chat.as_str());
                    // An id has no space: the DM's is `dm`.
                    let id = if choice.chat == model::DM { "dm".to_owned() } else { choice.chat.clone() };
                    rsx! {
                        MenuItem { key: "{choice.chat}", id: format!("topic-reminders-{id}"), label: choice.label.clone(),
                            icon: mark(chosen), option: true, selected: chosen, disabled: busy,
                            onclick: move |_| if !chosen { onchoose.call(Some(choice.clone())) } }
                    }
                }
            }
        }
    }
}

/// One chat in a topic's Telegram menu: its name and id, Open in Telegram
/// (a supergroup's General topic; a basic group has no link), Send test and
/// Unlink, then how the last test went.
#[component]
fn TelegramChatRow(
    link: TelegramLink,
    /// A test message is on its way, to this chat or another.
    testing: bool,
    /// It is on its way to this chat.
    sending: bool,
    tested: Option<Tested>,
    busy: bool,
    ontest: EventHandler<String>,
    onunlink: EventHandler<String>,
) -> Element {
    let ui = use_context::<Ui>();
    let chat = link.chat_id.clone();
    let url = model::group_link(&chat, None);
    rsx! {
        Row {
            title: link.label.clone(),
            sub: rsx! {
                SubItem { text: chat.clone() }
                if url.is_none() {
                    SubItem { text: if chat.starts_with('-') { "basic group: no link to open" } else { "private chat" } }
                }
            },
            div { class: "flex flex-wrap gap-1 mt-1",
                if let Some(url) = url {
                    Button {
                        id: format!("topic-telegram-open-{chat}"),
                        label: format!("Open {} in Telegram", link.label),
                        text: "Open",
                        icon: Icon::Open,
                        tip: url.clone(),
                        variant: Variant::Ghost,
                        onclick: move |_| margin_runtime::open_url(&url),
                    }
                }
                Button {
                    id: format!("topic-telegram-test-{chat}"),
                    label: format!("Send a test message to {}", link.label),
                    text: if sending { "Sending…" } else { "Send test" },
                    icon: Icon::Send,
                    tip: "The bot posts a short message there".to_string(),
                    variant: Variant::Ghost,
                    disabled: testing,
                    onclick: {
                        let chat = chat.clone();
                        move |_| ontest.call(chat.clone())
                    },
                }
                Button {
                    id: format!("topic-telegram-unlink-{chat}"),
                    label: format!("Unlink {}", link.label),
                    text: "Unlink",
                    variant: Variant::Ghost,
                    danger: true,
                    disabled: busy,
                    onclick: {
                        let chat = chat.clone();
                        move |_| onunlink.call(chat.clone())
                    },
                }
            }
            match tested {
                Some(Ok(bot)) => rsx! {
                    div { id: "topic-telegram-tested-{chat}", role: "status", class: "mt-1 text-ok text-small/[1.45]", "Sent by {bot}. Look for it in Telegram." }
                },
                Some(Err(why)) => {
                    let why = if ui.gateway_down() { "Not sent: the gateway can't be reached.".into() } else { why };
                    rsx! { div { id: "topic-telegram-tested-{chat}", role: "alert", class: "mt-1 text-alert text-small/[1.45]", "{why}" } }
                }
                None => rsx! {},
            }
        }
    }
}

// The dialog the Link Telegram button opens.
mod link_dialog;
use link_dialog::*;
