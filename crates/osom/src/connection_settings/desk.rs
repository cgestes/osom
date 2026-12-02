//! The connection settings in the Mac's dialog, on its first-run screen and
//! in a browser window wider than a phone: labelled cards and bordered lists.
use super::*;

/// The settings in their order: the gateway in use, its pairing, the
/// tailnet's gateways, those used before, and an address typed in.
#[component]
pub(super) fn DeskConnection(data: ConnectionData, actions: ConnectionActions, pairing: Option<Element>, manual: Element) -> Element {
    rsx! {
        if let Some((text, tone)) = data.notice {
            Banner { text, tone }
        }
        Gateway { card: data.gateway, actions }
        if let Some(pairing) = pairing {
            {pairing}
        }
        Tailnet { list: data.tailnet, actions }
        if !data.used_before.is_empty() {
            UsedBefore { rows: data.used_before, actions }
        }
        {manual}
    }
}

/// How the gateway's line reads: its address in mono, cut anywhere; with
/// none, a sentence saying what to do.
fn line_class(card: &GatewayCard) -> &'static str {
    if card.url.is_empty() { "mt-0.5 text-small text-faint" } else { "mt-0.5 font-mono text-mono text-faint break-all" }
}

#[component]
fn Gateway(card: GatewayCard, actions: ConnectionActions) -> Element {
    let mut confirming = use_signal(|| false);
    let mut copied = use_signal(|| false);
    let paired = card.link == Link::Paired;
    let unpair_label = GatewayCard::unpair_label();
    let (test_url, copy_url) = (card.url.clone(), card.url.clone());
    rsx! {
        div { class: "flex flex-col gap-1.5",
            div { class: "flex items-center justify-between gap-2",
                span { class: "text-faint type-label uppercase", "Current gateway" }
                Badge { text: card.link.label().to_string(), tone: card.link.tone() }
            }
            div { class: "p-3 border border-solid border-line rounded-lg bg-surface flex flex-col gap-2",
                div { class: "flex items-start justify-between gap-2",
                    div { class: "min-w-0",
                        div { class: "flex items-center gap-1.5 flex-wrap",
                            span { class: "font-semibold text-body text-ink", "{card.name}" }
                            if card.site {
                                Badge { text: kind_label(GatewayKind::Site).unwrap_or_default().to_string(), tone: Tone::Neutral }
                            }
                        }
                        div { id: "osom-gateway-url-line", class: line_class(&card), "{card.line}" }
                        if let Some(spaces) = &card.spaces {
                            div { id: "osom-connection-spaces", class: "mt-0.5 text-small text-muted", "{spaces}" }
                        }
                    }
                    if let Some(ms) = card.latency_ms {
                        span { class: "flex-none font-mono text-mono text-faint", "{ms} ms" }
                    }
                }
                if card.link != Link::NotSet {
                    div { class: "flex items-center gap-1.5 flex-wrap",
                        Button {
                            id: "osom-connection-test".to_string(),
                            label: "Test connection",
                            text: if card.checking { "Checking…" } else { "Test connection" },
                            variant: Variant::Ghost,
                            disabled: card.checking,
                            onclick: move |_| actions.test.call(test_url.clone()),
                        }
                        if card.copyable() {
                            Button {
                                id: "osom-connection-copy".to_string(),
                                label: "Copy the gateway address",
                                text: if copied() { "Copied" } else { "Copy address" },
                                icon: if copied() { Icon::Check } else { Icon::Copy },
                                variant: Variant::Ghost,
                                onclick: move |_| {
                                    if actions.copy.call(copy_url.clone()) {
                                        copied.set(true);
                                    }
                                },
                            }
                        }
                        if paired && !confirming() {
                            Button {
                                id: "osom-connection-signout".to_string(),
                                label: unpair_label.clone(),
                                variant: Variant::Ghost,
                                danger: true,
                                onclick: move |_| confirming.set(true),
                            }
                        }
                    }
                }
                if paired && confirming() {
                    Banner {
                        text: card.unpair_question(),
                        tone: Tone::Warn,
                        actions: rsx! {
                            Button {
                                id: "osom-connection-signout-confirm".to_string(),
                                label: unpair_label.clone(),
                                text: "Unpair",
                                danger: true,
                                onclick: move |_| {
                                    confirming.set(false);
                                    actions.unpair.call(());
                                },
                            }
                            Button { label: "Keep pairing", variant: Variant::Ghost, onclick: move |_| confirming.set(false) }
                        },
                    }
                }
                if let Some(reached) = &card.reachable {
                    div { class: "text-small text-ok", "{reached}" }
                }
                if let Some(why) = &card.error {
                    div { role: "alert", class: "text-small text-alert", "{why}" }
                }
            }
        }
    }
}

