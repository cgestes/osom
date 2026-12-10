# dioxus-vdom-macro 0.8.0-alpha.4, patched

A copy of Dioxus's `packages/vdom-macro` at the rev the workspace pins
(`81bba01e1a9dbd8339259f05177fe1e3c9d5920d`), MIT OR Apache-2.0, used
through `[patch."https://github.com/DioxusLabs/dioxus.git"]` in the
workspace's `Cargo.toml`. Its `Cargo.toml` names the dependencies Dioxus's
workspace gives it at that rev. 0.8.0-alpha.4 on crates.io has the same
code, so the fix can't come from a release yet.

One change, marked `OSOM PATCH`.

**An optional callback that comes in a later render**
(`src/props/mod.rs`, the `memoize` the props macro writes for an
`Option<EventHandler>` or `Option<Callback>` field): when a component kept
its props and the new ones brought a callback the old ones had not, the
macro moved the new callback in. Its slot stayed in the new props' owner,
which Dioxus drops with them once it has memoized: the next update of that
field (`__point_to`) or a call of the callback found it dropped and
panicked (`ValueDroppedError`). On an iPhone, in a touch, the app aborted:
New Topic's **Inside**, whose sheet has a way back its first page has not,
crashed as it re-rendered or on **‹ New Topic**. The callback now gets a
slot of its own, the current scope's (the parent being diffed), pointed at
the new one. The test is `margin-ui`'s
`a_way_back_that_comes_in_a_later_render_lasts`.

**Drop this copy** once Dioxus's `memoize` gives an optional callback that
comes in a later render a slot of its own (`src/props/mod.rs` is unchanged
from `0a7242a2` to `81bba01e`, 0.8.0-alpha.4).
