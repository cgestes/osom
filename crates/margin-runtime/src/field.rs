//! Where a Blitz text input draws its text.
use blitz_dom::{Node, node::TextInputData};

/// Where a text input's layout starts inside its border box, in CSS pixels:
/// the border and padding, less the field's own scroll (vertical in a
/// textarea, horizontal in a single-line input), plus the centering of a
/// single line. `scale` is the layout's (`layout.scale()`).
pub fn text_inset(node: &Node, input: &TextInputData, scale: f64) -> (f64, f64) {
    let l = node.final_layout();
    let scroll = f64::from(input.scroll_offset);
    let (scroll_x, scroll_y) = if input.is_multiline { (0.0, scroll) } else { (scroll, 0.0) };
    (
        f64::from(l.border.left + l.padding.left) - scroll_x,
        f64::from(l.border.top + l.padding.top) - scroll_y + node.text_input_v_centering_offset(scale),
    )
}
