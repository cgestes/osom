# blitz-dom 0.3.0-beta.4, patched

A copy of [blitz-dom](https://github.com/dioxuslabs/blitz) 0.3.0-beta.4
(commit `92b11f1bd8ab7975411328b0406a95a09445b4e7`, `packages/blitz-dom`),
MIT OR Apache-2.0, used through `[patch.crates-io]` in the workspace's
`Cargo.toml`. Dioxus pins this exact version, so the fix can't come from a
newer release.

Two changes, each marked `OSOM PATCH`.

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

**Drop this copy** once Dioxus moves to a blitz-dom whose `flush` checks
`get_node` before using these nodes, and that records a press when its
default action is cancelled (0.3.0-beta.6 does neither).
