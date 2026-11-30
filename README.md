# Margin · a Rust Markdown notebook

Margin is a live Markdown notebook built with Dioxus Native and Loro. Run `cargo run --locked -p margin` to open the desktop editor on *Field notes*, a sample note with an editable checklist, a listening table and two anchored discussions, kept in memory. Build with the `vault` feature (`cargo run --locked -p margin --features vault`) to keep your notes encrypted on your device: Margin then reopens your selected note on the next launch. The same editor runs in a browser with Dioxus Web.

The editor and every read-only view use the same table stylesheet. A light header with small muted labels sits above a single rule, fine horizontal rules separate the rows, and the accent appears only for focus and selection. The first left-aligned column uses a medium weight, descriptions use the body sans, and right-aligned values use the mono font. Columns keep their widths while you type. Long cell text wraps and its row grows. [Table styles](crates/margin-ui/assets/table.css) · [Desktop](mockup/native-table.png)

- Run `cargo run --locked -p margin -- --demo` for a fresh, in-memory copy of *Field notes*. Click the first letter of that title or any later ATX heading. At that position, **#** adds a heading level up to six, **Space** accepts the Markdown separator, and **Backspace** removes one level. Removing the last hash makes the line a paragraph. The left gutter shows the prefix while that heading is focused. Up and Down move one visual line at a time through headings, wrapped prose, blank lines and table rows. **Source** exposes the same Loro text and undo history. [Native table preview](mockup/native-table.png)

## Personal vault

The personal vault needs `margin`'s `vault` feature: `cargo run --locked -p margin --features vault`. Without it, `margin` opens *Field notes* in memory, and its status bar says nothing is saved.

**Notes** lists your notes, creates a device-only note, attaches a file, and exports an attachment. The first time an older vault resumes, Margin opens its most recently created note or its existing inbox if you wrote there. If vault access fails, **Try again** retries the unlock. **Open Field notes demo** opens an in-memory copy for that session.

**Sync a copy of current text** starts a fresh Loro document with the current Markdown. Earlier drafts, existing files and private conversations stay on the original device. Files attached to the new copy sync with its edits. F9 saves private inspector reports as encrypted files in the device inbox. Reopen a specific note with `--note ID`. Give the GUI `--vault PATH` and the CLI `--dir PATH` to select the same nondefault device directory.

`cargo run --locked -p margin -- --sync-file PATH` opens a standalone Loro history file. This explicit file mode reads and writes unencrypted local JSON, with or without the `vault` feature.

### Start a relay and pair devices

Build the standalone CLI with `cargo build --locked -p margin-vault-cli` (it writes `target/debug/margin-vault`). The examples below assume its directory is on your PATH. For a new owner vault, run the following in a private directory.

```sh
margin-vault init --recovery owner.recovery
margin-vault info
margin-vault serve --database relay.sqlite3 --owner PUBLIC_VAULT_ID
```

When upgrading an existing relay, restart it with the same database and owner ID. Paired devices reuse their keys and cursors.

The ID printed by `init` is public. If you already opened the desktop app, use `margin-vault backup owner.recovery` and the vault ID from `info`. The relay pins that ID and serves one vault. Leave it running, then use another terminal on the owner device.

```sh
margin-vault connect ws://127.0.0.1:8787
margin-vault invite second-device.invite
```

Transfer the invitation privately. Each invitation contains a shared vault key and a distinct device credential. On the receiving native device, run `margin-vault join second-device.invite`, then open Margin or run `margin-vault sync --watch`. `invite --qr` also prints a scannable code. For separate machines, configure a `wss://` endpoint with TLS termination in front of the loopback relay **before** issuing invitations. Restart an already-open desktop app after changing its relay or credentials.

### Keys, history and recovery

The desktop app keeps a wrapping key in the OS keychain. Headless use supports `--passphrase-file PATH` when creating and opening the device. It derives the wrapping key with Argon2id. Both use authenticated encryption. Keep the **owner recovery kit offline**. On a replacement device, run `recover owner.recovery`, connect to the original relay, and run `sync` to restore the shared history it retains. Device-only data needs a backup of that device’s encrypted storage and its unlock credentials.

