//! A topic's Telegram chats: the row under its header that lists them, with
//! Unlink, and the dialog that links one. A link is a row of the space
//! README's channel map (`osom_topics::routes`). A new group goes through
//! the agent's bot (`osom_topics::telegram`), and `live::link_groups`
//! finishes it.
use super::*;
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

/// Under a topic's header: its Telegram chats, each with Unlink, a pending
/// group request, and Link Telegram.
#[component]
pub(super) fn TopicTelegram(id: String, title: String, links: Vec<TelegramLink>, requested: bool) -> Element {
    let ui = use_context::<Ui>();
    let busy = use_signal(|| false);
    let notice = use_signal(|| None::<String>);
    let mut linking = use_signal(|| false);
    rsx! {
        div { id: "topic-telegram", class: "flex flex-wrap items-center gap-2 mb-3",
            ChannelGlyph { channel: Channel::Telegram }
            for link in links.iter() {
                Tag { key: "{link.chat_id}", label: link.label.clone(), tip: link.chat_id.clone(),
                    action: rsx! {
                        Button {
                            label: format!("Unlink {}", link.label),
                            text: "Unlink",
                            variant: Variant::Ghost,
                            disabled: busy(),
                            onclick: {
                                let (id, chat) = (id.clone(), link.chat_id.clone());
                                move |_| {
                                    let (id, chat) = (id.clone(), chat.clone());
                                    change_readme(ui, busy, notice, move |text| model::unlink(text, &id, &chat), || {});
                                }
                            },
                        }
                    },
                }
            }
            if requested {
                span { class: "text-faint", "Waiting for the group you choose in Telegram" }
                Button {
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
            } else if links.is_empty() {
                span { class: "text-faint", "No Telegram chat" }
            }
            Button {
                label: "Link Telegram…",
                id: "topic-telegram-link",
                icon: Icon::Plus,
                text: "Link Telegram…",
                variant: Variant::Ghost,
                disabled: busy(),
                onclick: move |_| linking.set(true),
            }
        }
        if let Some(text) = notice.read().clone() {
            div { class: "mb-3", Banner { text, tone: Tone::Alert } }
        }
        if linking() {
            LinkTelegramDialog { id, title, links, requested, onclose: move |()| linking.set(false) }
        }
    }
}

// The dialog the Link Telegram button opens.
mod link_dialog;
use link_dialog::*;