#[component]
fn Tailnet(list: TailnetList, actions: ConnectionActions) -> Element {
    let TailnetList { searching, badge: (badge, badge_tone), note, rows, more_coming, checked } = list;
    let note = note.map(|note| {
        let text = note.text();
        match note {
            TailnetNote::Said(_) => rsx! { Banner { text, tone: if cfg!(target_arch = "wasm32") { Tone::Neutral } else { Tone::Warn } } },
            TailnetNote::NoneFound | TailnetNote::NotSearched => rsx! {
                div { class: "p-3 border border-dashed border-line-strong rounded-lg text-faint text-small", "{text}" }
            },
            TailnetNote::PairToSearch => rsx! {
                div { class: "p-3 border border-solid border-line rounded-lg bg-surface text-muted text-small", "{text}" }
            },
            TailnetNote::Searching => rsx! {
                div { class: "p-3 border border-solid border-line rounded-lg bg-surface text-faint text-small", "{text}" }
            },
        }
    });
    rsx! {
        div { class: "flex flex-col gap-1.5",
            div { class: "flex items-center justify-between gap-2",
                span { class: "text-faint type-label uppercase", "{TailnetList::TITLE}" }
                div { class: "flex items-center gap-1.5",
                    Badge { text: badge, tone: badge_tone }
                    Button {
                        id: "osom-find-gateways".to_string(),
                        label: TailnetList::RESCAN_LABEL,
                        icon: Icon::Refresh,
                        text: if searching { "Scanning…" } else { "Rescan" },
                        variant: Variant::Ghost,
                        disabled: searching,
                        onclick: move |_| actions.rescan.call(()),
                    }
                }
            }
            {note}
            if !checked.is_empty() {
                CheckedList { checked }
            }
            if !rows.is_empty() {
                div { class: "flex flex-col border border-solid border-line rounded-lg bg-surface overflow-hidden max-h-[220px] overflow-y-auto",
                    for row in rows {
                        GatewayRow { key: "{row.url}", row, actions }
                    }
                    if more_coming {
                        div { class: "px-3 py-2 text-faint text-small", "{MORE_COMING}" }
                    }
                }
            }
        }
    }
}

#[component]
fn GatewayRow(row: TailnetRow, actions: ConnectionActions) -> Element {
    let in_use = matches!(row.action, RowAction::InUse { .. });
    rsx! {
        div {
            class: "flex items-center justify-between gap-2.5 px-3 py-2.5 border-0 border-b last:border-b-0 border-solid border-line",
            class: if in_use { "bg-wash" },
            div { class: "min-w-0 flex-1",
                div { class: "flex items-center gap-1.5 flex-wrap",
                    span {
                        class: "inline-block w-[7px] h-[7px] flex-none rounded-full",
                        class: if row.paired { "bg-ok" } else { "bg-line-strong" },
                    }
                    span { class: "font-semibold text-control text-ink truncate", "{row.name}" }
                    if let Some((state, tone)) = row.state {
                        Badge { text: state.to_string(), tone }
                    }
                    if let Some(kind) = row.kind {
                        Badge { text: kind.to_string(), tone: Tone::Accent }
                    }
                }
                div { class: "mt-0.5 flex items-center gap-1.5 flex-wrap text-mono text-faint",
                    span { class: "font-mono break-all", "{row.address}" }
                    if let Some(os) = &row.os { span { "· {os}" } }
                    if let Some(ms) = row.latency_ms { span { "· {ms} ms" } }
                }
                // The same server answered at other addresses too.
                if !row.also.is_empty() {
                    div { class: "mt-0.5 text-small text-faint break-all", "Also at {row.also.join(\", \")}" }
                }
            }
            div { class: "flex-none", {row_action(&row, actions)} }
        }
    }
}

