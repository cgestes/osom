# Server setup

Running `osom-server` beside ZeroClaw on the agent's machine, and connecting a space to Telegram, Google and Microsoft 365. What Osom is for: the [README](../README.md). Using the apps: [Using Osom](using-osom.md).

## Run the server beside ZeroClaw

`osom-server` runs on the agent's machine, next to ZeroClaw. ZeroClaw is the `main` branch of the fork [cgestes/zeroclaw](https://github.com/cgestes/zeroclaw): upstream plus the commits that have to live inside it ([which and why](zeroclaw-integration.md#zeroclaws-own-commits)), built with our features by `scripts/osom-server-zeroclaw.sh`. The spaces are no longer part of it. The server is one process:

- It serves the spaces at `/api/spaces` ([protocol](spaces-protocol.md)).
- It commits the agents' edits, as the agent that made them, and pushes when a remote is set.
- It serves `osom-web` at `/`, and the page that opens a link to a place in a space (`/go/…`) in the app or in `osom-web`.
- It puts itself on the tailnet when it starts: `tailscale serve` sends HTTPS port 8444 of the machine to it, where the apps’ **Connection…** list finds it. Pick another port with `[tailscale] https_port` in `server.toml` (443 drops the port from its address), or `0` to leave Tailscale alone. On Linux, a server that is not run as root needs `sudo tailscale set --operator=$USER` once.
- It forwards ZeroClaw's client API (`/api/*`, `/ws/*`, `POST /pair`) under `/_zeroclaw` and at the root, so the browser and the Mac app use one address.
- It starts ZeroClaw when no ZeroClaw answers, restarts it if it exits, and stops it when it stops.

Each agent runs its shell, git and coding-CLI commands under Landlock, Linux's own sandbox: set `sandbox_backend = "landlock"` in its risk profile (`[risk_profiles.<name>]` in ZeroClaw's `config.toml`). A command then reaches its agent's workspace and `allowed_roots`, the system's programs and libraries, `/tmp`, DNS and the certificates, and nothing else: not ZeroClaw's config and secret key, nor another space. The network stays open. `zeroclaw security status --agent <alias>` says `active landlock`; where Landlock can't start (not Linux, a build without `sandbox-landlock`, a kernel without it), ZeroClaw refuses the commands and says `active blocked`. Tools that run inside ZeroClaw itself (files, memory, channels, MCP) rely on ZeroClaw's own checks. [More](zeroclaw-integration.md#sandboxing-the-agents)

ZeroClaw still decides who may connect: each request carries the device's ZeroClaw token, and ZeroClaw checks it. A token it accepted keeps working for a day while ZeroClaw is down, so the spaces stay usable. Its files live in ZeroClaw's folder: settings in `~/.zeroclaw/osom/server.toml`, and beside them its own device token and its id (`server-id`, which the apps use to list its addresses as one; it is made again on another machine), which a `.gitignore` keeps out of git. [Why it is built this way](zeroclaw-integration.md)

