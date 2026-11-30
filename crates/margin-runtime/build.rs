fn main() {
    // Declared for every target, so Cargo reruns this only when these change.
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/ios_input.m");
    println!("cargo:rerun-if-changed=src/apple_links.m");
    let os = std::env::var("CARGO_CFG_TARGET_OS");
    if os.as_deref() == Ok("ios") {
        cc::Build::new()
            .file("src/ios_input.m")
            .flag("-fobjc-arc")
            .compile("margin_ios_input");
    }
    if matches!(os.as_deref(), Ok("ios" | "macos")) {
        cc::Build::new()
            .file("src/apple_links.m")
            .flag("-fobjc-arc")
            .compile("margin_apple_links");
    }
}
