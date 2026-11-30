//! Screenshots for tests: the gallery's here, and the apps' views.
use dioxus_native::DioxusDocument;
use std::path::Path;

/// Paint `doc`, laid out already, at its window's size into a PNG at `path`,
/// making the folder, and print where it went.
pub fn write_png(doc: &DioxusDocument, path: impl AsRef<Path>) {
    let path = path.as_ref();
    let (w, h, scale) = {
        let dom = doc.inner.borrow();
        let (w, h) = dom.viewport().window_size;
        (w, h, dom.viewport().scale_f64())
    };
    let pixels = anyrender::render_to_buffer::<anyrender_vello_cpu::VelloCpuImageRenderer, _>(
        |scene| blitz_paint::paint_scene(scene, &mut doc.inner.borrow_mut(), scale, w, h, 0, 0),
        w,
        h,
    );
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&pixels).unwrap();
    println!("{}", path.display());
}
