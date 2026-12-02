//! Settings on a phone, as a sheet over the screen: the space, the gateway
//! and how the app looks. On a Mac, the title bar's status menu holds them.
use super::*;
use crate::connection_settings::{device_noun, gateway_display_host};

#[component]
pub(super) fn SettingsSheet() -> Element {
    let ui = use_context::<Ui>();
    let sheets = use_context::<Sheets>();
    let live = ui.live();
    let paired = live.as_ref().is_some_and(Live::paired);
    let view = ConnectionView::of(&ui, live.as_ref());
    let space = Some(ui.active_space_title()).filter(|t| !t.is_empty()).unwrap_or_else(|| "No space".into());
    let agent = live.as_ref().map(|l| l.endpoints.agent.clone()).filter(|a| !a.is_empty());
    let host = live.as_ref().map(|l| gateway_display_host(&l.endpoints.zeroclaw));
    let then = move |f: fn(Ui)| {
        move |_| {
            sheets.close();
            f(ui);
        }
    };
    rsx! {
        Sheet { id: "phone-settings-sheet", label: "Settings", title: "Settings", onclose: move |_| sheets.close(),
            actions: rsx! { BarButton { id: "phone-settings-done", label: "Done", text: "Done", primary: true, onclick: move |_| sheets.close() } },
            ListSection { title: "Space",
                ListRow { id: "phone-settings-space", title: space, subtitle: agent.map_or_else(|| view.space_state.clone(), |a| format!("{} · @{a}", view.space_state)),
                    leading: rsx! { Tile { icon: Icon::Folder, hue: Hue::Ochre } }, onclick: then(Ui::open_spaces) }
            }
            ListSection { title: "Connection",
                if let Some(reach::Words { headline, hint, fix }) = ui.reach_words().filter(|_| paired) {
                    {
                        let pending = ui.sync.read().pending;
                        let waits = match pending {
                            0 => String::new(),
                            1 => " 1 edit waits to be sent.".into(),
                            n => format!(" {n} edits wait to be sent."),
                        };
                        let checking = (ui.checking)();
                        rsx! {
                            ListRow { id: "phone-reach", title: headline, subtitle: format!("{hint}{waits}"), wrap: true, chevron: false,
                                div { class: "flex flex-wrap gap-2 mt-2.5",
                                    Button { id: "phone-reach-retry", label: "Try now", text: if checking { "Checking…" } else { "Try now" }, variant: Variant::Touch,
                                        disabled: checking, onclick: move |_| ui.check_reach() }
                                    if let Some(fix) = fix {
                                        Button { id: "phone-reach-fix", label: fix.label(), variant: Variant::Touch, onclick: move |_| { sheets.close(); fix.run(ui) } }
                                    }
                                }
                            }
                        }
                    }
                }
                ListRow { id: "phone-settings-gateway", title: "Gateway", trailing: host.unwrap_or_else(|| "Not set".into()), onclick: then(Ui::open_connection) }
                ListRow { title: "Status", trailing: view.summary.clone() }
                if live.is_some() && !paired {
                    ListRow { id: "phone-settings-pair", title: format!("Pair {}…", device_noun()), tone: Tone::Accent, onclick: then(Ui::open_connection) }
                }
                ListRow { id: "phone-settings-refresh", title: "Refresh now", tone: Tone::Accent, chevron: false,
                    onclick: then(Ui::refresh_all) }
            }
            ListSection {
                div { class: "py-2 pl-2 pr-3 [&>div>span]:text-phone [&>div>span]:text-ink", appearance::ThemeSwitch {} }
            }
        }
    }
}
