# Spec: Channels & Routing (`channels-and-routing`) — V1

> Module id: `channels-and-routing` (see [capability-map.md](capability-map.md)).
> Depends on: `spaces-and-isolation` ([SPEC-spaces-and-isolation.md](SPEC-spaces-and-isolation.md)), `topics-and-wiki` ([SPEC-topics-and-wiki.md](SPEC-topics-and-wiki.md)), `agents-and-chat` ([SPEC-agents-and-chat.md](SPEC-agents-and-chat.md)).
> Status: approved.

## Objective

Connect **Telegram** (groups, supergroup Forum Topics, and threaded bot DM topics) and **Slack** channels to isolated **osom** Spaces and Topics — supporting **bot-created Telegram topics**, **forgiving multi-topic routing** for real-world messy human conversations, **discussion-driven Inbox discovery**, and reliable outbound delivery targets for reminders.

### Why
Users live in chat apps on their phone all day. They shouldn't have to remember strict folder rules or switch apps just to capture a thought, start a new topic, or follow up on a task. Channels must feel effortless and forgiving inside a space — letting the bot spin up Telegram topics automatically and file off-topic remarks into the right topic — while still enforcing the hard privacy wall between isolated Spaces.

### User Stories (V1)
1. **Space-bound channels (zero cross-space leakage):** Every Telegram group, bot DM, or Slack channel connects to **one** Space's agent. Private `personal` data can never leak into a `family` or `project` channel.
2. **Telegram Forum Topics & threaded DM topics (bot-created):** Each Space has a Telegram supergroup or bot DM with Telegram Topics enabled (`chat_id` + `message_thread_id`). Creating a topic (from Telegram or from the desktop app) can have the bot create the corresponding Telegram topic thread automatically and record its `(chat_id, thread_id)` binding in the topic's `README.md` frontmatter. Standalone Telegram groups (`chat_id` only) and Slack channels (`channel_id`) remain fully supported.
3. **Flexible, forgiving routing within a space:** A channel maps to a default topic (or multiple topics, like `people/nikki` + `wedding`), **not** a rigid fence. If the user asks about `pregnancy` inside the `car` group or in DM, the agent answers helpfully right there, files any facts/questions/reminders into the right topic(s) within the same space, and notes briefly where it was filed.
4. **Discussion-driven Inbox discovery:** Unrouted sessions (e.g., general DM, ad-hoc group threads, or newly arrived conversations whose topic isn't clear yet) surface in the space's **Inbox**. Topics are discovered through conversation with the agent — as you discuss, the agent extracts facts into existing topics or proposes creating a new topic (and its Telegram thread), clearing the Inbox item once triaged.
5. **Read-only Discussions facet in osom:** Every topic's **Discussions** tab shows all routed Telegram, Slack, and in-app chat sessions ordered by recent activity, filtered cleanly (no raw tool-call JSON), with source glyphs (`Telegram` / `Slack` / `Chat`) and source filter chips.
6. **Deterministic outbound delivery target:** Each topic exposes a resolved delivery target (`channel` + `chat_id` + optional `thread_id`) consumed by `agenda-and-reminders` so scheduled reminders land in the exact right Telegram topic or Slack channel.

## Tech Stack

- **Client pure core (`crates/osom-topics/src/{routes,chats}.rs`):** Rust (edition 2024), pure route parsing (frontmatter + root `README.md` fallback), session-key `Origin` parsing (including Telegram `message_thread_id`), thread-to-topic matching, and Inbox classification.
- **Client adapter (`crates/osom-hub/src/lib.rs`, `crates/osom/src/live.rs`):** Reads `/api/sessions` and `/api/sessions/{key}/messages` per space agent, caches transcripts locally for offline browsing, and exposes delivery target resolution.
- **Server (`~/src/osom/zeroclaw`):** Existing Telegram and Slack channel adapters, extended to preserve `message_thread_id` in session keys and outbound delivery, plus a bot tool to create Telegram Forum/DM topics (`createForumTopic`).

## Commands

```sh
# Type-check both binaries (0 warnings required)
cargo check --locked -p osom -p margin

# Run pure routing, origin parsing, and inbox tests
cargo test --locked -p osom-topics

# Run full workspace test suite
cargo test --locked --workspace

# Server: run Telegram/Slack channel & routing tests
cargo test --manifest-path ~/src/osom/zeroclaw/Cargo.toml telegram
cargo test --manifest-path ~/src/osom/zeroclaw/Cargo.toml slack
```

## Project Structure

```
spec/SPEC-channels-and-routing.md   → This specification
crates/osom-topics/src/routes.rs    → Route, ChannelRef (Telegram chat+thread, Slack channel), DeliveryTarget resolver
crates/osom-topics/src/chats.rs     → Origin parsing, session filing, transcript filtering, Inbox builder
crates/osom-hub/src/lib.rs          → Per-agent session listing & transcript fetching
crates/osom/src/live.rs             → Merges space routes + agent sessions into TopicView Discussions & Inbox
crates/osom/src/view.rs             → Discussions & Inbox view models
```

## Interface & Routing Contract

### 1. Channel Identifiers & Session Keys
Every external conversation carries a structured `ChannelRef`:
- **Telegram group/DM:** `{ kind: "telegram", chat_id: "-5318909829", thread_id: None }`
- **Telegram Forum / DM Topic:** `{ kind: "telegram", chat_id: "-5318909829", thread_id: Some("42") }`
- **Slack channel / thread:** `{ kind: "slack", channel_id: "C0CLHUN1UQ1", thread_ts: Option<String> }`

`osom_topics::chats::origin(key)` parses ZeroClaw session keys deterministically:
- `telegram_<alias>_<chat_id>_<topic>_<topic>_<user>` (or `telegram_<alias>_<chat_id>_<user>` without topic) → `Origin::Telegram { chat, topic }`. The bots Osom adds have the alias `osom_bot_<bot id>`, whose number is not the chat. When ZeroClaw names the session's channel (`channel_id`, `telegram.team_2`), `Session::origin()` reads past exactly that alias, so a number in an alias is not taken for the chat. `osom_topics::telegram_open(session)` turns the chat into the link **Open in Telegram** uses: `https://t.me/c/<id>/<topic>` for a supergroup (message 1, its General topic, without a topic), the bot's `https://t.me/<username>` for a private chat, its bot being the session's channel. The window keeps each space's bot usernames for a few minutes, so opening private chats doesn't ask the gateway each time.
- `slack_<alias>_<channel_id>_<thread_ts>_<user>` → `Origin::Slack { channel, thread }`
- `gw_osom.<space>.general` / `gw_osom.<space>.topic-<topic>` → `Origin::General` / `Origin::Topic` (a space id has no `.`, so the parts read back whatever its `-` and `_`). From before each space had its own: `gw_topic-<topic>` → `Origin::Topic` (labelled **Earlier Margin chat**), and `gw_margin-general`, which every space of a gateway shared → `Origin::EarlierGeneral`, read apart as a chat to file.
- `gw_osom-comment-<space>-<thread>` / `gw_margin-comment-<thread>` → `Origin::Comment` (hidden from Discussions & Inbox)

### 2. Route Storage & Precedence
Routes belong inside each space's git repo (Markdown + frontmatter only):
1. **Primary — Topic `README.md` YAML frontmatter:**
   ```yaml
   ---
   id: 01jdq8z6v9k3
   title: Car
   channels:
     - kind: telegram
       chat_id: "-5318909829"
       thread_id: "14"         # optional: omit for whole group
       label: "Telegram · Car"
     - kind: slack
       channel_id: "C0CLHUN1UQ1"
       label: "#car"
   ---
   ```
2. **Fallback — Space root `README.md` "Channel → folder" table:** Continues working seamlessly with existing `z-osom-tka` tables; frontmatter bindings take precedence when both exist.
3. **One channel → many topics allowed:** Multiple topics may reference the same `(chat_id, thread_id)` or `channel_id` (e.g., `people/nikki` and `wedding`), with optional `primary: true` marking the default delivery target.

### 3. Bot-Created Telegram Topics & Slack Channels/Threads
- **Telegram — Forum/DM Topics (not standalone groups):** Because Telegram bots cannot create standalone groups, the primary Telegram model is **one supergroup (with Forum Topics enabled) or threaded bot DM per Space** (`telegram_chat_id`, created once by the user). When a topic is created (in Telegram or from the desktop app while online), the space agent calls `telegram_create_topic(chat_id, name, icon_color?)` (`createForumTopic`), gets `message_thread_id`, and writes the `channels:` entry into `<topic>/README.md` frontmatter in the same commit. Existing standalone Telegram groups (e.g., legacy `z-osom-tka` groups) remain supported via route binding.
- **Telegram — a group per topic (bot-assisted):** The desktop app's **New topic** dialog, and **Link Telegram…** on a topic's page, can ask for a group of the topic's own. The agent calls `channel_room create_room` with no parent, the user as the only invite, and a `request_id` the app picked. The bot then sends the user a `request_chat` button that creates a forum supergroup (or picks one of theirs) with the bot as an admin that manages topics. Until the user taps it, the space README's channel map holds a request row for the topic whose channel id says `requested <time> via <bot>, request <id>`, so it routes nothing. ZeroClaw reports the group in the bot's private chat as `[Shared chat · chat_id <id> · request <id> · title "<title>"]`. The app's next load fills in the row of the request with that bot and id, reading only the private chats of the space's agent (`crates/osom-topics/src/telegram.rs`).
- **Linking and unlinking a topic:** A topic's header has a Telegram button with the number of chats the channel map routes to it; its menu lists them. Unlinking one removes its row from the map; the group stays. Linking a group the agent's bot already talks in adds a row (`crates/osom-topics/src/routes.rs`) whose Chat cell is `Telegram · <the group's name>`. ZeroClaw's sessions hold a group's chat id but not its name, so `osom-server` asks Telegram for it (`getChat`) with each bot of the space's agent, and the app lists the groups by those names (`crates/osom/src/topic_telegram/link_dialog.rs`); a group no bot is in any more is listed only while a topic links it. The window keeps what Telegram said by space (`crates/osom/src/remembered.rs`), so one space's names and departed groups never show in another, and asks again only about the groups it lacks or learnt of more than five minutes before. An answer where Telegram couldn't say leaves what was known.
- **Checking a link:** Each linked chat in that menu has **Open**, which opens a supergroup at message 1, its General topic (`osom_topics::group_link`; a basic group has no link), and **Send test**. The test is `POST /api/spaces/<id>/connections/telegram/test` with the chat id and the topic's title: `osom-server` tries the space agent's bots in turn, until one posts "✅ Osom test: this chat is linked to “<topic>” in <space>." with the Bot API's `sendMessage`, without a `message_thread_id`, so a forum group gets it in General. It answers with the bot that posted it, or why none could: not in the chat, removed, no right to post, the General topic closed, a group upgraded to a supergroup (with its new id), a revoked token, a token it can't read, or the space's bots all turned off in ZeroClaw. ZeroClaw has no API that posts to a chat, so the server reads the bots' tokens from ZeroClaw's `config.toml`, as the group names do (`crates/osom-server/src/integrations/telegram_chat.rs`).
- **Group privacy:** a group's messages reach the space only when its bot sees them. BotFather makes bots with group privacy on: the bot gets only messages that mention it or reply to it, unless it is an admin. `osom-server` asks Telegram for each bot whose token it reads (`getMe`'s `can_read_all_group_messages`) when the space's connections load and when a token is verified. While it is off, the bot in Space settings and the end of the bot guide say so. **Let it read groups** calls `POST /api/spaces/<id>/connections/telegram/privacy`, which sets `can_read_all_group_messages` with `setMySettings` and checks it with `getMe` (`crates/osom-server/src/integrations/group_privacy.rs`). Telegram applies it to groups the bot joins afterwards, so the bot is removed and added back to the others, or made an admin there.
- **Slack — Bot-created channels / threads (when permitted):** When a space is connected to Slack and the bot has channel management scopes (`channels:manage` / `groups:write`), creating a topic can likewise create a matching Slack channel (or thread under a space channel) and record its `channel_id` in `<topic>/README.md` frontmatter. Existing Slack channels remain bindable manually or via chat.
- **Offline resilience:** If offline or no channel container is configured on the space, the topic is still created locally without blocking; its Telegram topic / Slack channel can be provisioned or linked later.

