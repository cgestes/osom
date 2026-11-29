fn main() {
    // Declared for every target, so Cargo reruns this only when these change.
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/ios_input.m");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        cc::Build::new()
            .file("src/ios_input.m")
            .flag("-fobjc-arc")
            .compile("margin_ios_input");
    }
}
