# Working in this repo

Margin (a Markdown notebook) and Osom (an agent's spaces and topics on Mac, iPhone and the web) share one Rust workspace. The root README says what Osom is for and how it fits together, and its crate map says what each crate owns. `docs/using-osom.md` and `docs/server-setup.md` are Osom's manual. Margin's notebook, vault, editor and browser build each have a README in their crate folder.

## Before you change

- **UI**, in any crate: follow `docs/design-system.md`. Compose `margin_ui` components, take sizes and colours from its tokens (`text-small`, `type-title`, `bg-scrim`…), and put a look `margin-ui` lacks into `margin-ui` itself, with its gallery entry and its line in that doc. Run `./scripts/build-css` after adding utility classes.
- **Crate boundaries**: read `docs/crate-coherence.md` before moving code between crates. A new crate gets a row in the README crate map.
- **Osom features**: give each its own module, like `crates/osom/src/new_topic.rs`. `lib.rs` is the shell.

## Gotchas

- `crates/osom` builds for macOS, iOS and the browser from the same files. A change to one `cfg(target_arch = "wasm32")` or `cfg(target_os = "ios")` branch usually needs its siblings too. Check the web build with `cargo check -p osom-web --target wasm32-unknown-unknown`.
- The Mac's disk ignores case and the server's does not: compare space paths case-insensitively on both sides.
- There is no paid Apple Developer membership: no Universal Links, push notifications or iCloud. Links reach the app through `osom://`.

## Finishing a change

- A bug fix comes with a test that fails without it.
- Run the tests of each crate you touched, then `cargo check --locked --workspace --all-targets` with no warnings.
- Update the docs in the same commit as the behaviour: the steps and button labels in the manual that covers it (`docs/using-osom.md` and `docs/server-setup.md` for Osom, `crates/<crate>/README.md` for Margin), the root README when what Osom does changes, `docs/` and `spec/`. The rules agents follow to write a space are in `skills/osom-space/SKILL.md`, and the app reads the same layout: change both together. Search them for every label, command and path you rename.

## Shared checkouts

Other agents may be working in this checkout. Commit only the files you changed, and leave everyone else's uncommitted work as it is. When the tree holds someone else's changes, work in your own `git worktree add` from `origin/main`.

Give each worktree its own build directory: the default `target/` inside it. Cargo names a workspace crate's build the same in every worktree, so with a shared `CARGO_TARGET_DIR` it can link another worktree's copy of a crate, and the tests pass against code you don't have.