### 4. Forgiving In-Space Routing Rules (Agent Behavior)
When a user sends a message in any channel bound to Space `S`:
1. **Default context:** The agent loads the topic(s) mapped to that `(chat_id, thread_id)` or `channel_id` first.
2. **Messy/off-topic tolerance (same space only):** If the user's request clearly belongs to a different topic inside Space `S` (or spans two topics, e.g., mentioning a car WOF date inside the general DM or Nikki chat), the agent:
   - Answers directly in the channel where the user spoke (never refusing with "wrong channel"),
   - Writes extracted facts, questions, or reminders into the appropriate topic's files inside Space `S`,
   - Adds a brief 1-line footnote noting where it filed the update (e.g. *Filed to `car/maintenance.md`*),
   - Records a cross-topic filing hint in `_osom/routing.md` (optional) so Discussions can surface relevant context without duplicating transcripts.
3. **Hard space wall:** If the user asks about data belonging to another Space `S2`, the agent in Space `S` has zero access to `S2` and simply notes that it belongs to the other space.

### 5. Discussion-Driven Inbox
- Any Telegram or Slack session belonging to the space's agent that does **not** match a topic route (and is not a comment or ephemeral rebase session) appears in the space's **Inbox** ordered by `last_activity`.
- **Workflow:** The user discusses the unrouted thread with the agent (in Telegram/Slack or in the desktop Inbox view) to figure out what topic(s) it belongs to — or whether it warrants creating a new topic.
- Once the agent files the extracted content into a topic (or creates a new topic + binds the channel) or the user marks the thread **Dismissed / Handled** (stored in `_osom/inbox.md`), it leaves the active Inbox list.

