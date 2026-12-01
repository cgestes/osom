//! What a phone's hand feels: a tick for a choice (a tab, a box ticked) and
//! a tap for an action done (a message sent, a chat filed). Elsewhere,
//! nothing.

/// The feel of a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Haptic {
    /// A choice changed: a tab, a box.
    Selection,
    /// Something done: sent, filed, created.
    Tap,
}

/// Play `kind` on an iPhone; elsewhere do nothing.
pub fn play(kind: Haptic) {
    #[cfg(target_os = "ios")]
    {
        use objc2::MainThreadMarker;
        use objc2_ui_kit::{UIImpactFeedbackGenerator, UISelectionFeedbackGenerator};
        let Some(mtm) = MainThreadMarker::new() else { return };
        match kind {
            Haptic::Selection => UISelectionFeedbackGenerator::new(mtm).selectionChanged(),
            // A light tap: the default impact, at half its strength.
            Haptic::Tap => UIImpactFeedbackGenerator::new(mtm).impactOccurredWithIntensity(0.5),
        }
    }
    #[cfg(not(target_os = "ios"))]
    let _ = kind;
}