fn row_action(row: &TailnetRow, actions: ConnectionActions) -> Element {
    let action = row.action.clone();
    match &row.action {
        RowAction::InUse { paired: true } => rsx! { span { class: "text-accent font-semibold text-small px-1.5", "✓" } },
        RowAction::InUse { paired: false } => rsx! { span { class: "text-faint text-mono px-1", "Selected" } },
        RowAction::Use { url, paired } => rsx! {
            Button {
                label: format!("Use {url}"),
                text: use_verb(*paired),
                variant: if *paired { Variant::Default } else { Variant::Primary },
                onclick: move |_| actions.row(&action),
            }
        },
        RowAction::UseSite { .. } => rsx! {
            Button {
                id: "osom-use-site".to_string(),
                label: "Use this site",
                tip: "Use the gateway of the site serving this page".to_string(),
                onclick: move |_| actions.row(&action),
            }
        },
        RowAction::Open { .. } => rsx! {
            Button { label: format!("Open {}", row.name), text: "Open ↗", variant: Variant::Default, onclick: move |_| actions.row(&action) }
        },
    }
}

/// Each gateway used before with Switch and Forget…, which asks first.
#[component]
fn UsedBefore(rows: Vec<UsedGateway>, actions: ConnectionActions) -> Element {
    let mut asking = use_signal(|| None::<String>);
    rsx! {
        div { id: "osom-used-before", class: "flex flex-col gap-1.5",
            span { class: "text-faint type-label uppercase", "Used before" }
            div { class: "flex flex-col border border-solid border-line rounded-lg bg-surface overflow-hidden",
                for (i, row) in rows.into_iter().enumerate() {
                    {
                        let asked = asking.read().as_deref() == Some(row.url.as_str());
                        let (switch_url, ask_url, forget_url) = (row.url.clone(), row.url.clone(), row.url.clone());
                        rsx! {
                            div { key: "{row.url}", class: "flex flex-col gap-2 px-3 py-2.5 border-0 border-b last:border-b-0 border-solid border-line",
                                div { class: "flex items-center justify-between gap-2.5",
                                    div { class: "min-w-0 flex-1",
                                        div { class: "flex items-center gap-1.5 flex-wrap",
                                            span { class: "inline-block w-[7px] h-[7px] flex-none rounded-full border border-solid border-line-strong" }
                                            span { class: "font-semibold text-control text-ink truncate", "{row.name}" }
                                            if row.paired {
                                                Badge { text: "Paired".to_string(), tone: Tone::Neutral }
                                            }
                                            if row.silent {
                                                span { class: "text-small text-faint", "Not answering" }
                                            }
                                        }
                                        div { class: "mt-0.5 font-mono text-mono text-faint break-all", "{row.url}" }
                                    }
                                    if !asked {
                                        div { class: "flex-none flex items-center gap-1",
                                            Button {
                                                id: format!("osom-used-before-{i}-use"),
                                                label: format!("Use {}", row.url),
                                                text: use_verb(row.paired),
                                                onclick: move |_| actions.switch.call(switch_url.clone()),
                                            }
                                            Button {
                                                id: format!("osom-used-before-{i}-forget"),
                                                label: format!("Forget {}", row.name),
                                                text: "Forget…",
                                                variant: Variant::Ghost,
                                                onclick: move |_| asking.set(Some(ask_url.clone())),
                                            }
                                        }
                                    }
                                }
                                if asked {
                                    Banner {
                                        text: row.forget_question(),
                                        tone: Tone::Warn,
                                        actions: rsx! {
                                            Button { id: "osom-forget-confirm".to_string(), label: format!("Forget {}", row.name), text: "Forget", danger: true,
                                                onclick: move |_| { asking.set(None); actions.forget.call(forget_url.clone()); } }
                                            Button { label: "Keep", variant: Variant::Ghost, onclick: move |_| asking.set(None) }
                                        },
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_gateway_the_line_is_a_sentence_and_a_url_is_mono() {
        let none = GatewayCard::of(None, 0, &VerifyState::Idle);
        assert!(!line_class(&none).contains("font-mono"), "the hint reads as words");
        let some = GatewayCard { url: "https://box.tail0.ts.net:8444".into(), ..none };
        assert!(line_class(&some).contains("font-mono"));
    }
}
