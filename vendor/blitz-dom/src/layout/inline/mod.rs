mod build;
mod layout;

pub(crate) use build::build_inline_layout_into;
// OSOM PATCH (`text-overflow: ellipsis`).
pub(crate) use build::build_plain_text_into;
