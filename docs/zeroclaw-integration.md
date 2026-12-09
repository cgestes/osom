# ZeroClaw integration

Status: 2026-12-09, the fork rebased on upstream `e7b01e8f4`. Everything Osom adds to ZeroClaw lives in this repo. What lives where:
- ZeroClaw is the `main` branch of the fork [cgestes/zeroclaw](https://github.com/cgestes/zeroclaw): upstream plus our own commits ([below](#zeroclaws-own-commits)). `scripts/osom-server-zeroclaw.sh` builds it with our features.
- The spaces, their committer, `osom-web` and a proxy to ZeroClaw are one binary, `osom-server`, which runs beside ZeroClaw and starts it.

## What lives where

| Piece | Where | Why there |
|---|---|---|
| Agents, sessions, chat, channels, devices | ZeroClaw | Its job. |
| File watchers and command hook, Telegram forum topics, group requests, group members, invite links and space bots, `file_edit` in place | Commits on the fork's `main` ([below](#zeroclaws-own-commits)) | They change ZeroClaw's runtime, channels and tools. Nothing outside the process can reach those. |
| Spaces: `/api/spaces`, merges, committer, pushes | `osom-server` (`crates/osom-spaces`, `crates/osom-server`) | They need git, the agents' folders and an HTTP server. ZeroClaw's plugins get none of these (below). |
| `osom-web` | Served by `osom-server` at `/` | ZeroClaw serves one bundle, its own dashboard. |
| ZeroClaw's client API for browsers | Forwarded by `osom-server` under `/_zeroclaw` and at the root | One origin, no CORS, one address for the Mac app. |
| Starting ZeroClaw | `osom-server` (`[zeroclaw] daemon = "auto"`) | One command runs everything. A running ZeroClaw (systemd, a terminal) is used as is. |

## ZeroClaw's own commits

The fork's `main` is upstream `master` plus these commits, rebased when upstream moves. Everything else Osom needs is in this repo.

| Commit | What it does | Why it must be in ZeroClaw |
|---|---|---|
| File watchers and command hook | `[file_watchers.<name>]` watches a folder from the daemon, debounces changes, fires an `on_file_changed` hook and can mirror files to the live canvas. `[hooks.builtin.command_hook]` runs a shell command once matching tool calls or file changes go quiet. | It adds a `HookHandler` method, a builtin hook that sees every tool call, and a daemon task that writes into the gateway's canvas store. The committer replaced its git use, so it may go. |
| Telegram: create forum topics | `channel_room create_room` on Telegram creates a forum topic in an existing chat. | It changes the channel API and the Telegram channel. |
| Telegram: ask for a group | `channel_room create_room` on Telegram with no parent and one invited user ID sends that user a button that creates a group, with Topics on and the bot as an admin (`request_chat`). The caller may pick the request id (`request_id`); it returns `request:<id>`. The group arrives as `[Shared chat · chat_id <id> · request <id> · title "<title>"]` in the user's chat with the bot (the title last, as a JSON string, so a group's name can't fake the fields), which Osom reads to link the group to the topic it was made for. | It changes the Telegram channel's `create_room` and update parsing. |
| Telegram: group members | `channel_room list_members` with a group's chat ID answers its title, member count and the members the bot can name, each `owner`, `admin` or `member`. The Bot API can't list a group's members, so the bot names its admins (`getChatAdministrators`) and asks about each person it knows (`getChatMember`): the users its peer groups allow by numeric ID, then anyone it has seen in its groups since it started (who wrote, who was added), allowed or not, 50 at most. The people it asked about who aren't in the group are listed under `not_members`, and `complete` says whether the members named match the count. Those seen are kept in memory only. It only reads, so a read-only agent may call it. | It changes the channel API, the `channel_room` tool and the Telegram channel's update handling. |
| Telegram: label topic messages | Inbound forum-topic messages start with `[Topic: <name> #<id>]`. | It runs in the Telegram channel's update parsing. |
| `file_edit` in place | Upstream's `file_edit` replaces a file with a synced temp file and a rename (#12949, which made our own commit for it redundant), and fails where a rename can't replace the file: a file bind-mounted on its own (`EBUSY`, `EXDEV`) or a folder the agent can't create files in (`EACCES`). Ours then writes the file in place, through the same folder handle and without following a symlink. | `file_edit` is a built-in tool. |
| Read PDFs | `file_read` returns a PDF as an attachment instead of refusing it. Just before the request goes out, ZeroClaw reads the file in, and Anthropic's API gets it as a `document` block: Claude reads its text and sees its pages, scans and tables included. It is sent with the user turn that read it only, up to 10 MiB a file and 20 MiB a request. A model that can't read PDFs, an Anthropic-compatible endpoint other than `api.anthropic.com` included, gets a note saying so. Token estimates leave the PDF out. A PDF Anthropic refuses (over 600 pages on Opus 5.5, or password-protected) fails that turn; the next message works again. | `file_read`, the provider trait and the Anthropic adapter are ZeroClaw's; upstream dropped PDF reading over a security advisory. |
| Telegram: space bots | `GET /api/channels` gives each Telegram channel its bot's public ID (`telegram_bot_id`, the digits before the token's colon), never the token, so Osom finds a space's bot among the existing channels. `POST /api/channels/bind` takes an optional `space_bot` (`agent`, `token`) that puts a new token on the same bot in the same commit as the peer grant, once it has checked that the channel routes to that agent and no other alias holds the bot. A config patch that sets `channels.telegram.osom_bot_<id>.bot_token` is refused when the token is for another bot, another alias already holds that bot, or more than one agent routes the channel: a second listener on one bot would steal its updates. | It changes the gateway's channel list, bind and config patch handlers. |
| Telegram: invite links | `POST /api/channels/invites` (`{channel_type, alias, ttl_secs, welcome}`) makes a one-time invite to a Telegram bot, for a day unless `ttl_secs` says otherwise (a minute to a week). It answers `{id, code, channel, expires_in_secs}`. Making, reading or cancelling an invite needs the grant `POST /api/channels/bind` needs, and a build without the Telegram channel refuses to make one. Opening `https://t.me/<bot>?start=<code>` in a private chat allows that account by numeric ID, the write `/bind` makes, and the bot says the invite's `welcome`. `GET /api/channels/invites/{id}` says `waiting`, `joined` (the numeric ID, username and name) or `expired`; `DELETE` stops it. Invites live in the daemon's memory, shared by the gateway and the channels: a restart ends them. For an hour after an invite is used or expires, its link says so; any other `/start` gets the bot's usual answer. | It changes the Telegram channel's update handling and adds gateway routes. |
| Agent isolation | With several agents in one daemon, each agent's channel tools (`poll`, `reaction`, `channel_room`, `ask_user`, `escalate_to_human`, `git_forge`) hold only the channels in its `[agents.<alias>].channels`; before, the channel listener and the dashboard chat handed every agent every channel. The handles now know their agent and take configured channels only through `AgentChannelHandles::fill`, and a session tool can't be built without saying which sessions it reaches (`SessionAccess`). A dashboard chat takes its channels from the factory the binary registered (the running channels under the daemon), and building an agent's channels from config builds only that agent's. `sessions_list`, `sessions_history` and `sessions_send` see only the sessions recorded as the agent's own or held on its channels. A cron job announces only through its own agent's channels (`Config::agent_send_channel`), checked when a job is added or changed and again as it is delivered. This applies once more than one agent is enabled and channels are bound to them (`Config::isolates_agents`); otherwise nothing changes. | They change how the daemon builds each agent's tools and delivers cron jobs. |
| Restart channels | `POST /admin/channels/restart` ends the daemon's channels and starts them again from the live config, without reloading the daemon: the gateway, cron and RPC sessions keep running, and the channels' turns in flight are cancelled. It answers at once: `202` while the channels end their turns and start again, `200` when none run or the daemon is reloading. It is gated like `/admin/reload` (from loopback, or remotely with `allow_remote_admin` and pairing), and a standalone gateway answers `503`. | The daemon owns the channels' generation; nothing outside the process can restart them. |
| Required sandbox backend | A backend named in `sandbox_backend` that can't be used (not compiled in, not on this platform, failing its probe) blocks the agent's commands, each failing with the reason, instead of running them unsandboxed with a warning. The agent's other tools keep working, the daemon logs an error, and `zeroclaw security status` says `active blocked`. `sandbox_backend = "auto"` keeps the old fallback. Upstream merged this as #4821 (for #4812), though there it only raised the log to an error, and lost it the same day in a bulk revert (`c3ff63530`). | It changes how the runtime builds each agent's sandbox. |

