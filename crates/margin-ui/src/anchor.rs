//! A popover that hangs from the control that opens it. `MenuButton` shows
//! one under its trigger, or over it when there is no room below, always
//! inside the window, and closes it on Escape, a press outside or the focus
//! leaving it. `place` is the arithmetic; `Combobox` places its list with it.
use super::{Popover, focus_mounted};
use crate::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use dioxus_native::NodeHandle;

/// Room kept between a popover and the window's edges.
const VIEWPORT_PAD: f64 = 8.0;
/// Room between a `MenuButton`'s trigger and its popover.
const GAP: f64 = 6.0;

/// A mounted element: Blitz's node natively, Dioxus' handle in a browser.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type DomHandle = NodeHandle;
#[cfg(target_arch = "wasm32")]
pub(crate) type DomHandle = std::rc::Rc<MountedData>;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn capture_handle(e: &MountedEvent) -> Option<DomHandle> {
    e.downcast::<NodeHandle>().cloned()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn capture_handle(e: &MountedEvent) -> Option<DomHandle> {
    Some(e.data())
}

/// Which edges of a popover and its trigger line up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// Left edges: the popover opens towards the right.
    #[default]
    Start,
    /// Right edges: the popover opens towards the left, as from a header's end.
    End,
}

/// A box in the window, in CSS pixels from its top left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Which side of its trigger a popover opens on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Side {
    /// Below: the popover's top edge.
    Below { top: f64 },
    /// Above: the popover's bottom edge, measured up from the window's bottom.
    Above { bottom: f64 },
}

/// Where a popover goes: its `position: fixed` offsets, its width, and the
/// tallest it may grow before it scrolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub left: f64,
    pub width: f64,
    pub side: Side,
    pub max_height: f64,
}

impl Placement {
    /// The offsets and width, as a `style` for a `position: fixed` element.
    pub(crate) fn style(&self) -> String {
        let edge = match self.side {
            Side::Below { top } => format!("top:{top:.1}px;"),
            Side::Above { bottom } => format!("bottom:{bottom:.1}px;"),
        };
        format!("left:{:.1}px; {edge} width:{:.1}px;", self.left, self.width)
    }
}

/// Where a popover `size` big (width, height) goes next to `trigger` in a
/// window `viewport` big, `gap` away from it: below it, or above it when it
/// fits only there or there is more room there; its edge lined up with the
/// trigger's (`align`), then moved and narrowed to stay inside the window.
pub(crate) fn place(trigger: Rect, (width, height): (f64, f64), (vw, vh): (f64, f64), align: Align, gap: f64) -> Placement {
    let width = width.min(vw - 2.0 * VIEWPORT_PAD).max(0.0);
    let x = match align {
        Align::Start => trigger.x,
        Align::End => trigger.x + trigger.width - width,
    };
    let left = x.clamp(VIEWPORT_PAD, (vw - width - VIEWPORT_PAD).max(VIEWPORT_PAD));
    let floor = (vh - VIEWPORT_PAD).max(VIEWPORT_PAD);
    let top = (trigger.y + trigger.height + gap).clamp(VIEWPORT_PAD, floor);
    let bottom_edge = (trigger.y - gap).clamp(VIEWPORT_PAD, floor);
    let below = floor - top;
    let above = bottom_edge - VIEWPORT_PAD;
    if height <= below || below >= above {
        Placement { left, width, side: Side::Below { top }, max_height: below }
    } else {
        Placement { left, width, side: Side::Above { bottom: vh - bottom_edge }, max_height: above }
    }
}

/// The trigger's box, natively, and the window's size.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn measure_trigger(trigger: &DomHandle) -> Option<(Rect, (f64, f64))> {
    let doc = trigger.doc();
    let rect = doc.get_client_bounding_rect(trigger.node_id())?;
    let (vw, vh) = doc.viewport().logical_size();
    let viewport = (f64::from(vw), f64::from(vh));
    (viewport.0 > 0.0 && viewport.1 > 0.0).then_some((Rect { x: rect.x, y: rect.y, width: rect.width, height: rect.height }, viewport))
}

