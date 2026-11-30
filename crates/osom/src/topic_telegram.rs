//! A topic's Telegram chats: the button in its header whose menu lists them,
//! each with Open in Telegram, Send test and Unlink, and the dialog that
//! links one. A link is a row of the space README's channel map
//! (`osom_topics::routes`). A new group goes through the agent's bot
//! (`osom_topics::telegram`), and `live::link_groups` finishes it.
use super::*;
use margin_ui::{MenuItem, MenuSection, MenuSeparator, Popover};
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

/// Change the space README as `act` runs a job, and reload the space.
fn change_readme(
    ui: Ui,
    busy: Signal<bool>,
    notice: Signal<Option<String>>,
    change: impl FnOnce(&str) -> Option<String> + 'static,
    done: impl FnOnce() + 'static,
) {
    let Some(space) = ui.live().and_then(|l| l.space) else { return };
    act(busy, notice, async move { edit_readme(&space, change).await }, move || {
        ui.reload_space.call(());
        done();
    });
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
    ui.reload_space.call(());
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
pub(super) fn TopicTelegram(id: String, title: String, links: Vec<TelegramLink>, requested: bool) -> Element {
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
    // The focus left the menu, and has not come back to it yet.
    let mut leaving = use_signal(|| false);
    let count = (!links.is_empty()).then(|| links.len().to_string()).or_else(|| requested.then(|| "waiting".to_string()));
    rsx! {
        div {
            class: "relative flex-none",
            onkeydown: move |e| {
                if e.key() == Key::Named(NamedKey::Escape) && *open.peek() {
                    e.stop_propagation();
                    open.set(false);
                }
            },
            Button {
                id: "topic-telegram",
                label: "Telegram chats",
                text: "Telegram",
                icon: Icon::Telegram,
                hint: count,
                tip: telegram_tip(links.len(), requested),
                variant: Variant::Ghost,
                // A phone shows the glyph and the count.
                class: "max-sm:[&_.tool-caption]:hidden max-sm:[&_.ui-btn-hint]:pl-0",
                selected: Some(open()),
                expanded: Some(open()),
                controls: "topic-telegram-menu",
                // Pressing it leaves the focus in the open menu, which it closes.
                keep_focus: true,
                onclick: move |_| {
                    let shown = *open.peek();
                    open.set(!shown);
                },
            }
            if open() {
                // The menu takes the focus, so Escape reaches it wherever the
                // focus was, and keeps it through clicks on its buttons (Blitz
                // drops the focus on a click that lands on no field). The focus
                // leaving it closes it: a press anywhere else, or Tab past its
                // last button. (A fixed backdrop would sit above it on a phone,
                // where the page is a stacking context.)
                div {
                    tabindex: "-1",
                    class: "absolute top-[calc(100%+6px)] right-0 z-[20] outline-none",
                    onmounted: move |e| margin_ui::focus_mounted(&e),
                    onclick: move |e| e.prevent_default(),
                    onfocusin: move |_| leaving.set(false),
                    onfocusout: move |_| {
                        leaving.set(true);
                        // Moving to one of its buttons brings the focus back in at once.
                        spawn(async move {
                            if *leaving.peek() {
                                open.set(false);
                            }
                        });
                    },
                    Popover {
                        id: "topic-telegram-menu",
                        class: "w-[340px] max-w-[calc(100vw-32px)] p-1.5",
                        role: "dialog",
                        label: "Telegram chats",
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
                    }
                }
            }
            if linking() {
                LinkTelegramDialog { id, title, links, requested, onclose: move |()| linking.set(false) }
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
                        onclick: move |_| margin_editor::open_url(&url),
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
                Some(Err(why)) => rsx! {
                    div { id: "topic-telegram-tested-{chat}", role: "alert", class: "mt-1 text-alert text-small/[1.45]", "{why}" }
                },
                None => rsx! {},
            }
        }
    }
}

// The dialog the Link Telegram button opens.
mod link_dialog;
use link_dialog::*;
