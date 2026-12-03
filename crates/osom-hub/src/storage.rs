//! Where Osom keeps its settings and the paired device token: `~/.config/osom/`
//! and the macOS Keychain on native (reading what Margin left in
//! `~/.config/margin/` when there is nothing newer), `localStorage` and an
//! optional `config.json` beside the page in a browser.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod migration;

#[derive(Serialize, Deserialize)]
struct SavedGateway {
    #[serde(default)]
    gateway_storage_version: u32,
    #[serde(flatten)]
    endpoints: crate::Endpoints,
}

impl SavedGateway {
    fn current(endpoints: &crate::Endpoints) -> Self {
        Self { gateway_storage_version: 2, endpoints: endpoints.clone() }
    }

    // This must reproduce exactly how v1 looked up a token and named its directory.
    fn legacy_account(&self) -> Option<&str> {
        (self.gateway_storage_version < 2).then(|| legacy_account(&self.endpoints.zeroclaw))
    }
}

fn legacy_account(url: &str) -> &str {
    let url = url.trim_end_matches('/');
    url.split("://").nth(1).unwrap_or(url)
}

#[cfg(any(target_arch = "wasm32", test))]
fn site_connection(published: Option<crate::Endpoints>, previous: Option<crate::Endpoints>) -> Option<crate::Endpoints> {
    match (published, previous) {
        (Some(site), Some(last)) if last.uses_gateway(&site.zeroclaw) => Some(last),
        (site, last) => site.or(last),
    }
}

/// The user's appearance choice: follow the OS/browser, or pin light or dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

/// Persisted shell panel layout (open state, pixel widths, folded topics per space, and theme).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiLayout {
    #[serde(default = "default_true")]
    pub left_open: bool,
    #[serde(default = "default_true")]
    pub chat_open: bool,
    #[serde(default = "default_left_width")]
    pub left_width: f64,
    #[serde(default = "default_chat_width")]
    pub chat_width: f64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folded_topics: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    pub theme: ThemePreference,
}

fn default_true() -> bool {
    true
}

fn default_left_width() -> f64 {
    220.0
}

fn default_chat_width() -> f64 {
    300.0
}

impl Default for UiLayout {
    fn default() -> Self {
        Self {
            left_open: true,
            chat_open: true,
            left_width: default_left_width(),
            chat_width: default_chat_width(),
            folded_topics: BTreeMap::new(),
            theme: ThemePreference::System,
        }
    }
}

