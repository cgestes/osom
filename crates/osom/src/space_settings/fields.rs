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
                code { class: "font-mono text-body leading-snug font-semibold text-ink break-all select-text", "{value}" }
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
