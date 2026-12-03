# blitz-dom 0.3.0-beta.4, patched

A copy of [blitz-dom](https://github.com/dioxuslabs/blitz) 0.3.0-beta.4
(commit `92b11f1bd8ab7975411328b0406a95a09445b4e7`, `packages/blitz-dom`),
MIT OR Apache-2.0, used through `[patch.crates-io]` in the workspace's
`Cargo.toml`. Dioxus pins this exact version, so the fix can't come from a
newer release.

Four changes, each marked `OSOM PATCH`.

**Removed nodes** (`src/mutator.rs`, `DocumentMutator::flush`): the title,
`<style>` and form-control nodes recorded during a batch of changes are
skipped when they were removed before the flush. A form control mounted and
dropped in one batch, as when two renders land in the same frame, made
`reset_form_owner` index a dead node and panic ("invalid SlotMap key
used"). The test is `margin-ui`'s
`a_form_control_removed_in_the_same_batch_is_forgotten`.

**Cancelled presses** (`src/events/driver.rs`, `handle_ui_event`, and
`begin_press` in `src/events/pointer.rs`): where a press went down, its time
and click count are recorded before its handlers run, not by its default
action. A popover cancels that default action to keep the focus where it is,
so the position stayed at the press before; a finger moving a pixel then
measured as a pan and the tap's click was dropped. On an iPhone, no item of
a menu could be tapped. The test is `margin-ui`'s
`a_menu_closes_on_escape_a_press_outside_and_its_trigger`.

**Ellipsis** (`src/layout/inline.rs`, `ellipsize`; `build_plain_text_into`
and the end of `build_inline_layout_into` in `src/layout/construct.rs`;
`TextLayout::ellipsis` and `EllipsisCache` in `src/node/text.rs`):
Blitz parses `text-overflow` but does not draw it, so Tailwind's `truncate`
cut a label mid-letter. On the final layout of an inline context that asks
for an ellipsis at its end (`text-overflow: ellipsis` with `overflow` other
than visible) and whose one left-to-right line is wider than its box, the
text is laid out again cut to the whole clusters that fit beside "…", in the
root's own style. Only a root whose children are all text (no pseudo-element,
list marker or inline box) is cut; a mixed one still clips. The node keeps
both layouts, whole and cut, and the next layout of the node swaps the whole
one back first, so it measures whole and grows back in a wider box; a cut to
the same box swaps the cut one back, and the width of "…" is measured once.
Neither is shaped again until the text is built from the DOM again, which
drops them. The test is `margin-ui`'s
`a_truncated_line_ends_in_an_ellipsis_and_grows_back`.

**Scroll offsets** (`src/scrolling.rs`, `clamp_scroll_offsets`, called
from `resolve` in `src/resolve.rs` once layout is done): each element's
scroll offset, and the viewport's, is brought back within its scrollable
range, as a browser does. Blitz clamped an offset only when it was written,
so a box scrolled down whose content then got shorter kept its offset past
the new end and showed blank space until it was scrolled again: in Osom, a
space's settings went blank once Google sign-in started from the bottom of
its setup guide. No `scroll` event is sent for the change. The test is
`margin-ui`'s `a_box_whose_content_gets_shorter_scrolls_back_within_it`.

**Drop this copy** once Dioxus moves to a blitz-dom whose `flush` checks
`get_node` before using these nodes, that records a press when its default
action is cancelled, and that draws `text-overflow: ellipsis` (0.3.0-beta.6
does none of them), and that clamps scroll offsets after layout (not yet
checked against a newer release).
