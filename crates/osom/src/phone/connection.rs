//! Connection on a phone: a sheet of inset grouped rows (the gateway in use
//! and what to do with it, the tailnet's gateways, those used before), and
//! the first-run screen. The Mac's dialog draws the same `ConnectionData`
//! (`connection_settings/desk.rs`).
use super::*;
use crate::connection_settings::{
    CheckedList, ConnectionActions, ConnectionBody, ConnectionData, GatewayCard, Link, MORE_COMING, RowAction, TailnetList,
    TailnetRow, UsedGateway, use_verb,
};

/// Connection over the screen, Done in its bar.
#[component]
pub(crate) fn ConnectionSheet() -> Element {
    let ui = use_context::<Ui>();
    let onclose = use_callback(move |()| ui.close_connection());
    rsx! {
        Sheet { id: "osom-connection-dialog", label: "Connection settings", title: "Connection", onclose,
            actions: rsx! { BarButton { id: "osom-connection-done", label: "Done", text: "Done", primary: true, onclick: onclose } },
            ConnectionBody { onclose }
        }
    }
}

/// The screen a device opens on before it has a gateway: its title, what
/// to do, then the rows.
#[cfg(not(target_arch = "wasm32"))]
#[component]
pub(crate) fn ConnectionSetup() -> Element {
    rsx! {
        div { id: "osom-connection-onboarding", class: "flex flex-col",
            LargeTitle { eyebrow: "First-time setup", title: "Connect" }
            p { class: "m-0 px-5 text-heading text-muted", "{crate::connection_settings::SETUP_HINT}" }
            ConnectionBody { onclose: |_| {} }
        }
    }
}

/// The settings as grouped lists; what is not a list sits inset beside them.
#[component]
pub(crate) fn PhoneConnection(data: ConnectionData, actions: ConnectionActions, pairing: Option<Element>, manual: Element) -> Element {
    const INSET: &str = "mx-4 mt-4";
    rsx! {
        if let Some((text, tone)) = data.notice {
            div { class: INSET, Banner { text, tone } }
        }
        Gateway { card: data.gateway, actions }
        if let Some(pairing) = pairing {
            div { class: INSET, {pairing} }
        }
        Tailnet { list: data.tailnet, actions }
        if !data.used_before.is_empty() {
            UsedBefore { rows: data.used_before, actions }
        }
        div { class: INSET, {manual} }
    }
}

/// The gateway as a row, then a row for each thing to do with it.
#[component]
fn Gateway(card: GatewayCard, actions: ConnectionActions) -> Element {
    let mut confirming = use_signal(|| false);
    let mut copied = use_signal(|| false);
    let paired = card.link == Link::Paired;
    let detail = card.spaces.as_ref().map_or_else(|| card.line.clone(), |spaces| format!("{} · {spaces}", card.line));
    let (test_url, copy_url) = (card.url.clone(), card.url.clone());
    let checking = card.checking;
    rsx! {
        ListSection { title: "Gateway", footer: card.reachable.clone().unwrap_or_default(),
            ListRow { id: "osom-gateway-row", title: card.name.clone(), subtitle: detail, trailing: card.link.label(), wrap: card.link == Link::NotSet }
            if card.link != Link::NotSet {
                ListRow { id: "osom-connection-test", title: if checking { "Checking…" } else { "Test connection" }, tone: Tone::Accent, chevron: false,
                    onclick: move |_| if !checking { actions.test.call(test_url.clone()) } }
                if card.copyable() {
                    ListRow { id: "osom-connection-copy", title: if copied() { "Copied" } else { "Copy address" }, tone: Tone::Accent, chevron: false,
                        onclick: move |_| {
                            if actions.copy.call(copy_url.clone()) {
                                copied.set(true);
                            }
                        } }
                }
                if paired && !confirming() {
                    ListRow { id: "osom-connection-signout", title: GatewayCard::unpair_label(), tone: Tone::Alert, chevron: false, onclick: move |_| confirming.set(true) }
                }
            }
        }
        if paired && confirming() {
            div { class: "mx-4 mt-2",
                Banner {
                    text: card.unpair_question(),
                    tone: Tone::Warn,
                    actions: rsx! {
                        Button { id: "osom-connection-signout-confirm".to_string(), label: GatewayCard::unpair_label(), text: "Unpair", danger: true,
                            onclick: move |_| { confirming.set(false); actions.unpair.call(()); } }
                        Button { label: "Keep pairing", variant: Variant::Ghost, onclick: move |_| confirming.set(false) }
                    },
                }
            }
        }
        if let Some(why) = card.error {
            div { role: "alert", class: "mx-8 mt-1.5 text-body text-alert", "{why}" }
        }
    }
}

