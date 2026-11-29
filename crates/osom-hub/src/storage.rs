//! Where Osom keeps its settings and the paired device token: `~/.config/osom/`
//! and the macOS Keychain on native (reading what Margin left in
//! `~/.config/margin/` when there is nothing newer), `localStorage` and an
//! optional `config.json` beside the page in a browser.
use serde::{Deserialize, Serialize};

/// Persisted shell panel layout (open state and pixel widths).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiLayout {
    #[serde(default = "default_true")]
    pub left_open: bool,
    #[serde(default = "default_true")]
    pub chat_open: bool,
    #[serde(default = "default_left_width")]
    pub left_width: f64,
    #[serde(default = "default_chat_width")]
    pub chat_width: f64,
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
        }
    }
}

impl UiLayout {
    pub fn clamped(mut self) -> Self {
        self.left_width = self.left_width.clamp(170.0, 420.0);
        self.chat_width = self.chat_width.clamp(260.0, 640.0);
        self
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use crate::{Endpoints, Result, space_id};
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

    fn home_config_dir(app: &str) -> PathBuf {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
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

    /// Stored at `~/.config/osom/config.json` (or `OSOM_CONFIG`, or the older
    /// `MARGIN_TOPICS_CONFIG`; read from `~/.config/margin/topics.json` while
    /// there is nothing newer). Fields can be overridden with `OSOM_SPACE`,
    /// `OSOM_ZEROCLAW_URL` and `OSOM_ZEROCLAW_AGENT` (or the `MARGIN_` ones).
    impl Endpoints {
        pub fn path() -> PathBuf {
            config_override().unwrap_or_else(|| config_dir().join("config.json"))
        }

        /// Where the settings may be, first found wins: this device's own
        /// (`path`), the older Margin file, then on iPhone and iPad the
        /// settings `install-osom-ios.sh` puts beside the app. The pairing
        /// token is never among them; it stays on the device.
        fn sources() -> Vec<PathBuf> {
            let mut sources = vec![Self::path()];
            if config_override().is_none() {
                sources.push(legacy_margin_dir().join("topics.json"));
            }
            #[cfg(target_os = "ios")]
            sources.extend(std::env::current_exe().ok().map(|exe| exe.with_file_name("config.json")));
            sources
        }

        pub fn load() -> Result<Self> {
            let found = Self::sources().into_iter().find(|path| path.exists());
            let mut e: Endpoints = match found.map(|path| (std::fs::read(&path), path)) {
                Some((Ok(bytes), path)) => serde_json::from_slice(&bytes).map_err(|err| format!("{}: {err}", path.display()))?,
                _ => Endpoints::default(),
            };
            for (vars, field) in [
                (["OSOM_SPACE", "MARGIN_SPACE"], &mut e.space),
                (["OSOM_ZEROCLAW_URL", "MARGIN_ZEROCLAW_URL"], &mut e.zeroclaw),
                (["OSOM_ZEROCLAW_AGENT", "MARGIN_ZEROCLAW_AGENT"], &mut e.agent),
            ] {
                for var in vars {
                    if let Ok(v) = std::env::var(var)
                        && !v.is_empty()
                    {
                        *field = v;
                        break;
                    }
                }
            }
            if e.zeroclaw.is_empty() {
                return Err(format!("Set the \"zeroclaw\" URL in {}", Self::path().display()));
            }
            e.space = space_id(&e.space);
            e.zeroclaw = e.zeroclaw.trim_end_matches('/').into();
            Ok(e)
        }

        pub fn save(&self) -> Result<()> {
            let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
            crate::spaces::write_atomic(&Self::path(), (text + "\n").as_bytes())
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
            let text = serde_json::to_string_pretty(&self.clamped()).map_err(|e| e.to_string())?;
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
    /// build. Margin's older token is read when there is no newer one.
    /// `ZEROCLAW_TOKEN` overrides both.
    pub mod token {
        use crate::{Result, encode};

        const KEYCHAIN: bool = cfg!(all(target_os = "macos", not(debug_assertions)));

        #[cfg(target_os = "macos")]
        const SERVICE: &str = "Osom · ZeroClaw device token";
        #[cfg(target_os = "macos")]
        const LEGACY_SERVICE: &str = "Margin · ZeroClaw device token";

        pub fn load(account: &str) -> Option<String> {
            if let Ok(t) = std::env::var("ZEROCLAW_TOKEN")
                && !t.trim().is_empty()
            {
                return Some(t.trim().into());
            }
            if KEYCHAIN {
                #[cfg(target_os = "macos")]
                {
                    if let Ok(b) = security_framework::passwords::get_generic_password(SERVICE, account)
                        && let Ok(s) = String::from_utf8(b)
                    {
                        return Some(s);
                    }
                    return security_framework::passwords::get_generic_password(LEGACY_SERVICE, account)
                        .ok()
                        .and_then(|b| String::from_utf8(b).ok());
                }
            }
            let legacy = super::legacy_margin_dir().join(format!("token-{}", encode(account)));
            read_trimmed(&file(account)).or_else(|| read_trimmed(&legacy))
        }

        fn read_trimmed(path: &std::path::Path) -> Option<String> {
            std::fs::read_to_string(path)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        }

        pub fn store(account: &str, token: &str) -> Result<()> {
            if KEYCHAIN {
                #[cfg(target_os = "macos")]
                return security_framework::passwords::set_generic_password(SERVICE, account, token.as_bytes())
                    .map_err(|e| e.to_string());
            }
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let path = file(account);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&path)
                .map_err(|e| e.to_string())?;
            f.write_all(token.as_bytes()).map_err(|e| e.to_string())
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
            super::config_dir().join(format!("token-{}", encode(account)))
        }
    }

    /// This device's local UTC offset in seconds (cached once per process).
    pub fn local_tz_offset_secs() -> i64 {
        use std::sync::OnceLock;
        static OFFSET: OnceLock<i64> = OnceLock::new();
        *OFFSET.get_or_init(|| {
            #[cfg(all(unix, not(target_os = "ios")))]
            {
                std::process::Command::new("date")
                    .arg("+%z")
                    .output()
                    .ok()
                    .and_then(|o| o.status.success().then_some(o.stdout))
                    .and_then(|b| String::from_utf8(b).ok())
                    .and_then(|s| margin_core::dates::parse_tz_offset(&s))
                    .unwrap_or(0)
            }
            #[cfg(not(all(unix, not(target_os = "ios"))))]
            {
                0
            }
        })
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use crate::{Endpoints, Result, http_client, request, space_id};
    use reqwest::Method;
    use wasm_bindgen::JsValue;

    const ENDPOINTS_KEY: &str = "osom.endpoints";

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
            let raw = storage()?.get_item(ENDPOINTS_KEY).ok().flatten()?;
            let e: Self = serde_json::from_str(&raw).ok()?;
            (!e.zeroclaw.is_empty()).then(|| tidy(e))
        }

        /// Load endpoints for the browser: the `localStorage` override, else
        /// `config.json` served beside the bundle, else the same-origin defaults.
        pub async fn load_web() -> Result<Self> {
            if let Some(saved) = Self::load_saved() {
                return Ok(saved);
            }
            Ok(Self::site_defaults().await)
        }

        pub async fn site_defaults() -> Self {
            let client = http_client();
            if let Ok(r) = request(
                &client,
                Method::GET,
                "config.json".into(),
                vec![("Accept".into(), "application/json".into())],
                None,
            )
            .await
                && (200..300).contains(&r.status)
                && let Ok(mut e) = serde_json::from_str::<Self>(&r.body)
            {
                if e.zeroclaw.is_empty() {
                    e.zeroclaw = "/_zeroclaw".into();
                }
                return tidy(e);
            }
            Self::web_defaults()
        }

        pub fn save(&self) -> Result<()> {
            let s = storage().ok_or_else(|| "browser storage is unavailable".to_string())?;
            let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
            s.set_item(ENDPOINTS_KEY, &text).map_err(js_err)
        }

        pub fn clear_saved() {
            if let Some(s) = storage() {
                let _ = s.remove_item(ENDPOINTS_KEY);
            }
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
            let text = serde_json::to_string(&self.clamped()).map_err(|e| e.to_string())?;
            s.set_item(LAYOUT_KEY, &text).map_err(js_err)
        }
    }

    /// Device token kept in `localStorage`, scoped by gateway account.
    pub mod token {
        use super::{Result, js_err, storage};

        fn key(account: &str) -> String {
            format!("osom.token.{}", crate::encode(account))
        }

        pub fn load(account: &str) -> Option<String> {
            storage()?
                .get_item(&key(account))
                .ok()
                .flatten()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        }

        pub fn store(account: &str, token: &str) -> Result<()> {
            let s = storage().ok_or_else(|| "browser storage is unavailable".to_string())?;
            s.set_item(&key(account), token.trim()).map_err(js_err)
        }

        pub fn location(_account: &str) -> String {
            "browser storage".into()
        }
    }

    /// This browser's local UTC offset in seconds east of UTC.
    pub fn local_tz_offset_secs() -> i64 {
        let mins_west = js_sys::Date::new_0().get_timezone_offset();
        -(mins_west.round() as i64) * 60
    }

    /// Best-effort write to the browser clipboard (`navigator.clipboard.writeText`).
    pub fn copy_to_clipboard(text: &str) -> bool {
        use wasm_bindgen::JsCast;
        let Some(win) = web_sys::window() else {
            return false;
        };
        let Ok(clipboard) = js_sys::Reflect::get(&win.navigator(), &"clipboard".into()) else {
            return false;
        };
        let Ok(write) = js_sys::Reflect::get(&clipboard, &"writeText".into())
            .and_then(|v| v.dyn_into::<js_sys::Function>())
        else {
            return false;
        };
        write.call1(&clipboard, &JsValue::from_str(text)).is_ok()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use imp::config_dir;
#[cfg(target_arch = "wasm32")]
pub use imp::copy_to_clipboard;
pub use imp::{local_tz_offset_secs, token};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::imp::platform_config_dir;
    use std::path::Path;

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
}
