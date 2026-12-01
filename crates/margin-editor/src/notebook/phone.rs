//! The notebook on a phone (`Host::phone`): a phone's bar across the top,
//! with the way back, the title and Save; the tools in a bar at the bottom,
//! in reach of a thumb and, while the keyboard is up, just above it.
use super::{HostBar, Writing};
use crate::prelude::*;
use crate::ui;

/// The bar across the top: the app's way back (or its Notes menu), the
/// title (the app's crumb, else the note's `title`) with where the page
/// stands under it ("Edited", "Saved"), the app's actions and Save.
#[component]
pub(super) fn PhoneBar(writing: Writing, bar: Option<HostBar>, menu: Option<Signal<bool>>, title: String) -> Element {
    let status = writing.page_status();
    let title = bar.as_ref().map(|b| b.crumb.clone()).filter(|c| !c.is_empty()).unwrap_or(title);
    let back = bar.as_ref().and_then(|b| b.back.clone());
    let actions = bar.map(|b| b.actions).unwrap_or_default();
    let leading = menu.filter(|_| back.is_none()).map(|mut open| {
        rsx! { ui::BarButton { id: "notes-menu", label: "Notes", text: "Notes", onclick: move |_| { let shown = open(); open.set(!shown); } } }
    });
    let subtitle = status.as_ref().map(|s| s.note.clone()).unwrap_or_default();
    let save = status.filter(|_| !writing.read_only).map(|s| s.can_save);
    rsx! {
        ui::NavBar { id: "doc-bar", title, subtitle, leading,
            back_label: back.as_ref().map(|b| b.label.clone()),
            onback: back.map(|b| b.onclick),
            actions: rsx! {
                for a in actions {
                    ui::BarButton { key: "{a.label}", label: a.label.clone(), icon: a.icon, onclick: move |_| a.onclick.call(()) }
                }
                if let Some(can_save) = save {
                    ui::BarButton { id: "save-page", label: "Save", text: "Save", primary: true, disabled: !can_save, onclick: move |_| writing.save_page() }
                }
            },
        }
    }
}

/// The bar of tools at the bottom: the view, a table, undo and redo, the
/// comments. Its buttons are a finger's size.
pub(super) const TOOLS: &str = "flex-none flex items-center justify-between gap-1 h-12 px-2 bg-page border-0 border-t border-solid border-line [&_.ui-btn.icon]:w-10 [&_.ui-btn.icon]:h-10 [&_.ui-btn.icon]:rounded-lg [&_.tool-icon]:w-5 [&_.tool-icon]:h-5 [&_.tool-icon_svg]:w-5 [&_.tool-icon_svg]:h-5 [&_.ui-segment]:h-8 [&_.ui-segment]:px-2.5 [&_.ui-segment]:!text-body";
