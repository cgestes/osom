# Margin · a Rust Markdown notebook

Margin is a live Markdown notebook built with Dioxus Native and Loro. Run `cargo run --locked -p margin` to open the desktop editor on *Field notes*, a sample note with an editable checklist, a listening table and two anchored discussions, kept in memory. Build with the `vault` feature (`cargo run --locked -p margin --features vault`) to keep your notes encrypted on your device: Margin then reopens your selected note on the next launch. The same editor runs in a browser with Dioxus Web ([margin-web](../margin-web/README.md)).

Run `cargo run --locked -p margin -- --demo` for a fresh, in-memory copy of *Field notes*. Click the first letter of that title or any later ATX heading. At that position, **#** adds a heading level up to six, **Space** accepts the Markdown separator, and **Backspace** removes one level. Removing the last hash makes the line a paragraph. The left gutter shows the prefix while that heading is focused. Up and Down move one visual line at a time through headings, wrapped prose, blank lines and table rows. **Source** exposes the same Loro text and undo history. [Native table preview](../../mockup/native-table.png)

How to use the editor, how it works and how it is tested: [margin-editor](../margin-editor/README.md). Its components: [margin-ui](../margin-ui/README.md). `margin --help` lists the app's options.

## Personal vault

The personal vault needs `margin`'s `vault` feature: `cargo run --locked -p margin --features vault`. Without it, `margin` opens *Field notes* in memory, and its status bar says nothing is saved.

**Notes** lists your notes, creates a device-only note, attaches a file, and exports an attachment. The first time an older vault resumes, Margin opens its most recently created note or its existing inbox if you wrote there. If vault access fails, **Try again** retries the unlock. **Open Field notes demo** opens an in-memory copy for that session.

**Sync a copy of current text** starts a fresh Loro document with the current Markdown. Earlier drafts, existing files and private conversations stay on the original device. Files attached to the new copy sync with its edits. F9 saves private inspector reports as encrypted files in the device inbox. Reopen a specific note with `--note ID`. Give the GUI `--vault PATH` and the CLI `--dir PATH` to select the same nondefault device directory.

`cargo run --locked -p margin -- --sync-file PATH` opens a standalone Loro history file. This explicit file mode reads and writes unencrypted local JSON, with or without the `vault` feature.

The relay, pairing your devices, keys and recovery: [margin-vault](../margin-vault/README.md).

## On iPhone

On iPhone the notebook is the Dioxus Native app. Install the Dioxus CLI from the commit `dioxus-native` is pinned to, then boot a simulator and serve the `margin` binary. (Osom's scripts build that `dx` themselves: [`scripts/lib/dx.sh`](../../scripts/lib/dx.sh).)

```sh
cargo install --git https://github.com/DioxusLabs/dioxus --rev 0a7242a2a72b08975584bf8ecb05076a5ee0b9c7 dioxus-cli --locked
dx serve --ios --renderer native --package margin
```

Add `--features vault` for the personal vault. On iPhone (and on an iPad 820 px wide or narrower, as in a browser) the note is laid out for a phone: **Notes** and its title across the top, **Rich**, **Live**, **Source**, a table, undo, redo and the comments at the bottom, above the keyboard. A link's card, the format bar and the slash menu open between the two, and a link's card goes while its link is under one of them. **Notes** opens the vault's notes as a list with **New private note** and **Sync a copy of current text**; **Done** closes it. Edits to `rsx!` reload in the running app. In this crate, `Dioxus.toml` sets the bundle identifier and runs the app in a UIKit scene, and `build.rs` embeds the simulator's Keychain entitlement so the encrypted vault can store its key. For your own phone, add `--device` once Xcode has an Apple Development certificate and a provisioning profile for `dev.margin.native`. Typing, Backspace, checkboxes and the encrypted vault work, and tables render. winit's iOS view only implements `UIKeyInput`. Autocorrect, dictation, input methods, selection handles, and arrow keys from a hardware keyboard are therefore missing. The iOS layout follows the on-screen keyboard and keeps the focused caret visible. A long press opens the iOS edit menu. Command-A, X, C and V work with a hardware keyboard. Attaching and exporting files needs a native file dialog, so those menu items are hidden on iOS.

## Build order

1. **Prove native typing on one file.** Open a real `.md`, edit a wrapped paragraph, select across lines, paste, undo, and save it. Start on macOS. Exercise accented input, emoji, marked IME text, arrow navigation, and selection near soft wraps. Inspect the platform accessibility tree. Confirm the native surface can return caret and range geometry for decorations. If the stock input cannot expose these, prototype a custom text surface before porting the notebook shell. A read–save round trip should preserve untouched bytes, including line endings and the final newline.
2. **Extend native lists and tables.** The native editor supports list continuation, indentation, cell navigation, adding rows and columns, and rectangular paste. Exercise native cell focus during incoming edits. Measure key-to-paint latency on a 100-row table with two writers.
3. **Connect two native editors.** Apply local input immediately, persist incremental edits, and exchange Loro updates and version vectors on join or reconnect. Use per-author undo and expiring peer presence. Verify identical Markdown after concurrent same-position inserts, disconnected edits, reordered and repeated updates, and an application restart. Exercise adding a column while a peer types and removing the cell that holds a peer’s caret. Apply an external file change against the last saved version. If it overlaps unsaved local edits, retain both versions for review. [Loro synchronization and undo](https://docs.rs/loro/1.18.0/loro/struct.UndoManager.html)
4. **Port the inline review with the fake agent.** Support questions, an exact replacement, and checklist conversion. Run three two-writer cases. An edit before the target moves the proposal with its text. An edit inside the target marks it stale. Undoing an accepted proposal preserves the other writer’s changes. A model provider can later implement the same proposal interface.

The next native milestone is opening and saving a real Markdown file with the same editing surface.
