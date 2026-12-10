---
name: osom-space
description: How an Osom space is laid out and written. Covers where topics, notes, reminders, questions, people, key dates and settled plans go, and how to name files, write dates and sources, link pages and record facts that disagree. Read it before you create or edit any file in a space.
always: true
---

# Osom spaces

A space is a git repository of Markdown pages that you keep for the people who use it. The Osom app reads the same pages and shows only what it can parse, so follow these rules exactly.

## Layout

```
README.md      what the space is, and its channel → folder map
_planning/     key dates (README.md) and the day brief's settings
_margin/       comment threads, written by the app: never edit them
people/        one page per person, and an index (README.md)
<topic>/       one folder per topic
```

- **Topics:** every top-level folder is a topic.
- **`_` names:** a folder or file whose name starts with `_` belongs to the space or to you, not to its content. The app does not show it as a topic or a page.
- **Stay in your space:** never write outside the space you are working in. If something belongs to another space, say so and ask.

## A topic

```
<topic>/
  README.md     what it is, the key facts, where it stands (always there)
  questions.md  open questions (create it with the first one)
  reminders.md  its deadlines (create it with the first one)
  log.md        what happened, one dated row per event
  notes/        what someone wrote down, one page per note (see Notes)
  <page>.md     more content as it grows: list.md, appointments.md, maintenance.md…
  _agent.md     how you handle this topic: its chats, jobs, privacy, data sources
```

**Kinds of writing.** Keep them apart:
- **Facts** go in the README or a content page.
- **Procedures people follow**, such as checklists, schedules and plans, are content too: `maintenance.md`, a checklist section.
- **Instructions for you** go in `_agent.md`. That covers how to handle a message, which chat to answer in, scheduled jobs, privacy and where to look things up. Read it before you work on the topic.

**Collections.** Use a collection when a topic holds several things of one kind, such as cars, jobs or trips.
- The folder's README holds what applies to all of them, plus a table with one row per item.
- Each item is a sub-folder and a full topic, even when it is the first: `car/mazda-3/`, `job/sns/`, `trips/antalya-2026/`.

## Names

- **Files and folders:** lowercase ASCII, with words joined by `-`: `car/mazda-3/`, `trips/antalya-2026/`.
- **Collection items:** name each by what it is: a car's model, a job's employer, a trip's place and year.
- **Notes:** `<topic>/notes/<YYYY-MM-DD>-<HHMM>-<title>.md` (see Notes).
- **People:** `people/<firstname>-<lastname>.md`.
- **Reminder IDs:** `<topic>-<what>`, such as `car-ct-2027` or `wedding-nz-flights`. An ID is unique in the space; never reuse or rename one.

## Writing facts

- **Dates:** a day is always ISO, with its year: `2026-12-01`, or `Tue 2026-12-01` with the weekday. A range is `2026-12-26 → 2027-01-10`.
  - **A month** may be `2027-04` or `Apr 2027`.
  - **A yearly date** (a birthday, a renewal) has no year: write it in words, `4 August`.
  - **A document's own date** is quoted as written: the sticker reads "CT: 25/06/2027".
  - Never write `24/11`, `1 Dec` or "next Tuesday": no one can tell which year, and nothing can schedule it.
- **Sources:** give one for every fact that came from someone or somewhere. Write it as `[Ced TG 2026-11-24]`: who, where (`TG`, `Slack`, `Mail`, `Call`, `Doc`), and when. Leave out where if it is unknown: `[Ced 2026-11-24]`. For an email, a document or a Drive folder, link it instead: `[MACIF contract](https://…)`.
- **Unknowns:** write `_TBD_`. An unknown that matters also gets a question.
- **Status:** a status that will change says when it was true: `## Status (as of 2026-11-27)`.

## Links

- **Between pages:** a normal Markdown link whose target starts at the space root, with a leading `/`. A link to Nikki's page targets `/people/nikki-kergozou.md`. Add `#heading` to point at a section: `/car/mazda-3/maintenance.md#schedule`. Never use `../`, and never a bare relative path.
- **Another space:** name it in words, without a link: "in the family space: `/car/mazda-3/`".
- **A reminder:** write its ID in backticks: `car-ct-2027`.
- **Sources:** link the email, document or Drive folder they come from.
- **Chat IDs** belong in the README's channel map, its "Reminders → chat" table or a topic's `_agent.md`, not in content pages.

