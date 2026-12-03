//! The phone's sheet of spaces, from the round button at the top right and
//! from the Topics title: each space with what its agent is at (answering,
//! answered, asking to run a tool), a tick on the one shown, a tap to
//! switch, Manage spaces… for the rest, then the settings
//! (`settings::SettingsSections`).
use super::*;

#[component]
pub(super) fn SpacesSheet() -> Element {
    let ui = use_context::<Ui>();
    let sheets = use_context::<Sheets>();
    let live = ui.live();
    let shown = live.as_ref().map(|l| l.endpoints.space.clone()).unwrap_or_default();
    let spaces: Vec<hub::SpaceInfo> = ui.spaces.read().iter().filter(|s| s.enabled).cloned().collect();
    // How the copy of the space shown stands: synced, edits waiting…
    let state = ConnectionView::of(&ui, live.as_ref()).space_state;
    rsx! {
        Sheet { id: "phone-spaces-sheet", label: "Spaces", title: "Spaces", onclose: move |_| sheets.close(),
            actions: rsx! { BarButton { id: "phone-spaces-done", label: "Done", text: "Done", primary: true, onclick: move |_| sheets.close() } },
            ListSection { footer: "Each space has its own topics, agent and chats.",
                if spaces.is_empty() { ListRow { title: "No spaces found yet." } }
                for s in spaces {
                    {
                        let here = crate::spaces_ui::is_shown(&s, &shown);
                        let key = live.as_ref().map(|l| answers::space_key(&l.endpoints.with_space(&s))).unwrap_or_default();
                        let word = answers::space_word(&ui, &key);
                        let hint = [here.then(|| state.clone()), Some(crate::spaces_ui::space_hint(&s)), word].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                        rsx! { SpaceRow { key: "{s.id}", here, hint, space: s } }
                    }
                }
            }
            ListSection {
                ListRow { id: "phone-spaces-manage", title: "Manage spaces…", tone: Tone::Accent, chevron: false,
                    onclick: move |_| {
                        sheets.close();
                        ui.open_spaces();
                    } }
            }
            settings::SettingsSections {}
        }
    }
}

/// A space: its name, `hint` under it, a tick when it is the one shown.
#[component]
fn SpaceRow(space: hub::SpaceInfo, here: bool, hint: String) -> Element {
    let ui = use_context::<Ui>();
    let sheets = use_context::<Sheets>();
    rsx! {
        ListRow { id: format!("phone-space-{}", space.id), title: space.display_title().to_string(), subtitle: hint, chevron: false, checked: here,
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
