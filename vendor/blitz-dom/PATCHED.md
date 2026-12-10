# blitz-dom 0.3.0-beta.7, patched

A copy of [blitz-dom](https://github.com/dioxuslabs/blitz) 0.3.0-beta.7
(commit `ac3527439a639a3663edc5d456d4c335951811fe`, `packages/blitz-dom`),
MIT OR Apache-2.0, used through `[patch.crates-io]` in the workspace's
`Cargo.toml`. It is the crates.io package, with its `Cargo.toml` as
published. Dioxus pins this exact version, so the fix can't come from a
newer release.

Three changes, each marked `OSOM PATCH`.

**Removed nodes** (`src/mutator.rs`, `DocumentMutator::flush`): the title,
`<style>` and form-control nodes recorded during a batch of changes are
skipped when they were removed before the flush. A form control mounted and
dropped in one batch, as when two renders land in the same frame, made
`reset_form_owner` index a dead node and panic ("invalid SlotMap key
used"). The test is `margin-ui`'s
`a_form_control_removed_in_the_same_batch_is_forgotten`.

**Ellipsis** (`ellipsize` and its call after line breaking in
`src/layout/inline/layout.rs`; `build_plain_text_into` and the end of
`build_inline_layout_into` in `src/layout/inline/build.rs`;
`TextLayout::ellipsis` and `EllipsisCache` in `src/text/parley/inline.rs`):
Blitz parses `text-overflow` but does not draw it, so Tailwind's `truncate`
cut a label mid-letter. On the final layout of an inline context that asks
for an ellipsis at its end (`text-overflow: ellipsis` with `overflow` other
than visible) and whose one left-to-right line is wider than its box, the
text is laid out again cut to the whole clusters that fit beside "…", in the
root's own style, and broken into a line with the whole text's indent and
alignment. Only a root whose children are all text (no pseudo-element, list
marker or inline box) is cut; a mixed one still clips. The node keeps both
layouts, whole and cut, and the next layout of the node swaps the whole one
back first, so it measures whole and grows back in a wider box; a cut to the
same box swaps the cut one back, and the width of "…" is measured once.
Neither is shaped again until the text is built from the DOM again, which
drops them. The test is `margin-ui`'s
`a_truncated_line_ends_in_an_ellipsis_and_grows_back`.

**Animations cut short** (`src/stylo/traversal.rs`, `resolve_stylist`):
when a restyle takes an animation's name off an element (a phone's screen
sliding in as you switch space or tab), Stylo cancels the animation but
marks no change, so the new style keeps the values the animation had at
that frame, and Blitz then drops the cancelled animation without restyling
the element. The screen stayed where the slide was cut, off to the side,
and taps landed beside what they aimed at. The elements whose animation a
traversal cancelled are now styled once more in the same frame, without it.
The test is `margin-ui`'s `an_animation_cut_short_leaves_no_trace`; Osom's
`a_tool_the_agent_asks_to_run_waits_while_you_are_in_another_space` steps
back and switches space in one frame, and its tap on Approve hit Deny.

Two earlier changes are gone: Blitz made the same fixes.

- **Cancelled presses**: a press is recorded (`record_pointerdown` in
  `src/events/pointer.rs`) even when a handler cancels its default action
  (`handle_dom_event` in `src/events/mod.rs`), as a popover does to keep the
  focus, so a finger that moves a pixel still clicks. `margin-ui`'s
  `a_menu_closes_on_escape_a_press_outside_and_its_trigger` passes without
  the patch.
- **Scroll offsets**: an element's scroll offset is brought back within its
  scrollable range as its layout is set (`clamp_node_scroll_offset`, from
  `set_final_layout` in `src/layout/mod.rs`), and the viewport's after layout
  (`clamp_viewport_scroll` in `src/resolve.rs`). `margin-ui`'s
  `a_box_whose_content_gets_shorter_scrolls_back_within_it` passes without
  the patch.

**Drop this copy** once Dioxus moves to a blitz-dom whose `flush` checks
`get_node` before using these nodes, that draws `text-overflow: ellipsis`
and that restyles an element whose animation was cancelled, or a Stylo that
cascades again after a cancel (blitz-dom 0.3.0-beta.7 with Stylo 0.25 does
none of these).
