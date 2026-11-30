//! The URLs the system asks the app to open, in order, including the one it
//! was launched with: a link in one of the app's URL schemes, or a Universal
//! Link. The Apple windows receive them (`apple_links.m`); elsewhere none
//! arrive.
use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use std::sync::{Mutex, OnceLock};

struct Opened {
    sender: UnboundedSender<String>,
    receiver: Mutex<Option<UnboundedReceiver<String>>>,
}

fn opened() -> &'static Opened {
    static OPENED: OnceLock<Opened> = OnceLock::new();
    OPENED.get_or_init(|| {
        let (sender, receiver) = unbounded();
        Opened {
            sender,
            receiver: Mutex::new(Some(receiver)),
        }
    })
}

/// The URLs opened so far and those still to come. Only the first call gets
/// them; the later ones get `None`.
pub fn take() -> Option<UnboundedReceiver<String>> {
    opened().receiver.lock().ok()?.take()
}

#[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(dead_code))]
fn push(url: String) {
    let _ = opened().sender.unbounded_send(url);
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[unsafe(no_mangle)]
extern "C" fn margin_open_url(url: *const std::ffi::c_char) {
    if url.is_null() {
        return;
    }
    // `apple_links.m` passes a NUL-terminated UTF-8 string it keeps alive for the call.
    let url = unsafe { std::ffi::CStr::from_ptr(url) };
    push(url.to_string_lossy().into_owned());
}

#[cfg(test)]
mod tests {
    #[test]
    fn urls_wait_for_the_one_who_takes_them() {
        super::push("osom://go/home".into());
        let mut urls = super::take().expect("the first taker");
        assert!(super::take().is_none(), "only one taker");
        super::push("osom://go/work".into());
        assert_eq!(urls.try_recv().ok().as_deref(), Some("osom://go/home"));
        assert_eq!(urls.try_recv().ok().as_deref(), Some("osom://go/work"));
    }

    /// On iOS, links reach the delegate of the scene each app declares: it
    /// must be the class `apple_links.m` implements, or the app shows nothing.
    #[test]
    fn each_app_runs_in_the_scene_whose_delegate_receives_its_links() {
        let delegate = "MarginSceneDelegate";
        assert!(include_str!("apple_links.m").contains(&format!("@implementation {delegate}\n")));
        for (app, manifest) in [
            ("margin", include_str!("../../margin/Dioxus.toml")),
            ("osom", include_str!("../../osom/Dioxus.toml")),
        ] {
            let manifest: toml::Table = manifest.parse().unwrap();
            let scene = &manifest["ios"]["plist"]["UIApplicationSceneManifest"];
            assert_eq!(scene["UIApplicationSupportsMultipleScenes"].as_bool(), Some(false), "{app}");
            let application = &scene["UISceneConfigurations"]["UIWindowSceneSessionRoleApplication"][0];
            assert_eq!(application["UISceneDelegateClassName"].as_str(), Some(delegate), "{app}");
        }
    }
}