`main` also holds our ZeroClaw plugins in `plugins/` (`slack-home`, the Slack App Home tab). `scripts/osom-server-zeroclaw.sh` builds a checkout of `main` with our features (its `FEATURES` list), builds and installs those plugins, and runs it under `osom-server`. To move to a newer upstream, rebase `main` in a ZeroClaw checkout (`git rebase upstream/master`). Run `cargo check -p zeroclaw -p zeroclaw-runtime -p zeroclaw-channels -p zeroclaw-tools`, then push with `--force-with-lease`.

## Sandboxing the agents

ZeroClaw wraps the commands an agent starts (its shell, git and coding-CLI tools) in the sandbox its risk profile names, built from that agent's workspace and `allowed_roots`. We use Landlock: `sandbox-landlock` in the build's `FEATURES`, and `sandbox_backend = "landlock"` in each space agent's profile (`balanced` for `ced`, `family` for `tka`):

```sh
zeroclaw config set risk_profiles.balanced.sandbox_backend landlock
zeroclaw config set risk_profiles.family.sandbox_backend landlock
zeroclaw security status --agent ced   # Sandbox: requested landlock, active landlock
```

What a command reaches: its workspace and `allowed_roots` (read and write), the system's programs and libraries (`/usr`, `/bin`, `/lib`), `/tmp`, and the files DNS and TLS need. Not the rest of the home folder: ZeroClaw's `config.toml` and `.secret_key`, which open every bot's token, another agent's workspace and memory, `~/.ssh`, `~/.gitconfig`, `~/.cargo` and `~/.local`, so `pip --user`, `npm`'s cache and tools installed there fail. The network stays open. A root that doesn't exist is skipped.

