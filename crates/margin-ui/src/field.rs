//! Text entry and checkboxes.
use super::{Button, Icon, Variant};
use crate::prelude::*;

/// A text field with a placeholder Blitz can show (an overlay while empty).
/// Keys stay inside the field, so the editor around it does not react.
#[component]
pub fn TextField(
    value: Signal<String>,
    placeholder: String,
    #[props(default)] multiline: bool,
    #[props(default)] id: Option<String>,
    #[props(default)] disabled: bool,
    #[props(default)] onenter: Option<EventHandler<()>>,
    #[props(default)] onescape: Option<EventHandler<()>>,
) -> Element {
    let mut value = value;
    let keys = move |e: KeyboardEvent| {
        e.stop_propagation();
        if e.is_composing() {
            return;
        }
        match e.key() {
            Key::Named(NamedKey::Enter) if !e.modifiers().shift() => {
                if let Some(enter) = onenter {
                    e.prevent_default();
                    enter.call(());
                }
            }
            Key::Named(NamedKey::Escape) => {
                if let Some(escape) = onescape {
                    e.prevent_default();
                    escape.call(());
                }
            }
            _ => {}
        }
    };
    let input = move |e: FormEvent| {
        e.stop_propagation();
        value.set(e.value());
    };
    rsx! {
        span { class: "ui-field relative flex flex-auto min-w-0",
            if multiline {
                textarea {
                    id, rows: "2", value: "{value}", disabled,
                    class: "flex-auto min-w-0 m-0 p-0 border-0 outline-none bg-transparent text-ink [font:inherit] select-text resize-none",
                    oninput: input, onkeydown: keys
                }
            } else {
                input {
                    id, value: "{value}", disabled,
                    class: "flex-auto min-w-0 m-0 p-0 border-0 outline-none bg-transparent text-ink [font:inherit] select-text",
                    oninput: input, onkeydown: keys
                }
            }
            if value.read().is_empty() {
                span { class: "ui-field-ph absolute left-0 top-0 text-faint [font:inherit] pointer-events-none", "{placeholder}" }
            }
        }
    }
}

/// A text field in its frame: the one look for a field in a form. `mono`
/// for URLs, codes and ids; `multiline` for a short paragraph; `secret` for
/// a token or a key, shown as dots. The frame takes the accent while its
/// field has the focus, and grows to a 44 px touch target on narrow windows.
/// `class` adds layout only (`flex-auto`, a width).
#[component]
pub fn Field(
    value: Signal<String>,
    #[props(default)] placeholder: String,
    #[props(default)] id: Option<String>,
    #[props(default)] mono: bool,
    #[props(default)] multiline: bool,
    #[props(default)] secret: bool,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
    #[props(default)] onenter: Option<EventHandler<()>>,
    #[props(default)] onescape: Option<EventHandler<()>>,
) -> Element {
    let font = if mono || secret { "font-mono text-body" } else { "type-ui" };
    let size = if multiline && !secret { "min-h-[52px] py-1.5" } else { "h-8 phone:h-11 items-center" };
    rsx! {
        div { class: "flex {size} px-2.5 min-w-0 overflow-hidden border border-solid border-line-strong rounded-md bg-surface focus-within:border-accent {font} {class}",
            if secret {
                SecretText { value, id, disabled, onenter, onescape }
            } else {
                TextField { value, placeholder, multiline, id, disabled, onenter, onescape }
            }
        }
    }
}

