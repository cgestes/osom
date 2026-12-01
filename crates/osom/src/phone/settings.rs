//! Settings on a phone, as a sheet over the screen: the space, the gateway
//! and how the app looks. On a Mac, the title bar's status menu holds them.
use super::*;
use crate::connection_settings::gateway_display_host;

#[component]
pub(super) fn SettingsSheet() -> Element {
    let mut ui = use_context::<Ui>();
    let live = ui.live();
    let sync = ui.sync.read().clone();
    let paired = live.as_ref().is_some_and(Live::paired);
    let has_space = live.as_ref().is_some_and(|l| l.space.is_some() && !l.endpoints.space.is_empty());
    let view = ConnectionView::build(live.is_some(), has_space, paired, &sync);
    let space = Some(ui.active_space_title()).filter(|t| !t.is_empty()).unwrap_or_else(|| "No space".into());
    let agent = live.as_ref().map(|l| l.endpoints.agent.clone()).filter(|a| !a.is_empty());
    let host = live.as_ref().map(|l| gateway_display_host(&l.endpoints.zeroclaw));
    let then = move |f: fn(Ui)| {
        move |_| {
            ui.settings_open.set(false);
            f(ui);
        }
    };
    rsx! {
        DialogFrame { id: "phone-settings-sheet", label: "Settings", onclose: move |_| ui.settings_open.set(false),
            NavBar { title: "Settings",
                actions: rsx! { BarButton { id: "phone-settings-done", label: "Done", text: "Done", primary: true, onclick: move |_| ui.settings_open.set(false) } } }
            div { class: "flex-auto min-h-0 overflow-y-auto pb-10 bg-rail",
                ListSection { title: "Space",
                    ListRow { id: "phone-settings-space", title: space, subtitle: agent.map_or_else(|| view.space_state.clone(), |a| format!("{} · @{a}", view.space_state)),
                        leading: rsx! { Tile { icon: Icon::Folder, hue: Hue::Ochre } }, onclick: then(Ui::open_spaces) }
                }
                ListSection { title: "Connection",
                    ListRow { id: "phone-settings-gateway", title: "Gateway", trailing: host.unwrap_or_else(|| "Not set".into()), onclick: then(Ui::open_connection) }
                    ListRow { title: "Status", trailing: view.summary.clone() }
                    if live.is_some() && !paired {
                        ListRow { title: "Pair this iPhone…", tone: Tone::Accent, onclick: then(Ui::open_connection) }
                    }
                    ListRow { id: "phone-settings-refresh", title: "Refresh now", tone: Tone::Accent, chevron: false,
                        onclick: then(|ui| {
                            ui.refresh.call(());
                            ui.refresh_spaces();
                            ui.refresh_agent_model();
                        }) }
                }
                ListSection {
                    div { class: "py-2 pl-2 pr-3 [&_.ui-segment]:h-8 [&_.ui-segment]:px-3 [&_.ui-segment]:!text-body [&>div>span]:text-phone [&>div>span]:text-ink", appearance::ThemeSwitch {} }
                }
            }
        }
    }
}
