//! Print the tailnet as this Mac sees it, as an iPhone build bundles it
//! (`tailnet-hosts.json`): `scripts/install-osom-ios.sh` runs this. Without
//! Tailscale it prints empty lists, and the phone still checks `osom`.

#[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
fn main() {
    use osom_discovery::tailscale::{BundledHints, cli_hints};
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let hints = runtime.block_on(cli_hints()).map(BundledHints::from).unwrap_or_default();
    println!("{}", serde_json::to_string(&hints).expect("JSON"));
}

/// Only a Mac (or Linux) runs the Tailscale CLI.
#[cfg(any(target_os = "ios", target_arch = "wasm32"))]
fn main() {}