/// The tailnet's gateways as rows, Rescan in the section's header.
#[component]
fn Tailnet(list: TailnetList, actions: ConnectionActions) -> Element {
    let TailnetList { searching, note, rows, more_coming, checked, .. } = list;
    rsx! {
        ListSection { title: TailnetList::TITLE, action_label: if searching { "Scanning…" } else { "Rescan" }, action_id: "osom-find-gateways",
            onaction: move |_| if !searching { actions.rescan.call(()) },
            if let Some(note) = note {
                ListRow { title: note.text(), wrap: true }
            }
            for row in rows {
                GatewayRow { key: "{row.url}", row, actions }
            }
            if more_coming {
                ListRow { title: MORE_COMING, wrap: true }
            }
        }
        if !checked.is_empty() {
            div { class: "mx-4 mt-2", CheckedList { checked } }
        }
    }
}

/// A gateway the search found: its name, where it answered, whether it is
/// the one in use or paired. A tap does what its row offers.
#[component]
fn GatewayRow(row: TailnetRow, actions: ConnectionActions) -> Element {
    let dot = rsx! { span { class: "inline-block w-2 h-2 rounded-full", class: if row.paired { "bg-ok" } else { "bg-line-strong" } } };
    let action = row.action.clone();
    let onclick = (!matches!(action, RowAction::InUse { .. })).then(|| EventHandler::new(move |()| actions.row(&action)));
    rsx! {
        ListRow { title: row.name.clone(), subtitle: row.detail(), trailing: row.state.map_or("", |(state, _)| state), leading: dot, onclick }
    }
}

/// A row for each gateway used before, with Switch and Forget…; Forget asks
/// under the list first.
#[component]
pub(super) fn UsedBefore(rows: Vec<UsedGateway>, actions: ConnectionActions) -> Element {
    let mut asking = use_signal(|| None::<String>);
    let asked = rows.iter().find(|row| asking.read().as_deref() == Some(row.url.as_str())).cloned();
    rsx! {
        ListSection { id: "osom-used-before", title: "Used before",
            for (i, row) in rows.into_iter().enumerate() {
                {
                    let shown = asked.as_ref().is_some_and(|a| a.url == row.url);
                    let (switch_url, ask_url) = (row.url.clone(), row.url.clone());
                    rsx! {
                        ListRow { key: "{row.url}", title: row.name.clone(), subtitle: row.url.clone(), trailing: row.state(), chevron: false,
                            if !shown {
                                div { class: "flex flex-wrap gap-2 mt-2.5",
                                    Button { id: format!("osom-used-before-{i}-use"), label: format!("Use {}", row.url), text: use_verb(row.paired), variant: Variant::Touch,
                                        onclick: move |_| actions.switch.call(switch_url.clone()) }
                                    Button { id: format!("osom-used-before-{i}-forget"), label: format!("Forget {}", row.name), text: "Forget…", variant: Variant::Touch,
                                        onclick: move |_| asking.set(Some(ask_url.clone())) }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(row) = asked {
            div { id: "osom-forget-question", class: "mx-4 mt-2",
                Banner {
                    text: row.forget_question(),
                    tone: Tone::Warn,
                    actions: rsx! {
                        Button { id: "osom-forget-confirm".to_string(), label: format!("Forget {}", row.name), text: "Forget", danger: true,
                            onclick: move |_| { asking.set(None); actions.forget.call(row.url.clone()); } }
                        Button { label: "Keep", variant: Variant::Ghost, onclick: move |_| asking.set(None) }
                    },
                }
            }
        }
    }
}
