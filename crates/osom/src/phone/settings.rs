//! Settings on a phone, under the spaces in their sheet (`spaces`): the
//! gateway and how the app looks. On a Mac, the title bar's status menu
//! holds them.
use super::*;
use crate::connection_settings::{device_noun, gateway_display_host};

#[component]
pub(super) fn SettingsSections() -> Element {
    let ui = use_context::<Ui>();
    let sheets = use_context::<Sheets>();
    let live = ui.live();
    let paired = live.as_ref().is_some_and(Live::paired);
    let view = ConnectionView::of(&ui, live.as_ref());
    let host = live.as_ref().map(|l| gateway_display_host(&l.endpoints.zeroclaw));
    let then = move |f: fn(Ui)| {
        move |_| {
            sheets.close();
            f(ui);
        }
    };
    rsx! {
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
