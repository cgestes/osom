//! The phone's choice of space, from the Topics title: the spaces, a tick on
//! the one shown, a tap to switch, and Manage spaces… for the rest.
use super::*;

#[component]
pub(super) fn SpacesSheet() -> Element {
    let ui = use_context::<Ui>();
    let mut open = use_context::<Sheets>().spaces;
    let shown = ui.live().map(|l| l.endpoints.space).unwrap_or_default();
    let spaces: Vec<hub::SpaceInfo> = ui.spaces.read().iter().filter(|s| s.enabled).cloned().collect();
    rsx! {
        DialogFrame { id: "phone-spaces-sheet", label: "Spaces", onclose: move |_| open.set(false),
            NavBar { title: "Spaces",
                actions: rsx! { BarButton { id: "phone-spaces-done", label: "Done", text: "Done", primary: true, onclick: move |_| open.set(false) } } }
            div { class: "flex-auto min-h-0 overflow-y-auto pb-10 bg-rail",
                ListSection { footer: "Each space has its own topics, agent and chats.",
                    if spaces.is_empty() { ListRow { title: "No spaces found yet." } }
                    for s in spaces {
                        SpaceRow { key: "{s.id}", here: s.id.eq_ignore_ascii_case(&shown), space: s }
                    }
                }
                ListSection {
                    ListRow { id: "phone-spaces-manage", title: "Manage spaces…", tone: Tone::Accent, chevron: false,
                        onclick: move |_| {
                            open.set(false);
                            ui.open_spaces();
                        } }
                }
            }
        }
    }
}

/// A space: its name, its agent, a tick when it is the one shown.
#[component]
fn SpaceRow(space: hub::SpaceInfo, here: bool) -> Element {
    let ui = use_context::<Ui>();
    let mut open = use_context::<Sheets>().spaces;
    let subtitle = if space.agent.is_empty() { space.id.clone() } else { format!("@{}", space.agent) };
    let tick = here.then(|| rsx! { span { class: "flex text-accent [&>svg]:w-5 [&>svg]:h-5", {Icon::Check.svg("")} } });
    rsx! {
        ListRow { id: format!("phone-space-{}", space.id), title: space.display_title().to_string(), subtitle, chevron: false, accessory: tick,
            leading: rsx! { Tile { icon: Icon::Folder, hue: if here { Hue::Ochre } else { Hue::Slate } } },
            onclick: move |_| {
                open.set(false);
                if !here {
                    margin_runtime::haptic::play(margin_runtime::haptic::Haptic::Selection);
                    ui.switch_space(space.clone());
                }
            } }
    }
}
