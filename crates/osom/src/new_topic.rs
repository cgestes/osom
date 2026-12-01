//! The New topic dialog: a folder and README in the space and, when asked,
//! a Telegram group for the topic (`topic_telegram::ask_for_group`).
use super::*;

/// The id a topic named `title` gets inside `parent`; `None` for a name with
/// no letter or digit.
fn topic_id(parent: Option<&str>, title: &str) -> Option<String> {
    let name = model::slug(title);
    (!name.is_empty()).then(|| parent.map_or_else(|| name.clone(), |p| format!("{p}/{name}")))
}

/// Whether `files` already hold topic `id`, as a folder or a page. Case is
/// ignored on both sides: the Mac's copy is a folder on a disk that ignores
/// case, so `Library/` already holds `library/README.md`.
fn topic_taken(files: &[osom_topics::SpaceFile], id: &str) -> bool {
    let id = id.to_lowercase();
    let (folder, page) = (format!("{id}/"), format!("{id}.md"));
    files.iter().any(|f| {
        let name = f.name.to_lowercase();
        name.starts_with(&folder) || name == page
    })
}

/// Write the topic's README. Returns the topic id.
pub(super) async fn create_topic(space: &hub::Space, parent: Option<&str>, title: &str, about: &str) -> Result<String, String> {
    let id = topic_id(parent, title).ok_or("Give the topic a name with a letter or a digit in it.")?;
    let page = format!("{id}/README.md");
    // Reading the new page tells a browser the version it is absent at.
    let (files, existing) = futures_util::future::try_join(space.list(), space.read_optional(&page)).await?;
    // The Mac writes without a version, so this check is all that keeps an
    // existing README from being replaced.
    if existing.is_some() || topic_taken(&files, &id) {
        return Err(format!("The space already has {id}."));
    }
    space.write(&page, &model::topic_readme(title, about), None).await.map_err(|e| e.to_string())?;
    Ok(id)
}

