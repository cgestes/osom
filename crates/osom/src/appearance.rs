//! Appearance preference (`System`, `Light`, `Dark`): resolves against the
//! live OS/browser theme, keeps native window chrome and web root attributes in
//! sync, and renders the segmented switch in the status & settings menu.
use super::*;
use hub::ThemePreference;
use margin_runtime::theme::{self, Theme};

const OPTIONS: [(&str, &str, &str, ThemePreference); 3] = [
    ("osom-theme-system", "System", "Follow system appearance", ThemePreference::System),
    ("osom-theme-light", "Light", "Always use light mode", ThemePreference::Light),
    ("osom-theme-dark", "Dark", "Always use dark mode", ThemePreference::Dark),
];

/// Convert a user preference into a platform window override (`None` = follow system).
pub(super) fn platform_override(pref: ThemePreference) -> Option<Theme> {
    match pref {
        ThemePreference::System => None,
        ThemePreference::Light => Some(Theme::Light),
        ThemePreference::Dark => Some(Theme::Dark),
    }
}

/// Resolve a user preference against the current OS/browser appearance.
pub(super) fn resolve(pref: ThemePreference, system: Theme) -> Theme {
    platform_override(pref).unwrap_or(system)
}

/// Subscribe to OS/browser appearance changes, resolve the active theme, and
/// synchronize the platform window / document whenever either changes.
pub(super) fn use_theme(pref: Signal<ThemePreference>) -> Theme {
    let system = theme::use_system_theme();
    let resolved = resolve(pref(), system());
    use_effect(move || {
        let pref = pref();
        theme::apply(platform_override(pref), resolve(pref, system()));
    });
    resolved
}

/// Segmented appearance switch (`System` · `Light` · `Dark`) for the status &
/// settings menu.
#[component]
pub(super) fn ThemeSwitch() -> Element {
    let ui = use_context::<Ui>();
    let current = (ui.theme)();
    let items = OPTIONS
        .iter()
        .map(|&(id, label, tip, mode)| Segment {
            id: id.into(),
            label,
            tip: Some(tip),
            selected: current == mode,
        })
        .collect();

    rsx! {
        div { id: "osom-appearance", class: "flex items-center justify-between gap-2 px-2 py-1",
            span { class: "text-muted text-small", "Appearance" }
            Segmented {
                label: "Appearance",
                items,
                onselect: move |i| {
                    if let Some(&(_, _, _, next)) = OPTIONS.get(i) {
                        ui.set_theme(next);
                    }
                },
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn resolve_follows_system_or_pins_explicit_mode() {
        assert_eq!(resolve(ThemePreference::System, Theme::Light), Theme::Light);
        assert_eq!(resolve(ThemePreference::System, Theme::Dark), Theme::Dark);
        assert_eq!(resolve(ThemePreference::Light, Theme::Dark), Theme::Light);
        assert_eq!(resolve(ThemePreference::Dark, Theme::Light), Theme::Dark);
    }

    #[test]
    fn platform_override_leaves_system_unpinned() {
        assert_eq!(platform_override(ThemePreference::System), None);
        assert_eq!(platform_override(ThemePreference::Light), Some(Theme::Light));
        assert_eq!(platform_override(ThemePreference::Dark), Some(Theme::Dark));
    }
}