### 6. Outbound Delivery Target Contract (for `agenda-and-reminders`)
```rust
pub struct DeliveryTarget {
    pub channel: String,           // e.g. "telegram.personal" or "slack.main"
    pub chat_id: String,           // Telegram chat_id or Slack channel_id
    pub thread_id: Option<String>, // Telegram message_thread_id or Slack thread_ts
}
```
Resolution order for a reminder written in folder `F` of Space `S` (`osom_topics::Destinations`, `crates/osom-topics/src/delivery.rs`):
1. Its row's `Deliver to`: a chat's label (from the channel map or the "Reminders → chat" table), a Telegram chat id (`chat_id` or `chat_id:thread_id`), or `Telegram DM`. A label no table knows goes to the space's default, and the Calendar says so.
2. `F`'s row in the space README's `## Reminders → chat` table (`| Folder | Send reminders to | Chat ID |`), else the first Telegram chat the channel map routes to `F`. Then the same for each parent folder of `F`. A page route (`people/nikki-kergozou.md`) never counts: a reminder's folder is the folder of the page it is written on.
3. The table's `/` row: the space's default.
4. The Telegram DM of the person who connected the space's bot.

The table has its own columns so it is never read as a channel map. It names no bot: the space's bot sends. `Telegram DM`, as a `Deliver to` or a `Chat ID`, is the DM of the person who connected the bot (osom-server notes who that is when they connect), so the app can choose it without knowing their Telegram ID. Each topic's Calendar shows where each reminder goes. A topic's Telegram menu (**Reminders go to**) writes or removes the topic's row, and Space settings (**Reminders**) writes or removes the `/` row, through the copy of the space open in the window.