After pairing, each device subscribes to the vault over a WebSocket. The relay replays records after the device’s saved cursor and pushes new edits as they arrive. Documents use Loro’s binary `%ELO` updates and acknowledgements. Records above the single-frame limit use Loro fragments. Margin carries the device signatures, vault cursor and encrypted attachment chunks alongside those frames. An interrupted upload stays in the local outbox until the relay confirms its durable write. A receiver advances its cursor after it verifies and saves a complete record. [Loro encrypted sync format](https://github.com/loro-dev/protocol/blob/main/protocol-e2ee.md)

A fresh random file key, name, and size live inside the encrypted document. The relay can see opaque room, file, writer and device IDs, causal counters, record sizes, traffic timing and client addresses. It receives a separate bearer credential. Devices reopen each full checkpoint and check its version before publishing it. The relay requests checkpoints after 64 active deltas by default, retains concurrent edits, and keeps superseded records for seven days. Creating a new checkpoint requires an online, unlocked device. A compacted full Loro snapshot still contains integrated editing history. Deleting superseded ciphertext records shrinks the relay journal. Document records have a 16 MiB limit. Files move in 128 KiB chunks.

Use `margin-vault compact NOTE_ID` to request compaction immediately. `revoke --database … --owner … DEVICE_ID` blocks that credential at the relay. If a device is lost, the owner can run `rotate --recovery NEW_FILE`, then issue fresh invitations and use `refresh` on each remaining device. Previously downloaded content and keys remain on those devices. [Upstream encrypted record format](https://github.com/loro-dev/protocol/blob/main/protocol-e2ee.md) · [Upstream history investigation](docs/loro-history-brief.md) · [Measured encrypted range recovery](docs/loro-history-results.md)

## Browse your agent's topics

`osom topics` (the Osom app) opens a three-pane window over a [ZeroClaw](https://github.com/zeroclaw-labs/zeroclaw) agent and the space it keeps, reached over Tailscale. The Mac keeps a copy of the space and works offline; a background sync sends its edits to `osom-server`'s `/api/spaces` and pulls the agent's. Topics are the space's folders (`car/`, `wedding/`) and person pages (`people/<name>`). Each topic page has an Overview (its README, read-only but open to comments; **Edit** opens it in the editor), Notes, Discussions (the Telegram groups, Slack threads and Margin chats the space README routes to it), Calendar (its rows of `reminders.md`), Questions (`questions.md`), Docs and Lists. The right pane chats with the agent in the session `topic-<id>`. Docs open in the Live editor and save to the copy (**Save**, or ⌘S on a Mac), which refuses a save over a newer version of the page; the server merges each edit from the version it started from, so an edit never overwrites a newer change by the agent. After a save the window rereads only that page (and the space's file list, for a new page), so Notes, Docs and Lists show it at once. Comments on those pages are answered by a read-only agent that proposes replacements. Margin applies them, and threads are saved next to the page in `_margin/comments/`. [Comments backend](docs/comments-backend.md) [Design](docs/topics-design.md) · [Native window](mockup/topics-native.png) · [Design mockup](mockup/topics.html)

**+** next to **Topics** creates a topic: a folder with a README, at the top level or inside another topic. Tick **Create a Telegram group for it** to give the topic its own group. Telegram bots can't create groups, so Osom asks the agent to have its bot send you a button in your private chat with it. The button creates a group with Topics on and the bot as an admin, or picks one of yours. Until you tap it, the topic says it is waiting for the group. Then Osom adds the group to the channel map in the space README, and its chats file under the topic. Asking needs a paired Osom, a bot that has talked with you before, and ZeroClaw's group requests ([below](docs/zeroclaw-integration.md#zeroclaws-own-commits)).

**New note**, in each topic's header, opens a note in the editor with the caret in its title; Enter moves to the body. **Save** (⌘S) writes it to `<topic>/notes/`, named after the time it was started and its title (`car/notes/2026-11-30-1432-call-the-garage.md`); a person's notes go in `people/<name>/notes/`. Nothing is written before that first save, and an empty note is not saved, so a note you leave blank leaves nothing behind. The Notes tab lists a topic's notes newest first, with the date and the line under the title, and a search field once there are more than five; the Overview shows the latest three. Open one to edit it. On **Today**, **New note…** asks which topic first. Notes are not docs, and the agent files the notes it writes the same way.

In each topic's header, the **Telegram** button shows how many chats the channel map routes to the topic, and opens a menu that lists them. **Open** opens a group in Telegram at its first message (the General topic, in a group with Topics on); a basic group has no link, so it has no button. **Send test** has the space's bot post a short message in the chat, such as “✅ Osom test: this chat is linked to “Car” in Family.”, then says which bot posted it, or why it couldn't: the bot isn't in the group, it can't post there, it is turned off in ZeroClaw, or Osom can't read its token in ZeroClaw's config. A group with Topics on gets it in General. **Unlink** takes a chat's row out of the map; the group itself stays as it is. **Link Telegram…** asks the bot for a group the same way, or links a group the bot already talks in. While the bot waits for the group you choose, the menu says so, with **Cancel**.

Its dialog, **Link to Telegram**, lists the groups the agent's bot is in by their names in Telegram: the ones linked to this topic first, then the most recently active, each with the topics it is linked to. **Link** adds a group to the topic, and a group linked to it offers **Unlink**. A group shows up once the bot has seen a message in it. **Ask the bot for a group**, at the bottom, asks for a new one. ZeroClaw keeps no group names, so `osom-server` asks Telegram for them with each of the space's bots, whose tokens it reads from ZeroClaw's config ([how](docs/zeroclaw-integration.md#how-osom-server-talks-to-zeroclaw)). A group Telegram can't name shows its chat id. The window keeps the names of each space's groups, and asks again only about a group it hasn't named in the last few minutes.

A Telegram conversation, opened from Discussions, Today or the Inbox, has **Open in Telegram** in its bar. A group opens at the conversation's forum topic, or at its first message when there is none (the General topic, in a group with Topics on); a private chat opens at the bot. A basic group (one never upgraded to a supergroup) has no link, so it has no button.

On **Today**, **Key dates** shows the next three weeks of entries from the `Key dates` section of `_planning/README.md`. Give each list entry an ISO date such as `2031-04-08`. **Open Planning** opens the source for editing. **Coming up** shows open items from every topic's `reminders.md` (and the space-wide `reminders.md` of older spaces) by their next ping, or their deadline when no ping is set. Returning to Today or clicking **Refresh** rereads the agent's conversations and the pages that changed since the last read. ZeroClaw runs the notification jobs.

| Command | What it does |
| --- | --- |
| `cargo run --locked -p osom` | Launch the Osom workspace window. |
| `osom setup <gateway-url>` | Saves the gateway URL to `~/.config/osom/config.json`. |
| `osom discover` | Lists reachable Osom gateways on your Tailscale tailnet. |
| `osom pair <code>` | Exchanges a code from `zeroclaw gateway get-paircode --new` on the agent's host for a device token. A release Mac uses Keychain. A development Mac uses a private file under `~/.config/osom/tokens-v2/`. `ZEROCLAW_TOKEN` applies to the gateway configured at startup. |
| `osom` (or `osom topics`) | The live window. `--open <topic\|today\|inbox>`, `--tab <name>` (`notes`, `docs`…) and `--doc <path>` choose where it starts. |
| `osom comment-test <page> "<quote>" "<request>"` | Asks the comment agent about a passage of a page, as a new comment thread would, and prints its reply and proposed edit. Uses a throwaway session. |
| `osom topics --print` | Lists topics with their reminder, discussion, question, note and doc counts. |
| `scripts/bundle-osom.sh` | Builds `target/Osom.app`, the Topics window as a double-clickable macOS app. Its icon is drawn at build time by `scripts/lib/osom-icon.swift`. |
| `scripts/install-osom-mac.sh` | Builds `Osom.app` and installs it in `/Applications`, replacing (and first quitting) the one there, then opens it. Allow the Keychain once, on the first launch: it is signed with this Mac's Apple Development identity, so later installs don't ask again. |
| `scripts/install-osom-ios.sh [DEVICE]` | Builds the native Osom for iPhone and iPad, then installs and opens it on a paired device: the only one, when `DEVICE` is left out. The phone opens Today and has controls for Topics, Workspace, and Chat. |
| `scripts/build-osom-web.sh` | Builds `target/osom-web/`, the Dioxus Web build of Osom (same UI, live only — no Margin or demos) ready for Tailscale hosting. |
| `scripts/serve-osom-web.sh` | `osom-server` puts itself on the tailnet when it starts; this does it by hand, for a server started with `--no-tailscale`. It configures `tailscale serve` on the ZeroClaw host to put `osom-server` on one HTTPS origin (tailnet only). It serves `osom-web`, the spaces, and ZeroClaw's client API under `/_zeroclaw`, with zero CORS setup. |
| `scripts/dev-osom --web` | Runs `osom-web` on http://localhost:8080 the same way, against the gateway `scripts/dev-osom` uses, with its space, agents and device token: no pairing. Start that stack first with `scripts/dev-osom-server-zeroclaw.sh`, or set `OSOM_CONFIG` to use another config. |
| `scripts/release-osom.sh <tag>` | Builds `Osom.app` and `osom-web` and publishes them to a GitHub Release via `gh` (also automated on `osom-v*` tags in `.github/workflows/release-osom.yml`). |
| `margin ui` | The design system's gallery: every component in every state, and Markdown as the editor crate draws it. `cargo test -p margin-ui ui_gallery_shot -- --ignored` paints the components to `target/ui-gallery.png`. [Design system](docs/design-system.md) |
| `cargo test -p osom topics_shots -- --ignored` | Paints each view to `target/topics-shots`. Add `MARGIN_TOPICS_LIVE=1` for the live space. |
| `cargo test -p osom new_space_shots -- --ignored` | Paints each step of the new-space dialog, on a Mac window and a phone, to `target/topics-shots/new-space-*.png`, against a stand-in gateway. |

To put Osom on your phone, you need an Apple Development profile for `dev.margin.osom` that includes the phone. `xcrun devicectl list devices` shows the identifiers `scripts/install-osom-ios.sh` takes.

On Mac and iPhone, open the title bar’s status menu → **Connection…**. It lists the Osom gateways that answer on your tailnet. Osom checks HTTPS ports 443 and 8444 of online devices, the port in a saved MagicDNS URL, and the TCP ports advertised by services named `osom` or `osom-…`. **Rescan** checks again, and **What was checked** lists every address tried and its answer: Osom, no answer, a login, a redirect, a web page or another HTTP status. **Switch** moves to a gateway this device is paired with. **Connect** asks for a new gateway's pairing code first: run `zeroclaw gateway get-paircode --new` on its server, enter the code and choose **Pair and switch**. The current gateway stays connected until then. **Used before** lists the gateways this device has paired with that did not answer. Switching to one opens its offline copies. **Forget…** removes its pairing from the device and keeps those copies. For any other address, choose **Enter a gateway URL manually**: **Test URL** checks it and says why it is not a gateway, and **Save** uses it. On iPhone, Connection fills the screen. Use the sidebar to choose a space. Each space supplies its chat and review agents.

The Mac reads devices and named services from Tailscale. It can still check a saved MagicDNS gateway if the device list is unavailable. The iPhone looks up the MagicDNS name `osom`, checks the hostnames supplied by the Mac installer and, once paired, also lists the gateways its server sees on the tailnet. In the web app, the paired server lists the other gateways on the tailnet, and **Open ↗** opens each in its own site. **Use this server** returns to the gateway of the site serving the page and remembers your space there. **Unpair this Mac** (on iPhone **Unpair this iPhone**, in a browser **Unpair this browser**) forgets the device’s pairing once you confirm, and keeps its offline copies. Each device pairs with its own token, from **Connection…** or **Pair** in **Chat**.

**Upgrading an existing device.** Open Osom with its previously saved settings. It can migrate while the gateway is offline. The full gateway URL identifies a pairing and its local spaces, including the scheme, port, and base path. Your saved URL keeps its existing pairing, space list, and queued edits. On Mac and iPhone the new folder points to the original replica, so an older client can still open those same files. Fresh pairings use the new store.

Older versions sometimes paired a device without saving a gateway URL, particularly on iPhone. Open **Connection…**, choose **Enter a gateway URL manually** and enter the original URL, including HTTP or HTTPS and any explicit port. When Osom finds earlier device data, choose **Recover for this URL** to reconnect the pairing and queued edits. If that URL already has its own offline copy, because the device was paired again first, Osom names both folders instead and keeps both. If you cannot identify the original URL, you can pair another gateway separately. An upgrade that finds two independent copies of a replica reports both paths and preserves both copies. In a browser, importing an old absolute gateway pairing requires Web Locks. A pairing for a relative address on the same site carries forward directly.

**Links to a place.** `https://<server>/go/<space>/<path>` opens a topic (`/go/personal/car`, `/go/personal/people/nikki`), a page (`/go/personal/car/log.md#2026-04`) or, with no path, the space's Today. `?tab=questions` opens that tab of a topic. The link opens in the browser, in `osom-web`, which offers **Open in Osom** and **Always on this device**. After **Always**, that browser hands every link straight to the app; **Open links in the browser instead**, on the page it shows meanwhile, undoes it. The app opens `osom://go/<space>/<path>`, the same link, switching to that space first. Opening an https link directly in the app would need Universal Links, which only a paid Apple Developer membership allows. [Link format](crates/osom/src/link.rs)

## Run the server beside ZeroClaw

`osom-server` runs on the agent's machine, next to ZeroClaw. ZeroClaw is the `main` branch of the fork [cgestes/zeroclaw](https://github.com/cgestes/zeroclaw): upstream plus five commits that have to live inside it ([which and why](docs/zeroclaw-integration.md#zeroclaws-own-commits)), built with our features by `scripts/osom-server-zeroclaw.sh`. The spaces are no longer part of it. The server is one process:

- It serves the spaces at `/api/spaces` ([protocol](docs/spaces-protocol.md)).
- It commits the agents' edits, as the agent that made them, and pushes when a remote is set.
- It serves `osom-web` at `/`, and the page that opens a link to a place in a space (`/go/…`) in the app or in `osom-web`.
- It puts itself on the tailnet when it starts: `tailscale serve` sends HTTPS port 8444 of the machine to it, where the apps’ **Connection…** list finds it. Pick another port with `[tailscale] https_port` in `server.toml` (443 drops the port from its address), or `0` to leave Tailscale alone. On Linux, a server that is not run as root needs `sudo tailscale set --operator=$USER` once.
- It forwards ZeroClaw's client API (`/api/*`, `/ws/*`, `POST /pair`) under `/_zeroclaw` and at the root, so the browser and the Mac app use one address.
- It starts ZeroClaw when no ZeroClaw answers, restarts it if it exits, and stops it when it stops.

ZeroClaw still decides who may connect: each request carries the device's ZeroClaw token, and ZeroClaw checks it. A token it accepted keeps working for a day while ZeroClaw is down, so the spaces stay usable. Its files live in ZeroClaw's folder: settings in `~/.zeroclaw/osom/server.toml`, and its own device token beside them, which a `.gitignore` keeps out of git. [Why it is built this way](docs/zeroclaw-integration.md)

| Command | What it does |
| --- | --- |
| `cargo run --locked -p osom-server` | Serves on `127.0.0.1:8445` and starts ZeroClaw if none runs (`[zeroclaw] daemon = "auto"`). `--no-daemon` leaves ZeroClaw alone. |
| `osom-server pair` | Gives the server its own ZeroClaw device token, using `zeroclaw gateway get-paircode --new`. With it, an agent's edits are committed as soon as its turn ends; without it, after `space_quiet_secs` of quiet. |
| `osom-server import-zeroclaw` | Copies `[spaces.*]` and `[spaces_sync]` from the old fork's ZeroClaw `config.toml` into `server.toml`. Remove them from ZeroClaw's config afterwards. |
| `osom-server spaces` | Lists the spaces, their folders and their heads. |
| `scripts/osom-server-zeroclaw.sh` | Runs the real server: release builds of ZeroClaw (with the features listed in the script) and `osom-server`, with `~/.zeroclaw` and `~/.zeroclaw/osom/server.toml`. `osom-server` starts that ZeroClaw and stops it on Ctrl-C; the script refuses to start while another ZeroClaw answers. It builds ZeroClaw from `~/src/osom/zeroclaw`; `--zeroclaw-src DIR` or `$ZEROCLAW_SRC` picks another checkout, `--zeroclaw-bin` a binary. `--web` builds `osom-web` into the server; before the ZeroClaw build it gets the `wasm32-unknown-unknown` target and the Dioxus CLI at the revision `Cargo.lock` pins. |
| `scripts/dev-osom-server-zeroclaw.sh` | Runs an isolated dev stack (`osom-server` and a minimal ZeroClaw) in `~/.local/state/osom-zeroclaw-dev`. It builds ZeroClaw from `~/src/osom/zeroclaw`; `--zeroclaw-src DIR` or `$ZEROCLAW_SRC` picks another checkout, `--zeroclaw-bin` a binary. Then use `scripts/dev-osom`. |

Agents that edit a space follow [`skills/osom-space/SKILL.md`](skills/osom-space/SKILL.md): where topics, reminders, questions, people and key dates go, and how to name files, write dates and sources, link pages and record facts that disagree. The app reads the same rules, so a change to one goes with a change to the other. Install the skill into a ZeroClaw skill bundle, then add `skill_bundles = ["osom"]` to every agent that writes to a space (`[agents.<alias>]` in ZeroClaw's `config.toml`):

```sh
zeroclaw skills bundle add osom
zeroclaw skills install skills/osom-space --bundle osom
# After editing it: zeroclaw skills remove osom-space --bundle osom, then install again.
```

Build with `--features embed-web` to put `osom-web` inside the binary. Run `scripts/build-osom-web.sh` first. Without it, set `web_dir` in `server.toml`.

## Connect a space to Telegram and Google

Open **Spaces → New space…** to create a space. A guided dialog makes one decision per step, with the steps along its top. **Start** says what a space has (its own folder, agents and connections) and asks whether to **Start empty** or **Import from Git**. An import then asks for the **Repository address** and an optional branch. **Name** shows the space ID, agent and review agent the name gives; **Choose the id and agents yourself** changes them. **Create** lists what the gateway will set up, and **Create space** (or **Import space**) creates it. **Next** waits until a step is complete: an address Git can clone, a name whose id no other space uses, archived ones included, and agents the gateway can create for this space alone (lowercase letters, digits and single underscores, not `default`, and no agent another space has). The two connections come next, both optional, and **Later** skips either. On **Telegram**, **Set up bot** opens the bot guide below inside the dialog. On **Google**, tick what the agent may use, then **Sign in with Google**. **Search and read** covers Drive files, Gmail, Docs and Sheets. **Make changes** is separate: upload files to Drive, or create and edit Docs or Sheets. Ticking one also ticks reading that service. **Finish later** goes straight to the last step, which lists what is done and what is left: **Space settings** opens the space’s settings to finish it, and **Open Family** (for a space named Family) opens the space. For an existing space, open **Spaces → Edit** beside its name. This window holds its connections. Expand **Space details** to rename it, change its review agent, or archive it. To restore one, choose **Edit** in the archived list.

| Service | Available access |
| --- | --- |
| Google Drive | Search and read files. **Upload files to Drive** also uploads a committed file from this space, up to 5 MiB per file. It can’t change or delete your other files. |
| Gmail | Search messages and read their contents. |
| Google Docs | Find and read documents. **Create and edit Docs** also creates documents and edits any this Google account can edit. |
| Google Sheets | Find spreadsheets and read cells. **Create and edit Sheets** also creates spreadsheets and writes cell ranges in any this Google account can edit. |

### Add and test a Telegram bot

Choose **Add bot** in the space editor, or **Set up bot** on the Telegram step of a new space. The examples below use a space named Family.

| Step | Where | What to do | What to look for |
| --- | --- | --- | --- |
| 1. Create | Telegram → **@BotFather** | Open BotFather, or on a Mac scan its QR code with the phone that has Telegram. Send `/newbot`. When prompted, send a display name, such as `Family assistant`, then a unique username ending in `bot`, such as `family_osom_bot`. | BotFather sends a message containing the bot token. For an existing bot, choose **Use an existing bot**, send `/mybots`, select it, and open **API Token**. |
| 2. Verify | Osom | Select **I have a bot token** and paste the token, or choose **Paste** on Mac and iPhone. Osom checks it with Telegram as soon as it is pasted; **Verify bot** checks a typed one. | Osom displays the bot’s verified @username. |
| 3. Tap Start | Telegram → **your bot** | Choose **Open the bot and tap Start**, or on a Mac scan the QR code with the phone that has Telegram, and tap **Start**. The link works once, for 10 minutes: the first account that taps it can chat with the space, so don't forward it. | The bot says hello, and Osom shows **Telegram is connected** with your name. |

The gateway reads the new bot's messages itself until **Start** arrives, then hands the bot to the space's agent with that account allowed by its numeric ID. A bot ZeroClaw already runs can't wait for a Start there, and the same goes for a link that can't be used: Osom asks for a Telegram @username or numeric user ID instead (**Enter a username instead** on the Start step). Choose **Connect bot**, then tap **Start** in Telegram. When the space's agent replies, choose **I received a reply**; if it stays silent, **No reply? Check gateway** checks the listener.

Under each bot, **Who can chat** lists the people allowed to chat with it: by the name Telegram gives, such as *Sam Kim (@sam_k)*, with their numeric ID beside it, by `@username`, or as *Telegram ID 4242* while Telegram hasn't named that ID. Telegram tells a person's name only to a bot they started, so the gateway asks as the bot: on the Start tap, when you connect someone, and on **Show names**, which appears while an ID has no name. Show names asks with the bot's token from ZeroClaw's config, about the IDs Telegram hasn't named yet. When Osom can't read that token (it is in 1Password, under ZeroClaw's older encryption, or in files Osom can't open), Show names says so and asks for the token instead. The gateway keeps the names in its owner-only `server.toml.connections-private/` folder, and never keeps a token. **Remove** stops one person, after you confirm, and leaves the bot and everyone else. **Add a person** asks for the bot’s token again, then their username. You can repeat the chat test from **Spaces → Edit → Test chat**. The editor lists bots already assigned to the space’s agent in ZeroClaw. If the gateway only knows the channel name, such as `telegram.telegram`, open that bot’s existing chat in Telegram. Pasting its BotFather token lets Osom identify the existing bot, authorize your Telegram account on that channel, and display the bot’s @username. A replacement token for the same bot keeps its channel and existing users. [Telegram’s BotFather guide](https://core.telegram.org/bots/features#botfather)

Under **Google Workspace**, a space that already uses Gmail through ZeroClaw shows its existing connection. When Osom starts ZeroClaw and the agent’s tool permissions allow it, Osom asks Gmail for the signed-in address. For a separately managed daemon or an unavailable mailbox, the editor shows the configured address when available and labels it **account unverified**. The Google sign-in controls manage accounts connected through Osom.

Run the gateway and native onboarding tests locally, including during a gateway migration.

```sh
cargo test --locked -p osom-server --lib telegram
cargo test --locked -p osom-server --lib start_link
cargo test --locked -p osom --lib telegram_onboarding
cargo test --locked -p osom --lib new_space
```

**Google.** Open **Spaces → Edit → Google Workspace** in the space that should have access, or use the Google step of a new space, where the sign-in button is **Sign in with Google**. Select its services and permissions. If the gateway has no shared Web client, open **Google Cloud clients**, create a **Web application** OAuth client in your project, and register the exact **Authorized redirect URI** shown in Osom. Download the client JSON, then choose the file in the web app or paste its contents in either app. Select **Set up Google sign-in**, then **Continue with Google**, and confirm the displayed account in Osom. The gateway saves a space-supplied client with that space’s private grant after confirmation. Signing in to Family this way leaves Cedric’s existing Gmail account in place. If you untick some permissions on Google’s screen, Osom lists what Google declined: **Connect with these** keeps the rest, **Ask Google again** starts over. Open a new chat with the space’s agent to use its tools.

Once the account is connected, **Permissions** lists what Google granted, by service. Each line says what it allows in plain words, with the scope’s short name beside it (`gmail.readonly`; the browser shows the full name on hover). **Granted** means the agent uses it. **Turned off** means Google granted it but the space’s access leaves it off. **Not granted** means the sign-in asked for it and Google declined; **Ask Google again** signs in again for it, keeping what the space has. **Check with Google** asks Google what it grants now, and the gateway keeps the answer. For an account connected before the gateway kept Google’s answer, Osom checks once when the settings open. If Google has ended the sign-in, because it was removed from the Google account or the app is in Testing and 7 days passed, nothing is granted and **Sign in again** reconnects. Later, removing access only needs **Save access** and applies to the agent’s next request. Adding access goes through **Change access** and Google again.

### Gateway setup for Google

1. In a Google Cloud project, enable the Google Drive API (Docs and Sheets are found through it), plus the Gmail, Google Docs and Google Sheets APIs for the services you will use. In **Google Auth Platform**, choose **Get started**, name the app, and pick **External** (or **Internal** for an account your Google Workspace organization owns). Under **Audience**, add the accounts that will sign in as test users. Under **Data Access**, choose **Add or remove scopes** and add the scopes the spaces will ask for:

   | Scope | Asked for when the space can |
   | --- | --- |
   | `userinfo.email` | always: shows which account is connected |
   | `drive.readonly` | search and read Drive files |
   | `drive.metadata.readonly` | find Docs and Sheets without Drive access |
   | `drive.file` | upload files to Drive |
   | `gmail.readonly` | search and read Gmail |
   | `documents.readonly` / `documents` | read Docs / create and edit them |
   | `spreadsheets.readonly` / `spreadsheets` | read Sheets / create and edit them |

   Each scope's full name starts with `https://www.googleapis.com/auth/`. While the audience is in **Testing**, Google ends each sign-in after 7 days. **Publish app** under **Audience** keeps it; Google then warns at sign-in that it has not verified the app, which you pass with **Advanced**. When the gateway has no client, Space settings and a new space's Google step walk through these steps with links and copyable values for the services ticked there.
2. Create an OAuth client of type **Web application**. Register the exact gateway callback URL that the sign-in browser can reach, for example `https://notes.example.com/_osom/google/callback`. Include the port when the gateway uses one. For development on the gateway machine, `http://localhost:8445/_osom/google/callback` also works.
3. Download the client JSON to an owner-readable file outside your repositories. Set its path at the top of `~/.zeroclaw/osom/server.toml`, before any section headers.

   ```toml
   google_client_file = "/absolute/path/to/google-client.json"
   ```

4. Enable MCP in ZeroClaw and give each connected space its own agent. The source build helper applies the bundled [configuration list fix](scripts/patches/zeroclaw-config-array-test.patch) and [Telegram identity and reconnect support](scripts/patches/zeroclaw-telegram-bot-id.patch) to the selected ZeroClaw checkout as needed. When using `--zeroclaw-bin`, supply a binary built with both fixes.

Setting `google_client_file` makes one OAuth client available for new sign-ins in all spaces. Each space still authorizes its own account and permissions. The gateway keeps confirmed grants in an owner-only directory beside its settings, such as `server.toml.connections-private/`. Disconnecting removes that space’s grant and any client saved with it. [Google’s OAuth web-server setup](https://developers.google.com/identity/protocols/oauth2/web-server)

## Export Apple Notes

[`tools/apple-notes-export`](tools/apple-notes-export/README.md) mirrors Apple Notes into a folder of Markdown files, attachments included, so they can go to Google Drive or into a space. It runs on the Mac that has the notes, with plain `python3`.

## Test native Live editing

Run `./scripts/test-editor --inspect` to open a fresh native note. In an existing Live note, click in the text and press **F8** to toggle the inspector. On keyboards with media keys, use **Fn+F8** and **Fn+F9**. [Inspector preview](mockup/native-inspector.png)

The inspector colors headings, blank lines and prose, outlines table controls and paints the active caret magenta. The header shows the focused field, Markdown line and column, directed UTF-8 byte selection and latest input. The native window title keeps the position visible when the header scrolls away. **Save report** or **F9** captures a JSON report with the starting and current Markdown, focus, text selection, selected table corners, field and caret rectangles, window scale and the last 48 groups of inputs. A frame can contain several inputs between draws. The launcher writes reports under `target/editor-tests/reports`. In a personal vault the report is an encrypted inbox attachment. Otherwise, as in demo mode or any build without the `vault` feature, it is a plain JSON file readable only by you, in the system temporary directory under `margin-reports`. Set `MARGIN_REPORT_DIR` for demo or test reports. Existing plaintext exports and inspector files from earlier versions remain in their original locations.

| Command | What it exercises |
| --- | --- |
| `./scripts/test-editor` | Runs the portable Live workflows and, on macOS, a separate native window keyboard check. Opens a disposable note for the window check. |
| `./scripts/test-editor --headless` | Drives pointer, key-down, key-up and IME events through Dioxus, checks the Loro Markdown and native selection, and inspects rendered caret pixels at 1× and 2×. |
| `./scripts/test-editor --headless --seed 17` | Repeats the same sequence of 60 edits. The reference model checks the Markdown and caret after every input. The standard run uses four seeds. |
| `./scripts/test-editor --mac-window` | Drives arrows, Return, deletion, rectangular selection and forward/backward Tab in a new macOS window. Checks its Markdown, focus and selection after each physical key. Uses a logged-in macOS desktop, Orca’s background window driver and the Swift compiler. |

The runner writes a self-contained [HTML report](target/editor-tests/index.html) with the failed checks first. Expand **Passed checks** to inspect the other screenshots or **Inputs and Markdown** to see how a checkpoint was reached. Each run also has its own directory. A mismatch or an unavailable requested window check returns a nonzero exit status. The native window checks use the observed state before each key as their starting point, so an earlier failure does not change the expected behavior of the next gesture. Interactive F9 reports are observations. Seeded workflows can be replayed by seed.

## Run it in a browser and on iPhone

The notebook is one editor on two renderers. Blitz draws it on the desktop and on iPhone, and Dioxus Web runs the same code in a browser:

```sh
rustup target add wasm32-unknown-unknown
dx serve --web --package margin-web
```

That is the notebook itself: Live and Rich editing, Source, tables, checkboxes, the slash menu, comments and Loro undo. Only `crates/margin-editor/src/platform/` differs. Natively it re-exports Blitz's document and Parley's text layouts. In a browser it answers the same calls from the DOM, and measures text with a hidden mirror of each field. It is the build without the `vault` feature: the page opens *Field notes*, keeps it in memory and says **Not saved** in the status bar, so a reload starts over. The vault, the relay and the space need an operating system. Comments are answered by the stand-in agent. The inspector's **Save report** downloads its JSON. [Platform layer](crates/margin-editor/src/platform/mod.rs) · [Browser side](crates/margin-editor/src/platform/web.rs)

`dx bundle --web --release --package margin-web` builds it as a static site. `crates/margin-web/public/` adds the web app manifest, icons and an offline worker, so **Share → Add to Home Screen** in Safari installs it full screen. One online visit is enough to open it offline afterwards.

On iPhone it is the Dioxus Native app. Install the Dioxus CLI from the commit `dioxus-native` is pinned to, then boot a simulator and serve the `margin` binary. Osom's scripts don't need this step: they use the `dx` on `PATH` when it is from that commit, else they build it once from the same pinned source into `~/.cache/osom/dx-<rev>` ([`scripts/lib/dx.sh`](scripts/lib/dx.sh)).

```sh
cargo install --git https://github.com/DioxusLabs/dioxus --rev 0a7242a2a72b08975584bf8ecb05076a5ee0b9c7 dioxus-cli --locked
dx serve --ios --renderer native --package margin
```

Add `--features vault` for the personal vault. Edits to `rsx!` reload in the running app. In `crates/margin`, `Dioxus.toml` sets the bundle identifier, and `build.rs` embeds the simulator's Keychain entitlement so the encrypted vault can store its key. For your own phone, add `--device` once Xcode has an Apple Development certificate and a provisioning profile for `dev.margin.native`. Typing, Backspace, checkboxes and the encrypted vault work, and tables render. winit's iOS view only implements `UIKeyInput`. Autocorrect, dictation, input methods, selection handles, and arrow keys from a hardware keyboard are therefore missing. The iOS layout follows the on-screen keyboard and keeps the focused caret visible. A long press opens the iOS edit menu. Command-A, X, C and V work with a hardware keyboard. Attaching and exporting files needs a native file dialog, so those menu items are hidden on iOS.

## Try the editor

- Type Markdown directly. Headings, bold, italic, strikethrough, links, inline and fenced code, and blockquotes have live styling. The opening and closing punctuation hide independently until the caret reaches them. The text keeps its position. Focused headings show their prefix in the left margin. **Source** shows every delimiter.
- In prose and task lists, `[ ]`, `[x]`, and `[X]` occupy a fixed space. A checkbox is visible at rest. When the caret is immediately before it, inside it, or immediately after it, the checkbox reveals its Markdown brackets. Between the brackets, **Space** or **X** toggles once. At the outer edges, typing continues normally. Click a marker to toggle it, or Alt-click to place the caret inside. The footer offers **Edit as text** (F2) inside a marker. **Keep literal** writes a Markdown backslash before the opening bracket.
- Click a letter in a table cell to place the caret there. Double-click a word to select it. Tab and Shift+Tab move horizontally. Enter and Shift+Enter move vertically. Tab at the last cell or Enter in the last row creates the next row. Left and Right cross into neighboring cells at the ends of their text. Up and Down keep the current column and leave the grid at the top or bottom. Ctrl/⌘+Home and End reach the first and last cells. Escape returns to the document. Type a pipe header and its alignment line, then press Enter to start the first data row. **Insert table** adds a two-column Markdown table at the current paragraph. **Source** shows its pipes.
- Hover a grid or focus a cell to reveal its two **+** buttons. The right edge adds a column and the bottom edge adds a row. Clicking beside either button puts the caret in the nearest visible edge cell. A click in the following paragraph places it there. A new row opens in its first cell. A new column opens with its header selected. Paste tab- or newline-separated spreadsheet values into a cell to fill a rectangle and expand the table. One Undo reverses the paste or structural command. Click **Table actions** below the left edge or press **Shift+F10** in a cell to delete a row or column. The menu shows the affected address and opens outside the grid when space permits. **Escape** closes it and restores the cell focus. Undo restores the contents and alignment.
- Drag across cells or click one cell and Shift-click another to select a rectangle. Option/Alt+Shift+Arrow starts a range from the keyboard. Shift+Arrow changes its moving corner. Tab and Shift+Tab cycle inside the selected rectangle, and typing edits the active cell. Copy exports tab-separated values. Delete clears the cells. Pasting one value fills the selection, and larger clipboard blocks are clipped at its edges. **Table actions** can remove all selected rows or columns in one undoable edit. The header and final column are protected. Escape returns to editing one cell.
- Select words in a heading, paragraph or cell to open the floating formatting bar. Bold, italic, strikethrough and inline code edit Markdown and preserve your selection. The shortcuts use ⌘ on macOS and Ctrl elsewhere, with B, I, Shift+X and E respectively.
- In a bullet, numbered item, or checklist, Enter continues the list. A new task starts unchecked. Tab nests an item and its children under its previous sibling. Shift+Tab outdents it. Enter on an empty top-level item starts a paragraph. Backspace at the first letter outdents a nested item or removes a top-level list prefix.
- Select a sentence and choose **Ask inline** or press ⌘J / Ctrl+J. Try **Make a checklist**, ask a question, or type `Replace with:` followed by your own Markdown. Review the original and proposed text, then **Apply edit** or **Discard**. The local demo uses deterministic replies. Accepted edits can be undone in one step.

## How a checkbox edit works

1. **Find the source range.** The Rust parser recognizes GFM task markers and scans ordinary Markdown text for the same three-character tokens. This second rule is a notebook extension. Links, code, and escaped brackets keep their Markdown meaning. [Rust parser and command](src/checkbox.rs) · [GFM task-list syntax](https://github.github.com/gfm/#task-list-items-extension-)
2. **Consume the input once.** Both caret positions inside the brackets and a selection of just the middle character are eligible. Space, x, and X request the opposite value. Key repeat and other text edits inside a structured marker leave it alone. Arrow keys navigate normally. A selection spanning a bracket uses ordinary text semantics. Literal editing is local to the view. A saved `\[x]` travels with the document. [Native input handling](crates/margin-editor/src/notebook/writing.rs)
3. **Commit to Loro.** Each note has a `LoroText` named `markdown`. A structured toggle applies the Boolean `markdown.checked` attribute to the existing middle character with expansion disabled. Two disconnected peers checking the same box target the same character. Ordinary source edits splice text. Reading Source or exporting projects the attribute onto that one ASCII character, producing plain `[x]` or `[ ]`. Use `Note::markdown()` for native output. [Rust document model](src/note.rs) · [Loro text and marks](https://www.loro.dev/docs/tutorial/text)
4. **Preserve position.** Parser ranges are UTF-8 byte offsets and the native model uses Loro’s byte-indexed mark and edit APIs. In a browser, the platform layer converts the DOM's UTF-16 offsets at its boundary. Peer selections use Loro cursors, and undo belongs to the local author. [Boundary conversion](crates/margin-editor/src/platform/web.rs) · [LoroText positions](https://docs.rs/loro/1.18.0/loro/struct.LoroText.html)

The interaction follows SilverBullet’s live preview. A writer can read a typeset paragraph, put the caret into it, and edit its punctuation. Tables keep their grid during cell entry. Each cell maps to a range in the pipe source, so a single keystroke can update another writer’s view without rebuilding the focused input. The column widths stay steady during typing. **Edit Markdown pipes** and **Source** give direct access to the delimiters. Peer presence marks the active cell and leaves local focus alone. [SilverBullet live preview](https://github.com/silverbulletmd/silverbullet/blob/main/docs/Live%20Preview.md) · [GFM tables](https://github.github.com/gfm/#tables-extension-)

## Editing interaction review

Dioxus Native and Loro can support this editor. The weak point in the first prototype was selection ownership. A table rail could receive a click without placing a caret, a heading could receive Enter without splitting, and a local input could select only its own piece of the note. A directed Markdown text selection and a rectangular table selection give the pointer, keyboard and clipboard a shared editing model. This is the same design principle CodeMirror uses for document state, selection and transactions. [CodeMirror editor state](https://github.com/codemirror/state/blob/main/src/state.ts)

| Gesture | Expected result and implementation |
| --- | --- |
| Click or drag | Native inputs handle clicks on their letters, word selection and IME. The paper resolves its gutters to the nearest shaped caret. The right table rail belongs to the visible cell in its row and the bottom rail to the cell above the pointer. Only the button activates growth. [Native caret after a rail click](mockup/table-caret.png) · [Native pointer handling](crates/margin-editor/src/notebook/pointer.rs) |
| Select and replace | A selection has a fixed anchor and a moving head in the Markdown. Shift+arrows, Shift+click, drag, Select All, copy, cut and replacement can cross headings, prose and table cells. Dragging within one grid selects cells by row and column. Copy writes their tab-separated values. A text selection crossing into prose includes the intervening Markdown. Parley paints the selected text in the native fields. [Selection projection](crates/margin-editor/src/notebook/selection.rs) |
| Navigate and join | Up and Down follow the rendered lines and keep the caret in view. Horizontal arrows cross field boundaries. Enter splits any heading at the caret. At its end, Enter writes one Markdown newline and places the caret on the new line. Backspace at the start of the following paragraph rejoins it. Tab from the note title jumps to the existing body. [Navigation](crates/margin-editor/src/notebook/navigation.rs) · [Document commands](crates/margin-editor/src/notebook/commands.rs) |
| Toggle syntax | The drawn checkbox toggles on click. Clicking its visible bracket text places a caret. Space and X toggle inside, and F2 edits the literal characters. Heading and inline punctuation use the same source positions before and after reveal. |
| Undo | Native undo items capture both selection ends as Loro cursors. Undo after a replacement can restore the original directed selection in Live or Source. Structural edits and rectangular pastes each make one commit. [Loro undo integration](src/note.rs) |

Live uses multiple native text inputs, and Source one input for the whole note. Dragging beyond the viewport, marked-text composition with a real IME, and selection announcements through VoiceOver remain to be checked by hand in Live. The automated suite covers native IME events, a long 2× viewport, Unicode, CRLF, escaped pipes and backward selections. Native two-window editing and typing latency on large tables remain unverified.

Run `cargo test --locked --workspace --all-features` for the Rust input and storage tests; `--all-features` includes the personal vault. For the browser build, run `npm --prefix mockup ci` once and keep `dx serve --web --package margin-web --port 8741` running. With Chrome installed, `npm --prefix mockup run test:web` then drives real pointer gestures, touch, paste, selection, typing and undo in the same editor. After `dx bundle --web --release --package margin-web`, `npm --prefix mockup run test:web:offline` checks that the bundle opens without the network. `npm --prefix mockup test` runs the Loro history recovery study.

## Native architecture

| Layer | Implementation |
| --- | --- |
| Interface | Dioxus Native with Blitz owns the title, prose fields, grid cells, and Source view. Live selections map to UTF-8 offsets in Loro. In a browser the same components run on Dioxus Web, and `platform/` answers the layout queries from the DOM. |
| Shared note | Rust and JavaScript use Loro 1.18, the same text container name, and the same checkbox attribute. A snapshot containing an inline checked box and emoji was opened and edited in Rust, then read back in JavaScript with both checkbox values intact. The Rust tests also exercise disconnected peers and duplicate updates. |
| Editing surface | Each standalone ATX heading receives prefix edits at its first letter. Parley’s glyph positions locate checkboxes and Markdown styling without changing line wraps. Top-level GFM tables have stable cell inputs and byte ranges for their values, padding, and delimiters. Nested or incomplete table syntax stays editable in prose. A structural command commits its source edits together. [Native text styling](crates/margin-editor/src/notebook/markdown.rs) · [Table source model](src/table.rs) |
| Files and sync | Native vaults store encrypted Loro records and file chunks in SQLite. A durable outbox and cursor resume interrupted transfers. Devices provide full checkpoints and the relay prunes the covered history. |
| Inline agent | Keep the prompt and proposed diff private until acceptance. Resolve relative positions and compare the original passage before committing one undoable edit. |

The native study pins Dioxus main at `0a7242a` with Blitz `0.3.0-beta.4`. This revision applies DOM mutations after Dioxus finishes rendering, so a component can access the native editor from an effect to restore its selection. When updating the pin, run `cargo test --locked --workspace --all-features` to exercise pointer, keyboard, and text input across the two views. `vendor/blitz-dom` is that Blitz release with one fix, used through `[patch.crates-io]`: a form control added and removed in the same frame no longer panics. Its `PATCHED.md` says when it can go. [Pinned Dioxus renderer](https://github.com/DioxusLabs/dioxus/tree/0a7242a2a72b08975584bf8ecb05076a5ee0b9c7/packages/native) · [Upstream mutation handling change](https://github.com/DioxusLabs/dioxus/pull/5943)

### Crates

A crate depends only on crates listed above it, and each heavy dependency enters at the lowest crate that needs it. An edit rebuilds its crate and the crates that depend on it.

| Crate | Holds | Heavy dependencies |
| --- | --- | --- |
| `crates/workspace-hack` | No code: it pins the dependency features that builds would otherwise resolve differently, so `cargo run`, a vault build and `cargo test` share one compile of Dioxus, Blitz and the workspace crates | none |
| `crates/margin-core` | What every crate shares: edits to Markdown source, the comment file and what an agent is asked about a comment, page titles and dates, and the interfaces to an agent (`agent::AgentChat`) and to versioned files on a server (`files::PageFiles`). No I/O. It builds for native and for wasm. | none |
| `crates/margin-note` | `Note` (a Loro document), and a note kept in one local file (`--sync-file`) | Loro |
| `crates/margin-projection` | Markdown as it is shown, no UI. For editing: what a field shows and how its edits map back to the source, title and body, blocks, list continuation, span styles, link cards. For reading: lines of styled runs, and tables. Both highlight code on native builds. Its tests build no renderer. | the highlighter's grammars (native) |
| `crates/margin-vault` | The encrypted vault: keys, SQLite storage, relay and sync. `margin` uses it only with `--features vault`. | crypto, SQLite, tokio |
| `crates/osom-topics` | Osom's model: the topics of the agent's space, its chats and reminders. It parses; the hub does the I/O. | none |
| `crates/osom-discovery` | Finding Osom gateways: the `/_osom/health` and `/_osom/discover` probes, and on Mac and the server, the candidates read from Tailscale's devices and services. Shared by the apps and `osom-server`. | HTTP, the `tailscale` CLI |
| `crates/osom-integrations` | What the apps and `osom-server` share about a space: the gateway's rules for its id and its agents' names and the agents it gets by default (`names`, which the server enforces and the new-space wizard checks with), and the non-secret part of its external connections (Telegram bot, Google access levels, the scopes Google granted and what each allows) | none |
| `crates/osom-hub` | Osom's access to the gateway: the space (a copy on the Mac synced with `/api/spaces`, a live client in a browser), the ZeroClaw agent, the device token. It implements the core's agent and page-file interfaces. | HTTP, WebSocket, SSE |
| `crates/osom-spaces` | The spaces engine: git-backed folders that clients edit offline, with every client edit stored as a commit before a merge that never drops content | git (the CLI) |
| `crates/osom-server` | `osom-server`: the spaces API, the committer, `osom-web`, the ZeroClaw proxy and supervisor | axum, hyper |
| `crates/margin-ui` | The design system: tokens, components, fonts, the gallery. It uses no other workspace crate: it knows no Markdown and no app. | Dioxus |
| `crates/margin-runtime` | What an app runs around its interface: the window it opens (`launch`, with the macOS key bridge), blocking work and agent turns off the UI thread (`worker`), and the restart into a newer build (`restart`). It knows no notebook. | Dioxus Native, Blitz |
| `crates/margin-editor` | The Markdown editor: Rich, Live and Source views, tables, comments, undo, on Blitz (native) or Dioxus Web (browser). The app that opens it decides where the note lives (`NoteStore`: a vault, a sync file, a page on a server) and who answers comments (`AgentChat`). Also Markdown to read (`MarkdownView`). | Dioxus Native, Blitz |
| `crates/margin` | `margin`, the notebook app: your personal vault (`--features vault`), a sync file or the Field notes sample, and the gallery (`margin ui`) | clap |
| `crates/margin-web` | `margin-web`, the notebook in a browser page, installable as a web app (`dx serve --web --package margin-web`) | Dioxus Web |
| `crates/osom` | The Topics window (`osom`), shared between native macOS and `osom-web` | |
| `crates/osom-web` | `osom-web`, the live Osom browser app (`scripts/build-osom-web.sh`), built for tailnet hosting alongside ZeroClaw | Dioxus Web |
| `crates/margin-vault-cli` | `margin-vault`, the vault from the terminal | |

Loro is the document model in every build: it merges your edits with an agent's and gives undo that restores the selection. [Why Loro stays](docs/decisions/0001-loro-is-the-document-model.md)

`margin-ui` depends on no other workspace crate, so no change to the Markdown core, the editor, the vault or an app rebuilds it, and it compiles alongside them. The editor reaches the agent and the space only through the core's interfaces, so a hub change rebuilds only the hub and Osom. `margin --help`, `osom --help` and `margin-vault --help` list each binary's options.

## Build order

1. **Prove native typing on one file.** Open a real `.md`, edit a wrapped paragraph, select across lines, paste, undo, and save it. Start on macOS. Exercise accented input, emoji, marked IME text, arrow navigation, and selection near soft wraps. Inspect the platform accessibility tree. Confirm the native surface can return caret and range geometry for decorations. If the stock input cannot expose these, prototype a custom text surface before porting the notebook shell. A read–save round trip should preserve untouched bytes, including line endings and the final newline.
2. **Extend native lists and tables.** The native editor supports list continuation, indentation, cell navigation, adding rows and columns, and rectangular paste. Exercise native cell focus during incoming edits. Measure key-to-paint latency on a 100-row table with two writers.
3. **Connect two native editors.** Apply local input immediately, persist incremental edits, and exchange Loro updates and version vectors on join or reconnect. Use per-author undo and expiring peer presence. Verify identical Markdown after concurrent same-position inserts, disconnected edits, reordered and repeated updates, and an application restart. Exercise adding a column while a peer types and removing the cell that holds a peer’s caret. Apply an external file change against the last saved version. If it overlaps unsaved local edits, retain both versions for review. [Loro synchronization and undo](https://docs.rs/loro/1.18.0/loro/struct.UndoManager.html)
4. **Port the inline review with the fake agent.** Support questions, an exact replacement, and checklist conversion. Run three two-writer cases. An edit before the target moves the proposal with its text. An edit inside the target marks it stale. Undoing an accepted proposal preserves the other writer’s changes. A model provider can later implement the same proposal interface.

The next native milestone is opening and saving a real Markdown file with the same editing surface.