/// Measure the trigger, the popover as first laid out and the window, then
/// place the popover. Natively at once, after a layout pass so the popover
/// has its size; in a browser once the measurements come back. `screen` is
/// the browser's measure of the window.
#[cfg(not(target_arch = "wasm32"))]
fn arrange(anchor: DomHandle, own: DomHandle, _screen: Option<DomHandle>, width: f64, align: Align, mut placement: Signal<Option<Placement>>) {
    own.doc_mut().resolve_at_frame_time();
    let Some((trigger, viewport)) = measure_trigger(&anchor) else { return };
    let Some(natural) = own.doc().get_client_bounding_rect(own.node_id()) else { return };
    placement.set(Some(place(trigger, (width, natural.height), viewport, align, GAP)));
}

#[cfg(target_arch = "wasm32")]
fn arrange(anchor: DomHandle, own: DomHandle, screen: Option<DomHandle>, width: f64, align: Align, mut placement: Signal<Option<Placement>>) {
    let Some(screen) = screen else { return };
    spawn(async move {
        let (Ok(trigger), Ok(natural), Ok(window)) = (anchor.get_client_rect().await, own.get_client_rect().await, screen.get_client_rect().await) else {
            return;
        };
        let trigger = Rect { x: trigger.origin.x, y: trigger.origin.y, width: trigger.size.width, height: trigger.size.height };
        placement.set(Some(place(trigger, (width, natural.size.height), (window.size.width, window.size.height), align, GAP)));
    });
}

/// A trigger and the popover that hangs from it: a menu, a short list with
/// actions. The popover opens under the trigger, or over it when it fits
/// only there, lined up with its start or end edge (`align`), `width` wide or
/// the window's width less a margin, and scrolls rather than leave the
/// window. It takes the focus, so Escape closes it wherever the focus was,
/// and so does a press outside it or the focus moving out of it.
///
/// The caller owns `open`: the trigger's `onclick` toggles it, and an item
/// that finishes the task clears it. Pressing the trigger leaves the focus
/// where it was, so it closes an open popover rather than reopening it.
/// `id`, `class`, `role` and `label` are the popover's (`class` for its
/// padding and type).
#[component]
pub fn MenuButton(
    open: Signal<bool>,
    trigger: Element,
    width: f64,
    #[props(default)] align: Align,
    #[props(default)] id: Option<String>,
    #[props(default)] class: String,
    #[props(default)] role: Option<String>,
    #[props(default)] label: Option<String>,
    children: Element,
) -> Element {
    let mut anchor = use_signal(|| None::<DomHandle>);
    rsx! {
        div {
            class: "flex flex-none",
            onmounted: move |e| anchor.set(capture_handle(&e)),
            // A press on the trigger keeps the focus where it is (a browser
            // would move it to the trigger, out of an open popover).
            onmousedown: move |e| e.prevent_default(),
            onkeydown: move |e| {
                if e.key() == Key::Named(NamedKey::Escape) && *open.peek() {
                    e.stop_propagation();
                    e.prevent_default();
                    open.set(false);
                }
            },
            {trigger}
            if open() {
                Anchored { open, anchor, width, align, id, class, role, label, {children} }
            }
        }
    }
}

