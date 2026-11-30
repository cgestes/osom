# margin-ui · the design system

Tokens, components, fonts and the gallery shared by Margin and Osom. It uses no other workspace crate: it knows no Markdown and no app. How to use it, and every component: [Design system](../../docs/design-system.md).

| Command | What it does |
| --- | --- |
| `cargo run --locked -p margin -- ui` | The gallery: every component in every state, and Markdown as the editor crate draws it. |
| `cargo test -p margin-ui ui_gallery_shot -- --ignored` | Paints the components to `target/ui-gallery.png`. |
| `./scripts/build-css` | Compiles the Tailwind utilities in `assets/tailwind.in.css` and the tokens in `assets/theme.css` into `assets/tailwind.css`. Run it after adding utility classes. |
