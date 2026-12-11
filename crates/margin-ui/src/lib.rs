//! Margin's design system: the components every surface is built from.
//!
//! Tokens (colours, type, radii, spacing) live in `assets/theme.css` and
//! `assets/tailwind.in.css`; components are styled with Tailwind v4 utilities
//! compiled into `assets/tailwind.css` (with shared base/prose rules in
//! `assets/ui.css`). Features compose these components and add only layout:
//! no button, card, row, Markdown or checkbox styles of their own. `margin ui`
//! shows every component in every state (see `docs/design-system.md`).
//!
//! This crate depends on no other workspace crate: it knows no Markdown and
//! no app. The editor crate draws Markdown (`margin_editor::MarkdownView`) in
//! these styles and hands it to the components that show it.
/// Dioxus for the renderer this build targets: Blitz natively, the DOM in a
/// browser. Components import this, so the same `rsx!` serves both.
pub mod prelude {
    #[cfg(target_arch = "wasm32")]
    pub use dioxus::prelude::*;
    #[cfg(not(target_arch = "wasm32"))]
    pub use dioxus_native::prelude::*;
    /// A task of the app's rather than the component's: it outlives the
    /// component that started it (a save as a page closes).
    #[cfg(target_arch = "wasm32")]
    pub use dioxus::dioxus_vdom::spawn_forever;
    #[cfg(not(target_arch = "wasm32"))]
    pub use dioxus_native::prelude::dioxus_vdom::spawn_forever;
}

mod anchor;
mod button;
mod combobox;
mod content;
mod dialog;
mod field;
pub mod gallery;
mod icon;
mod menu;
mod message;
mod scroll;
mod touch;
// In every desktop build, not only tests': behind a feature, test builds would
// compile each crate above this one a second time.
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "ios")))]
pub mod testing;
pub mod typefaces;
mod wizard;

pub use anchor::{Align, MenuButton};
pub use button::{Button, Chip, Disclosure, Segment, Segmented, TabItem, Tabs, Variant};
pub use combobox::{Combobox, ComboboxItem, focus_mounted};
pub use content::{Avatar, Badge, Banner, Card, CardTitle, Channel, ChannelGlyph, CodeBlock, DateBox, Facts, NavItem, Row, QrCode, Rows, SubItem, Tag, Tile, TileSize};
pub use dialog::{Dialog, DialogFrame, DialogHeader};
pub use field::{CheckItem, CheckOption, Checkbox, Composer, Field, TextField};
pub use icon::{Icon, icon};
pub use menu::{Menu, MenuItem, MenuRow, MenuSection, MenuSeparator, Popover, Toolbar, ToolbarLook, ToolbarSep};
pub use message::{Message, MessageStyle, ToolCall, duration};
pub use touch::{ActionTile, AskBar, BarButton, GroupedBody, LargeTitle, ListRow, ListSection, NavBar, Sheet, TabBar, TabBarItem};
pub use scroll::{ScrollHandle, capture_scroll, check_near_bottom, copy_native_clipboard, scroll_to_bottom};
pub use wizard::{Choice, StepItem, StepState, Steps, Wizard};

/// Tokens, component styles, and compiled Tailwind v4 utilities, for every window.
/// Rebuild with `./scripts/build-css` after changing CSS or Tailwind classes.
pub const CSS: &str = include_str!("../assets/tailwind.css");

/// A tint for tiles and glyphs (`--hue-*` tokens).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hue {
    Slate,
    Rose,
    Clay,
    Ochre,
    Plum,
    #[default]
    Pine,
}

impl Hue {
    pub const ALL: [Hue; 6] = [Hue::Slate, Hue::Rose, Hue::Clay, Hue::Ochre, Hue::Plum, Hue::Pine];
}

/// What a badge or banner says about its content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Neutral,
    Accent,
    Ok,
    Info,
    Warn,
    Alert,
}

