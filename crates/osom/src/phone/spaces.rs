//! The phone's choice of space, from the Topics title: the spaces, a tick on
//! the one shown, a tap to switch, and Manage spaces… for the rest.
use super::*;

#[component]
pub(super) fn SpacesSheet() -> Element {
    let ui = use_context::<Ui>();
    let sheets = use_context::<Sheets>();
    let shown = ui.live().map(|l| l.endpoints.space).unwrap_or_default();
    let spaces: Vec<hub::SpaceInfo> = ui.spaces.read().iter().filter(|s| s.enabled).cloned().collect();
    rsx! {
        Sheet { id: "phone-spaces-sheet", label: "Spaces", title: "Spaces", onclose: move |_| sheets.close(),
            actions: rsx! { BarButton { id: "phone-spaces-done", label: "Done", text: "Done", primary: true, onclick: move |_| sheets.close() } },
            ListSection { footer: "Each space has its own topics, agent and chats.",
                if spaces.is_empty() { ListRow { title: "No spaces found yet." } }
                for s in spaces {
                    SpaceRow { key: "{s.id}", here: crate::spaces_ui::is_shown(&s, &shown), space: s }
                }
            }
            ListSection {
                ListRow { id: "phone-spaces-manage", title: "Manage spaces…", tone: Tone::Accent, chevron: false,
                    onclick: move |_| {
                        sheets.close();
                        ui.open_spaces();
                    } }
            }
        }
    }
}

/// A space: its name, its agent, a tick when it is the one shown.
#[component]
fn SpaceRow(space: hub::SpaceInfo, here: bool) -> Element {
    let ui = use_context::<Ui>();
    let sheets = use_context::<Sheets>();
    rsx! {
        ListRow { id: format!("phone-space-{}", space.id), title: space.display_title().to_string(), subtitle: crate::spaces_ui::space_hint(&space), chevron: false, checked: here,
            leading: crate::spaces_ui::space_tile(here),
            onclick: move |_| {
                sheets.close();
                if !here {
                    margin_runtime::haptic::play(margin_runtime::haptic::Haptic::Selection);
                    ui.switch_space(space.clone());
                }
            } }
    }
}
