# Osom

Osom is the app for a [ZeroClaw](https://github.com/zeroclaw-labs/zeroclaw) agent's space: a folder of Markdown pages, kept in git, where the agent keeps what it knows (topics, people, reminders, questions) and files the chats it has about them. Osom shows those topics, lets you read, comment on and edit their pages, and chats with the agent. It runs on Mac, iPhone and in a browser, and reaches the agent's machine over Tailscale. The Mac and the iPhone keep a copy of the space and work offline. `osom-server` runs beside ZeroClaw and serves the spaces, the web app and the agent's API at one address.

Pages open in the editor of [Margin](crates/margin/README.md), a Markdown notebook that shares this repository.

## Browse your agent's topics

`osom topics` (the Osom app) opens a three-pane window over a [ZeroClaw](https://github.com/zeroclaw-labs/zeroclaw) agent and the space it keeps, reached over Tailscale. The Mac keeps a copy of the space and works offline; a background sync sends its edits to `osom-server`'s `/api/spaces` and pulls the agent's. Topics are the space's folders (`car/`, `wedding/`) and person pages (`people/<name>`). Each topic page has an Overview (its README, read-only but open to comments; **Edit** opens it in the editor), Notes, Discussions (the Telegram groups, Slack threads and Margin chats the space README routes to it), Calendar (its rows of `reminders.md`), Questions (`questions.md`), Docs and Lists. The right pane chats with the agent in the session `topic-<id>`. Docs open in the Live editor and save to the copy (**Save**, or ⌘S on a Mac), which refuses a save over a newer version of the page; the server merges each edit from the version it started from, so an edit never overwrites a newer change by the agent. After a save the window rereads only that page (and the space's file list, for a new page), so Notes, Docs and Lists show it at once. Comments on those pages are answered by a read-only agent that proposes replacements. Margin applies them, and threads are saved next to the page in `_margin/comments/`. [Comments backend](docs/comments-backend.md) [Design](docs/topics-design.md) · [Native window](mockup/topics-native.png) · [Design mockup](mockup/topics.html)

**+** next to **Topics** creates a topic: a folder with a README, at the top level or inside another topic. Topics with sub-topics can be folded in the sidebar, and Osom remembers which ones are folded per space. Tick **Create a Telegram group for it** to give the topic its own group. Telegram bots can't create groups, so Osom asks the agent to have its bot send you a button in your private chat with it. The button creates a group with Topics on and the bot as an admin, or picks one of yours. Until you tap it, the topic says it is waiting for the group. Then Osom adds the group to the channel map in the space README, and its chats file under the topic. Asking needs a paired Osom, a bot that has talked with you before, and ZeroClaw's group requests ([below](docs/zeroclaw-integration.md#zeroclaws-own-commits)).

**New note**, in each topic's header, opens a note in the editor with the caret in its title; Enter moves to the body. **Save** (⌘S) writes it to `<topic>/notes/`, named after the time it was started and its title (`car/notes/2026-11-30-1432-call-the-garage.md`); a person's notes go in `people/<name>/notes/`. Nothing is written before that first save, and an empty note is not saved, so a note you leave blank leaves nothing behind. The Notes tab lists a topic's notes newest first, with the date and the line under the title, and a search field once there are more than five; the Overview shows the latest three. Open one to edit it. On **Today**, **New note…** asks which topic first. Notes are not docs, and the agent files the notes it writes the same way.

Each reminder in a topic's Calendar says which chat its pings go to. A blank `Deliver to` means the topic's chat for reminders. That is its row in the space README's `## Reminders → chat` table, else the chat the channel map links to it. Failing both, its parent folder's chat, then the table's `/` row (the space's default), then the DM of the person who connected the space's bot. A `Deliver to` that names no known chat says so, and goes to the default.

To send a topic's reminders somewhere else, open its **Telegram** menu. Under **Reminders go to**, **Automatic** names the chat they go to now (its linked chat, a parent's, or the default), and each chat of the space follows. **Telegram DM** is the DM of the person who connected the bot. Choosing a chat writes the topic's row in the table; choosing **Automatic** takes it out. The space's default is under **Spaces → Edit → Reminders**: the DM of the person who connected the bot, another person's DM, or one of the space's chats. Osom reads and saves the README through the copy of the space open in the window, so the setting appears for that space only.

In each topic's header, the **Telegram** button shows how many chats the channel map routes to the topic, and opens a menu that lists them. **Open** opens a group in Telegram at its first message (the General topic, in a group with Topics on); a basic group has no link, so it has no button. **Send test** has the space's bot post a short message in the chat, such as “✅ Osom test: this chat is linked to “Car” in Family.”, then says which bot posted it, or why it couldn't: the bot isn't in the group, it can't post there, it is turned off in ZeroClaw, or Osom can't read its token in ZeroClaw's config. A group with Topics on gets it in General. **Unlink** takes a chat's row out of the map; the group itself stays as it is. **Link Telegram…** asks the bot for a group the same way, or links a group the bot already talks in. While the bot waits for the group you choose, the menu says so, with **Cancel**.

Its dialog, **Link to Telegram**, lists the groups the agent's bot is in by their names in Telegram: the ones linked to this topic first, then the most recently active, each with the topics it is linked to. **Link** adds a group to the topic, and a group linked to it offers **Unlink**. A group shows up once the bot has seen a message in it. **Ask the bot for a group**, at the bottom, asks for a new one. ZeroClaw keeps no group names, so `osom-server` asks Telegram for them with each of the space's bots, whose tokens it reads from ZeroClaw's config ([how](docs/zeroclaw-integration.md#how-osom-server-talks-to-zeroclaw)). A group Telegram can't name shows its chat id. The window keeps the names of each space's groups, and asks again only about a group it hasn't named in the last few minutes.

A Telegram conversation, opened from Discussions, Today or the Inbox, has **Open in Telegram** in its bar. A group opens at the conversation's forum topic, or at its first message when there is none (the General topic, in a group with Topics on); a private chat opens at the bot. A basic group (one never upgraded to a supergroup) has no link, so it has no button.

On **Today**, **Key dates** shows the next three weeks of entries from the `Key dates` section of `_planning/README.md`. Give each list entry an ISO date such as `2031-04-08`. **Open Planning** opens the source for editing. **Coming up** shows open items from every topic's `reminders.md` (and the space-wide `reminders.md` of older spaces) by their next ping, or their deadline when no ping is set. Returning to Today or clicking **Refresh** rereads the agent's conversations and the pages that changed since the last read.

`osom-server` can keep the reminder jobs in ZeroClaw: one a day for each chat that a space's open reminders go to, each listing the rows it pings. Turn it on with `enabled = true` under `[reminders]` in `server.toml`; it is off by default, because it replaces the hand-written sweeps. `hour = 10` and `timezone = "Europe/Paris"` set when the pings go out, and each chat gets its own minute in that hour. It needs the server's own ZeroClaw token (`osom-server pair`). It checks a space's jobs after a commit that touches its README or a `reminders.md` in it, and every space's every 15 minutes, so a new bot or a newly linked chat needs nothing more. Its jobs are called `osom-reminders <chat id>`; when a chat's rows change, its job is changed in place, so it keeps its runs. A job goes through the space's bot, or, in a space with several, through one that has talked in that chat. A job you pause in ZeroClaw stays paused. Once every open reminder of a space has a job, its agent's `reminder-sweeper…` jobs are removed. Its other daily jobs that post through a bot the agent no longer has move to the space's bot. Jobs written in ZeroClaw's `config.toml` come back on each restart, so for those the server log says what to change there instead. The DM of the person who connected the bot (Osom notes who that is when they connect; for a bot added elsewhere, its first person) is their numeric ID; for someone allowed by `@username`, it is the bot's private chat with them, once they have written to it. Until then, the reminders that go to that DM get no job, and the old sweeps stay.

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
| `scripts/dev-osom --web` | Runs `osom-web` on http://localhost:8080 the same way, against the gateway `scripts/dev-osom` uses, with its space, agents and device token: no pairing. Start that stack first with `scripts/dev-osom-server-zeroclaw.sh`, pass `--prod` to use `~/.config/osom` (on port 8081 so browser storage stays separate), or set `OSOM_CONFIG` to use another config. |
| `scripts/release-osom.sh <tag>` | Builds `Osom.app` and `osom-web` and publishes them to a GitHub Release via `gh` (also automated on `osom-v*` tags in `.github/workflows/release-osom.yml`). |
| `cargo test -p osom topics_shots -- --ignored` | Paints each view to `target/topics-shots`. Add `MARGIN_TOPICS_LIVE=1` for the live space. |
| `cargo test -p osom new_space_shots -- --ignored` | Paints each step of the new-space dialog, on a Mac window and a phone, to `target/topics-shots/new-space-*.png`, against a stand-in gateway. |

To put Osom on your phone, you need an Apple Development profile for `dev.margin.osom` that includes the phone. `xcrun devicectl list devices` shows the identifiers `scripts/install-osom-ios.sh` takes.

On Mac and iPhone, open the title bar’s status menu → **Connection…**. It lists the Osom gateways that answer on your tailnet. Osom checks HTTPS ports 443 and 8444 of online devices, the port in a saved MagicDNS URL, and the TCP ports advertised by services named `osom` or `osom-…`. **Rescan** checks again, and **What was checked** lists every address tried and its answer: Osom, no answer, a login, a redirect, a web page or another HTTP status. **Switch** moves to a gateway this device is paired with. **Connect** asks for a new gateway's pairing code first: run `zeroclaw gateway get-paircode --new` on its server, enter the code and choose **Pair and switch**. The current gateway stays connected until then. **Used before** lists the gateways this device has paired with that did not answer. Switching to one opens its offline copies. **Forget…** removes its pairing from the device and keeps those copies. For any other address, choose **Enter a gateway URL manually**: **Test URL** checks it and says why it is not a gateway, and **Save** uses it. On iPhone, Connection fills the screen. Use the sidebar to choose a space. Each space supplies its chat and review agents.

The same status menu holds **Appearance** (**System** · **Light** · **Dark**), saved per device on Mac, iPhone and the browser. **System** follows the OS or browser appearance and switches automatically when it changes.

The Mac reads devices and named services from Tailscale. It can still check a saved MagicDNS gateway if the device list is unavailable. The iPhone looks up the MagicDNS name `osom`, checks the hostnames the Mac installer read from Tailscale (offline devices too) and, once paired, also lists the gateways its server sees on the tailnet. In the web app, the paired server lists the other gateways on the tailnet, and **Open ↗** opens each in its own site. When the browser uses another gateway, the site serving the page is listed as **This site**, even if it does not answer: **Use this site** returns to the gateway it publishes and remembers your space there. Once this device is paired with a server, its other addresses, such as a Tailscale Service and `host:8444`, are listed under the paired one instead of as rows of their own. Until then each address keeps its row, because any device on the tailnet could claim to be that server. **Unpair this Mac** (on iPhone **Unpair this iPhone**, in a browser **Unpair this browser**) forgets the device’s pairing once you confirm, and keeps its offline copies. Each device pairs with its own token, from **Connection…** or **Pair** in **Chat**.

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

ZeroClaw still decides who may connect: each request carries the device's ZeroClaw token, and ZeroClaw checks it. A token it accepted keeps working for a day while ZeroClaw is down, so the spaces stay usable. Its files live in ZeroClaw's folder: settings in `~/.zeroclaw/osom/server.toml`, and beside them its own device token and its id (`server-id`, which the apps use to list its addresses as one; it is made again on another machine), which a `.gitignore` keeps out of git. [Why it is built this way](docs/zeroclaw-integration.md)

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

BotFather makes every bot with group privacy on: in a group, the bot sees only the messages that mention it or reply to it, unless it is an admin there, so the agent misses most of what is said in a topic's group. Osom asks Telegram (`getMe`) when it verifies the token and each time the space editor opens; nothing else waits on that answer. While privacy is on, the last step of the bot guide and the bot in the space editor say so. **Let it read groups** has the gateway turn it off with the bot's token from ZeroClaw's config (Telegram's `setMySettings`). Telegram applies the change only to groups the bot joins afterwards. Remove the bot from the groups it is already in and add it back, or make it an admin there. When Osom can't change it, the message says how: send `/setprivacy` to BotFather, choose the bot, then **Disable**. **Open BotFather** opens it with the command typed in.

Under each bot, **Who can chat** lists the people allowed to chat with it: by the name Telegram gives, such as *Sam Kim (@sam_k)*, with their numeric ID beside it, by `@username`, or as *Telegram ID 4242* while Telegram hasn't named that ID. Telegram tells a person's name only to a bot they started, so the gateway asks as the bot: on the Start tap, when you connect someone, and on **Show names**, which appears while an ID has no name. Show names asks with the bot's token from ZeroClaw's config, about the IDs Telegram hasn't named yet. When Osom can't read that token (it is in 1Password, under ZeroClaw's older encryption, or in files Osom can't open), Show names says so and asks for the token instead. The gateway keeps the names in its owner-only `server.toml.connections-private/` folder, and never keeps a token. **Remove** stops one person, after you confirm, and leaves the bot and everyone else. **Add a person** asks for the bot’s token again, then their username. You can repeat the chat test from **Spaces → Edit → Test chat**. The editor lists bots already assigned to the space’s agent in ZeroClaw. If the gateway only knows the channel name, such as `telegram.telegram`, open that bot’s existing chat in Telegram. Pasting its BotFather token lets Osom identify the existing bot, authorize your Telegram account on that channel, and display the bot’s @username. A replacement token for the same bot keeps its channel and existing users. [Telegram’s BotFather guide](https://core.telegram.org/bots/features#botfather)

Under **Google Workspace**, a space that already uses Gmail through ZeroClaw shows its existing connection. When Osom starts ZeroClaw and the agent’s tool permissions allow it, Osom asks Gmail for the signed-in address. For a separately managed daemon or an unavailable mailbox, the editor shows the configured address when available and labels it **account unverified**. The Google sign-in controls manage accounts connected through Osom.

Run the gateway and native onboarding tests locally, including during a gateway migration.

```sh
cargo test --locked -p osom-server --lib telegram
cargo test --locked -p osom-server --lib start_link
cargo test --locked -p osom-server --lib group_privacy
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

## Develop

- `cargo test --locked --workspace --all-features` runs every crate's tests. `--all-features` includes Margin's personal vault. [AGENTS.md](AGENTS.md) lists what a change needs before it is committed.
- The windows are built from [`margin-ui`](crates/margin-ui/README.md), the design system: `margin ui` opens its gallery, and [docs/design-system.md](docs/design-system.md) says how to use it.
- Osom's scripts use the `dx` on `PATH` when it is from the Dioxus commit `Cargo.lock` pins, else they build it once from that source into `~/.cache/osom/dx-<rev>` ([`scripts/lib/dx.sh`](scripts/lib/dx.sh)).
- `osom --help`, `osom-server --help`, `margin --help` and `margin-vault --help` list each binary's options.

## Crates

Osom and Margin share one Rust workspace. A crate depends only on crates listed above it, and each heavy dependency enters at the lowest crate that needs it. An edit rebuilds its crate and the crates that depend on it.

| Crate | Holds | Heavy dependencies |
| --- | --- | --- |
| `crates/workspace-hack` | No code: it pins the dependency features that builds would otherwise resolve differently, so `cargo run`, a vault build and `cargo test` share one compile of Dioxus, Blitz and the workspace crates | none |
| `crates/margin-core` | What every crate shares: edits to Markdown source, the comment file and what an agent is asked about a comment, page titles and dates, and the interfaces to an agent (`agent::AgentChat`) and to versioned files on a server (`files::PageFiles`). No I/O. It builds for native and for wasm. | none |
| `crates/margin-note` | `Note` (a Loro document), and a note kept in one local file (`--sync-file`) | Loro |
| `crates/margin-projection` | Markdown as it is shown, no UI. For editing: what a field shows and how its edits map back to the source, title and body, blocks, list continuation, span styles, link cards. For reading: lines of styled runs, and tables. Both highlight code on native builds. Its tests build no renderer. | the highlighter's grammars (native) |
| [`crates/margin-vault`](crates/margin-vault/README.md) | The encrypted vault: keys, SQLite storage, relay and sync. `margin` uses it only with `--features vault`. | crypto, SQLite, tokio |
| `crates/osom-topics` | Osom's model: the topics of the agent's space, its chats and reminders. It parses; the hub does the I/O. | none |
| `crates/osom-discovery` | Finding Osom gateways: the `/_osom/health` and `/_osom/discover` probes, and on Mac and the server, the candidates read from Tailscale's devices and services. Shared by the apps and `osom-server`. Its `osom-tailnet-hints` command writes the hosts the iPhone installer bundles. | HTTP, the `tailscale` CLI |
| `crates/osom-integrations` | What the apps and `osom-server` share about a space: the gateway's rules for its id and its agents' names and the agents it gets by default (`names`, which the server enforces and the new-space wizard checks with), and the non-secret part of its external connections (Telegram bot, Google access levels, the scopes Google granted and what each allows) | none |
| `crates/osom-hub` | Osom's access to the gateway: the space (a copy on the Mac synced with `/api/spaces`, a live client in a browser), the ZeroClaw agent, the device token. It implements the core's agent and page-file interfaces. | HTTP, WebSocket, SSE |
| `crates/osom-spaces` | The spaces engine: git-backed folders that clients edit offline, with every client edit stored as a commit before a merge that never drops content | git (the CLI) |
| `crates/osom-server` | `osom-server`: the spaces API, the committer, `osom-web`, the ZeroClaw proxy and supervisor | axum, hyper |
| [`crates/margin-ui`](crates/margin-ui/README.md) | The design system: tokens, components, fonts, the gallery. It uses no other workspace crate: it knows no Markdown and no app. | Dioxus |
| `crates/margin-runtime` | What an app runs around its interface: the window it opens (`launch`, with the macOS key bridge), blocking work and agent turns off the UI thread (`worker`), the restart into a newer build (`restart`), and the links it opens in a browser (`open_url`). It knows no notebook. | Dioxus Native, Blitz |
| [`crates/margin-editor`](crates/margin-editor/README.md) | The Markdown editor: Rich, Live and Source views, tables, comments, undo, on Blitz (native) or Dioxus Web (browser). The app that opens it decides where the note lives (`NoteStore`: a vault, a sync file, a page on a server) and who answers comments (`AgentChat`). Also Markdown to read (`MarkdownView`). | Dioxus Native, Blitz |
| [`crates/margin`](crates/margin/README.md) | `margin`, the notebook app: your personal vault (`--features vault`), a sync file or the Field notes sample, and the gallery (`margin ui`) | clap |
| [`crates/margin-web`](crates/margin-web/README.md) | `margin-web`, the notebook in a browser page, installable as a web app (`dx serve --web --package margin-web`) | Dioxus Web |
| `crates/osom` | The Topics window (`osom`), shared between native macOS and `osom-web` | |
| `crates/osom-web` | `osom-web`, the live Osom browser app (`scripts/build-osom-web.sh`), built for tailnet hosting alongside ZeroClaw | Dioxus Web |
| `crates/margin-vault-cli` | `margin-vault`, the vault from the terminal | |

`margin-ui` depends on no other workspace crate, so no change to the Markdown core, the editor, the vault or an app rebuilds it, and it compiles alongside them. The editor reaches the agent and the space only through the core's interfaces, so a hub change rebuilds only the hub and Osom.