impl Tone {
    pub const ALL: [Tone; 6] = [Tone::Neutral, Tone::Accent, Tone::Ok, Tone::Info, Tone::Warn, Tone::Alert];

    pub fn class(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Accent => "accent",
            Self::Ok => "ok",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Alert => "alert",
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod theme_tests {
    use crate::prelude::*;
    use blitz_traits::shell::Viewport;
    use dioxus_native::{DioxusDocument, DocumentConfig};

    fn pages() -> Element {
        rsx! {
            style { "{crate::CSS}" }
            div { "data-theme": "light", class: "bg-page", style: "position:absolute; left:0; top:0; width:10px; height:10px;" }
            div { "data-theme": "dark", class: "bg-page", style: "position:absolute; left:10px; top:0; width:10px; height:10px;" }
        }
    }

    /// Blitz drops a whole rule over one selector it cannot parse, as it did
    /// the dark theme's over `:has()`: dark mode painted light.
    #[test]
    fn each_theme_paints_its_own_page() {
        let viewport = Viewport { window_size: (20, 10), ..Default::default() };
        let mut doc = DioxusDocument::new(VirtualDom::new(pages), DocumentConfig { viewport: Some(viewport), ..Default::default() });
        doc.initial_build();
        doc.inner.borrow_mut().resolve_at_frame_time();
        let pixels = anyrender::render_to_buffer::<anyrender_vello_cpu::VelloCpuImageRenderer, _>(
            |scene| blitz_paint::paint_scene(scene, &mut doc.inner.borrow_mut(), 1.0, 20, 10, 0, 0),
            20,
            10,
        );
        let at = |x: usize| pixels[(5 * 20 + x) * 4..][..3].to_vec();
        assert_eq!(at(5), [0xfc, 0xfb, 0xf8], "light page");
        assert_eq!(at(15), [0x1b, 0x1a, 0x18], "dark page");
    }
}

#[cfg(test)]
mod blitz_patch_tests {
    use blitz_dom::{BaseDocument, DocumentConfig, QualName, local_name, ns};

    /// A form control mounted and removed in one batch of changes, as when
    /// two renders land in the same frame: Blitz panicked when it flushed
    /// ("invalid SlotMap key used"). Fixed in `vendor/blitz-dom`.
    #[test]
    fn a_form_control_removed_in_the_same_batch_is_forgotten() {
        let mut doc = BaseDocument::new(DocumentConfig::default());
        let root = doc.root_node().id;
        let mut batch = doc.mutate();
        let input = batch.create_element(QualName::new(None, ns!(html), local_name!("input")), vec![]);
        batch.append_children(root, &[input]);
        batch.remove_and_drop_node(input);
        drop(batch);
        assert!(doc.get_node(input).is_none());
    }

    /// `text-overflow: ellipsis` (Tailwind's `truncate`): Blitz parsed it and
    /// cut the text without a sign. Fixed in `vendor/blitz-dom`: the line ends
    /// in "…" inside its box, and grows back whole when the box does.
    #[test]
    fn a_truncated_line_ends_in_an_ellipsis_and_grows_back() {
        use blitz_dom::Document as _;
        use dioxus_native::prelude::*;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        fn app() -> Element {
            let width = use_signal(|| 120);
            use_context_provider(|| width);
            let words = use_signal(|| "Ask the agent about anything in the space".to_string());
            use_context_provider(|| words);
            rsx! {
                div { id: "box", style: "width: {width}px",
                    span { id: "cut", style: "display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap",
                        "{words}"
                    }
                    span { id: "clip", style: "display: block; overflow: hidden; white-space: nowrap", "Ask the agent about anything in the space" }
                }
            }
        }
        let mut doc = DioxusDocument::new(VirtualDom::new(app), DocumentConfig { font_ctx: Some(crate::typefaces::fonts()), ..Default::default() });
        doc.initial_build();
        doc.inner.borrow_mut().resolve_at_frame_time();
        let shown = |doc: &DioxusDocument, id: &str| {
            let dom = doc.inner.borrow();
            let node = dom.get_node(dom.get_element_by_id(id).unwrap()).unwrap();
            let text = node.element_data().unwrap().inline_layout_data.as_ref().unwrap();
            (text.text.clone(), text.layout.width())
        };
        let (text, width) = shown(&doc, "cut");
        assert!(text.ends_with('…') && text.starts_with("Ask the"), "{text}");
        assert!(width <= 120.0, "{width}");
        assert!(!text.contains(" …"), "no space before the ellipsis: {text}");
        assert_eq!(shown(&doc, "clip").0, "Ask the agent about anything in the space", "only with text-overflow: ellipsis");
        let set = |doc: &mut DioxusDocument, width: Option<i32>, words: Option<&str>| {
            doc.vdom.in_scope(ScopeId::APP, || {
                if let Some(width) = width {
                    consume_context::<Signal<i32>>().set(width);
                }
                if let Some(words) = words {
                    consume_context::<Signal<String>>().set(words.to_string());
                }
            });
            doc.poll(None);
            doc.inner.borrow_mut().resolve_at_frame_time();
        };
        set(&mut doc, Some(400), None);
        assert_eq!(shown(&doc, "cut").0, "Ask the agent about anything in the space", "whole again in a wider box");
        set(&mut doc, Some(120), None);
        assert_eq!(shown(&doc, "cut").0, text, "the same cut in the same box");
        set(&mut doc, Some(200), None);
        let wider = shown(&doc, "cut").0;
        assert!(wider.ends_with('…') && wider.len() > text.len(), "a longer cut in a wider box: {wider}");
        // The text changes while it is cut: the new one is cut, not the old one.
        set(&mut doc, None, Some("Check the tyres before the long drive north"));
        let (changed, width) = shown(&doc, "cut");
        assert!(changed.starts_with("Check the") && changed.ends_with('…') && width <= 200.0, "{changed}");
        set(&mut doc, Some(600), None);
        assert_eq!(shown(&doc, "cut").0, "Check the tyres before the long drive north");
    }

    /// A box scrolled down whose content gets shorter: Blitz kept its offset,
    /// past the new end, and the box showed blank space until it was scrolled
    /// again. Blitz fixed it in 0.3.0-beta.7: after layout, each offset is
    /// brought back within its box, as a browser does.
    #[test]
    fn a_box_whose_content_gets_shorter_scrolls_back_within_it() {
        use blitz_dom::Document as _;
        use dioxus_native::prelude::*;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        fn app() -> Element {
            let tall = use_signal(|| 2000);
            use_context_provider(|| tall);
            rsx! {
                div { id: "box", style: "width: 100px; height: 100px; overflow-y: auto",
                    div { style: "height: {tall}px" }
                }
            }
        }
        let viewport = blitz_traits::shell::Viewport { window_size: (200, 200), ..Default::default() };
        let mut doc = DioxusDocument::new(VirtualDom::new(app), DocumentConfig { viewport: Some(viewport), ..Default::default() });
        doc.initial_build();
        doc.inner.borrow_mut().resolve_at_frame_time();
        let id = doc.inner.borrow().get_element_by_id("box").unwrap();
        doc.inner.borrow_mut().scroll_by(id, 0.0, 10_000.0, blitz_dom::ScrollBehavior::Instant);
        let offset = |doc: &DioxusDocument| doc.inner.borrow().get_node(id).unwrap().scroll_offset().y;
        assert_eq!(offset(&doc), 1900.0, "at its end");
        let tall = |doc: &mut DioxusDocument, px: i32| {
            doc.vdom.in_scope(ScopeId::APP, || consume_context::<Signal<i32>>().set(px));
            doc.poll(None);
            doc.inner.borrow_mut().resolve_at_frame_time();
        };
        tall(&mut doc, 300);
        assert_eq!(offset(&doc), 200.0, "at its new end");
        tall(&mut doc, 50);
        assert_eq!(offset(&doc), 0.0, "nothing left to scroll");
    }

    /// An animation cut short, its class taken off mid-way (a phone's screen
    /// sliding in as you switch space): Blitz kept the frame it was cut at,
    /// and the screen stayed off to the side, taps landing beside what they
    /// aimed at. Fixed in `vendor/blitz-dom`: the element is styled again
    /// without it.
    #[test]
    fn an_animation_cut_short_leaves_no_trace() {
        use blitz_dom::Document as _;
        use dioxus_native::prelude::*;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        use std::time::Duration;
        fn app() -> Element {
            let sliding = use_signal(|| false);
            use_context_provider(|| sliding);
            rsx! {
                style { "@keyframes slide {{ from {{ transform: translateX(-100px) }} to {{ transform: none }} }} .slide {{ animation: slide 10s linear }}" }
                div { id: "screen", class: if sliding() { "slide" }, "A screen" }
            }
        }
        let mut doc = DioxusDocument::new(VirtualDom::new(app), DocumentConfig::default());
        doc.initial_build();
        doc.inner.borrow_mut().resolve_at_frame_time();
        let slide = |doc: &mut DioxusDocument, on: bool| {
            doc.vdom.in_scope(ScopeId::APP, || consume_context::<Signal<bool>>().set(on));
            doc.poll(None);
            doc.inner.borrow_mut().resolve_at_frame_time();
        };
        let moved = |doc: &DioxusDocument| {
            let dom = doc.inner.borrow();
            let node = dom.get_node(dom.get_element_by_id("screen").unwrap()).unwrap();
            node.transform().as_deref().map(|t| t.translation().x)
        };
        slide(&mut doc, true);
        assert_eq!(moved(&doc), Some(-100.0), "it starts off to the side");
        let mut dom = doc.inner.borrow_mut();
        let later = dom.frame_time() + Duration::from_secs(1);
        dom.resolve_frame(later);
        drop(dom);
        assert_eq!(moved(&doc), Some(-90.0), "a tenth of the way in");
        slide(&mut doc, false);
        assert_eq!(moved(&doc), None, "cut short, it is where it belongs");
    }
}

/// A component's optional callback that comes in a later render (a sheet
/// pushing a page with a way back, as New Topic does for Inside): Dioxus
/// moved it into the props it keeps but left it in the new props' owner,
/// dropped with them, so the next render or a tap on it panicked
/// (`ValueDroppedError`); on an iPhone, inside a touch, the app aborted.
/// Fixed in `vendor/dioxus-vdom-macro`.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod optional_callback_tests {
    use crate::prelude::*;
    use blitz_dom::Document as _;
    use blitz_traits::events::{MouseEventButtons, UiEvent, UiEventData};
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use keyboard_types::Modifiers;

    #[derive(Clone, Copy)]
    struct State(Signal<i32>, Signal<bool>, Signal<i32>);

    fn app() -> Element {
        let renders = use_signal(|| 0);
        let inside = use_signal(|| false);
        let backs = use_signal(|| 0);
        use_context_provider(|| State(renders, inside, backs));
        let _ = renders();
        let mut backs = backs;
        // Two pages of one sheet, from two branches: the second has a way back.
        if inside() {
            return rsx! {
                crate::Sheet { id: "sheet", label: "New topic", title: "Inside", onclose: move |_| {},
                    back_label: "New Topic", onback: move |_| backs += 1,
                    div { "Topics" }
                }
            };
        }
        rsx! { crate::Sheet { id: "sheet", label: "New topic", title: "New Topic", onclose: move |_| {}, div { "Fields" } } }
    }

    #[test]
    fn a_way_back_that_comes_in_a_later_render_lasts() {
        let mut doc = DioxusDocument::new(VirtualDom::new(app), DocumentConfig::default());
        doc.initial_build();
        let act = |doc: &mut DioxusDocument, f: &dyn Fn(State)| {
            doc.vdom.in_scope(ScopeId::APP, || f(consume_context::<State>()));
            doc.poll(None);
        };
        act(&mut doc, &|State(_, mut inside, _)| inside.set(true));
        for _ in 0..3 {
            act(&mut doc, &|State(mut renders, _, _)| {
                let next = *renders.peek() + 1;
                renders.set(next);
            });
        }
        // A press on the way back, as a finger's.
        doc.inner.borrow_mut().resolve_at_frame_time();
        let back = doc.inner.borrow().get_element_by_id("sheet-bar-back").expect("the way back");
        let mut press = doc.inner.borrow().get_node(back).unwrap().synthetic_click_event_data(Modifiers::empty());
        press.buttons = MouseEventButtons::Primary;
        doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerDown(press.clone())));
        press.buttons = MouseEventButtons::None;
        doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerUp(press)));
        doc.poll(None);
        let backs = doc.vdom.in_scope(ScopeId::APP, || *consume_context::<State>().2.peek());
        assert_eq!(backs, 1, "the way back works");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod vello_gpu_patch_tests {
    use glifo::Glyph;
    use skrifa::{FontRef, MetadataProvider};
    use std::sync::Arc;
    use vello_gpu::peniko::{Blob, FontData};

    const SIZE: u16 = 64;

    /// A colour emoji drawn outside Vello GPU's glyph atlas, as Blitz's
    /// window renderer draws every glyph: Vello GPU panicked ("pixmap image
    /// sources are not supported by Vello GPU") and the Mac app closed when it
    /// first painted one. Fixed in `vendor/vello_gpu`. The second frame frees
    /// the first frame's copy of the emoji.
    #[test]
    fn an_emoji_outside_the_glyph_atlas_is_drawn() {
        let data = std::fs::read("/System/Library/Fonts/Apple Color Emoji.ttc").unwrap();
        let id = FontRef::from_index(&data, 0).unwrap().charmap().map('😀').unwrap().to_u32();
        let font = FontData::new(Blob::new(Arc::new(data)), 0);

        let adapter = pollster::block_on(wgpu::Instance::default().request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("a GPU");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: SIZE.into(), height: SIZE.into(), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let config = vello_gpu::RenderTargetConfig { format: target.format(), width: SIZE, height: SIZE };
        let (mut renderer, mut resources) = vello_gpu::Renderer::new(&device, &queue, &config);

        let mut scene = vello_gpu::Scene::new(SIZE, SIZE);
        scene
            .glyph_run(&mut resources, &font)
            .font_size(48.0)
            .fill_glyphs([Glyph { id, x: 8.0, y: 52.0 }].into_iter())
            .unwrap();

        let row = (u32::from(SIZE) * 4).next_multiple_of(256);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row) * u64::from(SIZE),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        for frame in 0..2 {
            let mut encoder = device.create_command_encoder(&Default::default());
            let target_view = vello_gpu::RenderTarget { view: &view, depth_view: None };
            renderer
                .render(&scene, &mut resources, &mut encoder, target_view, &vello_gpu::TextureBindings::new(), Default::default())
                .unwrap();
            if frame == 1 {
                encoder.copy_texture_to_buffer(
                    target.as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &readback,
                        layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
                    },
                    wgpu::Extent3d { width: SIZE.into(), height: SIZE.into(), depth_or_array_layers: 1 },
                );
            }
            queue.submit([encoder.finish()]);
        }
        readback.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = readback.slice(..).get_mapped_range().unwrap().to_vec();
        // The grinning face is yellow: some pixel is opaque, and redder than it is blue.
        let yellow = pixels.chunks_exact(4).filter(|p| p[3] > 200 && u16::from(p[0]) > u16::from(p[2]) + 64).count();
        assert!(yellow > 100, "the emoji is drawn ({yellow} yellow pixels)");
    }
}