impl UiLayout {
    pub fn clamped(mut self) -> Self {
        self.left_width = self.left_width.clamp(170.0, 420.0);
        self.chat_width = self.chat_width.clamp(260.0, 640.0);
        self.folded_topics.retain(|_, topics| !topics.is_empty());
        self
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use crate::{Endpoints, Result, gateway_identity, space_id};
    use std::path::{Path, PathBuf};

    fn config_override() -> Option<PathBuf> {
        std::env::var_os("OSOM_CONFIG")
            .or_else(|| std::env::var_os("MARGIN_TOPICS_CONFIG"))
            .map(PathBuf::from)
    }

    pub(super) fn platform_config_dir(home: &Path, app: &str, ios: bool) -> PathBuf {
        // On iOS, `$HOME` is the app's sandbox container root, which is
        // read-only (`EPERM` on creating `$HOME/.config`). Keep config,
        // pairing tokens, and space replicas under `Library/Application Support`.
        if ios {
            home.join("Library").join("Application Support").join(app)
        } else {
            home.join(".config").join(app)
        }
    }

    static HOME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

    /// Keep this process's device settings under `home` rather than the
    /// user's: an app's tests, whose windows must neither read the gateway,
    /// token and spaces this machine uses nor write over them. The first
    /// call wins; `OSOM_CONFIG` still names the settings file.
    pub fn use_home(home: PathBuf) {
        let _ = HOME.set(home);
    }

    fn home_config_dir(app: &str) -> PathBuf {
        let home = HOME.get().cloned().or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_default();
        platform_config_dir(&home, app, cfg!(target_os = "ios"))
    }

    /// Osom's configuration folder (`~/.config/osom/` on desktop,
    /// `~/Library/Application Support/osom/` on iOS).
    pub fn config_dir() -> PathBuf {
        match config_override() {
            Some(pb) => pb.parent().map(Path::to_path_buf).unwrap_or(pb),
            None => home_config_dir("osom"),
        }
    }

    fn legacy_margin_dir() -> PathBuf {
        home_config_dir("margin")
    }

    fn adopt_saved_gateway(saved: &super::SavedGateway) -> Result<()> {
        let Some(old) = saved.legacy_account() else { return Ok(()) };
        let Ok(account) = gateway_identity(&saved.endpoints.zeroclaw) else { return Ok(()) };
        adopt_gateway(old, &account)
    }

    fn adopt_gateway(old: &str, account: &str) -> Result<()> {
        // Both Mac builds share the config. File-to-file adoption can finish
        // in either build; only the signed release should open the Keychain.
        super::migration::migrate_files(&config_dir(), &legacy_margin_dir(), old, account)?;
        #[cfg(target_os = "macos")]
        token::defer_keychain(old, account)?;
        Ok(())
    }

    /// Stored at `~/.config/osom/config.json` (or `OSOM_CONFIG`, or the older
    /// `MARGIN_TOPICS_CONFIG`; read from `~/.config/margin/topics.json` while
    /// there is nothing newer). Fields can be overridden with `OSOM_SPACE`,
    /// `OSOM_ZEROCLAW_URL` and `OSOM_ZEROCLAW_AGENT` (or the `MARGIN_` ones).
    impl Endpoints {
        pub fn path() -> PathBuf {
            config_override().unwrap_or_else(|| config_dir().join("config.json"))
        }

        /// The device's own settings, followed by the older Margin file.
        fn device_sources() -> Vec<PathBuf> {
            let mut sources = vec![Self::path()];
            if config_override().is_none() {
                sources.push(legacy_margin_dir().join("topics.json"));
            }
            sources
        }

        fn saved_device() -> Result<Option<(PathBuf, Vec<u8>)>> {
            for path in Self::device_sources() {
                match std::fs::read(&path) {
                    Ok(bytes) => return Ok(Some((path, bytes))),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(format!("{}: {e}", path.display())),
                }
            }
            Ok(None)
        }

        // A freshly installed iPhone bundle can specify a different gateway.
        // Only the settings already saved on this device identify a legacy owner.
        fn stored_endpoints() -> Result<Endpoints> {
            if let Some((path, bytes)) = Self::saved_device()? {
                let saved: super::SavedGateway = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                adopt_saved_gateway(&saved)?;
                return Ok(saved.endpoints);
            }
            #[cfg(target_os = "ios")]
            if let Ok(exe) = std::env::current_exe() {
                let path = exe.with_file_name("config.json");
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        let bundled: Self = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                        return bundled.prepare_installed_gateway(&config_dir());
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(format!("{}: {e}", path.display())),
                }
            }
            Ok(Endpoints::default())
        }

        #[cfg(any(target_os = "ios", test))]
        pub(super) fn prepare_installed_gateway(self, root: &Path) -> Result<Self> {
            // Opening a preselected space would create an independent replica
            // before the user can identify which URL owns the existing one.
            let account = self.account()?;
            if super::migration::can_recover(root, super::legacy_account(&self.zeroclaw), &account)? {
                Ok(self.without_space())
            } else {
                Ok(self)
            }
        }

        /// Older native apps could pair and edit without saving a gateway URL.
        pub fn can_recover_gateway(&self) -> Result<bool> {
            let account = self.account()?;
            super::migration::can_recover(&config_dir(), super::legacy_account(&self.zeroclaw), &account)
        }

        /// The earlier replica and this URL's own, when the URL already has
        /// one: recovery keeps both rather than choosing, so it can't run.
        pub fn gateway_recovery_conflict(&self) -> Result<Option<(PathBuf, PathBuf)>> {
            let account = self.account()?;
            super::migration::recovery_conflict(&config_dir(), super::legacy_account(&self.zeroclaw), &account)
        }

        /// Called only after the user identifies the original URL in settings.
        pub fn recover_gateway(&self) -> Result<Self> {
            let account = self.account()?;
            let old = super::legacy_account(&self.zeroclaw);
            super::migration::confirm_owner(&config_dir(), old, &account)?;
            adopt_gateway(old, &account)?;
            #[cfg(target_os = "macos")]
            token::finish_keychain(&account)?;
            // A phone's original space selection may have come from its bundle.
            let mut restored = Self::load().ok().filter(|e| e.uses_gateway(&self.zeroclaw)).unwrap_or_else(|| self.clone());
            if restored.space.is_empty()
                && let [only] = crate::SpaceRegistry::for_endpoints(&restored)?.cached().as_slice()
            {
                restored = restored.with_space(only);
            }
            restored.save()?;
            Ok(restored)
        }

        pub fn load() -> Result<Self> {
            let mut e = Self::stored_endpoints()?;
            let setting = |names: [&str; 2]| {
                names.into_iter().find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
            };
            if let Some(gateway) = setting(["OSOM_ZEROCLAW_URL", "MARGIN_ZEROCLAW_URL"]) {
                e = e.with_gateway(&gateway)?;
            }
            for (vars, field) in [
                (["OSOM_SPACE", "MARGIN_SPACE"], &mut e.space),
                (["OSOM_ZEROCLAW_AGENT", "MARGIN_ZEROCLAW_AGENT"], &mut e.agent),
            ] {
                if let Some(value) = setting(vars) {
                    *field = value;
                }
            }
            if e.zeroclaw.is_empty() {
                return Err(format!("Set the \"zeroclaw\" URL in {}", Self::path().display()));
            }
            e.space = space_id(&e.space);
            e.zeroclaw = e.zeroclaw.trim().trim_end_matches('/').into();
            let account = e.account()?;
            #[cfg(target_os = "macos")]
            token::finish_keychain(&account)?;
            token::bind_environment(&account);
            Ok(e)
        }

        pub fn save(&self) -> Result<()> {
            self.account()?;
            // CLI setup may replace the old configuration before the UI has opened it.
            if let Some((_, bytes)) = Self::saved_device()?
                && let Ok(saved) = serde_json::from_slice(&bytes)
            {
                adopt_saved_gateway(&saved)?;
            }
            #[cfg(target_os = "macos")]
            token::finish_keychain(&self.account()?)?;
            let text = serde_json::to_string_pretty(&super::SavedGateway::current(self)).map_err(|e| e.to_string())?;
            crate::spaces::write_atomic(&Self::path(), (text + "\n").as_bytes())
        }

        pub fn save_space(&self) -> Result<()> {
            self.save()
        }
    }

