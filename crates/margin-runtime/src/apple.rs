//! What the macOS and iOS windows share: the event loop, the document in the
//! bundled typefaces, and the Dioxus application that renders it. Each platform
//! wraps that application in its own `ApplicationHandler`, which hands the
//! events it does not handle straight through (`forward_to_native!`).
use blitz_shell::{BlitzShellEvent, BlitzShellProxy, WindowConfig, create_default_event_loop};
use dioxus_native::{
    DioxusDocument, DioxusNativeApplication, DioxusNativeWindowRenderer, DocumentConfig,
    WindowAttributes, prelude::VirtualDom, winit::event_loop::EventLoop,
};
use std::sync::mpsc::Receiver;

unsafe extern "C" {
    /// Hands the links the app is opened with to `crate::opened`
    /// (`apple_links.m`): on macOS through the application's delegate; on iOS
    /// through the scene delegate each app's Dioxus.toml names, which this
    /// only keeps linked.
    fn margin_install_links();
}

/// A window's document and the event loop that will run it, before the
/// window opens: the platform can still share the document and the proxy.
pub(crate) struct Native {
    events: EventLoop,
    pub proxy: BlitzShellProxy,
    queue: Receiver<BlitzShellEvent>,
    pub document: DioxusDocument,
}

impl Native {
    /// `config` adds the platform's providers; the typefaces are the bundled ones.
    pub fn new(vdom: VirtualDom, config: DocumentConfig) -> Self {
        let events = create_default_event_loop();
        // The event loop has created the application, which takes the macOS delegate.
        unsafe { margin_install_links() };
        let (proxy, queue) = BlitzShellProxy::new(events.create_proxy());
        #[cfg(debug_assertions)]
        {
            let proxy = proxy.clone();
            dioxus_devtools::connect(move |event| {
                proxy.send_event(BlitzShellEvent::embedder_event(
                    dioxus_native::DioxusNativeEvent::DevserverEvent(event),
                ));
            });
        }
        let document = DioxusDocument::new(
            vdom,
            DocumentConfig {
                font_ctx: Some(margin_ui::typefaces::fonts()),
                ..config
            },
        );
        Self { events, proxy, queue, document }
    }

    /// The application for `window`, and the loop to run its handler on.
    pub fn open(self, window: WindowAttributes) -> (EventLoop, DioxusNativeApplication) {
        // On iOS the surface spans the safe areas, which Blitz leaves unpainted.
        // A clear frame there shows the theme's page colour that `ios_input.m`
        // gives the views behind it, not white.
        #[cfg(target_os = "ios")]
        let renderer = DioxusNativeWindowRenderer::with_options(dioxus_native::RendererOptions {
            base_color: Some(dioxus_native::Color::TRANSPARENT),
            alpha_mode: Some(dioxus_native::CompositeAlphaMode::Transparent),
            ..Default::default()
        });
        #[cfg(not(target_os = "ios"))]
        let renderer = DioxusNativeWindowRenderer::default();
        let config = WindowConfig::with_attributes(Box::new(self.document), renderer, window);
        (self.events, DioxusNativeApplication::new(self.proxy, self.queue, config))
    }
}

/// The `ApplicationHandler` methods an Apple window hands straight to the
/// Dioxus application in its field `$app`.
macro_rules! forward_to_native {
    ($app:ident) => {
        fn new_events(
            &mut self,
            events: &dyn dioxus_native::winit::event_loop::ActiveEventLoop,
            cause: dioxus_native::winit::event::StartCause,
        ) {
            self.$app.new_events(events, cause);
        }
        fn can_create_surfaces(&mut self, events: &dyn dioxus_native::winit::event_loop::ActiveEventLoop) {
            self.$app.can_create_surfaces(events);
        }
        fn destroy_surfaces(&mut self, events: &dyn dioxus_native::winit::event_loop::ActiveEventLoop) {
            self.$app.destroy_surfaces(events);
        }
        fn resumed(&mut self, events: &dyn dioxus_native::winit::event_loop::ActiveEventLoop) {
            self.$app.resumed(events);
        }
        fn suspended(&mut self, events: &dyn dioxus_native::winit::event_loop::ActiveEventLoop) {
            self.$app.suspended(events);
        }
    };
}
pub(crate) use forward_to_native;
