//! A new note from Today on a phone: a sheet of the topics to write it in,
//! and a tap opens the note there, full screen.
use super::*;

#[component]
pub(super) fn NoteSheet() -> Element {
    let ui = use_context::<Ui>();
    let mut open = use_context::<Sheets>().note;
    // Each topic's id, title and tile: a row needs no more of it.
    let topics: Vec<(String, String, Icon, Hue)> = ui
        .ws
        .read()
        .as_ref()
        .map(|w| w.all().filter(|t| t.id != "people").map(|t| (t.id.clone(), t.title.clone(), t.icon, t.hue)).collect())
        .unwrap_or_default();
    rsx! {
        Sheet { id: "phone-note-sheet", label: "New note", title: "New note in…", onclose: move |_| open.set(false),
            leading: rsx! { BarButton { id: "phone-note-cancel", label: "Cancel", text: "Cancel", onclick: move |_| open.set(false) } },
            ListSection { footer: "The note opens in its topic, ready to type.",
                for (id, title, icon, hue) in topics {
                    ListRow { key: "{id}", id: topic_dom_id("phone-note-in", &id), title, chevron: false,
                        leading: rsx! { Tile { icon, hue } },
                        onclick: move |_| {
                            open.set(false);
                            ui.new_note(&id);
                        } }
                }
            }
        }
    }
}