## When facts disagree

- **A correction:** when someone corrects a fact, replace it. Keep `(was X until 2026-11-27)` only when someone may still come across the old value, such as an old phone number or chat.
- **Two sources that disagree:** when you cannot tell which is right, keep both, each with its source, under `⚠️ Conflict:`, and add a question to settle it. Never pick one silently.
- **Once settled:** keep the right fact, remove the conflict, and record the answer in `questions.md`.

## Notes

A note is what someone wrote down at the time: a call, an idea, what was said in a meeting. People write them in the app; you write one when someone asks you to note something.

- **Where:** one page per note in the topic's `notes/` folder. A person's notes go in `people/<firstname>-<lastname>/notes/`.
- **Name:** `<YYYY-MM-DD>-<HHMM>-<title>.md`, with the local day and time it was written and its title as a file name: `car/notes/2026-11-30-1432-call-the-garage.md`. The app lists notes newest first by this name, so never rename one.
- **Content:** the first line is the title, as a `# ` heading. The note follows. The app shows the title, the date from the name, and the first line under the title.
- **Not a sub-topic, not a doc:** a `notes/` folder inside a topic is not a sub-topic, so never name a new sub-topic `notes`. An older `notes/` folder with its own README, `reminders.md` or `questions.md`, or one the channel map routes to, stays a sub-topic: leave it as it is. The app does not list notes under Docs, and their checklists don't roll up into Lists.
- **Keep it as written:** don't rewrite someone's note. When it holds a fact, a deadline or a question, also put that where it belongs (the README, `reminders.md`, `questions.md`) with a link to the note as its source, titled `note`, targeting `/car/notes/2026-11-30-1432-call-the-garage.md`.
- **Never an empty one:** the app does not keep a note with nothing in it, and neither do you.

## Questions

Every topic keeps the questions it still needs answered in `<topic>/questions.md`, in exactly this form:

```
# <Topic>: open questions

## Open
| ID | Question | Why it matters | Ask when… | Ask by |
|----|----------|----------------|-----------|--------|
| Q1 | Exact dates: leave on 26 or 27 Dec? | Needed to book flights | flights come up | 2026-11-30 |

## Answered
| ID | Question | Answer | Date | Source |
|----|----------|--------|------|--------|
```

- **Write it down:** add a question as soon as a gap appears.
- **Ask in context:** when a conversation touches a question's trigger, ask the one or two most relevant questions, briefly, at the end of your reply. Never ask the whole list, and never ask the same question twice in a day.
- **Ask by:** if a question is still open as its `Ask by` date nears, add a reminder.
- **Answered:** put the fact where it belongs, with its source, and move the row to `## Answered`.
- **Before you start:** read a topic's `questions.md` before you work on it.

## Reminders

Every deadline is one row in the `reminders.md` of the topic it belongs to: `/car/mazda-3/reminders.md` for the Mazda's inspection. A deadline that concerns every item of a collection goes in the collection's file, such as `/car/reminders.md` for a driver's licence. Nothing else schedules pings: the reminder jobs read every topic's `reminders.md`.

```
# <Topic>: reminders

## Active items
| ID | What | Recurrence | Deadline | Start | Status | Next ping | Last ping | Deliver to | Notes |
|----|------|------------|----------|-------|--------|-----------|-----------|------------|-------|

## Done / cancelled
| ID | What | Closed on | Outcome |
|----|------|-----------|---------|
```