What to know:
- **It fails closed.** A build without `sandbox-landlock`, or a kernel without Landlock (`landlock` missing from `/sys/kernel/security/lsm`), blocks the agents' commands: each fails with "Landlock sandbox requested but not available", and `zeroclaw security status` says `active blocked` ([the fork's commit](#zeroclaws-own-commits)). Upstream ZeroClaw would run them unsandboxed instead.
- **Bubblewrap doesn't fit.** ZeroClaw's bubblewrap backend mounts no workspace, so an agent's commands can't reach its files.
- **`level = "full"` turns `workspace_only` off**, whatever the profile says (`zeroclaw-config/src/policy.rs`, `from_profiles`). The file tools stay out of the other agents' folders only because `/home` is in `forbidden_paths`: keep it there.
- **The sandbox covers commands only.** File tools, memory, channels, cron, MCP servers and the `gws` program run in ZeroClaw's process, or are started outside the sandbox, and rely on ZeroClaw's own checks. Only a ZeroClaw per space, each as its own Unix user, would put those behind the operating system too.

## Why not WASM plugins

ZeroClaw's plugins are WASI components on wasmtime ([plugins](https://docs.zeroclaw.com/master/en/plugins/index.html), `wit/v0`, still experimental). Today a plugin is a tool, a channel or a memory backend, or a Markdown skill bundle. It gets no filesystem, it opens no listener, and its only HTTP way in is a channel's message webhook at `/plugin/{path}`.

The plans keep these limits:
- **Plugin runtime:** RFC [#10076](https://github.com/zeroclaw-labs/zeroclaw/issues/10076), accepted 2026-09-20, keeps "listener denial" and no ambient filesystem.
- **Routes and workspaces:** they come later, as typed services the host owns.
- **A plugin's UI:** in [#8832](https://github.com/zeroclaw-labs/zeroclaw/issues/8832) it is a declarative view that the host renders. Plugin HTML and JavaScript are excluded.
- **Separate gateway:** [ADR-007](https://docs.zeroclaw.com/master/en/architecture/decisions/ADR-007-gateway-extraction.html), still proposed, moves the gateway to its own process. Trusted local programs talk to the runtime over its RPC.

A git-backed spaces server can't be a plugin under any of these. A separate local process using ZeroClaw's API fits the direction.

## Why not link ZeroClaw as a library

The `zeroclaw` crate has a library target, but the daemon's startup and reload wiring sits in its 30,000-line `main.rs`. Linking it would track an unstable internal API and compile all of ZeroClaw into our build. It is the fork again under another name.

## How osom-server talks to ZeroClaw

It uses the gateway's documented HTTP API on loopback. It doesn't use the RPC crate, which pulls in ZeroClaw's whole config schema.

- **Who may connect:** each request carries the device's ZeroClaw token. `osom-server` asks `GET /api/status` with it and remembers a yes for a minute. A token ZeroClaw accepted keeps working for 24 hours while ZeroClaw is down.
- **Reminder jobs:** with its own token, `GET /api/cron` lists the jobs, `POST /api/cron` makes one, `PATCH /api/cron/{id}` changes a job's prompt, schedule and timezone, `DELETE /api/cron/{id}` removes one (`crates/osom-server/src/integrations/reminder_jobs.rs`). One round reads `/api/config`, `/api/channels` and `/api/cron` once for every space, and `/api/sessions` only when a space needs it; Telegram's `getChat` says which of a space's bots is in a group. ZeroClaw's `PATCH` can't change where a job posts, so one of Osom's jobs that must post elsewhere is made again, then the old one removed. The sweeps it replaces are paused (`PATCH … enabled`), and resumed when it stops. It never changes a job it didn't make: one on a bot the agent hasn't got is logged with the `zeroclaw cron update` command that moves it. A job ZeroClaw reads from its `config.toml` (`source: "declarative"`) comes back on each restart, so Osom leaves it and logs what to change there. Turning it on: `[reminders] enabled = true` in `server.toml`. A job runs with nobody to approve its tools: since upstream #12809, it gets only those its agent's risk profile allows without asking (all of them at `level = "full"`, the `auto_approve` list under `supervised`), and the rest are refused before they run.
- **Google tools reach Telegram and Slack:** ZeroClaw's channels build each agent's tools and system prompt when they start, and a config write restarts them only when it changes `channels`, `peer_groups` or an agent's `enabled` or `channels`. A new MCP server or bundle isn't one of these, and a change of Google access doesn't touch ZeroClaw's config at all, only the tools' list. App chats and cron jobs build their agent from the live config, so they never needed it. So after it connects a space's Google account, changes its access or disconnects it, `osom-server` calls `POST /admin/channels/restart` ([the fork's commit](#zeroclaws-own-commits)), which ZeroClaw allows from loopback without a token (`crates/osom-server/src/integrations/channel_restart.rs`). It skips the restart when the agent's tools didn't change (the same access signed in again, nothing to disconnect) or when no channel routes to the agent. It is a workaround: the restart cancels every agent's channel turns in flight. When it fails, the change is saved, `GET …/connections` gives the reason (`channels_outdated`), space settings shows it with **Restart channels** (`POST …/connections/channels/restart`), and the next change tries again. A ZeroClaw without the commit answers `404`, and the reason says to rebuild it.
- **Turn ends:** with its own token (`osom-server pair`), the server reads `/api/events` and commits an agent's spaces on `agent_end`. Without a token, the quiet-period commit still runs.
- **New agents for a new space:** `PATCH /api/config` with the client's token, so ZeroClaw authorizes it. It adds field by field (`/agents/<alias>/enabled`); ZeroClaw refuses a whole object at `/agents/<alias>`. ZeroClaw aliases allow no hyphens, so `family-home` gets `family_home` and `scribe_family_home`. A review agent another space already has, as its agent or its review agent, is refused (409): it would read that space. These rules are `osom_integrations::names`, which the new-space wizard checks with before it asks.
- **Invite links:** **Add a person** asks `POST /api/channels/invites` for an invite to the bot, with the space's greeting, builds the bot's deep link from its code, and polls `GET /api/channels/invites/{id}`. When someone joins, the gateway keeps the name ZeroClaw reports (`crates/osom-server/src/integrations/telegram_invite.rs`). It remembers which space asked for each invite, so another space can't read or cancel it.
- **Telegram group names:** ZeroClaw's sessions carry a group's chat id, not its name. `POST /api/spaces/{id}/connections/telegram/chats` asks Telegram's `getChat` for each group with every bot of the space's agent, and returns only the titles, and which groups no bot is in any more. The bots' tokens come from `channels.telegram.<alias>.bot_token` in ZeroClaw's `config.toml`, as written or, when ZeroClaw encrypted them (`enc2:`), opened with its `.secret_key` beside the config; the gateway's `GET /api/config` masks them. A token in ZeroClaw's older `enc:` form or in 1Password (`op://`) isn't read. A topic's **Send test** reads the same tokens to post its test message (`sendMessage`, `POST /api/spaces/{id}/connections/telegram/test`): ZeroClaw has no API that posts to a chat on its own. Space settings reads them to ask Telegram whether each bot sees every message in its groups (`getMe`'s `can_read_all_group_messages`), and **Let it read groups** to turn group privacy off (`setMySettings`, `POST /api/spaces/{id}/connections/telegram/privacy`). **Show names** reads them too, to ask Telegram what the people who can chat with a bot are called (`POST /api/spaces/{id}/connections/telegram/people/names`): only about the numeric IDs it hasn't named yet, at most 30 per request, and never to list a bot's people. For a bot whose token it can't read, it takes the token pasted, once Telegram's `getMe` shows it is that bot's by its channel, bot ID or username (or, for a bot known by none of them, none of the space's other bots'). When the space's bots are all turned off in ZeroClaw, Send test and the group names say so, rather than that a token couldn't be read.
- **Workspaces:** read from ZeroClaw's `config.toml`: `agents.<alias>.workspace.path` exactly as ZeroClaw uses it, else `<dir>/agents/<alias>/workspace`. A relative path is relative to the daemon's working folder, so keep these absolute.
- **The dashboard:** the apps read ZeroClaw through the proxy with the device's token: `GET /api/cron`, `GET /api/cron/{id}/runs`, `GET /api/sessions`, `GET /api/sessions/{key}/messages`, and `GET /api/logs?cron_job_id=…` or `?session_key=…` (`osom_topics::activity`). ZeroClaw saves a conversation's text without its tool calls, and a run's output without its conversation (`persistence: "not_bound"`). Its log has both at its default level, `INFO`: `tool_call_start` (with `arguments`), `tool_call_result` (with `output`), `llm_response` (what the model wrote, its tokens) and `turn_final_response`. They share the turn's `trace_id` and name the agent and the conversation or job. A call that didn't run (denied, cancelled by a hook, repeated, a duplicate) has no `tool_call_start`: its `tool_call_result` holds its `arguments` and why (`result`). `/api/logs` lists entries newest first in the order they were written; their times go to the millisecond and their ids are random, so the app keeps that order for entries of the same millisecond. A run's entries are those of its job between its start and end. The default log (`log_persistence = "rolling"`) keeps the last 10,000 entries for every agent. To keep a month, set `log_persistence = "rotating"`, `log_persistence_rotate_daily = true` and `log_persistence_retention_max_age_days = 30` under `[observability]` in `config.toml`. `/api/logs` reads the older files too. ZeroClaw's `/api/cron` and `/api/sessions` don't filter by agent, so the app does.
- **Forwarded:** `/api/*` (except the spaces), `/ws/*`, `POST /pair` and `/health`. Not forwarded: the dashboard, `/admin/*` and `/pair/code`. Forwarded requests reach ZeroClaw from loopback, and ZeroClaw relaxes some limits for loopback, the pairing lockout among them. So set `[gateway] trust_forwarded_headers = true`: ZeroClaw then reads the client from the `X-Forwarded-For` that `osom-server` adds. This is safe while ZeroClaw listens on loopback only. The old `tailscale serve` setup had the same gap.

## Deploying on ctankerbook

`procedures/` was split into two spaces on 2026-11-29, and each space has its own agent and reviewer: `ced` and `scribe_ced` for Cedric's space, `tka` and `scribe_tka` for the family's. luc, the single agent before, is retired. The two are fully separate: neither can see the other's workspace. `ced` keeps luc's credentials (Telegram, Slack, Google). `tka` has its own Telegram bot, `telegram.tka`, for the family chats and the family's jobs, and no Slack: Slack is `ced`'s only.

Already on the server: `~/.zeroclaw` without `procedures/`, `~/osom-web` (built on a Mac with `scripts/build-osom-web.sh`, as the server has no `dx`; its `config.json` opens the family space), and SilverBullet and its commit timer stopped and disabled.

To finish:
1. Add the family bot as `[channels.telegram.tka]` in `~/.zeroclaw/config.toml` (another alias: set `TKA_TELEGRAM` for step 3). Add it to the family groups, remove the old bot from them, and start a DM with it.
2. Build: `scripts/osom-server-zeroclaw.sh --build-only`. It builds ZeroClaw from `~/src/osom/zeroclaw` with our features and our plugins, and osom-server.
3. With that ZeroClaw on `PATH` (or in `ZEROCLAW_BIN`) and ZeroClaw stopped: `cd ~/.zeroclaw && git pull --rebase --autostash && scripts/switch-to-space-agents.sh`. It is in p-zc-conf, and was tested end to end on a replica. It creates the four agents, gives `tka` its bot, and moves the channels and the two space clones (to `agents/<agent>/workspace/space`). It writes `~/.zeroclaw/osom/server.toml`, installs the `osom` skill bundle, and sets `trust_forwarded_headers`. It recreates luc's jobs: 7 for `tka`, plus a DM sweep and the day brief for `ced`. With `[reminders] enabled = true` in `server.toml`, osom-server then pauses the `reminder-sweeper…` jobs once its own cover every reminder. Jobs still on a bot `tka` hasn't got are logged with the command that moves them. It turns auto-sync into a systemd timer, and deletes luc and scribe. Backups of `config.toml` and the jobs database come first.
4. Start the unit below, or `scripts/osom-server-zeroclaw.sh` in a terminal. Then `osom-server pair`.
5. osom-server puts itself on HTTPS port 8444 of the tailnet when it starts (`[tailscale] https_port`), and logs the address. Point the apps at it: `osom setup https://ctankerbook.<tailnet>.ts.net:8444`, then `osom pair <code>`. The space, and with it the agent, is chosen in the app.

Any device paired with ZeroClaw can read both spaces. Until osom-server checks who may read which space, pair only Cedric's devices.

```ini
# ~/.config/systemd/user/osom.service
[Unit]
Description=Osom server and ZeroClaw
After=network-online.target

[Service]
ExecStart=%h/src/osom/osom/target/release/osom-server serve
# The ZeroClaw that scripts/osom-server-zeroclaw.sh --build-only built.
Environment=ZEROCLAW_BIN=%h/src/osom/zeroclaw/target/release/zeroclaw
Environment=PATH=%h/.cargo/bin:%h/.local/bin:/usr/local/bin:/usr/bin:/bin
Restart=always
RestartSec=3
# osom-server stops ZeroClaw, which first finishes the turns in flight.
KillMode=mixed
TimeoutStopSec=600

[Install]
WantedBy=default.target
```

## Upstream candidates

- Channels that pick up an agent's new tools without restarting, so `osom-server` can stop restarting them after a Google change ([above](#how-osom-server-talks-to-zeroclaw)) and no turn is cancelled. On each message a channel already checks whether `config.toml` changed, to swap the model (`maybe_apply_runtime_config_update` in `zeroclaw-channels/src/orchestrator/mod.rs`); it could rebuild that agent's tools and system prompt there too, and let the turns in flight finish on the old ones. The same rebuild would pick up risk profiles, skills and the workspace's prompt files, which the channels also read once. MCP's `notifications/tools/list_changed`, which ZeroClaw ignores today, would let our Google tools say their list changed without a config write.
- Restart channels: until then, a smaller step than a daemon reload for any client that changes an agent's tools. A next step: ZeroClaw restarts them itself when a config write changes an agent's MCP servers (compare `Config::mcp_servers_for_agent` before and after, in `persist_and_swap_prepared` in `zeroclaw-gateway/src/api_config.rs`, as it already does for `channels`), so every client gets it. Osom would then call the route only for a change of Google access, which never reaches ZeroClaw's config.
- `file_edit` in place where a rename can't replace the file: a small bug fix on top of upstream's atomic replace.
- Telegram forum topics.
- Telegram invite links.
- A cron run's conversation: `run_agent_job_inner` makes a session id for each run but keeps it only in its tracing span, and records `persistence: "not_bound"`. Saving it with the run would let the dashboard open a run without matching times.
- `PATCH /api/config` can't create a hyphenated alias. Hyphenated ones written in `config.toml` load, though `validate_alias_key` rejects hyphens. Worth an issue.

Watch:
- the follow-up designs of #10076, for route and workspace services;
- the projection contract in #8832, which could put a read-only Today view in ZeroClaw's dashboard;
- ADR-007, for when the gateway leaves the runtime: invites live in the daemon's memory, shared by the gateway and the Telegram channel.