#[component]
pub(super) fn NewTopicDialog() -> Element {
    let ui = use_context::<Ui>();
    let title = use_signal(String::new);
    let about = use_signal(String::new);
    let mut parent = use_signal(|| None::<String>);
    let mut parent_open = use_signal(|| false);
    let mut telegram = use_signal(|| false);
    let busy = use_signal(|| false);
    let mut notice = use_signal(|| None::<String>);

    let live = ui.live();
    let paired = live.as_ref().is_some_and(Live::paired);
    let dm = ui.telegram_dm();
    let folders: Vec<(String, String)> = ui
        .ws
        .read()
        .as_ref()
        .map(|w| w.all().filter(|t| t.vault_path.ends_with('/')).map(|t| (t.id.clone(), t.title.clone())).collect())
        .unwrap_or_default();
    let with_telegram = dm.is_some() && telegram();
    let id = topic_id(parent.read().as_deref(), &title.read());
    let can_create = !busy() && id.is_some() && live.as_ref().is_some_and(|l| l.space.is_some());
    // Leaving mid-save would drop the task that finishes it.
    let close = move |()| {
        if !*busy.peek() {
            ui.close_new_topic();
        }
    };

    let ask = dm.clone().filter(|_| with_telegram);
    let on_create = use_callback(move |()| {
        let Some(space) = ui.live().and_then(|l| l.space) else {
            return notice.set(Some("There is no active space to add the topic to.".into()));
        };
        let (title, about, parent, ask) = (title.peek().trim().to_string(), about.peek().trim().to_string(), parent.peek().clone(), ask.clone());
        let created = async move {
            let id = create_topic(&space, parent.as_deref(), &title, &about).await?;
            // Shown at once, until the window reads the README just written.
            ui.show_topic(new_topic_view(&id, &title));
            let Some(dm) = ask else {
                ui.go(Place::Topic(id));
                return Ok(());
            };
            ask_for_group(ui, &space, &id, &title, &dm).await.map_err(|e| {
                // The topic is there: it opens behind the dialog, where Link Telegram can try again.
                ui.go(Place::Topic(id.clone()));
                format!("Created {id}, but could not ask for its Telegram group: {e}")
            })
        };
        if !*busy.peek() {
            act(busy, notice, created, move || ui.close_new_topic());
        }
    });

    let top = ComboboxItem { value: String::new(), label: "Top level".into(), hint: None, keywords: Vec::new(), id: None };
    let parent_items: Vec<ComboboxItem> = std::iter::once(top)
        .chain(folders.iter().map(|(id, title)| ComboboxItem {
            value: id.clone(),
            label: title.clone(),
            hint: Some(format!("{id}/")),
            keywords: vec![id.clone()],
            id: None,
        }))
        .collect();
    let parent_label = parent
        .read()
        .as_deref()
        .and_then(|p| folders.iter().find(|(id, _)| id == p).map(|(_, t)| t.clone()))
        .unwrap_or_else(|| "Top level".into());
    let picker = rsx! {
        Combobox {
            label: "Parent topic",
            value_label: parent_label.clone(),
            selected: parent.read().clone().unwrap_or_default(),
            items: parent_items,
            open: parent_open(),
            ontoggle: move |open| parent_open.set(open),
            onselect: move |value: String| {
                parent.set((!value.is_empty()).then_some(value));
                parent_open.set(false);
            },
            placeholder: "Search topics…",
            trigger_id: "new-topic-parent",
        }
    };
    let hint = group_hint(paired, ui.telegram_dm().as_ref());
    let mut toggle_telegram = move || {
        if dm.is_some() {
            telegram.set(!telegram());
        }
    };

    // On a phone, a sheet: Cancel and Create in its bar, the fields as rows.
    // Inside pushes the list of topics to pick from, within the sheet.
    if (ui.phone)() && parent_open() {
        let here = parent.read().clone().unwrap_or_default();
        let choices = std::iter::once((String::new(), "Top level".to_string())).chain(folders.iter().cloned());
        return rsx! {
            DialogFrame { id: "new-topic-dialog", label: "New topic", onclose: close,
                margin_ui::NavBar { id: "new-topic-inside", title: "Inside", back_label: "New Topic", onback: move |_| parent_open.set(false) }
                div { class: "flex-auto min-h-0 overflow-y-auto pb-10 bg-rail",
                    margin_ui::ListSection { id: "new-topic-parents",
                        for (value, label) in choices {
                            margin_ui::ListRow { key: "{value}", id: format!("new-topic-parent-{}", if value.is_empty() { "top" } else { value.as_str() }),
                                title: label, subtitle: if value.is_empty() { String::new() } else { format!("{value}/") }, chevron: false,
                                accessory: (value == here).then(|| rsx! { span { class: "flex text-accent [&>svg]:w-5 [&>svg]:h-5", {Icon::Check.svg("")} } }),
                                onclick: move |_| {
                                    parent.set((!value.is_empty()).then(|| value.clone()));
                                    parent_open.set(false);
                                } }
                        }
                    }
                }
            }
        };
    }
    if (ui.phone)() {
        let saved_as = id.as_ref().map(|id| format!("Saved as {id}/README.md")).unwrap_or_default();
        return rsx! {
            DialogFrame { id: "new-topic-dialog", label: "New topic", onclose: close,
                margin_ui::NavBar { title: "New Topic",
                    leading: rsx! { margin_ui::BarButton { id: "new-topic-cancel", label: "Cancel", text: "Cancel", disabled: busy(), onclick: move |_| close(()) } },
                    actions: rsx! { margin_ui::BarButton { id: "new-topic-create", label: "Create topic", text: if busy() { "Creating…" } else { "Create" },
                        primary: true, disabled: !can_create, onclick: move |_| on_create.call(()) } } }
                div { class: "flex-auto min-h-0 overflow-y-auto pb-10 bg-rail",
                    if let Some(text) = notice.read().clone() {
                        div { class: "mx-4 mt-3", Banner { text, tone: Tone::Alert } }
                    }
                    margin_ui::ListSection { footer: saved_as,
                        div { class: "flex items-center min-h-11 px-4 text-phone [&_input]:text-phone [&_.ui-field-ph]:text-phone",
                            TextField { id: "new-topic-title", value: title, placeholder: "Name", onenter: on_create, onescape: close }
                        }
                    }
                    margin_ui::ListSection {
                        margin_ui::ListRow { id: "new-topic-parent", title: "Inside", trailing: parent_label, onclick: move |_| parent_open.set(true) }
                    }
                    margin_ui::ListSection { title: "About",
                        div { class: "px-4 py-3 text-phone [&_textarea]:text-phone [&_textarea]:min-h-20 [&_.ui-field-ph]:text-phone",
                            TextField { value: about, multiline: true, placeholder: "The first lines of its README (optional)", onescape: close }
                        }
                    }
                    margin_ui::ListSection { footer: hint,
                        margin_ui::ListRow { id: "new-topic-telegram", title: "Telegram group", chevron: false,
                            leading: rsx! { margin_ui::Checkbox { checked: with_telegram } }, onclick: move |_| toggle_telegram() }
                    }
                }
            }
        };
    }

    rsx! {
        Dialog {
            id: "new-topic-dialog",
            label: "New topic",
            crumb: ui.active_space_title(),
            title: "New topic",
            meta: "A folder in the space, with a README the agent keeps up to date.",
            onclose: close,
            footer: rsx! {
                span { class: "min-w-0 truncate text-faint font-mono text-small",
                    {id.as_ref().map(|id| format!("{id}/README.md")).unwrap_or_default()}
                }
                div { class: "flex items-center gap-2",
                    Button { label: "Cancel", variant: Variant::Ghost, disabled: busy(), onclick: move |_| close(()) }
                    Button {
                        label: if busy() { "Creating…" } else { "Create topic" },
                        icon: Icon::Plus,
                        text: if busy() { "Creating…" } else { "Create topic" },
                        variant: Variant::Primary,
                        disabled: !can_create,
                        onclick: move |_| on_create.call(()),
                    }
                }
            },
            if let Some(text) = notice.read().clone() {
                Banner { text, tone: Tone::Alert }
            }
            Field {
                id: "new-topic-title",
                value: title,
                placeholder: "Name (e.g. Car, Wedding, Garden)",
                onenter: on_create,
                onescape: close,
            }
            div { class: "flex items-center gap-2",
                span { class: "text-faint", "Inside" }
                {picker}
            }
            Field {
                value: about,
                multiline: true,
                placeholder: "What it's about (optional): the first lines of its README",
                onescape: close,
            }
            div { class: "flex flex-col gap-0.5 pt-1",
                CheckItem {
                    text: "Create a Telegram group for it".to_string(),
                    checked: with_telegram,
                    onclick: move |()| toggle_telegram(),
                }
                div { class: "pl-[25px] text-faint text-small/[1.45]", "{hint}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[&str]) -> Vec<osom_topics::SpaceFile> {
        names.iter().map(|n| osom_topics::SpaceFile { name: n.to_string(), ..Default::default() }).collect()
    }

    #[test]
    fn an_existing_topic_is_taken_whatever_the_case_of_its_parent() {
        let id = topic_id(Some("Library"), "Car").unwrap();
        assert_eq!(id, "Library/car");
        assert!(topic_taken(&files(&["Library/car/README.md"]), &id));
        assert!(topic_taken(&files(&["library/CAR/readme.md"]), &id));
        assert!(topic_taken(&files(&["Library/Car.md"]), &id));
        assert!(!topic_taken(&files(&["Library/cart/README.md", "Library/README.md"]), &id));
    }
}
