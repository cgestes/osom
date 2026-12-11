# vello_gpu 0.5.0, patched

A copy of [vello_gpu](https://github.com/linebender/vello) 0.5.0, the
crates.io package with its `Cargo.toml` as published, MIT OR Apache-2.0,
used through `[patch.crates-io]` in the workspace's `Cargo.toml`.
`anyrender_vello_gpu` 0.13, which Dioxus's pinned Blitz draws with on the
Mac, needs this version, and no later release fixes it.

One change, marked `OSOM PATCH`.

**Emoji outside the glyph atlas** (`ScenePixmaps` and
`Resources::upload_scene_pixmaps`/`retire_scene_pixmaps` in `src/text.rs`,
the field in `src/resources.rs`, `Renderer::render` in
`src/render/wgpu/mod.rs`, the `ImageSource::Pixmap` arms in
`src/render/common/scene_preparer.rs` and `src/paint.rs`): glifo paints a
colour bitmap glyph (Apple Color Emoji) that is not in the glyph atlas as an
`ImageSource::Pixmap`, and Vello GPU panicked on one ("pixmap image sources
are not supported by Vello GPU"). `anyrender_vello_gpu` leaves the glyph
atlas off, so every emoji took that path, and the Mac app closed when it
first painted one. Before each render, each pixmap the scene paints with is
copied into an image atlas slot of its own, and its paint samples that slot.
A pixmap the atlas can't hold draws a transparent 1×1 slot. The slots are
cleared, since the glyph atlas expects free space to be transparent, and
freed after the next render. Only the wgpu renderer copies pixmaps; under
WebGL a pixmap is drawn as an empty gradient instead of panicking. The test
is `margin-ui`'s `an_emoji_outside_the_glyph_atlas_is_drawn`.