/// The one-line field of a secret `Field`. A browser masks a password input
/// itself. Blitz paints it as plain text, so natively the text is drawn
/// transparent and a mask of dots, in the same monospace advance, follows
/// the input's scroll on paste, selection and resize. With an `id`, the
/// mask is `{id}-mask`.
#[component]
fn SecretText(
    value: Signal<String>,
    id: Option<String>,
    disabled: bool,
    onenter: Option<EventHandler<()>>,
    onescape: Option<EventHandler<()>>,
) -> Element {
    let mut value = value;
    #[cfg(target_arch = "wasm32")]
    let ink = "text-ink";
    #[cfg(not(target_arch = "wasm32"))]
    let ink = "text-transparent caret-ink";
    #[cfg(not(target_arch = "wasm32"))]
    let mut field = use_signal(|| None::<dioxus_native::NodeHandle>);
    #[cfg(not(target_arch = "wasm32"))]
    let mut offset = use_signal(|| 0.0f32);
    #[cfg(not(target_arch = "wasm32"))]
    let mut sync_scroll = move || {
        let Some(handle) = field.peek().clone() else {
            return;
        };
        let doc = handle.doc();
        let next = doc
            .get_node(handle.node_id())
            .and_then(|n| n.element_data())
            .and_then(|e| e.text_input_data())
            .map_or(0.0, |input| input.scroll_offset);
        if *offset.peek() != next {
            offset.set(next);
        }
    };
    // Only a window delivers redraws; a test document has none.
    #[cfg(not(target_arch = "wasm32"))]
    if use_hook(|| try_consume_context::<std::sync::Arc<dyn dioxus_native::winit::window::Window>>().is_some()) {
        let mut sync = sync_scroll;
        dioxus_native::use_window_event(move |event, _| {
            if matches!(event, dioxus_native::winit::event::WindowEvent::RedrawRequested) {
                sync();
            }
        });
    }
    let keys = move |e: KeyboardEvent| {
        e.stop_propagation();
        match e.key() {
            Key::Named(NamedKey::Enter) => {
                e.prevent_default();
                if let Some(enter) = onenter {
                    enter.call(());
                }
            }
            Key::Named(NamedKey::Escape) => {
                if let Some(escape) = onescape {
                    e.prevent_default();
                    escape.call(());
                }
            }
            _ => {}
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    let mask_id = id.as_ref().map(|id| format!("{id}-mask"));
    rsx! {
        span { class: "relative flex flex-auto items-center min-w-0 overflow-hidden",
            input {
                id, r#type: "password", autocomplete: "off", spellcheck: "false", disabled,
                class: "min-w-0 w-full m-0 p-0 border-0 outline-none bg-transparent [font:inherit] leading-5 select-text {ink}",
                value: "{value}",
                onmounted: move |_e| {
                    #[cfg(not(target_arch = "wasm32"))]
                    field.set(_e.downcast::<dioxus_native::NodeHandle>().cloned());
                },
                oninput: move |e| {
                    e.stop_propagation();
                    value.set(e.value());
                    #[cfg(not(target_arch = "wasm32"))]
                    sync_scroll();
                },
                onkeydown: keys,
            }
            {
                #[cfg(not(target_arch = "wasm32"))]
                let mask = rsx! {
                    span { id: mask_id, aria_hidden: "true",
                        class: "absolute pointer-events-none whitespace-nowrap [font:inherit] leading-5 text-ink",
                        left: "-{offset}px", {"•".repeat(value.read().chars().count())}
                    }
                };
                #[cfg(target_arch = "wasm32")]
                let mask = rsx! {};
                mask
            }
        }
    }
}

/// A message box: a field and its send button. Holds its own draft, so
/// typing re-renders only this. `onsend` receives the text and the field
/// clears. Without `send_label` the button is an arrow. With `touch` (a
/// phone), it is a glass capsule, and the button stays grey and disabled
/// until there is a draft.
#[component]
pub fn Composer(
    placeholder: String,
    onsend: EventHandler<String>,
    #[props(default)] multiline: bool,
    #[props(default)] send_label: Option<String>,
    #[props(default)] field_id: Option<String>,
    #[props(default)] send_id: Option<String>,
    #[props(default)] busy: bool,
    #[props(default)] onstop: Option<EventHandler<()>>,
    #[props(default)] onescape: Option<EventHandler<()>>,
    #[props(default)] touch: bool,
) -> Element {
    let mut draft = use_signal(String::new);
    let send = use_callback(move |()| {
        if busy {
            return;
        }
        let text = draft.peek().trim().to_string();
        draft.set(String::new());
        onsend.call(text);
    });
    let stopping = busy && onstop.is_some();
    let empty = use_memo(move || draft.read().trim().is_empty());
    let inert = touch && !stopping && empty();
    let (variant, icon, send_cls) = if stopping {
        (
            Variant::Icon,
            Some(Icon::Square),
            "!w-7 !h-7 !bg-ink !text-page hover:!bg-alert hover:!text-on-accent",
        )
    } else {
        match send_label {
            Some(_) => (Variant::Primary, None, "!h-7"),
            None if inert => (Variant::Icon, Some(Icon::Send), "!w-7 !h-7 !bg-line-strong !text-page !opacity-100"),
            None => (
                Variant::Icon,
                Some(Icon::Send),
                "!w-7 !h-7 !bg-accent !text-on-accent hover:!bg-accent-deep hover:!text-on-accent",
            ),
        }
    };
    let send_cls = if touch { format!("{send_cls} !w-8 !h-8 !rounded-full") } else { send_cls.to_string() };
    // A phone's composer floats over the conversation, in glass.
    let frame = if touch { "glass" } else { "border border-solid border-line-strong rounded-lg bg-surface focus-within:border-accent" };
    let layout_cls = if touch {
        "items-end min-h-[42px] py-[4px] pr-[4px] pl-4 !rounded-[21px] !text-phone [&_.ui-field_textarea]:min-h-8 [&_.ui-field_textarea]:py-[5px] [&_.ui-field_input]:h-8 [&_.ui-field_input]:leading-8 [&_.ui-field-ph]:top-[5px] [&_.ui-field-ph]:leading-[1.3]"
    } else if multiline {
        "items-end py-1.5 pr-1.5 pl-[11px] [&_.ui-field_textarea]:h-11 [&_.ui-field_textarea]:py-[3px] [&_.ui-field-ph]:top-[3px] [&_.ui-field-ph]:leading-[1.4]"
    } else {
        "items-center py-1 pr-1 pl-2.5 [&_.ui-field_input]:h-[26px] [&_.ui-field_input]:leading-[26px] [&_.ui-field-ph]:leading-[26px]"
    };
    let action = use_callback(move |()| {
        if stopping {
            if let Some(stop) = onstop {
                stop.call(());
            }
        } else {
            send.call(());
        }
    });
    let btn_label = if stopping {
        "Stop".to_string()
    } else {
        send_label.clone().unwrap_or_else(|| "Send".into())
    };
    let btn_text = if stopping { None } else { send_label };
    rsx! {
        div { class: "flex gap-1.5 font-sans text-[13px] leading-[1.4] font-normal {frame} {layout_cls}",
            TextField { value: draft, placeholder, multiline, id: field_id, onenter: send, onescape }
            Button { id: send_id, label: btn_label, text: btn_text, disabled: inert,
                icon, variant, class: send_cls, stop: true, onclick: action }
        }
    }
}

/// The notebook's checkbox: a 15px box, filled with a tick when checked.
#[component]
pub fn Checkbox(checked: bool) -> Element {
    rsx! {
        span { class: "ui-check relative flex items-center justify-center flex-[0_0_15px] w-[15px] h-[15px]", aria_hidden: "true",
            span { class: "marker-face", class: if checked { "checked" } }
            if checked { span { class: "marker-tick" } }
        }
    }
}

/// One choice in a form: the box, a label, and an optional `hint` under it
/// that says what ticking it allows. Unlike a `CheckItem`, a ticked option
/// stays in full ink.
#[component]
pub fn CheckOption(
    label: String,
    checked: bool,
    #[props(default)] hint: Option<String>,
    #[props(default)] id: Option<String>,
    #[props(default)] disabled: bool,
    onclick: EventHandler<()>,
) -> Element {
    rsx! {
        button {
            id, disabled,
            class: "flex items-start justify-start gap-2.5 w-full h-auto min-h-8 phone:min-h-11 m-0 py-1.5 px-0 border-0 rounded-none bg-transparent text-ink text-left cursor-pointer disabled:cursor-default disabled:opacity-60 [&_.ui-check]:mt-0.5 [&:hover_.marker-face]:border-accent",
            role: "checkbox",
            aria_checked: if checked { "true" } else { "false" },
            onclick: move |_| onclick.call(()),
            Checkbox { checked }
            span { class: "flex flex-col gap-0.5 min-w-0",
                span { class: "type-ui", "{label}" }
                if let Some(hint) = hint {
                    span { class: "type-hint text-faint", "{hint}" }
                }
            }
        }
    }
}

/// A checklist line: the box, the text, and an optional tag at the end.
#[component]
pub fn CheckItem(
    text: String,
    checked: bool,
    #[props(default)] tag: Option<String>,
    onclick: EventHandler<()>,
) -> Element {
    let text_cls = if checked {
        "flex-auto text-faint line-through"
    } else {
        "flex-auto"
    };
    rsx! {
        button {
            class: "flex items-start justify-start gap-2.5 w-full h-auto m-0 py-1 px-0 border-0 rounded-none bg-transparent text-ink font-sans text-[13px] leading-[1.45] font-normal text-left cursor-pointer [&_.ui-check]:mt-0.5 [&:hover_.marker-face]:border-accent",
            role: "checkbox",
            aria_checked: if checked { "true" } else { "false" },
            onclick: move |_| onclick.call(()),
            Checkbox { checked }
            span { class: "{text_cls}", "{text}" }
            if let Some(tag) = tag {
                span { class: "ml-auto text-faint font-mono text-[10.5px] font-normal whitespace-nowrap", "{tag}" }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use blitz_dom::Document;
    use dioxus_native::DioxusDocument;

    #[test]
    fn a_phones_send_button_waits_for_something_to_send() {
        use blitz_traits::events::{BlitzImeEvent, UiEvent, UiEventData};
        fn app() -> Element {
            rsx! { Composer { placeholder: "Ask", onsend: |_| {}, touch: true, field_id: "ask".to_string(), send_id: "send".to_string() } }
        }
        let settle = |doc: &mut DioxusDocument| {
            for _ in 0..4 {
                doc.poll(None);
                doc.inner.borrow_mut().resolve_at_frame_time();
            }
        };
        let mut doc = DioxusDocument::new(VirtualDom::new(app), Default::default());
        doc.initial_build();
        settle(&mut doc);
        let disabled = |doc: &DioxusDocument| {
            let dom = doc.inner.borrow();
            dom.get_node(dom.get_element_by_id("send").unwrap()).unwrap().attr("disabled".into()).is_some()
        };
        assert!(disabled(&doc), "nothing typed, nothing to send");
        let field = doc.inner.borrow().get_element_by_id("ask").unwrap();
        doc.inner.borrow_mut().set_focus_to(field);
        doc.handle_ui_event(UiEvent::untimed(UiEventData::Ime(BlitzImeEvent::Commit("hi".into()))));
        settle(&mut doc);
        assert!(!disabled(&doc), "a draft can be sent");
    }

    #[test]
    fn a_secret_field_draws_dots_over_its_text_natively() {
        fn app() -> Element {
            let token = use_signal(|| "123:abc".to_string());
            rsx! { Field { value: token, secret: true, id: "token".to_string() } }
        }
        let mut doc = DioxusDocument::new(VirtualDom::new(app), Default::default());
        doc.initial_build();
        doc.poll(None);
        doc.inner.borrow_mut().resolve_at_frame_time();
        let dom = doc.inner.borrow();
        let input = dom.get_node(dom.get_element_by_id("token").unwrap()).unwrap();
        assert_eq!(input.attr("type".into()), Some("password"));
        assert!(input.attr("class".into()).unwrap().contains("text-transparent"), "the typed text is not painted");
        let mask = dom.get_node(dom.get_element_by_id("token-mask").unwrap()).unwrap();
        assert_eq!(mask.text_content(), "•••••••");
        assert_eq!(mask.attr("aria-hidden".into()), Some("true"));
    }
}
