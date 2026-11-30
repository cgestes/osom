use super::*;

#[component]
pub(super) fn CopyLine(label: String, value: String) -> Element {
    let mut copied = use_signal(|| None::<bool>);
    #[cfg(not(target_arch = "wasm32"))]
    let mut handle = use_signal(|| None::<ui::ScrollHandle>);
    let copy_value = value.clone();
    rsx! {
        div {
            class: "ui-row min-w-0 py-2 flex flex-wrap items-center justify-between gap-x-3 gap-y-1 border-0 border-t border-solid border-line",
            onmounted: move |_e| {
                #[cfg(not(target_arch = "wasm32"))]
                handle.set(ui::capture_scroll(&_e));
            },
            div { class: "min-w-0 flex-1 flex flex-col gap-1",
                div { class: "type-hint text-muted", "{label}" }
                code { class: "font-mono text-[13px] leading-snug font-semibold text-ink break-all select-text", "{value}" }
            }
            Button {
                label: format!("Copy {label}"), icon: if copied() == Some(true) { Icon::Check } else { Icon::Copy },
                text: if copied() == Some(true) { "Copied" } else { "Copy" }, class: "min-w-[4.5rem]",
                variant: Variant::Ghost,
                onclick: move |_| {
                    #[cfg(not(target_arch = "wasm32"))]
                    copied.set(Some(handle.peek().as_ref().is_some_and(|h| ui::copy_native_clipboard(h, copy_value.clone()))));
                    #[cfg(target_arch = "wasm32")]
                    {
                        let written = hub::copy_to_clipboard_confirmed(&copy_value);
                        spawn(async move { copied.set(Some(written.await)); });
                    }
                },
            }
            if copied() == Some(false) {
                div { role: "status", class: "w-full type-hint text-muted", "Select the text to copy it manually." }
            }
        }
    }
}

#[component]
pub(super) fn SecretInput(
    id: String,
    mut value: Signal<String>,
    busy: bool,
    onenter: Option<EventHandler<()>>,
) -> Element {
    #[cfg(target_arch = "wasm32")]
    let ink = "text-ink";
    #[cfg(not(target_arch = "wasm32"))]
    let ink = "text-transparent caret-ink";
    #[cfg(not(target_arch = "wasm32"))]
    let mut field = use_signal(|| None::<dioxus_native::NodeHandle>);
    #[cfg(not(target_arch = "wasm32"))]
    let mut offset = use_signal(|| 0.0f32);
    // Blitz paints password input as plain text. The mask uses the same monospace
    // advance as the input and follows its scroll on paste, selection and resize.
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
    #[cfg(not(target_arch = "wasm32"))]
    if use_hook(|| {
        try_consume_context::<std::sync::Arc<dyn dioxus_native::winit::window::Window>>().is_some()
    }) {
        let mut sync = sync_scroll;
        dioxus_native::use_window_event(move |event, _| {
            if matches!(
                event,
                dioxus_native::winit::event::WindowEvent::RedrawRequested
            ) {
                sync();
            }
        });
    }
    rsx! {
        div { class: "relative flex items-center min-w-0 w-full overflow-hidden",
            input {
                id: id.clone(), r#type: "password", autocomplete: "off", spellcheck: "false",
                class: "min-w-0 w-full border-0 p-0 outline-none bg-transparent font-mono text-sm leading-5 {ink}",
                disabled: busy, value: "{value}",
                onmounted: move |_e| {
                    #[cfg(not(target_arch = "wasm32"))]
                    field.set(_e.downcast::<dioxus_native::NodeHandle>().cloned());
                },
                oninput: move |e| {
                    value.set(e.value());
                    #[cfg(not(target_arch = "wasm32"))]
                    sync_scroll();
                },
                onkeydown: move |e| if e.key() == Key::Named(NamedKey::Enter) { e.prevent_default(); if let Some(enter) = onenter { enter.call(()); } },
            }
            {
                #[cfg(not(target_arch = "wasm32"))]
                let mask = rsx! { span { id: "{id}-mask", aria_hidden: "true",
                    class: "absolute pointer-events-none whitespace-nowrap font-mono text-sm leading-5 text-ink",
                    left: "-{offset}px", {"•".repeat(value.read().chars().count())}
                } };
                #[cfg(target_arch = "wasm32")]
                let mask = rsx! {};
                mask
            }
        }
    }
}
