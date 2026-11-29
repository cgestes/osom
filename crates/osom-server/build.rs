//! With `embed-web`, name the osom-web bundle to build in: `OSOM_WEB_DIST`,
//! else `target/osom-web` (what `scripts/build-osom-web.sh` writes), and
//! refuse to build without its `index.html`.

fn main() {
    println!("cargo:rerun-if-env-changed=OSOM_WEB_DIST");
    if std::env::var_os("CARGO_FEATURE_EMBED_WEB").is_none() {
        return;
    }
    let dist = std::env::var("OSOM_WEB_DIST").unwrap_or_else(|_| {
        let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
        let target = std::env::var("CARGO_TARGET_DIR")
            .unwrap_or_else(|_| format!("{manifest}/../../target"));
        format!("{target}/osom-web")
    });
    let dist = std::fs::canonicalize(&dist).unwrap_or_else(|_| {
        panic!(
            "feature `embed-web` needs the osom-web bundle at {dist}: run scripts/build-osom-web.sh"
        )
    });
    assert!(
        dist.join("index.html").is_file(),
        "feature `embed-web`: {} has no index.html; run scripts/build-osom-web.sh",
        dist.display()
    );
    println!("cargo:rerun-if-changed={}", dist.display());
    println!("cargo:rustc-env=OSOM_WEB_DIST={}", dist.display());
}