## Code Style

Keep route parsing, session key classification, Inbox filtering, and delivery target resolution pure in `crates/osom-topics` with zero network I/O:

```rust
/// Where a session's messages come from, read from its ZeroClaw key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Space(String),
    Topic { space: String, topic: String },
    Comment(String),
    Telegram { chat: String, thread: Option<String> },
    Slack { channel: String, thread: String },
    Gateway,
    Other,
}
```

## Testing Strategy

| Layer | Location | What it verifies |
|---|---|---|
| Pure routing & origin unit tests | `crates/osom-topics/src/tests.rs` | Frontmatter `channels:` parsing, root `README.md` fallback, precedence rules, Telegram `chat_id` + `thread_id` key parsing, Slack thread key parsing, multi-topic channel routing, Inbox unrouted filtering + handled state, `DeliveryTarget` resolution order |
| Transcript filtering unit tests | `crates/osom-topics/src/tests.rs` | Tool-call / tool-result messages stripped cleanly from Discussions view; human + assistant messages preserved |
| Server Telegram topic tests | `zeroclaw` Telegram adapter tests | `message_thread_id` round-trip in session keys, outbound `sendMessage` with `message_thread_id`, `createForumTopic` tool payload |

## Boundaries

- **Always:**
  - Keep session-key parsing, route matching, and `DeliveryTarget` resolution 100% pure and deterministic in `crates/osom-topics`.
  - Preserve backwards compatibility with existing `README.md` "Channel → folder" tables (such as `z-osom-tka`).
  - Filter raw tool-call/result turns out of the Discussions UI so transcripts stay readable.