    impl super::UiLayout {
        fn path() -> PathBuf {
            config_dir().join("ui-state.json")
        }

        pub fn load() -> Self {
            std::fs::read(Self::path())
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
                .map(Self::clamped)
                .unwrap_or_default()
        }

        pub fn save(&self) -> Result<()> {
            let text = serde_json::to_string_pretty(&self.clone().clamped()).map_err(|e| e.to_string())?;
            crate::spaces::write_atomic(&Self::path(), (text + "\n").as_bytes())
        }
    }

    /// The device token. Release builds on macOS keep it in the Keychain. Dev
    /// builds (and other platforms) keep it in a `0600` file under
    /// `~/.config/osom/`: every rebuild is a new binary the Keychain no longer
    /// trusts, so it would ask again each time. A release build keeps that
    /// trust from one install to the next only when it is signed with a stable
    /// identity (`scripts/install-osom-mac.sh` uses this Mac's Apple
    /// Development one); an ad-hoc signature, as in CI, is new with each
    /// build. Older tokens can be adopted by their previously saved gateway.
    /// `ZEROCLAW_TOKEN` applies only to the gateway configured at startup.
    pub mod token {
        use crate::Result;
        use std::sync::OnceLock;

        pub(super) const KEYCHAIN: bool = cfg!(all(target_os = "macos", not(debug_assertions)));
        static ENV_GATEWAY: OnceLock<String> = OnceLock::new();

        pub(super) fn bind_environment(account: &str) {
            ENV_GATEWAY.get_or_init(|| account.to_owned());
        }

        #[cfg(target_os = "macos")]
        const SERVICE: &str = "Osom · Gateway device token v2";

        pub fn load(account: &str) -> Option<String> {
            if account.is_empty() { return None; }
            if ENV_GATEWAY.get().is_some_and(|initial| initial == account)
                && let Ok(token) = std::env::var("ZEROCLAW_TOKEN")
                && !token.trim().is_empty()
            {
                return Some(token.trim().into());
            }
            #[cfg(target_os = "macos")]
            if KEYCHAIN {
                let _ = finish_keychain(account);
                let key = super::super::migration::filename(account);
                return security_framework::passwords::get_generic_password(SERVICE, &key)
                    .ok().and_then(|bytes| String::from_utf8(bytes).ok());
            }
            std::fs::read_to_string(file(account)).ok()
                .map(|token| token.trim().to_owned()).filter(|token| !token.is_empty())
        }

        pub fn store(account: &str, token: &str) -> Result<()> {
            if account.is_empty() { return Err("Missing gateway account.".into()); }
            #[cfg(target_os = "macos")]
            if KEYCHAIN {
                let key = super::super::migration::filename(account);
                return security_framework::passwords::set_generic_password(SERVICE, &key, token.trim().as_bytes())
                    .map_err(|e| e.to_string());
            }
            super::super::migration::write_private(&file(account), token.trim().as_bytes(), true)
        }