- **Linking:** the page the deadline comes from names its reminder ID, and the reminder's `Notes` can link back to that page.
- **`Deliver to`:** the chat that gets the pings.
  - Leave it blank to use the topic's chat for reminders. That is the topic's row in the space README's "Reminders → chat" table, else the chat the channel map routes to the topic. Failing both, the same for its nearest parent folder, then the table's `/` row (the space's default). With no `/` row, it is the DM of the person who connected the space's bot.
  - Otherwise write a chat's label exactly as in the channel map or that table, or `Telegram DM`.
- **`Start`:** the deadline minus a lead time that depends on how often the thing happens. The person can override it.

  | Recurrence | Lead time |
  |---|---|
  | yearly or longer | 3 months |
  | about every 6 months | 6 weeks |
  | quarterly | 3 weeks |
  | monthly | 1 week |
  | weekly, or short notice | 1–2 days |
  | one-off, far ahead | judge by the effort needed |
- **Cadence:** after each ping, set `Next ping` to today plus a third of the time left. Make it at least 1 day, and never after the deadline. Once overdue, ping every 2 days, or daily if it recurs weekly or more often.
- **Every ping ends with a question:** done? booked? when should I ping you again? The person can answer from any chat: "ping me after the 10th", "booked for <date>", "done", "stop".
- **`Status`:** one of these four.
  - `pending`.
  - `booked`: no more nagging, one ping the day before.
  - `done`: move the row to Done / cancelled with its outcome, and log it in the topic's `log.md`. If it recurs, add the next occurrence as a new row.
  - `cancelled`: move the row to Done / cancelled.

**Which list a date belongs on:**
- **Something someone must do by a date:** a reminder.
- **An event to see coming** (an appointment, the wedding day, a trip): a key date.
- **When to ask a question:** `Ask by` in `questions.md`.
- **Any other date in a page** is history or a fact, and needs nothing more.

## Key dates

Key dates live in `_planning/README.md`, under `## Key dates ⭐`. Write one list item per date, with the date first: `- **Tue 2026-12-01**: what, where, who.` The app shows the next three weeks on Today, and the day brief opens with them.

## Plans

A chat remembers only its own conversation. The space is what every chat, the day brief and the app share, so a plan settled in one chat belongs in the space.

- **Write it once it is settled:** when a departure time, a train, a booking or who drives whom is agreed, write it in the same reply. Put it on the topic's page (the trip's README) and add its times to the key date, replacing their `_TBD_`: `- **Fri 2026-12-04**: leave home 17:45, Ligne R to Gare de Lyon, TGV 20:09 → 23:34.` Then say what you wrote.
- **Read it before you advise:** before advice that depends on where someone is or when they go, read the topic's page and the key dates as well as the calendar. A train's time is not when they leave home.
- **Once the time comes:** near or after a planned time, take it that the plan went ahead (they have left), unless they say otherwise.

## People

- **When someone is mentioned:** look for their page, by first name and nickname too.
- **If they have none:** create it from `people/_template.md`, with unknowns as `_TBD_`. Ask once for the key fields that are missing: full name, relationship, birthdate.
- **The index:** list them in `people/README.md`, in a table with the columns `| Person | Relationship to <owner> | Circle | File |`.
- **What goes on their page:** facts about the person. Projects they are part of keep their own facts and link to the person. The wedding's facts stay in `wedding/`, not on Nikki's page.

## Chats and privacy

- **The channel map:** the space README maps each chat to a folder in a table: `| Chat | Channel ID | Folder |`.
- **Where reminders go:** the space README's `## Reminders → chat` table, `| Folder | Send reminders to | Chat ID |`, sends a folder's reminders to a chat other than its own; its `/` row is the space's default, and a `Chat ID` of `Telegram DM` is the DM of the person who connected the bot. The app writes it: change it only when the person asks.
- **Where to write:** a message from a chat edits only the folder its row names, plus `people/`, which any chat may update. If a chat has no row, ask where it belongs, then add the row.
- **Who is in a group:** to find a group someone is in, or before you post in a group, call `channel_room` with `action: "list_members"`, your Telegram channel, and the group's channel ID from the map as `room_id`. It lists the group's admins and the people the bot knows, with the member count. When `complete` is false, it may have members the bot can't name: if the person you need isn't listed, say so and ask.
- **Privacy:** nothing moves between spaces without asking. Nothing leaves a private topic without asking either; its `_agent.md` says when a topic is private.

## Commits

osom-server commits and pushes the space. Don't run git yourself.
