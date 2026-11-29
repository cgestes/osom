#![cfg(all(debug_assertions, not(any(target_arch = "wasm32", target_os = "ios"))))]

use osom_hub::{Endpoints, Space, SpaceRegistry, encode, spaces::Replica, token};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn upgrade_a_saved_profile_while_using_a_different_startup_gateway() {
    // Each process has one startup gateway. Exercise the public entry points in
    // a fresh process whose settings and older Margin store are both disposable.
    if std::env::var_os("OSOM_TEST_GATEWAY_UPGRADE").is_none() {
        let home = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "upgrade_a_saved_profile_while_using_a_different_startup_gateway",
            ])
            .env("OSOM_TEST_GATEWAY_UPGRADE", "1")
            .env("HOME", home.path())
            .env("OSOM_CONFIG", home.path().join("profile/config.json"))
            .env("OSOM_ZEROCLAW_URL", "http://gateway.test:443/site")
            .env("ZEROCLAW_TOKEN", "startup-only")
            .env_remove("OSOM_SPACE")
            .env_remove("MARGIN_SPACE")
            .env_remove("OSOM_ZEROCLAW_AGENT")
            .env_remove("MARGIN_ZEROCLAW_AGENT")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    let config = Endpoints::path();
    let root = config.parent().unwrap();
    let previous = Endpoints::new("family", "https://GATEWAY.test:443/site", "family");
    let old_name = encode("GATEWAY.test:443/site");
    let old_root = root.join("spaces").join(&old_name);
    let old = Replica::open(&old_root.join("family"), "fixture").unwrap();
    old.write("draft.md", b"offline edit", None).unwrap();
    fs::write(
        old_root.join("index.json"),
        br#"[{"id":"family","agent":"family"}]"#,
    )
    .unwrap();
    fs::write(root.join(format!("token-{old_name}")), b"saved-pairing").unwrap();
    fs::write(&config, serde_json::to_vec(&previous).unwrap()).unwrap();

    let startup = Endpoints::load().unwrap();
    assert!(startup.space.is_empty() && startup.agent.is_empty());
    assert_eq!(
        token::load(&startup.account().unwrap()).as_deref(),
        Some("startup-only")
    );
    assert!(!std::path::Path::new(&token::location(&startup.account().unwrap())).exists());
    assert!(
        SpaceRegistry::for_endpoints(&startup)
            .unwrap()
            .cached()
            .is_empty()
    );
    assert_eq!(
        SpaceRegistry::for_endpoints(&previous).unwrap().cached()[0].id,
        "family"
    );
    assert_eq!(
        token::load(&previous.account().unwrap()).as_deref(),
        Some("saved-pairing")
    );
    let private_token = token::location(&previous.account().unwrap());
    assert_eq!(
        fs::metadata(private_token).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let restored = Space::open(&previous).unwrap();
    let copy = Replica::open(restored.dir(), "upgraded").unwrap();
    assert_eq!(copy.read("draft.md").unwrap().unwrap(), b"offline edit");
    copy.write("draft.md", b"edited after upgrade", None)
        .unwrap();
    assert_eq!(
        old.read("draft.md").unwrap().unwrap(),
        b"edited after upgrade"
    );
    assert_eq!(
        fs::read_dir(restored.dir().join("outbox")).unwrap().count(),
        1
    );

    let other_space = Endpoints::new("family", &startup.zeroclaw, "family");
    let fresh = Space::open(&other_space).unwrap();
    assert!(
        Replica::open(fresh.dir(), "http")
            .unwrap()
            .read("draft.md")
            .unwrap()
            .is_none()
    );
    other_space.save().unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    assert_eq!(saved["gateway_storage_version"], 2);
    #[cfg(target_os = "macos")]
    {
        // A release build can still find the original Keychain account after a
        // dev build has saved v2 settings and switched to a different URL.
        let token_path = std::path::PathBuf::from(token::location(&previous.account().unwrap()));
        let deferred = root
            .join("keychain-upgrades-v2")
            .join(token_path.file_name().unwrap());
        assert_eq!(
            fs::read_to_string(deferred).unwrap(),
            "GATEWAY.test:443/site"
        );
    }

    // Repairing a broken config or entering a new URL cannot claim an orphan.
    let unassigned = Endpoints::new("", "https://unassigned.test", "");
    fs::write(root.join("token-unassigned.test"), b"orphan").unwrap();
    fs::write(&config, b"{").unwrap();
    unassigned.save().unwrap();
    Endpoints::load().unwrap();
    assert!(token::load(&unassigned.account().unwrap()).is_none());
    assert_eq!(
        fs::read(root.join("token-unassigned.test")).unwrap(),
        b"orphan"
    );
    assert!(unassigned.can_recover_gateway().unwrap());
    assert_eq!(unassigned.recover_gateway().unwrap(), unassigned);
    assert_eq!(
        token::load(&unassigned.account().unwrap()).as_deref(),
        Some("orphan")
    );
}
