# Osom

Osom gives each part of your life and work a place to live. Your own agent keeps it up to date from your notes and chats, in plain Markdown, on your own machine.

## Why

What you know about a car, a wedding, a client or a hiring round ends up spread across Telegram groups, Slack threads, email, a calendar and notes you can't find again. Osom gathers each of them into a **topic**: its key facts, its documents, its deadlines, its open questions, your notes, and every conversation about it, wherever it happened.

A self-hosted agent ([ZeroClaw](https://github.com/zeroclaw-labs/zeroclaw)) does the upkeep. When something is said in a chat or written in a note, it records the fact on the topic's page with its source. It adds a reminder for the deadline and a question for what's still unknown, and pings you in your chats before things are due. You read, comment and edit next to it, on a Mac, an iPhone or in a browser.

Topics live in **spaces**: Personal, Family, your job, a side project. Each space has its own agents, memory, chats and Google or Microsoft 365 account, and nothing crosses from one space to another. So Osom works as well for work as for home: the agent that knows a client's roadmap never sees your family's medical appointments.

## Notes

Notes are the main way to put things into Osom. Write one in a topic (**New note**, or the pencil on Today, which asks which topic it goes in). It's saved as a page of the topic's `notes/` folder, named after when you started it and its title. The topic's Notes tab lists them newest first.

The agent keeps a note as you wrote it. It copies the facts, deadlines and questions in it to where they belong (the topic's README, `reminders.md`, `questions.md`), each linking back to the note as its source. Comment on a passage to ask the agent about it or have it propose an edit. Apple Notes can come in through [`tools/apple-notes-export`](tools/apple-notes-export/README.md).

Where note-taking is going:

- **Capture first, file later:** write a note without picking a topic, and let the agent file it or suggest where it goes.
- **Search** across a space's notes.
- **Private notes:** where notes the agent should never read belong (today, that's [Margin](crates/margin/README.md)'s encrypted vault, apart from any space).

## How it works

- **A space is a git repository of Markdown pages.** Every topic is a folder with a README. The rules the agent follows to write it (where facts, notes, reminders, questions and people go, how dates and sources are written) are in the [`osom-space` skill](skills/osom-space/SKILL.md). The app reads the same pages.
- **You own the data.** Every edit, yours or an agent's, is a git commit made in the name of whoever wrote it, and is pushed to a remote if you set one.
- **Self-hosted and private.** ZeroClaw and `osom-server` run on your machine. The apps reach them only over your Tailscale network, and each agent's commands can run in a Linux sandbox (Landlock) that reaches its own space and nothing else.
- **Offline first.** The Mac and the iPhone keep a copy of each space and sync it when they're back online. A merge never drops content.

```
 Mac · iPhone · browser
        │  Tailscale
        ▼
   osom-server ──── spaces: git repos of Markdown pages
        │                 ▲
        ▼                 │ reads and writes
     ZeroClaw ────── agents (one set per space)
        │
 Telegram · Slack · Google · Microsoft 365
```

`osom-server` serves the spaces, the web app and the agent's API at one address. It commits the agents' edits, and starts and supervises ZeroClaw.

## What works today

| | |
| --- | --- |
| **Topics** | Overview, Notes, Discussions, Calendar, Questions, Docs and Lists for each topic. Sub-topics, and a page for each person. |
| **Chat** | A chat with the agent in each topic and each space. Telegram groups and Slack threads are filed under the topics they're routed to. |
| **Today and Inbox** | Today: key dates for the next three weeks, what's due, and recent discussions. The Inbox: the chats that aren't routed to a topic yet, with the topics they likely belong to. |
| **Reminders** | One row per deadline in a topic's `reminders.md`. Once `osom-server`'s reminder jobs are on, the agent pings the topic's chat ahead of each deadline, with a lead time that suits it. |
| **Connections** | Telegram bots and groups, Google Drive, Gmail, Docs, Sheets and Calendar, and Outlook mail and calendar for Microsoft 365, set up per space. |
| **Apps** | macOS, iPhone and iPad, and `osom-web` in a browser. |

The design behind each area is in [`spec/`](spec/capability-map.md).

## Get started

1. On the machine that runs the agent, run `scripts/osom-server-zeroclaw.sh`. It builds ZeroClaw and `osom-server` and starts both: see [Server setup](docs/server-setup.md).
2. On a Mac, run `scripts/install-osom-mac.sh`. On an iPhone, run `scripts/install-osom-ios.sh`.
3. In the app, open the gateway list (**Connection…** in the Mac's status menu, **Gateway** under the space's name on an iPhone), pick your server and pair the device.
4. Create a space with **Spaces → New space…**, then add topics with **+** next to **Topics**.

How to use the apps: [Using Osom](docs/using-osom.md). Connecting a space to Telegram, Google and Microsoft 365: [Server setup](docs/server-setup.md#connect-a-space-to-telegram-google-and-microsoft-365).

## Margin

Pages open in the editor of [Margin](crates/margin/README.md), a Markdown notebook that shares this repository. Margin also runs on its own, with notes kept encrypted on your device.

## Develop

- `cargo test --locked --workspace --all-features` runs every crate's tests. `--all-features` includes Margin's personal vault. [AGENTS.md](AGENTS.md) lists what a change needs before it is committed.
- The windows are built from [`margin-ui`](crates/margin-ui/README.md), the design system: `margin ui` opens its gallery, and [docs/design-system.md](docs/design-system.md) says how to use it.
- Osom's scripts use the `dx` on `PATH` when it is from the Dioxus commit `Cargo.lock` pins, else they build it once from that source into `~/.cache/osom/dx-<rev>` ([`scripts/lib/dx.sh`](scripts/lib/dx.sh)).
- `osom --help`, `osom-server --help`, `margin --help` and `margin-vault --help` list each binary's options.
- [`site/`](site/README.md) is osom.ooo: the homepage, privacy policy and terms of service that Google's and Microsoft's sign-in screens link to.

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
| `crates/osom-discovery` | Finding Osom gateways: the `/_osom/health` and `/_osom/discover` probes, and on Mac and the server, the candidates read from Tailscale's devices and services, and whether a gateway's machine is online. Shared by the apps and `osom-server`. Its `osom-tailnet-hints` command writes the hosts the iPhone installer bundles. | HTTP, the `tailscale` CLI |
| `crates/osom-integrations` | What the apps and `osom-server` share about a space: the gateway's rules for its id and its agents' names and the agents it gets by default (`names`, which the server enforces and the new-space wizard checks with), and the non-secret part of its external connections (Telegram bot, Google and Microsoft 365 access levels, the scopes each granted and what each allows) | none |
| `crates/osom-hub` | Osom's access to the gateway: the space (a copy on the Mac synced with `/api/spaces`, a live client in a browser), the ZeroClaw agent, the device token, and why the gateway can't be used when it can't (`reach`). It implements the core's agent and page-file interfaces. | HTTP, WebSocket, SSE |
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
