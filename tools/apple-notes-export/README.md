# apple-notes-export

Mirrors Apple Notes into a folder of Markdown files, attachments included, so it
can be uploaded to / synced with Google Drive. Runs on the Mac that has the
notes; plain `python3` (standard library only), nothing to install.

```sh
tools/apple-notes-export/apple-notes-export ~/Notes-export            # export / update
tools/apple-notes-export/apple-notes-export ~/Notes-export --dry-run  # preview changes
tools/apple-notes-export/apple-notes-export ~/Notes-export --exclude-folder Private
```

**Full Disk Access is required** (macOS protects the Notes data): System Settings →
Privacy & Security → Full Disk Access → enable your terminal app (Terminal, iTerm,
…), then restart it. Without it the tool stops with "Operation not permitted".

## Re-running (idempotent)

Run it as often as you like; each run makes the folder match Apple Notes:

- unchanged notes and attachments are **not rewritten** (content hashes and source
  file stats are kept in `.apple-notes-export.json` inside the folder), so a synced
  Drive folder only re-uploads what changed;
- edited notes are rewritten; renamed or moved notes move, and the old file is removed;
- notes deleted in Notes (or sitting in *Recently Deleted*) are removed;
- files the tool did not create are never touched.

Guards: it refuses to write into a non-empty folder it did not create, and refuses a
run that would delete more than half of the export (wrong database, iCloud not
synced…). `--force` overrides both.

## Output

```
INDEX.md                                    every note by folder, newest first, with links
<Folder>/<Subfolder>/<Note title>.md         one file per note
<Folder>/_attachments/<Note title>/<file>    that note's images, PDFs, scans, drawings…
.apple-notes-export.json                    sync state — keep it with the folder
```

An extra top level per account is added only if you have several accounts (e.g.
iCloud and *On My Mac*). Each note starts with YAML front matter (`title`, `folder`,
`created`, `modified`, `pinned`, `apple_notes_id`).

Converted: headings, bold/italic/strikethrough/underline, highlights, bulleted /
numbered / checklists (with nesting), quotes, monospaced blocks, links, links
between notes (relative Markdown links), hashtags, tables, images and other files,
URL cards, scanned documents (one image per page), drawings (with the handwriting
transcription when Notes has one).

Not exported: **locked notes** (encrypted; listed by title in `INDEX.md`), notes
never downloaded from iCloud (open them once in Notes), and text alignment.

## Google Drive

Uploading the folder through drive.google.com creates duplicates on every
re-upload. For updates to sync cleanly, export straight into the Google Drive for
Desktop folder, e.g.
`~/Library/CloudStorage/GoogleDrive-<you>/My Drive/Apple Notes`, or add the export
folder to Drive for Desktop's synced folders.

## How it works

Reads a private copy of `~/Library/Group Containers/group.com.apple.notes/NoteStore.sqlite`
(+ its WAL, so recent edits are included) — Notes' own database is never opened or
modified. Note bodies and tables are gzipped protobufs decoded by `notesexport/proto.py`;
the format knowledge comes from [obsidian-importer](https://github.com/obsidianmd/obsidian-importer)
and [apple_cloud_notes_parser](https://github.com/threeplanetssoftware/apple_cloud_notes_parser).

| module | role |
|---|---|
| `store.py` | SQLite queries; columns missing on a given macOS version read as NULL |
| `render.py` | note protobuf → Markdown |
| `mergeable.py` | tables and scan galleries (CRDT blobs) |
| `export.py` | folder layout, attachments, front matter, `INDEX.md`, safety guards |
| `sync.py` | incremental write/copy/delete against the manifest |

Tests build a synthetic NoteStore (`tests/fixture.py`); no real notes involved:

```sh
python3 -m unittest discover -s tools/apple-notes-export/tests
```