        pub fn clear(account: &str) -> Result<()> {
            if account.is_empty() { return Ok(()); }
            #[cfg(target_os = "macos")]
            if KEYCHAIN {
                use security_framework_sys::base::errSecItemNotFound;
                let key = super::super::migration::filename(account);
                return match security_framework::passwords::delete_generic_password(SERVICE, &key) {
                    Ok(()) => Ok(()),
                    Err(e) if e.code() == errSecItemNotFound => Ok(()),
                    Err(e) => Err(e.to_string()),
                };
            }
            match std::fs::remove_file(file(account)) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.to_string()),
            }
        }

        #[cfg(target_os = "macos")]
        fn pending_keychain(account: &str) -> std::path::PathBuf {
            super::config_dir().join("keychain-upgrades-v2").join(super::super::migration::filename(account))
        }

        #[cfg(target_os = "macos")]
        pub(super) fn defer_keychain(old: &str, account: &str) -> Result<()> {
            if KEYCHAIN { return migrate_keychain(old, account); }
            let path = pending_keychain(account);
            if !path.try_exists().map_err(|e| e.to_string())? {
                super::super::migration::write_private(&path, old.as_bytes(), false)?;
            }
            Ok(())
        }

        #[cfg(target_os = "macos")]
        pub(super) fn finish_keychain(account: &str) -> Result<()> {
            if !KEYCHAIN { return Ok(()); }
            let path = pending_keychain(account);
            let old = match std::fs::read_to_string(&path) {
                Ok(old) => old,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(format!("{}: {e}", path.display())),
            };
            migrate_keychain(&old, account)?;
            match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("{}: {e}", path.display())),
            }
        }

        #[cfg(target_os = "macos")]
        pub(super) fn migrate_keychain(old: &str, account: &str) -> Result<()> {
            use security_framework::{item::{ItemClass, ItemSearchOptions}, os::macos::keychain::SecKeychain, passwords::get_generic_password};
            use security_framework_sys::base::{errSecDuplicateItem, errSecItemNotFound};
            for service in ["Osom · ZeroClaw device token", "Margin · ZeroClaw device token"] {
                // The stored account spelling identifies the physical item even
                // when the Keychain matches a differently cased query.
                let found = match ItemSearchOptions::new().class(ItemClass::generic_password())
                    .service(service).account(old).load_attributes(true).limit(1).search() {
                    Ok(found) => found,
                    Err(error) if error.code() == errSecItemNotFound => continue,
                    Err(error) => return Err(format!("Read the previous Keychain pairing: {error}")),
                };
                let original = found.first().and_then(|item| item.simplify_dict())
                    .and_then(|mut attributes| attributes.remove("acct"))
                    .ok_or("The previous Keychain pairing has no account name.")?;
                // These services are per user, including when OSOM_CONFIG points to another profile.
                let root = super::home_config_dir("osom").join("keychain");
                let receipt = super::super::migration::filename(&original);
                return super::super::migration::with_owner(&root, &receipt, account, || {
                    let key = super::super::migration::filename(account);
                    match get_generic_password(SERVICE, &key) {
                        Ok(_) => return Ok(()),
                        Err(e) if e.code() == errSecItemNotFound => {}
                        Err(e) => return Err(format!("Read the gateway's Keychain pairing: {e}")),
                    }
                    let bytes = get_generic_password(service, &original)
                        .map_err(|e| format!("Read the previous Keychain pairing: {e}"))?;
                    match SecKeychain::default().and_then(|k| k.add_generic_password(SERVICE, &key, &bytes)) {
                        Ok(()) => Ok(()),
                        Err(e) if e.code() == errSecDuplicateItem => Ok(()),
                        Err(e) => Err(format!("Migrate the Keychain pairing: {e}")),
                    }
                });
            }
            Ok(())
        }

        /// Where it is kept, for messages.
        pub fn location(account: &str) -> String {
            if KEYCHAIN {
                "the Keychain".into()
            } else {
                file(account).display().to_string()
            }
        }

        fn file(account: &str) -> std::path::PathBuf {
            super::super::migration::token_file(&super::config_dir(), account)
        }
    }

    /// This device's UTC offset in seconds at the Unix time `at`, daylight
    /// saving included, from the C library: an iPhone app can't run `date`.
    /// Asked each time, so a clock change while the app runs counts.
    pub fn local_tz_offset_secs(at: i64) -> i64 {
        #[cfg(unix)]
        {
            // SAFETY: `localtime_r` only writes to the `tm` passed in.
            unsafe {
                let time = at as libc::time_t;
                let mut tm: libc::tm = std::mem::zeroed();
                if libc::localtime_r(&time, &mut tm).is_null() { 0 } else { tm.tm_gmtoff as i64 }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = at;
            0
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use crate::{Endpoints, Result, gateway_url, http_client, resolve_url, space_id};
    use wasm_bindgen::JsValue;

    const ENDPOINTS_KEY: &str = "osom.endpoints";
    const SITE_SPACE_KEY: &str = "osom.site-space";

    fn js_err(v: JsValue) -> String {
        v.as_string()
            .or_else(|| js_sys::JSON::stringify(&v).ok().and_then(|s| s.as_string()))
            .unwrap_or_else(|| format!("{v:?}"))
    }

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok().flatten()
    }

    fn tidy(mut e: Endpoints) -> Endpoints {
        e.space = space_id(&e.space);
        e.zeroclaw = e.zeroclaw.trim_end_matches('/').into();
        e
    }

    impl Endpoints {
        /// The gateway on the page's own origin (`/_zeroclaw`, served by
        /// `tailscale serve` on the ZeroClaw host), with no space selected yet.
        pub fn web_defaults() -> Self {
            Self::new("", "/_zeroclaw", "")
        }

        /// Saved browser settings from `localStorage`, if present.
        pub fn load_saved() -> Option<Self> {
            Self::saved_at(ENDPOINTS_KEY)
        }

        fn saved_at(key: &str) -> Option<Self> {
            let raw = storage()?.get_item(key).ok().flatten()?;
            let e: Self = serde_json::from_str(&raw).ok()?;
            (!e.zeroclaw.is_empty()).then(|| tidy(e))
        }

        /// Load endpoints for the browser: the `localStorage` override, else
        /// `config.json` served beside the bundle, else the same-origin defaults.
        pub async fn load_web() -> Result<Self> {
            for key in [ENDPOINTS_KEY, SITE_SPACE_KEY] {
                if let Some(raw) = storage().and_then(|s| s.get_item(key).ok().flatten())
                    && let Ok(saved) = serde_json::from_str::<super::SavedGateway>(&raw)
                    && let Some(old) = saved.legacy_account()
                    && let Ok(account) = saved.endpoints.account()
                {
                    token::adopt(key, &raw, old, &account).await?;
                }
            }
            if let Some(saved) = Self::load_saved() {
                return Ok(saved);
            }
            let site = Self::site_defaults().await;
            Ok(Self::load_saved().unwrap_or(site))
        }

        pub async fn site_defaults() -> Self {
            let published = Self::published_site().await;
            let site = super::site_connection(published, Self::saved_at(SITE_SPACE_KEY)).unwrap_or_else(Self::web_defaults);
            let _ = site.save_at(SITE_SPACE_KEY);
            site
        }

        async fn published_site() -> Option<Self> {
            let response = http_client().get(resolve_url("/config.json"))
                .header(reqwest::header::ACCEPT, "application/json")
                .fetch_cache_no_store()
                .timeout(std::time::Duration::from_secs(5))
                .send().await.ok()?;
            if !response.status().is_success() {
                return None;
            }
            let bytes = response.bytes().await.ok()?;
            let mut site: Self = serde_json::from_slice(&bytes).ok()?;
            if site.zeroclaw.is_empty() {
                site.zeroclaw = Self::web_defaults().zeroclaw;
            }
            site.zeroclaw = gateway_url(&site.zeroclaw, true).ok()?.into();
            let site = tidy(site);
            // `scripts/dev-osom --web` signs its pages in with the dev
            // profile's device token, once per page load: an Unpair in the
            // page holds until it reloads. A release build never reads it.
            #[cfg(debug_assertions)]
            {
                use std::sync::atomic::{AtomicBool, Ordering};
                static SEEDED: AtomicBool = AtomicBool::new(false);
                #[derive(serde::Deserialize)]
                struct Dev {
                    dev_token: Option<String>,
                }
                if let Ok(Dev { dev_token: Some(dev) }) = serde_json::from_slice(&bytes)
                    && let Ok(account) = site.account()
                    && !SEEDED.swap(true, Ordering::Relaxed)
                {
                    let _ = token::store(&account, &dev);
                }
            }
            Some(site)
        }

        pub fn save(&self) -> Result<()> {
            self.save_at(ENDPOINTS_KEY)
        }

        /// Selecting a space on the site's gateway should still follow config.json on the next launch.
        pub fn save_space(&self) -> Result<()> {
            let key = if Self::load_saved().is_some() { ENDPOINTS_KEY } else { SITE_SPACE_KEY };
            self.save_at(key)
        }

        fn save_at(&self, key: &str) -> Result<()> {
            let s = storage().ok_or_else(|| "browser storage is unavailable".to_string())?;
            let text = serde_json::to_string(&super::SavedGateway::current(self)).map_err(|e| e.to_string())?;
            s.set_item(key, &text).map_err(js_err)
        }

        pub fn use_site_gateway(&self) -> Result<()> {
            self.save_at(SITE_SPACE_KEY)?;
            storage().ok_or_else(|| "browser storage is unavailable".to_string())?
                .remove_item(ENDPOINTS_KEY).map_err(js_err)
        }
    }

    const LAYOUT_KEY: &str = "osom.layout";

    impl super::UiLayout {
        pub fn load() -> Self {
            storage()
                .and_then(|s| s.get_item(LAYOUT_KEY).ok().flatten())
                .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
                .map(Self::clamped)
                .unwrap_or_default()
        }

        pub fn save(&self) -> Result<()> {
            let s = storage().ok_or_else(|| "browser storage is unavailable".to_string())?;
            let text = serde_json::to_string(&self.clone().clamped()).map_err(|e| e.to_string())?;
            s.set_item(LAYOUT_KEY, &text).map_err(js_err)
        }
    }

    /// Device token kept in `localStorage`, scoped by gateway account.
    pub mod token {
        use super::{Result, js_err, storage};
        use wasm_bindgen::prelude::*;

        #[wasm_bindgen(module = "/src/storage/browser_migration.js")]
        extern "C" {
            #[wasm_bindgen(catch, js_name = adoptBrowserPairing)]
            async fn adopt_pairing(config_key: &str, snapshot: &str, legacy_key: &str, owner_key: &str,
                account: &str, adopted_key: &str) -> std::result::Result<JsValue, JsValue>;
        }

        pub(super) async fn adopt(config: &str, snapshot: &str, old: &str, account: &str) -> Result<()> {
            let old = crate::encode(old);
            adopt_pairing(config, snapshot, &format!("osom.token.{old}"), &format!("osom.v2.owner.{old}"), account,
                &format!("osom.v2.adopted.{}", crate::encode(account))).await.map_err(js_err)?;
            Ok(())
        }

        pub fn load(account: &str) -> Option<String> {
            let store = storage()?;
            let get = |key: &str| store.get_item(key).ok().flatten()
                .map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
            let url = reqwest::Url::parse(account).ok()?;
            get(&crate::storage::web_token_key(account))
                .or_else(|| get(&format!("osom.v2.adopted.{}", crate::encode(account))))
                .or_else(|| {
                    // A relative v1 token was already isolated by the page origin, including its scheme.
                    let origin = web_sys::window()?.location().origin().ok()?;
                    if url.origin().ascii_serialization() != origin { return None; }
                    get(&format!("osom.token.{}", crate::encode(url.path().trim_end_matches('/'))))
                })
        }

        pub fn store(account: &str, token: &str) -> Result<()> {
            if account.is_empty() { return Err("Missing gateway account.".into()); }
            let s = storage().ok_or_else(|| "browser storage is unavailable".to_string())?;
            s.set_item(&crate::storage::web_token_key(account), token.trim()).map_err(js_err)
        }

        pub fn clear(account: &str) -> Result<()> {
            if account.is_empty() { return Ok(()); }
            let Some(s) = storage() else { return Ok(()) };
            let _ = s.remove_item(&crate::storage::web_token_key(account));
            let _ = s.remove_item(&format!("osom.v2.adopted.{}", crate::encode(account)));
            if let Ok(url) = reqwest::Url::parse(account)
                && let Some(origin) = web_sys::window().and_then(|w| w.location().origin().ok())
                && url.origin().ascii_serialization() == origin
            {
                let _ = s.remove_item(&format!("osom.token.{}", crate::encode(url.path().trim_end_matches('/'))));
            }
            Ok(())
        }

        pub fn location(_account: &str) -> String {
            "browser storage".into()
        }
    }

    /// This browser's UTC offset in seconds east of UTC at the Unix time
    /// `at`, daylight saving included.
    pub fn local_tz_offset_secs(at: i64) -> i64 {
        let mins_west = js_sys::Date::new(&JsValue::from_f64(at as f64 * 1000.0)).get_timezone_offset();
        -(mins_west.round() as i64) * 60
    }

    fn clipboard_write(text: &str) -> Option<js_sys::Promise> {
        use wasm_bindgen::JsCast;
        let clipboard = js_sys::Reflect::get(&web_sys::window()?.navigator(), &"clipboard".into()).ok()?;
        let write = js_sys::Reflect::get(&clipboard, &"writeText".into()).ok()?.dyn_into::<js_sys::Function>().ok()?;
        write.call1(&clipboard, &JsValue::from_str(text)).ok()?.dyn_into().ok()
    }

    pub fn copy_to_clipboard(text: &str) -> bool {
        clipboard_write(text).is_some()
    }

    /// Show successful copy feedback only after the browser has written the text.
    pub fn copy_to_clipboard_confirmed(text: &str) -> impl Future<Output = bool> + use<> {
        // Start the write inside the click handler while the browser grants user activation.
        let write = clipboard_write(text);
        async move {
            let Some(write) = write else { return false };
            wasm_bindgen_futures::JsFuture::from(write).await.is_ok()
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use imp::{config_dir, use_home};
#[cfg(target_arch = "wasm32")]
pub use imp::{copy_to_clipboard, copy_to_clipboard_confirmed};

/// Gateways this device has paired with, so Connection can list them again
/// ("Used before"). Token stores are keyed by a digest of the gateway URL and
/// cannot name their gateways. The browser keeps no list: it reaches another
/// gateway through that gateway's own site.
pub(crate) mod known {
    use crate::Result;
    #[cfg(not(target_arch = "wasm32"))]
    use std::path::{Path, PathBuf};

    #[cfg(not(target_arch = "wasm32"))]
    fn path() -> PathBuf {
        super::imp::config_dir().join("known-gateways-v2.json")
    }

    /// The gateway accounts (full URLs) paired on this device, oldest first.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn list() -> Vec<String> {
        list_at(&path())
    }
    #[cfg(target_arch = "wasm32")]
    pub fn list() -> Vec<String> {
        Vec::new()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn remember(account: &str) -> Result<()> {
        remember_at(&path(), account)
    }
    #[cfg(target_arch = "wasm32")]
    pub fn remember(_: &str) -> Result<()> {
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn forget(account: &str) -> Result<()> {
        forget_at(&path(), account)
    }
    #[cfg(target_arch = "wasm32")]
    pub fn forget(_: &str) -> Result<()> {
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn list_at(path: &Path) -> Vec<String> {
        std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn write_at(path: &Path, accounts: &[String]) -> Result<()> {
        let text = serde_json::to_string_pretty(accounts).map_err(|e| e.to_string())?;
        crate::spaces::write_atomic(path, (text + "\n").as_bytes())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn remember_at(path: &Path, account: &str) -> Result<()> {
        let mut accounts = list_at(path);
        if accounts.iter().any(|known| known == account) {
            return Ok(());
        }
        accounts.push(account.to_owned());
        write_at(path, &accounts)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn forget_at(path: &Path, account: &str) -> Result<()> {
        let mut accounts = list_at(path);
        let before = accounts.len();
        accounts.retain(|known| known != account);
        if accounts.len() == before {
            return Ok(());
        }
        write_at(path, &accounts)
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    #[test]
    fn a_gateway_is_listed_once_until_it_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known.json");
        assert!(list_at(&path).is_empty());
        remember_at(&path, "https://home.test:8444").unwrap();
        remember_at(&path, "https://work.test").unwrap();
        remember_at(&path, "https://home.test:8444").unwrap();
        assert_eq!(list_at(&path), ["https://home.test:8444", "https://work.test"]);
        forget_at(&path, "https://home.test:8444").unwrap();
        forget_at(&path, "https://never.test").unwrap();
        assert_eq!(list_at(&path), ["https://work.test"]);
    }
}
pub use imp::{local_tz_offset_secs, token};

/// Where a browser keeps its device token for the gateway `account`
/// (`Endpoints::account`), in `localStorage`.
#[cfg(any(target_arch = "wasm32", test))]
fn web_token_key(account: &str) -> String {
    format!("osom.v2.token.{}", crate::encode(account))
}

#[cfg(all(test, unix))]
mod local_time_tests {
    /// The offset in effect at each instant, daylight saving included: not
    /// UTC (an iPhone once got 0), and not the offset of the moment the app
    /// started.
    #[test]
    fn the_local_offset_follows_daylight_saving() {
        unsafe extern "C" {
            fn tzset();
        }
        // SAFETY: no other test of this crate reads or writes `TZ`, and
        // `tzset` only rereads it.
        unsafe {
            std::env::set_var("TZ", "CET-1CEST,M3.5.0,M10.5.0/3");
            tzset();
        }
        let winter = 1_767_225_600; // 2026-01-01 00:00 UTC
        let summer = 1_782_864_000; // 2026-07-01 00:00 UTC
        assert_eq!(super::local_tz_offset_secs(winter), 3600);
        assert_eq!(super::local_tz_offset_secs(summer), 7200);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::imp::platform_config_dir;
    use std::path::Path;

    use crate::Endpoints;

    #[test]
    fn a_browser_keeps_its_token_under_the_encoded_site_gateway() {
        // Browsers already hold tokens under this key: it must not change.
        let site = Endpoints::new("", "http://localhost:8080/_zeroclaw", "").account().unwrap();
        assert_eq!(super::web_token_key(&site), "osom.v2.token.http%3A%2F%2Flocalhost%3A8080%2F_zeroclaw");
    }

    #[test]
    fn an_installed_iphone_profile_recovers_only_after_confirming_its_original_url() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let old = "phone.test";
        let saved = Endpoints::new("family", "https://phone.test", "family");
        let other = Endpoints::new("family", "http://phone.test", "family");
        let old_space = root.join("spaces").join(old).join("family");
        let replica = crate::spaces::Replica::open(&old_space, "phone").unwrap();
        replica.write("draft.md", b"offline", None).unwrap();
        std::fs::write(root.join("token-phone.test"), b"phone-pairing").unwrap();

        for bundle in [&saved, &other] {
            assert!(bundle.clone().prepare_installed_gateway(root).unwrap().space.is_empty());
            assert!(!super::migration::spaces(root, &bundle.account().unwrap()).exists());
        }
        let account = saved.account().unwrap();
        super::migration::confirm_owner(root, old, &account).unwrap();
        super::migration::migrate_files(root, &root.join("margin"), old, &account).unwrap();
        assert_eq!(saved.clone().prepare_installed_gateway(root).unwrap(), saved);
        let registry = crate::SpaceRegistry::with(super::migration::spaces(root, &account), crate::ZeroClaw::new(&saved.zeroclaw, None));
        assert_eq!(registry.cached().iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["family"]);
        let recovered = crate::spaces::Replica::open(&super::migration::spaces(root, &account).join("family"), "phone").unwrap();
        assert_eq!(recovered.pending(), 1);
        assert_eq!(recovered.read("draft.md").unwrap().unwrap(), b"offline");
        assert_eq!(std::fs::read(super::migration::token_file(root, &account)).unwrap(), b"phone-pairing");
        assert!(super::migration::confirm_owner(root, old, &other.account().unwrap()).is_err());
    }

    #[test]
    fn the_site_keeps_its_space_offline_and_follows_a_published_gateway_change() {
        let selected = Endpoints::new("family", "https://home.example", "family_agent");
        let same_site = Endpoints::new("", "https://HOME.example:443", "");
        let migrated = Endpoints::new("", "https://new.example", "");
        assert_eq!(super::site_connection(None, None), None);
        assert_eq!(super::site_connection(None, Some(selected.clone())), Some(selected.clone()));
        assert_eq!(super::site_connection(Some(same_site), Some(selected.clone())), Some(selected.clone()));
        assert_eq!(super::site_connection(Some(migrated.clone()), Some(selected)), Some(migrated));
    }

    #[test]
    fn ios_uses_application_support_instead_of_readonly_container_root() {
        let home = Path::new("/private/var/mobile/Containers/Data/Application/TEST-UUID");
        assert_eq!(
            platform_config_dir(home, "osom", true),
            home.join("Library/Application Support/osom")
        );
        assert_eq!(
            platform_config_dir(home, "osom", false),
            home.join(".config/osom")
        );
    }

    #[test]
    fn ui_layout_preserves_folded_topics_and_reads_older_files() {
        let old: super::UiLayout = serde_json::from_str(r#"{"left_open":true,"chat_open":false,"left_width":240.0,"chat_width":320.0}"#).unwrap();
        assert!(old.folded_topics.is_empty());
        assert!(!old.chat_open);

        let mut layout = old;
        layout.folded_topics.insert("personal".into(), ["people".into(), "house".into()].into_iter().collect());
        layout.folded_topics.insert("empty".into(), Default::default());
        let saved = serde_json::to_string(&layout.clamped()).unwrap();
        let reloaded: super::UiLayout = serde_json::from_str(&saved).unwrap();
        assert_eq!(reloaded.folded_topics.len(), 1);
        assert!(reloaded.folded_topics["personal"].contains("people"));
        assert!(reloaded.folded_topics["personal"].contains("house"));
        assert_eq!(reloaded.theme, super::ThemePreference::System);
    }

    #[test]
    fn ui_layout_persists_theme_preference_and_defaults_to_system() {
        let old: super::UiLayout = serde_json::from_str(r#"{"left_open":true}"#).unwrap();
        assert_eq!(old.theme, super::ThemePreference::System);

        for (pref, expected_json) in [
            (super::ThemePreference::System, r#""theme":"system""#),
            (super::ThemePreference::Light, r#""theme":"light""#),
            (super::ThemePreference::Dark, r#""theme":"dark""#),
        ] {
            let layout = super::UiLayout { theme: pref, ..Default::default() };
            let saved = serde_json::to_string(&layout).unwrap();
            assert!(saved.contains(expected_json), "expected {expected_json} in {saved}");
            let reloaded: super::UiLayout = serde_json::from_str(&saved).unwrap();
            assert_eq!(reloaded.theme, pref);
        }
    }
}
