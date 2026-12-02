# margin-web · the notebook in a browser

The [Margin](../margin/README.md) notebook on Dioxus Web: the same editor as the desktop app ([margin-editor](../margin-editor/README.md)), in a page you can install as a web app.

```sh
rustup target add wasm32-unknown-unknown
dx serve --web --package margin-web
```

The page is the notebook itself: Live and Rich editing, Source, tables, checkboxes, the slash menu, comments and Loro undo. In a window 820 px wide or narrower (a phone, an iPad's Split View) it is laid out for a phone: its title and state across the top, **Rich**, **Live**, **Source**, a table, undo, redo and the comments in a bar at the bottom, the note scrolling between them. It is the build without the `vault` feature: the page opens *Field notes*, keeps it in memory and says **Not saved** in the status bar, so a reload starts over. The vault, the relay and the space need an operating system. Comments are answered by the stand-in agent. The inspector's **Save report** downloads its JSON.

`dx bundle --web --release --package margin-web` builds it as a static site. `public/` adds the web app manifest, icons and an offline worker, so **Share → Add to Home Screen** in Safari installs it full screen. One online visit is enough to open it offline afterwards.

## Test it in Chrome

Run `npm --prefix mockup ci` once and keep `dx serve --web --package margin-web --port 8741` running. With Chrome installed, `npm --prefix mockup run test:web` then drives real pointer gestures, touch, paste, selection, typing and undo in the same editor. After `dx bundle --web --release --package margin-web`, `npm --prefix mockup run test:web:offline` checks that the bundle opens without the network. `npm --prefix mockup test` runs the Loro history recovery study.
