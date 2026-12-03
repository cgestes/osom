# dioxus-vdom-macro 0.8.0-alpha.3, patched

A copy of Dioxus's `packages/vdom-macro` at the rev the workspace pins
(`0a7242a2a72b08975584bf8ecb05076a5ee0b9c7`), MIT OR Apache-2.0, used
through `[patch."https://github.com/DioxusLabs/dioxus.git"]` in the
workspace's `Cargo.toml`. 0.7.10 and 0.8.0-alpha.3 on crates.io have the
same code, so the fix can't come from a release yet.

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
