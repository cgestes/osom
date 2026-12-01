//! A new note from Today on a phone: a sheet of the topics to write it in,
//! and a tap opens the note there, full screen.
use super::*;

#[component]
pub(super) fn NoteSheet() -> Element {
    let ui = use_context::<Ui>();
    let mut open = use_context::<Sheets>().note;
    let topics: Vec<TopicView> = ui.ws.read().as_ref().map(|w| w.all().filter(|t| t.id != "people").cloned().collect()).unwrap_or_default();
    rsx! {
        DialogFrame { id: "phone-note-sheet", label: "New note", onclose: move |_| open.set(false),
            NavBar { title: "New note in…",
                leading: rsx! { BarButton { id: "phone-note-cancel", label: "Cancel", text: "Cancel", onclick: move |_| open.set(false) } } }
            div { class: "flex-auto min-h-0 overflow-y-auto pb-10 bg-rail",
                ListSection { footer: "The note opens in its topic, ready to type.",
                    for t in topics {
                        {
                            let id = t.id.clone();
                            rsx! {
                                ListRow { key: "{t.id}", id: topic_dom_id("phone-note-in", &t.id), title: t.title.clone(), chevron: false,
                                    leading: rsx! { Tile { icon: t.icon, hue: t.hue } },
                                    onclick: move |_| {
                                        open.set(false);
                                        ui.new_note(&id);
                                    } }
                            }
                        }
                    }
                }
            }
        }
    }
}