- **Ask first:**
  - Changing ZeroClaw's Telegram or Slack session-key naming format (ensure backwards-compatible parsing of existing session keys).
  - Adding new external messaging channel adapters beyond Telegram and Slack.
- **Never:**
  - Route or read a session across Space boundaries in V1.
  - Refuse a user's request just because they posted it in the wrong channel inside the same space.
  - Impersonate the user by posting user-authored text into Telegram or Slack from the desktop app.

## Success Criteria

1. **Telegram topics (supergroup + DM) end-to-end:** ZeroClaw routes incoming Telegram messages with `message_thread_id` to their exact topic session, and `telegram_create_topic` creates a new Telegram topic and saves its `(chat_id, thread_id)` in `<topic>/README.md` frontmatter.
2. **Backwards-compatible routing:** Both frontmatter `channels:` entries and existing `z-osom-tka` `README.md` route tables resolve deterministically, including one channel mapped to multiple topics.
3. **Forgiving in-space routing:** Asking about Topic B inside Topic A's channel (same space) answers in place, updates Topic B's files, and notes where it was filed — without ever leaking across spaces.
4. **Discussion-driven Inbox:** Unrouted Telegram/Slack sessions appear in Inbox, allow conversational triage with the agent to file or create topics, and clear cleanly once handled.
5. **Delivery target resolution:** Given any topic (with a Telegram topic, standalone Telegram group, Slack channel, or no binding), `DeliveryTarget` resolves deterministically using the 3-step precedence order.

## Out of Scope (Deferred to V2)

- **Instagram channel adapter** — Deferred to V2 (V1 covers Telegram + Slack).
- **Automated LLM confidence-scored background classifier** — V1 uses explicit routes + forgiving agent filing + discussion-driven Inbox; background auto-filing classifiers with few-shot training are deferred to V2.
- **Replying to Telegram/Slack directly from osom as the user** — Impossible without user-account impersonation; out of scope.
- **Multi-user per-channel permissions inside a shared group** — Deferred to V2 alongside multi-user Spaces.

## Open Questions

None — all V1 decisions are resolved (Telegram uses bot-created Forum/DM topics inside each space's existing container rather than separate groups per topic; Slack supports bot-created channels/threads when permitted).
