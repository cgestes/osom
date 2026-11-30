use super::*;

#[component]
pub(super) fn GoogleClientSetup(
    setup: Option<GoogleSetup>,
    mut client_json: Signal<String>,
    callback: String,
    busy: bool,
    onretry: EventHandler<()>,
    onescape: EventHandler<()>,
) -> Element {
    let mut paste = use_signal(|| !cfg!(target_arch = "wasm32"));
    rsx! {
        div { class: "pt-2 flex flex-col gap-2",
            match setup {
                Some(GoogleSetup::NeedsWebClient) => rsx! {
                    div { class: "type-control text-ink", "Set up Google for this space" }
                    p { class: "m-0 type-ui text-muted",
                        "In your Google Cloud project, create or open a Web application OAuth client. Add this redirect URI and download the client JSON."
                    }
                    CopyLine { label: "Authorized redirect URI", value: callback }
                    div { Button { label: "Open Google Cloud clients", text: "Open Google Cloud clients", icon: Icon::Open,
                        onclick: |_| margin_editor::open_url("https://console.cloud.google.com/auth/clients") } }
                    if paste() {
                        label { r#for: "space-google-client", class: "type-hint text-muted", "Paste Web client JSON" }
                        Field { id: "space-google-client", value: client_json, secret: true, disabled: busy, onescape }
                        if cfg!(target_arch = "wasm32") {
                            div { Button { label: "Choose a file instead", text: "Choose a file instead", variant: Variant::Ghost,
                                disabled: busy, onclick: move |_| { client_json.set(String::new()); paste.set(false); } } }
                        }
                    } else {
                        {
                            #[cfg(target_arch = "wasm32")]
                            let picker = rsx! { GoogleClientFile { client_json, busy } };
                            #[cfg(not(target_arch = "wasm32"))]
                            let picker = rsx! {};
                            picker
                        }
                        div { Button { label: "Paste JSON instead", text: "Paste JSON instead", variant: Variant::Ghost,
                            disabled: busy, onclick: move |_| { client_json.set(String::new()); paste.set(true); } } }
                    }
                    p { class: "m-0 type-hint text-muted", "Choose your services above, then start sign-in. Osom saves this client privately for this space when you confirm the Google account." }
                },
                Some(GoogleSetup::InvalidGatewayClient) => rsx! {
                    p { class: "m-0 type-ui text-muted", "The gateway could not load its configured Web OAuth client. Check google_client_file in the Osom server settings and its registered redirect URI." }
                    CopyLine { label: "Authorized redirect URI", value: callback }
                },
                Some(GoogleSetup::McpDisabled) => rsx! {
                    p { class: "m-0 type-ui text-muted", "MCP is disabled in ZeroClaw. Enable it in the gateway settings so this agent can use its own Google tools." }
                },
                _ => rsx! { p { class: "m-0 type-ui text-muted", "This gateway cannot start Google sign-in. Update osom-server to see its setup options here." } },
            }
            div { Button { label: "Recheck Google setup", text: "Recheck gateway setup", variant: Variant::Ghost, disabled: busy, onclick: move |_| onretry.call(()) } }
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[component]
fn GoogleClientFile(mut client_json: Signal<String>, busy: bool) -> Element {
    let mut error = use_signal(|| None::<String>);
    rsx! {
        label { class: "flex flex-col gap-1 type-hint text-muted", "Downloaded Web client"
            input {
                r#type: "file", accept: ".json,application/json", disabled: busy,
                class: "min-w-0 w-full text-ink file:mr-2 file:rounded-md file:border file:border-solid file:border-line file:bg-surface file:px-2.5 file:py-1.5 file:text-ink file:cursor-pointer",
                onchange: move |event| async move {
                    client_json.set(String::new());
                    error.set(None);
                    let Some(file) = event.files().into_iter().next() else { return };
                    if file.size() > 6144 {
                        error.set(Some("Choose a Google Web client JSON file of up to 6 KiB.".into()));
                        return;
                    }
                    match file.read_string().await {
                        Ok(text) => client_json.set(text),
                        Err(_) => error.set(Some("Could not read the file. Choose Paste JSON instead to enter its contents.".into())),
                    }
                }
            }
        }
        if let Some(message) = error() { Banner { text: message, tone: Tone::Warn } }
    }
}
