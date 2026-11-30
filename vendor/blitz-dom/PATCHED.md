# blitz-dom 0.3.0-beta.4, patched

A copy of [blitz-dom](https://github.com/dioxuslabs/blitz) 0.3.0-beta.4
(commit `92b11f1bd8ab7975411328b0406a95a09445b4e7`, `packages/blitz-dom`),
MIT OR Apache-2.0, used through `[patch.crates-io]` in the workspace's
`Cargo.toml`. Dioxus pins this exact version, so the fix can't come from a
newer release.

**The change** (`src/mutator.rs`, `DocumentMutator::flush`, marked
`OSOM PATCH`): the title, `<style>` and form-control nodes recorded during a
batch of changes are skipped when they were removed before the flush. A form
control mounted and dropped in one batch, as when two renders land in the
same frame, made `reset_form_owner` index a dead node and panic ("invalid
SlotMap key used"). The test is `margin-ui`'s
`a_form_control_removed_in_the_same_batch_is_forgotten`.

**Drop this copy** once Dioxus moves to a blitz-dom whose `flush` checks
`get_node` before using these nodes (0.3.0-beta.6 still doesn't).