| Command | What it does |
| --- | --- |
| `cargo run --locked -p osom-server` | Serves on `127.0.0.1:8445` and starts ZeroClaw if none runs (`[zeroclaw] daemon = "auto"`). `--no-daemon` leaves ZeroClaw alone. |
| `osom-server pair` | Gives the server its own ZeroClaw device token, using `zeroclaw gateway get-paircode --new`. With it, an agent's edits are committed as soon as its turn ends; without it, after `space_quiet_secs` of quiet. |
| `osom-server import-zeroclaw` | Copies `[spaces.*]` and `[spaces_sync]` from the old fork's ZeroClaw `config.toml` into `server.toml`. Remove them from ZeroClaw's config afterwards. |
| `osom-server spaces` | Lists the spaces, their folders and their heads. |
| `scripts/osom-server-zeroclaw.sh` | Runs the real server: release builds of ZeroClaw (with only the features listed in the script, those the server's config uses: uncomment a channel's or tool's line there before configuring it) and `osom-server`, with `~/.zeroclaw` and `~/.zeroclaw/osom/server.toml`. `osom-server` starts that ZeroClaw and stops it on Ctrl-C; the script refuses to start while another ZeroClaw answers. It builds ZeroClaw from `~/src/osom/zeroclaw`; `--zeroclaw-src DIR` or `$ZEROCLAW_SRC` picks another checkout, `--zeroclaw-bin` a binary. `--pull` first runs `git pull --rebase` in this checkout and the ZeroClaw one; an uncommitted change in either stops it. `--web` builds `osom-web` into the server; before the ZeroClaw build it gets the `wasm32-unknown-unknown` target and the Dioxus CLI at the revision `Cargo.lock` pins. |
| `scripts/dev-osom-server-zeroclaw.sh` | Runs an isolated dev stack (`osom-server` and a minimal ZeroClaw) in `~/.local/state/osom-zeroclaw-dev`. It builds ZeroClaw from `~/src/osom/zeroclaw`; `--zeroclaw-src DIR` or `$ZEROCLAW_SRC` picks another checkout, `--zeroclaw-bin` a binary. Then use `scripts/dev-osom`. |

Agents that edit a space follow [`skills/osom-space/SKILL.md`](../skills/osom-space/SKILL.md): where topics, reminders, questions, people and key dates go, and how to name files, write dates and sources, link pages and record facts that disagree. A plan settled in one chat, such as when to leave and which train, goes into the space at once, so every other chat and the day brief see it. The app reads the same rules, so a change to one goes with a change to the other. Once, add an `osom` skill bundle to ZeroClaw, then add `skill_bundles = ["osom"]` to every agent that writes to a space (`[agents.<alias>]` in ZeroClaw's `config.toml`):

```sh
zeroclaw skills bundle add osom
```

From then on, `scripts/osom-server-zeroclaw.sh` installs the skill into that bundle each time it runs. It replaces the installed copy when the checkout's differs, unless ZeroClaw's skill audit refuses the new one (a Markdown link to a path, for one): then it warns, and the agents keep the old copy. `scripts/dev-osom-server-zeroclaw.sh` does the same for its dev agents, whose config it seeds with the bundle.

Build with `--features embed-web` to put `osom-web` inside the binary. Run `scripts/build-osom-web.sh` first. Without it, set `web_dir` in `server.toml`.

## Connect a space to Telegram, Google and Microsoft 365

Open **Spaces → New space…** to create a space. A guided dialog makes one decision per step, with the steps along its top. **Start** says what a space has (its own folder, agents and connections) and asks whether to **Start empty** or **Import from Git**. An import then asks for the **Repository address** and an optional branch. **Name** shows the space ID, agent and review agent the name gives; **Choose the id and agents yourself** changes them. **Create** lists what the gateway will set up, and **Create space** (or **Import space**) creates it. **Next** waits until a step is complete: an address Git can clone, a name whose id no other space uses, archived ones included, and agents the gateway can create for this space alone (lowercase letters, digits and single underscores, not `default`, and no agent another space has). The two connections come next, both optional, and **Later** skips either. On **Telegram**, **Set up bot** opens the bot guide below inside the dialog. On **Accounts**, choose **Google** or, when the gateway offers it, **Microsoft 365**, tick what the agent may use, then **Sign in with Google** (or **Sign in with Microsoft**). **Search and read** covers Drive files, Gmail, Docs, Sheets and Calendar for Google, and Outlook mail and calendar for Microsoft 365. **Make changes** is separate: upload files to Drive, create and edit Docs or Sheets, or create and edit calendar events. Ticking one also ticks reading that service. **Finish later** goes straight to the last step, which lists what is done and what is left: **Space settings** opens the space’s settings to finish it, and **Open Family** (for a space named Family) opens the space. For an existing space, open **Spaces → Edit** beside its name. Its settings open on **Connections**: one line each for **Telegram**, **Google Workspace** and, when the gateway offers it, **Microsoft 365**, saying whether it is connected (and as whom), not set up, signing in or paused. Choose one to open its page; the button with the space's name at the top, or Escape, goes back. What a button there did, or why it failed, shows under the window’s title, however far down the button is, until the next action or **Dismiss**. Expand **Space details** to rename it, change its review agent, or archive it. To restore one, choose **Edit** in the archived list.

| Service | Available access |
| --- | --- |
| Google Drive | Search and read files. **Upload files to Drive** also uploads a committed file from this space, up to 5 MiB per file. It can’t change or delete your other files. |
| Gmail | Search messages and read their contents. |
| Google Docs | Find and read documents. **Create and edit Docs** also creates documents and edits any this Google account can edit. |
| Google Sheets | Find spreadsheets and read cells. **Create and edit Sheets** also creates spreadsheets and writes cell ranges in any this Google account can edit. |
| Google Calendar | List calendars, and find and read their events. **Create and edit events** also creates, changes and deletes events on any calendar this Google account can edit. Guests aren’t emailed. |
| Outlook mail | Search messages and read their contents. It can’t send, move or delete mail. |
| Outlook calendar | List calendars, and find and read their events. **Create and edit events** also creates, changes and deletes events on your own calendars, only events without guests: Outlook would email them, so the agent refuses to add guests or touch an event that has them. It changes a recurring event one occurrence at a time, never the whole series, since any occurrence may have guests of its own. |

The apps offer only the services the gateway knows: a gateway from before Google Calendar shows the other four until it is updated, and one from before Microsoft 365 shows no Microsoft 365 card or choice.

### Add and test a Telegram bot

Choose **Add bot** under **Spaces → Edit → Telegram**, or **Set up bot** on the Telegram step of a new space. The examples below use a space named Family.

| Step | Where | What to do | What to look for |
| --- | --- | --- | --- |
| 1. Create | Telegram → **@BotFather** | Open BotFather, or on a Mac scan its QR code with the phone that has Telegram. Send `/newbot`. When prompted, send a display name, such as `Family assistant`, then a unique username ending in `bot`, such as `family_osom_bot`. | BotFather sends a message containing the bot token. For an existing bot, choose **Use an existing bot**, send `/mybots`, select it, and open **API Token**. |
| 2. Verify | Osom | Select **I have a bot token** and paste the token, or choose **Paste** on Mac and iPhone. Osom checks it with Telegram as soon as it is pasted; **Verify bot** checks a typed one. | Osom displays the bot’s verified @username. |
| 3. Tap Start | Telegram → **your bot** | Choose **Open the bot and tap Start**, or on a Mac scan the QR code with the phone that has Telegram, and tap **Start**. The link works once, for 10 minutes: the first account that taps it can chat with the space, so don't forward it. | The bot says hello, and Osom shows **Telegram is connected** with your name. |

The gateway reads the new bot's messages itself until **Start** arrives, then hands the bot to the space's agent with that account allowed by its numeric ID. A bot ZeroClaw already runs can't wait for a Start there, and the same goes for a link that can't be used: Osom asks for a Telegram @username or numeric user ID instead (**Enter a username instead** on the Start step). Choose **Connect bot**, then tap **Start** in Telegram. When the space's agent replies, choose **I received a reply**; if it stays silent, **No reply? Check gateway** checks the listener.

BotFather makes every bot with group privacy on: in a group, the bot sees only the messages that mention it or reply to it, unless it is an admin there, so the agent misses most of what is said in a topic's group. Osom asks Telegram (`getMe`) when it verifies the token and each time the space editor opens; nothing else waits on that answer. While privacy is on, the last step of the bot guide and the bot in the space editor say so. **Let it read groups** has the gateway turn it off with the bot's token from ZeroClaw's config (Telegram's `setMySettings`). Telegram applies the change only to groups the bot joins afterwards. Remove the bot from the groups it is already in and add it back, or make it an admin there. When Osom can't change it, the message says how: send `/setprivacy` to BotFather, choose the bot, then **Disable**. **Open BotFather** opens it with the command typed in.

Under each bot, **Who can chat** lists the people allowed to chat with it: by the name Telegram gives, such as *Sam Kim (@sam_k)*, with their numeric ID beside it, by `@username`, or as *Telegram ID 4242* while Telegram hasn't named that ID. Telegram tells a person's name only to a bot they started, so the gateway asks as the bot: on the Start tap, when you connect someone, and on **Show names**, which appears while an ID has no name. Show names asks with the bot's token from ZeroClaw's config, about the IDs Telegram hasn't named yet. When Osom can't read that token (it is in 1Password, under ZeroClaw's older encryption, or in files Osom can't open), Show names says so and asks for the token instead. The gateway keeps the names in its owner-only `server.toml.connections-private/` folder, and never keeps a token. **Remove** stops one person, after you confirm, and leaves the bot and everyone else. **Add a person** makes a one-time invite link to the bot, with its QR code: send it to the person. Whoever opens it first in Telegram and taps **Start** can chat with the bot, allowed by their numeric ID. The bot greets them, and Osom shows their name. The link works for a day, or until ZeroClaw restarts. Closing the guide leaves it working; **Cancel link** stops it. Someone who opens a used or expired link is told to ask for a new one. **Enter a username instead** asks for the bot’s token again, then their username. ZeroClaw matches a username with its exact capitals (`NikkiKer`, not `nikkiker`), so an invite, which allows the numeric ID, is safer. Being in a group the bot is in doesn't let someone chat with it: they need to be in this list too. The agent can tell who is in each of the space's groups ([how](zeroclaw-integration.md#zeroclaws-own-commits)). Telegram doesn't let a bot list a group's members, so the agent names its admins and, among everyone else, the people the bot knows: those in this list, and those it has seen in its groups since ZeroClaw last started. You can repeat the chat test from **Spaces → Edit → Telegram → Test chat**. The editor lists bots already assigned to the space’s agent in ZeroClaw. If the gateway only knows the channel name, such as `telegram.telegram`, open that bot’s existing chat in Telegram. Pasting its BotFather token lets Osom identify the existing bot, authorize your Telegram account on that channel, and display the bot’s @username. A replacement token for the same bot keeps its channel and existing users. [Telegram’s BotFather guide](https://core.telegram.org/bots/features#botfather)

Under **Google Workspace**, a space that already uses Gmail through ZeroClaw shows its existing connection. When Osom starts ZeroClaw and the agent’s tool permissions allow it, Osom asks Gmail for the signed-in address. For a separately managed daemon or an unavailable mailbox, the editor shows the configured address when available and labels it **account unverified**. The Google sign-in controls manage accounts connected through Osom.

Run the gateway and native onboarding tests locally, including during a gateway migration.

```sh
cargo test --locked -p osom-server --lib telegram
cargo test --locked -p osom-server --lib start_link
cargo test --locked -p osom-server --lib group_privacy
cargo test --locked -p osom --lib telegram_onboarding
cargo test --locked -p osom --lib new_space
```

**Google.** Open **Spaces → Edit → Google Workspace** in the space that should have access, or choose **Google** on the Accounts step of a new space, where the sign-in button is **Sign in with Google**. Select its services and permissions. If the gateway has no shared Web client, open **Google Cloud clients**, create a **Web application** OAuth client in your project, and register the exact **Authorized redirect URI** shown in Osom. Download the client JSON, then choose the file in the web app or paste its contents in either app. Select **Set up Google sign-in**, then **Continue with Google**, and confirm the displayed account in Osom. The gateway saves a space-supplied client with that space’s private grant after confirmation. Signing in to Family this way leaves Cedric’s existing Gmail account in place. If you untick some permissions on Google’s screen, Osom lists what Google declined: **Connect with these** keeps the rest, **Ask Google again** starts over. Open a new chat with the space’s agent to use its tools. Connecting, changing access, disconnecting, and archiving or restoring a space with Google also restart ZeroClaw’s Telegram and Slack channels, so the agent’s chats there get the new tools at their next message. The restart stops any answer an agent is writing there, in every space; app chats and scheduled jobs carry on. If the gateway can’t restart them, the space’s settings say why, at the top of each of their pages, until a restart works or ZeroClaw itself restarts, and **Restart channels** tries again.

Once the account is connected, **Permissions** lists what Google granted, by service. Each line says what it allows in plain words, with the scope’s short name beside it (`gmail.readonly`; the browser shows the full name on hover). **Granted** means the agent uses it. **Turned off** means Google granted it but the space’s access leaves it off. **Not granted** means the sign-in asked for it and Google declined; **Ask Google again** signs in again for it, keeping what the space has. **Check with Google** asks Google what it grants now, and the gateway keeps the answer. For an account connected before the gateway kept Google’s answer, Osom checks once when the settings open. If Google has ended the sign-in, because it was removed from the Google account or the app is in Testing and 7 days passed, nothing is granted and **Sign in again** reconnects. Later, removing access only needs **Save access** and applies to the agent’s next request, in Telegram and Slack too. Adding access goes through **Change access** and Google again.

**Microsoft 365.** For a work or school account. Open **Spaces → Edit → Microsoft 365**, or choose **Microsoft 365** on the Accounts step of a new space. Tick **Outlook mail**, **Outlook calendar**, or both, and **Create and edit events** to let the agent change events. If the gateway has no Microsoft app of its own, the card walks through registering one in Microsoft Entra: **App registrations → New registration**, with the **Redirect URI (Web)** shown in Osom; then a client secret under **Certificates & secrets**; then the Microsoft Graph delegated permissions it lists under **API permissions**. Fill in **Application (client) ID**, **Directory (tenant) ID** and **Client secret Value** (the Value, not the Secret ID). Select **Set up Microsoft sign-in**, then **Continue with Microsoft**, and confirm the displayed account in Osom. Many organizations let only an administrator approve an app that reads mail; Osom then says so, and an administrator chooses **Grant admin consent** under the app's **API permissions**. When the client secret expires (24 months at most), add a new one in Entra and sign in again. **Permissions**, **Check with Microsoft**, **Save access**, **Change access** and **Disconnect** work as they do for Google, and so does the restart of Telegram and Slack's channels.

### Gateway setup for Google

1. In a Google Cloud project, enable the Google Drive API (Docs and Sheets are found through it), plus the Gmail, Google Docs, Google Sheets and Google Calendar APIs for the services you will use. In **Google Auth Platform**, choose **Get started**, name the app, and pick **External** (or **Internal** for an account your Google Workspace organization owns). Under **Audience**, add the accounts that will sign in as test users. Under **Data Access**, choose **Add or remove scopes** and add the scopes the spaces will ask for:

   | Scope | Asked for when the space can |
   | --- | --- |
   | `userinfo.email` | always: shows which account is connected |
   | `drive.readonly` | search and read Drive files |
   | `drive.metadata.readonly` | find Docs and Sheets without Drive access |
   | `drive.file` | upload files to Drive |
   | `gmail.readonly` | search and read Gmail |
   | `documents.readonly` / `documents` | read Docs / create and edit them |
   | `spreadsheets.readonly` / `spreadsheets` | read Sheets / create and edit them |
   | `calendar.readonly` / `calendar.events` | read Calendar / create, edit and delete events (with `calendar.readonly`) |

   Each scope's full name starts with `https://www.googleapis.com/auth/`. While the audience is in **Testing**, Google ends each sign-in after 7 days. **Publish app** under **Audience** keeps it; Google then warns at sign-in that it has not verified the app, which you pass with **Advanced**. Verification needs a home page, a privacy policy and terms of service under **Branding**, on a domain you own; Osom's are `https://osom.ooo`, `https://osom.ooo/privacy` and `https://osom.ooo/tos` ([`site/`](../site/README.md)). When the gateway has no client, Space settings and a new space's Accounts step walk through these steps with links and copyable values for the services ticked there.
2. Create an OAuth client of type **Web application**. Register the exact gateway callback URL that the sign-in browser can reach, for example `https://notes.example.com/_osom/google/callback`. Include the port when the gateway uses one. For development on the gateway machine, `http://localhost:8445/_osom/google/callback` also works.
3. Download the client JSON to an owner-readable file outside your repositories. Set its path at the top of `~/.zeroclaw/osom/server.toml`, before any section headers.

   ```toml
   google_client_file = "/absolute/path/to/google-client.json"
   ```

4. Enable MCP in ZeroClaw and give each connected space its own agent. Telegram bot discovery and reconnecting need the fork's `main` ([Telegram: space bots](zeroclaw-integration.md#zeroclaws-own-commits)): with `--zeroclaw-bin`, use a binary built from it.

Setting `google_client_file` makes one OAuth client available for new sign-ins in all spaces. Each space still authorizes its own account and permissions. The gateway keeps confirmed grants in an owner-only directory beside its settings, such as `server.toml.connections-private/`. Disconnecting removes that space’s grant and any client saved with it. [Google’s OAuth web-server setup](https://developers.google.com/identity/protocols/oauth2/web-server)

### Gateway setup for Microsoft 365

1. In [Microsoft Entra](https://entra.microsoft.com), open **App registrations → New registration**. Name it, keep **Accounts in this organizational directory only**, and under **Redirect URI** pick **Web** with the gateway's callback URL, such as `https://notes.example.com/_osom/microsoft/callback` (`http://localhost:8445/_osom/microsoft/callback` on the gateway machine: Entra takes `http` only with `localhost`, so Osom shows a gateway at `127.0.0.1` as `localhost`). Under **Branding & properties**, Osom's **Home page URL**, **Terms of service URL** and **Privacy statement URL** are `https://osom.ooo`, `https://osom.ooo/tos` and `https://osom.ooo/privacy`.
2. Under **Certificates & secrets**, add a client secret and copy its **Value**. Under **API permissions**, add the Microsoft Graph delegated permissions the spaces will ask for, and grant admin consent if your organization requires it:

   | Permission | Asked for when the space can |
   | --- | --- |
   | `User.Read`, `offline_access` | always: shows which account is connected, and keeps access between sign-ins |
   | `Mail.Read` | search and read Outlook mail |
   | `Calendars.Read` / `Calendars.ReadWrite` | read the calendar / create, edit and delete events without guests, one occurrence of a series at a time |

3. Save the registration to an owner-readable file outside your repositories, and set its path at the top of `~/.zeroclaw/osom/server.toml`, before any section headers. `tenant` is the **Directory (tenant) ID** or one of its domains; without it, any work or school account can sign in (`organizations`), which needs a multitenant registration.

   ```json
   {"client_id": "…", "client_secret": "…", "tenant": "…", "redirect_uris": ["https://notes.example.com/_osom/microsoft/callback"]}
   ```

   ```toml
   microsoft_client_file = "/absolute/path/to/microsoft-client.json"
   ```

Microsoft renews the refresh token each time the gateway uses it; the gateway keeps the newest beside the space's grant. Each space gets its own tool server (`osom-server microsoft-tools`), which reads mail and calendars through Microsoft Graph. [Microsoft's authorization code flow](https://learn.microsoft.com/entra/identity-platform/v2-oauth2-auth-code-flow)
