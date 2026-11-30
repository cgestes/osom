use super::*;
use hub::UpdateSpaceRequest;

#[derive(Clone, Copy)]
enum Change {
    Save,
    Archive,
    Restore,
}

#[component]
pub(super) fn SpaceDetails(
    space: SpaceInfo,
    mut busy: Signal<bool>,
    onupdated: EventHandler<SpaceInfo>,
    onback: EventHandler<Option<String>>,
) -> Element {
    let ui = use_context::<Ui>();
    let mut expanded = use_signal(|| !space.enabled);
    let mut confirming = use_signal(|| false);
    let mut title = use_signal(|| space.display_title().to_owned());
    let mut review = use_signal(|| space.review_agent.clone().unwrap_or_default());
    let mut message = use_signal(|| None::<(String, Tone)>);
    let can_archive = ui
        .spaces
        .read()
        .iter()
        .any(|s| s.enabled && s.id != space.id);
    let cancel = use_callback({
        let space = space.clone();
        move |()| {
            if !*busy.peek() {
                title.set(space.display_title().to_owned());
                review.set(space.review_agent.clone().unwrap_or_default());
                confirming.set(false);
                expanded.set(false);
            }
        }
    });
    let original = space.clone();
    let change = use_callback(move |change: Change| {
        if *busy.peek() {
            return;
        }
        let Some(live) = ui.live() else { return };
        let title_value = title.peek().trim().to_owned();
        let review_value = review.peek().trim().to_owned();
        let update = match change {
            Change::Save if title_value.is_empty() => return,
            Change::Save => UpdateSpaceRequest {
                title: (title_value != original.display_title()).then_some(title_value),
                review_agent: (review_value != original.review_agent.as_deref().unwrap_or(""))
                    .then_some(review_value),
                ..Default::default()
            },
            Change::Restore => UpdateSpaceRequest {
                enabled: Some(true),
                ..Default::default()
            },
            Change::Archive if !can_archive => return,
            Change::Archive => Default::default(),
        };
        if matches!(change, Change::Save) && update.title.is_none() && update.review_agent.is_none()
        {
            return;
        }
        let name = original.display_title().to_owned();
        let id = original.id.clone();
        busy.set(true);
        message.set(None);
        spawn(async move {
            let result = match change {
                Change::Archive => live.zc.archive_space(&id).await.map(|_| None),
                _ => live.zc.update_space(&id, &update).await.map(Some),
            };
            busy.set(false);
            match result {
                Ok(Some(updated)) => {
                    title.set(updated.display_title().to_owned());
                    review.set(updated.review_agent.clone().unwrap_or_default());
                    message.set(Some(("Space details saved.".into(), Tone::Ok)));
                    ui.refresh_spaces();
                    onupdated.call(updated);
                }
                Ok(None) => {
                    let next = ui
                        .spaces
                        .peek()
                        .iter()
                        .find(|s| s.enabled && s.id != id)
                        .cloned();
                    if ui.live().is_some_and(|l| l.endpoints.space == id)
                        && let Some(next) = next
                    {
                        ui.switch_space_inner(next, false);
                    }
                    ui.refresh_spaces();
                    onback.call(Some(format!(
                        "Archived {name}. You can restore it from Archived spaces."
                    )));
                }
                Err(err) => message.set(Some((err, Tone::Alert))),
            }
        });
    });
    let changed = title.read().trim() != space.display_title()
        || review.read().trim() != space.review_agent.as_deref().unwrap_or("");
    rsx! {
        section { class: "min-w-0 py-2",
            Button {
                id: "space-details-toggle", label: "Space details", text: "Space details", icon: Icon::ChevronDown, hint: if space.enabled { "Name and archive" } else { "Archived" },
                class: "w-full min-h-11 justify-start [&_.ui-btn-hint]:font-sans [&[aria-expanded=false]_.tool-icon]:-rotate-90",
                expanded: Some(expanded()), variant: Variant::Ghost,
                onclick: move |_| { expanded.toggle(); confirming.set(false); },
            }
            if expanded() {
                div { class: "pt-3 pb-4 flex flex-col gap-4",
                    div { class: "flex flex-col sm:flex-row gap-3",
                        div { class: "min-w-0 flex-1 flex flex-col gap-1.5",
                            label { r#for: "space-edit-title", class: "type-control text-ink", "Space name" }
                            div { class: SETTINGS_FIELD,
                                TextField { id: "space-edit-title", value: title, placeholder: "Space name", onenter: move |_| change.call(Change::Save), onescape: cancel }
                            }
                        }
                        div { class: "min-w-0 flex-1 flex flex-col gap-1.5",
                            label { r#for: "space-edit-review", class: "type-control text-ink", "Review agent" }
                            div { class: SETTINGS_FIELD,
                                TextField { id: "space-edit-review", value: review, placeholder: "Default review agent", onenter: move |_| change.call(Change::Save), onescape: cancel }
                            }
                        }
                    }
                    div { class: "flex flex-wrap gap-x-4 gap-y-1 type-hint text-muted",
                        span { class: "min-w-0 break-all", "Space ID · " code { "{space.id}" } }
                        span { class: "min-w-0 break-all", "Agent · " code { "@{space.agent}" } }
                    }
                    div { class: "flex",
                        Button { label: "Save space details", text: "Save changes", variant: Variant::Default, class: "min-h-9",
                            disabled: busy() || !changed || title.read().trim().is_empty(), onclick: move |_| change.call(Change::Save) }
                    }
                    if let Some((text, tone)) = message() { Banner { text, tone } }
                    div { class: "pt-3 border-0 border-t border-solid border-line flex flex-col items-start gap-2",
                        if !space.enabled {
                            div { class: PAGE_META, "This space is archived. Restore it to open it and manage its connections." }
                            Button { label: "Restore space", text: "Restore space", disabled: busy(), onclick: move |_| change.call(Change::Restore) }
                        } else if confirming() {
                            div { class: "text-[13px]", "Archive {space.display_title()}? Its repository stays on the gateway. You can restore it from Archived spaces." }
                            div { class: "flex flex-wrap gap-2",
                                Button { label: "Keep space", text: "Keep space", disabled: busy(), onclick: move |_| confirming.set(false) }
                                Button { label: "Confirm archive", text: "Archive space", danger: true, disabled: busy() || !can_archive, onclick: move |_| change.call(Change::Archive) }
                            }
                        } else {
                            Button { label: "Archive space", text: "Archive space…", icon: Icon::Trash, variant: Variant::Ghost,
                                disabled: busy() || !can_archive, onclick: move |_| confirming.set(true) }
                            if !can_archive { div { class: PAGE_META, "Keep one active space. Create or restore another to archive this one." } }
                        }
                    }
                }
            }
        }
    }
}