/// The open popover of a `MenuButton`: laid out unseen first, then placed.
#[component]
fn Anchored(
    open: Signal<bool>,
    anchor: Signal<Option<DomHandle>>,
    width: f64,
    align: Align,
    id: Option<String>,
    class: String,
    role: Option<String>,
    label: Option<String>,
    children: Element,
) -> Element {
    let placement = use_signal(|| None::<Placement>);
    let mut own = use_signal(|| None::<DomHandle>);
    // In a browser, a box the window's size tells the window's size.
    let mut screen = use_signal(|| None::<DomHandle>);
    // The focus left the popover, and has not come back to it yet.
    let mut leaving = use_signal(|| false);
    use_effect(move || {
        let (Some(anchor), Some(own)) = (anchor(), own()) else { return };
        arrange(anchor, own, screen(), width, align, placement);
    });
    let placed = placement();
    let style = placed.map_or_else(|| format!("left:0; top:0; width:{width:.1}px; max-width:calc(100vw - {:.0}px);", 2.0 * VIEWPORT_PAD), |p| p.style());
    let max_height = placed.map(|p| format!("max-height:{:.1}px;", p.max_height));
    rsx! {
        if cfg!(target_arch = "wasm32") {
            div { class: "fixed inset-0 invisible pointer-events-none", aria_hidden: "true", onmounted: move |e| screen.set(capture_handle(&e)) }
        }
        div {
            tabindex: "-1",
            class: "fixed z-30 outline-none",
            class: if placed.is_none() { "opacity-0 pointer-events-none" },
            style,
            onmounted: move |e| {
                own.set(capture_handle(&e));
                focus_mounted(&e);
            },
            onfocusin: move |_| leaving.set(false),
            onfocusout: move |_| {
                leaving.set(true);
                // Moving to one of its own controls brings the focus back in at once.
                spawn(async move {
                    if *leaving.peek() {
                        open.set(false);
                    }
                });
            },
            // Blitz takes the focus from a popover on a click that lands on
            // none of its fields; this keeps it inside.
            onclick: move |e| {
                if cfg!(not(target_arch = "wasm32")) {
                    e.prevent_default();
                }
            },
            onmousedown: move |e| e.stop_propagation(),
            Popover { id, class: "overflow-y-auto {class}", style: max_height, role, label, {children} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_screen(p: &Placement, height: f64, (vw, vh): (f64, f64)) -> bool {
        let shown = height.min(p.max_height);
        let (top, bottom) = match p.side {
            Side::Below { top } => (top, top + shown),
            Side::Above { bottom } => (vh - bottom - shown, vh - bottom),
        };
        p.left >= 0.0 && p.left + p.width <= vw && top >= 0.0 && bottom <= vh
    }

    #[test]
    fn a_popover_stays_in_the_window_wherever_its_trigger_is() {
        for viewport in [(390.0, 844.0), (1320.0, 860.0), (320.0, 240.0)] {
            for size in [(340.0, 180.0), (272.0, 2000.0), (120.0, 30.0)] {
                for align in [Align::Start, Align::End] {
                    for x in (-60..=1400).step_by(20) {
                        for y in (-60..=920).step_by(20) {
                            let trigger = Rect { x: f64::from(x), y: f64::from(y), width: 80.0, height: 30.0 };
                            let p = place(trigger, size, viewport, align, GAP);
                            assert!(on_screen(&p, size.1, viewport), "{size:?} from {trigger:?} in {viewport:?} ({align:?}): {p:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_popover_opens_below_its_trigger_unless_only_above_has_room() {
        let viewport = (390.0, 844.0);
        let at = |y: f64| Rect { x: 300.0, y, width: 60.0, height: 30.0 };
        let p = place(at(60.0), (340.0, 300.0), viewport, Align::End, GAP);
        assert_eq!(p.side, Side::Below { top: 96.0 });
        assert_eq!((p.left, p.width), (20.0, 340.0), "its right edge on the trigger's");
        let p = place(at(700.0), (340.0, 300.0), viewport, Align::End, GAP);
        assert_eq!(p.side, Side::Above { bottom: 150.0 }, "flipped over the trigger");
        let p = place(at(700.0), (340.0, 100.0), viewport, Align::End, GAP);
        assert!(matches!(p.side, Side::Below { .. }), "it fits below");
        let p = place(at(60.0), (500.0, 300.0), viewport, Align::Start, GAP);
        assert_eq!((p.left, p.width), (8.0, 374.0), "narrowed to the window");
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod rendered {
    use super::*;
    use crate::Button;
    use blitz_dom::Document;
    use blitz_traits::events::{BlitzKeyEvent, BlitzPointerEvent, BlitzPointerId, KeyState, MouseEventButtons, UiEvent, UiEventData};
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};

    const SIZE: (u32, u32) = (390, 600);

    #[derive(Clone, PartialEq, Props)]
    struct Fixture {
        /// Where the trigger is, as a `style`.
        at: &'static str,
        align: Align,
    }

    fn app(props: Fixture) -> Element {
        let mut open = use_signal(|| false);
        let mut acted = use_signal(|| false);
        rsx! {
            style { "{crate::CSS}" }
            div { style: "position:absolute; {props.at}",
                MenuButton {
                    open,
                    width: 300.0,
                    align: props.align,
                    id: "menu",
                    label: "Menu",
                    trigger: rsx! { Button { id: "trigger", label: "Open", onclick: move |_| open.toggle() } },
                    for i in 0..8 {
                        div { id: "item-{i}", class: "h-[30px]", "Item {i}" }
                    }
                    Button { id: "act", label: "Act", onclick: move |_| acted.set(true) }
                }
            }
            button { id: "elsewhere", style: "position:absolute; left:150px; top:540px;", "Elsewhere" }
            if acted() {
                span { id: "acted" }
            }
        }
    }

    fn show(at: &'static str, align: Align) -> DioxusDocument {
        let viewport = Viewport { window_size: SIZE, ..Default::default() };
        let dom = VirtualDom::new_with_props(app, Fixture { at, align });
        let mut doc = DioxusDocument::new(dom, DocumentConfig { viewport: Some(viewport), ..Default::default() });
        doc.initial_build();
        render(&mut doc);
        doc
    }

    fn render(doc: &mut DioxusDocument) {
        for _ in 0..8 {
            let changed = doc.poll(None);
            doc.inner.borrow_mut().resolve_at_frame_time();
            if !changed {
                return;
            }
        }
        panic!("did not settle");
    }

    fn bounds(doc: &DioxusDocument, id: &str) -> Option<[f64; 4]> {
        let dom = doc.inner.borrow();
        let r = dom.get_client_bounding_rect(dom.get_element_by_id(id)?)?;
        Some([r.x, r.y, r.width, r.height])
    }

    /// A finger's tap on the middle of `id`. Like a finger on glass, it moves
    /// a pixel between touching down and lifting.
    fn tap(doc: &mut DioxusDocument, id: &str) {
        let [x, y, w, h] = bounds(doc, id).unwrap_or_else(|| panic!("no {id}"));
        let element = doc.inner.borrow().get_element_by_id(id).unwrap();
        let mut pointer = doc.inner.borrow().get_node(element).unwrap().synthetic_click_event_data(Modifiers::empty());
        pointer.id = BlitzPointerId::finger(1);
        let at = |pointer: &mut BlitzPointerEvent, (cx, cy): (f32, f32)| {
            (pointer.coords.client_x, pointer.coords.client_y) = (cx, cy);
            (pointer.coords.page_x, pointer.coords.page_y) = (cx, cy);
            (pointer.coords.screen_x, pointer.coords.screen_y) = (cx, cy);
        };
        let (cx, cy) = ((x + w / 2.0) as f32, (y + h / 2.0) as f32);
        at(&mut pointer, (cx, cy));
        doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerMove(pointer.clone())));
        pointer.buttons = MouseEventButtons::Primary;
        doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerDown(pointer.clone())));
        at(&mut pointer, (cx + 1.0, cy + 1.0));
        doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerMove(pointer.clone())));
        pointer.buttons = MouseEventButtons::None;
        doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerUp(pointer)));
        render(doc);
    }

    fn press(doc: &mut DioxusDocument, key: Key) {
        doc.handle_ui_event(UiEvent::untimed(UiEventData::KeyDown(BlitzKeyEvent {
            key,
            code: Code::Unidentified,
            modifiers: Modifiers::empty(),
            location: Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: KeyState::Pressed,
            text: None,
        })));
        render(doc);
    }

    fn shown(doc: &DioxusDocument) -> bool {
        doc.inner.borrow().get_element_by_id("menu").is_some()
    }

    #[test]
    fn a_menu_stays_on_screen_wherever_its_trigger_is() {
        let corners = [
            ("left:0; top:0;", Align::Start, false),
            ("right:0; top:0;", Align::Start, false),
            ("left:0; top:0;", Align::End, false),
            ("right:0; top:0;", Align::End, false),
            ("left:120px; top:280px;", Align::End, false),
            ("left:0; bottom:0;", Align::Start, true),
            ("right:0; bottom:0;", Align::End, true),
        ];
        for (at, align, above) in corners {
            let mut doc = show(at, align);
            tap(&mut doc, "trigger");
            let [_, ty, _, th] = bounds(&doc, "trigger").unwrap();
            let [x, y, w, h] = bounds(&doc, "menu").unwrap_or_else(|| panic!("no menu from {at}"));
            let (vw, vh) = (f64::from(SIZE.0), f64::from(SIZE.1));
            assert!(x >= 0.0 && x + w <= vw && y >= 0.0 && y + h <= vh, "menu at {x},{y} {w}×{h} from a trigger at {at}");
            assert_eq!(w, 300.0, "{at}");
            if above {
                assert!(y + h <= ty, "over the trigger at {at}: {y} + {h} vs {ty}");
            } else {
                assert!(y >= ty + th, "under the trigger at {at}: {y} vs {}", ty + th);
            }
        }
    }

    fn combobox() -> Element {
        let mut open = use_signal(|| false);
        let mut picked = use_signal(|| "notes".to_string());
        let items = ["notes", "car", "house"].map(|v| crate::ComboboxItem { value: v.into(), label: v.into(), hint: None, keywords: Vec::new(), id: None }).to_vec();
        rsx! {
            style { "{crate::CSS}" }
            crate::Combobox { label: "Inside", value_label: picked(), selected: picked(), items, open: open(), trigger_id: "inside",
                ontoggle: move |v| open.set(v), onselect: move |v| { picked.set(v); open.set(false); } }
        }
    }

    fn focused(doc: &DioxusDocument) -> Option<String> {
        let dom = doc.inner.borrow();
        dom.get_node(dom.get_focussed_node_id()?)?.attr(blitz_dom::local_name!("id")).map(str::to_owned)
    }

    /// A list that closes, by Escape or a pick, gives the focus back to its
    /// button, so the keyboard carries on from there.
    #[test]
    fn a_combobox_that_closes_gives_the_focus_back_to_its_button() {
        let viewport = Viewport { window_size: SIZE, ..Default::default() };
        let mut doc = DioxusDocument::new(VirtualDom::new(combobox), DocumentConfig { viewport: Some(viewport), ..Default::default() });
        doc.initial_build();
        render(&mut doc);
        tap(&mut doc, "inside");
        assert_eq!(focused(&doc).as_deref(), Some("ui-combobox-search"), "the search takes the focus");
        press(&mut doc, Key::Named(NamedKey::Escape));
        assert!(doc.inner.borrow().get_element_by_id("ui-combobox-search").is_none(), "Escape closes it");
        assert_eq!(focused(&doc).as_deref(), Some("inside"), "after Escape");
        tap(&mut doc, "inside");
        press(&mut doc, Key::Named(NamedKey::ArrowDown));
        press(&mut doc, Key::Named(NamedKey::Enter));
        assert!(doc.inner.borrow().get_element_by_id("ui-combobox-search").is_none(), "a pick closes it");
        assert_eq!(focused(&doc).as_deref(), Some("inside"), "after a pick");
    }

    #[test]
    fn a_menu_closes_on_escape_a_press_outside_and_its_trigger() {
        let mut doc = show("left:20px; top:20px;", Align::Start);
        tap(&mut doc, "trigger");
        assert!(shown(&doc));
        tap(&mut doc, "act");
        assert!(shown(&doc), "a press inside keeps it");
        // The popover keeps the focus by cancelling the press's default
        // action; the finger moving a pixel is still a tap, not a scroll.
        assert!(doc.inner.borrow().get_element_by_id("acted").is_some(), "a tap reaches its buttons");
        press(&mut doc, Key::Named(NamedKey::Escape));
        assert!(!shown(&doc), "Escape closes it");

        tap(&mut doc, "trigger");
        tap(&mut doc, "elsewhere");
        assert!(!shown(&doc), "a press outside closes it");

        tap(&mut doc, "trigger");
        tap(&mut doc, "trigger");
        assert!(!shown(&doc), "its trigger closes it");
        tap(&mut doc, "trigger");
        assert!(shown(&doc), "and opens it again");

        press(&mut doc, Key::Named(NamedKey::Tab));
        press(&mut doc, Key::Named(NamedKey::Tab));
        press(&mut doc, Key::Named(NamedKey::Tab));
        assert!(!shown(&doc), "the focus moving out closes it");
    }
}
