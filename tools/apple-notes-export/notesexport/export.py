"""Build the Markdown tree from a NoteStore and mirror it into the destination.

Layout:
    <dest>/INDEX.md                                   every note, by folder
    <dest>/<Folder>/<Subfolder>/<Note title>.md        one file per note
    <dest>/<Folder>/_attachments/<Note title>/<file>   that note's attachments
    <dest>/.apple-notes-export.json                   sync manifest (do not edit)
An account level (<dest>/<Account>/...) is added only if notes come from several accounts.
"""

from __future__ import annotations

import glob
import json
import os
import posixpath
import re
import sys
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path

from . import mergeable, render, sync
from .proto import gunzip
from .store import FOLDER_SMART, FOLDER_TRASH, Account, Folder, Note, NoteStore, col

ATTACHMENTS_DIR = "_attachments"
IMAGE_EXTS = {".jpg", ".jpeg", ".png", ".gif", ".heic", ".heif", ".tif", ".tiff", ".webp", ".bmp"}
DRAWING_UTIS = {"com.apple.paper", "com.apple.drawing", "com.apple.drawing.2"}
MASS_DELETE_MIN = 20
EPOCH0 = datetime.min.replace(tzinfo=timezone.utc)
EXT = re.compile(r"^\.[A-Za-z0-9]{1,5}$")


class ExportError(Exception):
    pass


@dataclass
class Stats:
    notes: int = 0
    attachments: int = 0
    locked: list[str] = field(default_factory=list)
    not_downloaded: list[str] = field(default_factory=list)
    missing_files: list[str] = field(default_factory=list)
    render_errors: list[str] = field(default_factory=list)


@dataclass
class Planned:
    note: Note
    account: Account | None
    folder_path: str      # display path, e.g. "Recipes/Desserts"
    rel: str              # "<dir>/<stem>.md"
    title: str
    doc: object = None    # decoded Note protobuf (render.Msg) or None


def _iso(dt: datetime | None) -> str:
    return dt.astimezone().isoformat(timespec="seconds") if dt else ""


def _q(s: str) -> str:
    return json.dumps(s, ensure_ascii=False)  # JSON strings are valid YAML scalars


def _link_dest(rel: str) -> str:
    return f"<{rel}>" if re.search(r"[\s()<>]", rel) else rel


def _md_text(s: str) -> str:
    return re.sub(r"([\[\]])", r"\\\1", s)


class Exporter:
    def __init__(self, store: NoteStore, exclude_folders: list[str]):
        self.store = store
        self.exclude = {f.casefold() for f in exclude_folders}
        self.stats = Stats()
        self.files: list[sync.OutFile] = []
        self.names = sync.NameAllocator()
        self.by_identifier: dict[str, Planned] = {}

    # -- planning ------------------------------------------------------------

    def plan(self) -> list[Planned]:
        accounts = self.store.accounts()
        folders = self.store.folders()
        notes = sorted(self.store.notes(), key=lambda n: (n.created or EPOCH0, n.pk))

        def chain(f: Folder) -> list[Folder]:
            out, seen = [], set()
            while f is not None and f.pk not in seen:
                seen.add(f.pk)
                out.append(f)
                f = folders.get(f.parent_pk) if f.parent_pk else None
            return list(reversed(out))

        candidates: list[tuple[Note, Account | None, list[Folder]]] = []
        for n in notes:
            if n.deleted:
                continue
            folder = folders.get(n.folder_pk) if n.folder_pk else None
            if folder is None:
                continue  # orphan rows are notes being deleted
            fchain = chain(folder)
            if any(f.folder_type in (FOLDER_TRASH, FOLDER_SMART) or f.deleted for f in fchain):
                continue
            if any(f.name.casefold() in self.exclude for f in fchain):
                continue
            account = accounts.get(fchain[0].account_pk)
            if account is None and len(accounts) == 1:  # old schemas without ZOWNER
                account = next(iter(accounts.values()))
            candidates.append((n, account, fchain))

        multi_account = len({a.pk if a else None for _, a, _ in candidates}) > 1
        self.names.reserve("INDEX.md")
        self.names.reserve(sync.MANIFEST)
        folder_dirs: dict[tuple, str] = {}

        def folder_dir(account: Account | None, fchain: list[Folder]) -> str:
            key = (account.pk if account else None, tuple(f.pk for f in fchain))
            if key not in folder_dirs:
                if fchain:
                    parent = folder_dir(account, fchain[:-1])
                    folder_dirs[key] = self.names.take(parent, sync.safe_name(fchain[-1].name))
                else:  # the account level, only materialised with several accounts
                    folder_dirs[key] = (self.names.take("", sync.safe_name(account.name if account else "Notes"))
                                        if multi_account else "")
            return folder_dirs[key]

        planned: list[Planned] = []
        for n, account, fchain in candidates:
            display_folder = "/".join(([account.name if account else "Notes"] if multi_account else [])
                                      + [f.name for f in fchain])
            if n.locked:
                self.stats.locked.append(f"{display_folder}/{n.stored_title or 'Untitled'}")
                continue
            if n.data is None:
                self.stats.not_downloaded.append(f"{display_folder}/{n.stored_title or 'Untitled'}")
                continue
            try:
                doc = render.note_from_blob(gunzip(n.data))
                title = render.title_of(render.plain_text(doc), n.stored_title or "Untitled")
            except Exception as exc:  # undecodable body: still export a stub, never drop the file
                self.stats.render_errors.append(f"{display_folder}/{n.stored_title}: {exc}")
                doc, title = None, n.stored_title or "Untitled"
            d = folder_dir(account, fchain)
            rel = self.names.take(d, sync.safe_name(title), ".md")
            p = Planned(n, account, display_folder, rel, title, doc)
            planned.append(p)
            self.by_identifier[n.identifier.upper()] = p
        return planned

    # -- rendering -----------------------------------------------------------

    def build(self) -> list[sync.OutFile]:
        planned = self.plan()
        for p in planned:
            ctx = _NoteContext(self, p)
            body = ""
            if p.doc is not None:
                try:
                    body = render.render_note(ctx, p.doc)
                except Exception as exc:  # fall back to the raw text rather than losing the note
                    self.stats.render_errors.append(f"{p.rel}: {exc}")
                    body = render.plain_text(p.doc).replace(render.OBJ, "").replace(render.SOFT_RETURN, "\n")
            else:
                body = "*(This note's content could not be decoded.)*"
            fm = ["---", f"title: {_q(p.title)}", f"folder: {_q(p.folder_path)}"]
            if p.note.created:
                fm.append(f"created: {_iso(p.note.created)}")
            if p.note.modified:
                fm.append(f"modified: {_iso(p.note.modified)}")
            if p.note.pinned:
                fm.append("pinned: true")
            fm += [f"apple_notes_id: {_q(p.note.identifier)}", "---", ""]
            self.files.append(sync.OutFile(p.rel, ("\n".join(fm) + body.strip() + "\n").encode()))
            self.stats.notes += 1
        self.files.append(sync.OutFile("INDEX.md", self._index(planned).encode()))
        return self.files

    def _index(self, planned: list[Planned]) -> str:
        lines = ["# Apple Notes", "", f"{len(planned)} notes, newest first in each folder.", ""]
        by_folder: dict[str, list[Planned]] = {}
        for p in planned:
            by_folder.setdefault(posixpath.dirname(p.rel), []).append(p)
        for d in sorted(by_folder, key=str.casefold):
            lines += [f"## {by_folder[d][0].folder_path}", ""]
            for p in sorted(by_folder[d], key=lambda p: (p.note.modified or EPOCH0), reverse=True):
                date = p.note.modified.astimezone().date().isoformat() if p.note.modified else ""
                lines.append(f"- [{_md_text(p.title)}]({_link_dest(p.rel)}) — {date}")
            lines.append("")
        if self.stats.locked:
            lines += ["## Locked notes (not exported)", ""] + [f"- {_md_text(t)}" for t in sorted(self.stats.locked)] + [""]
        return "\n".join(lines)


class _NoteContext:
    """Resolves attachments and note links for one note while it renders."""

    def __init__(self, ex: Exporter, p: Planned):
        self.ex, self.p, self.store = ex, p, ex.store
        d, base = posixpath.split(p.rel)
        self.note_dir = d
        self.att_dir = posixpath.join(d, ATTACHMENTS_DIR, base[:-3])
        self.copied: dict[Path, str] = {}

    # render.Context -------------------------------------------------------

    def note_link(self, uuid: str, text: str | None) -> str:
        target = self.ex.by_identifier.get(uuid.upper())
        if target is None:
            return text or "*(link to a note that was not exported)*"
        rel = posixpath.relpath(target.rel, self.note_dir or ".")
        return f"[{text or _md_text(target.title)}]({_link_dest(rel)})"

    def table(self, identifier: str):
        row = self.store.row_by_identifier(identifier)
        blob = col(row, "ZMERGEABLEDATA1") or col(row, "ZMERGEABLEDATA")
        if not blob:
            return None
        try:
            return mergeable.table_cells(blob)
        except Exception as exc:
            self.ex.stats.render_errors.append(f"{self.p.rel}: table {identifier}: {exc}")
            return None

    def attachment(self, identifier: str, uti: str) -> str:
        row = self.store.row_by_identifier(identifier)
        uti = uti or col(row, "ZTYPEUTI1") or col(row, "ZTYPEUTI") or ""
        if "com.apple.notes.inlinetextattachment" in uti:
            alt = col(row, "ZALTTEXT") or ""
            if uti.endswith(".link"):
                m = render.NOTE_URI.search(col(row, "ZTOKENCONTENTIDENTIFIER") or "")
                if m:
                    return self.note_link(m.group(1), _md_text(alt) if alt else None)
            return alt
        if row is None:
            return f"\n*(missing attachment: {uti})*\n"
        if uti == "public.url":
            url = col(row, "ZURLSTRING") or ""
            title = col(row, "ZTITLE") or url
            return f"\n[{_md_text(title)}]({_link_dest(url)})\n" if url else f"\n{_md_text(title)}\n"
        if uti == "com.apple.notes.gallery":
            return self._gallery(row)
        if uti in DRAWING_UTIS:
            return self._drawing(row)
        if uti == "com.apple.paper.doc.scan":
            return self._link(self._fallback_pdf(row), "Scan", uti)
        src = self._media(row) or self._fallback_pdf(row) or self._fallback_image(row)
        media = self.store.row_by_pk(col(row, "ZMEDIA"))
        name = col(media, "ZFILENAME") or col(row, "ZTITLE") or col(row, "ZFILENAME") or "attachment"
        return self._link(src, name, uti)

    # attachment kinds -------------------------------------------------------

    def _account(self) -> Account | None:
        return self.p.account

    def _media(self, row) -> Path | None:
        media = self.store.row_by_pk(col(row, "ZMEDIA"))
        mid = col(media, "ZIDENTIFIER")
        if not mid:
            return None
        fname = col(media, "ZFILENAME") or ""
        rels = []
        for gen_col in ("ZGENERATION1", "ZGENERATION"):
            gen = col(media, gen_col)
            if gen and fname:
                rels.append(f"Media/{mid}/{gen}/{fname}")
        if fname:
            rels.append(f"Media/{mid}/{fname}")
        return self.store.find_file(self._account(), rels, glob=f"Media/{_gesc(mid)}/**/*")

    def _fallback_pdf(self, row) -> Path | None:
        aid = col(row, "ZIDENTIFIER")
        gen = col(row, "ZFALLBACKPDFGENERATION")
        rels = ([f"FallbackPDFs/{aid}/{gen}/FallbackPDF.pdf"] if gen else []) + [
            f"FallbackPDFs/{aid}/FallbackPDF.pdf", f"FallbackPDFs/{aid}.pdf"]
        return self.store.find_file(self._account(), rels, glob=f"FallbackPDFs/{_gesc(aid)}/*/FallbackPDF.pdf")

    def _fallback_image(self, row) -> Path | None:
        aid = col(row, "ZIDENTIFIER")
        gen = col(row, "ZFALLBACKIMAGEGENERATION")
        rels = ([f"FallbackImages/{aid}/{gen}/FallbackImage.png", f"FallbackImages/{aid}/{gen}/FallbackImage.jpg"]
                if gen else []) + [f"FallbackImages/{aid}.{e}" for e in ("png", "jpg", "jpeg")]
        return self.store.find_file(self._account(), rels, glob=f"FallbackImages/{_gesc(aid)}/*/FallbackImage.*")

    def _drawing(self, row) -> str:
        out = self._link(self._fallback_image(row), "Drawing", "drawing")
        summary = col(row, "ZHANDWRITINGSUMMARY")
        if summary:
            out = out.rstrip("\n") + "\n> Handwriting: " + summary.strip().replace("\n", "\n> ") + "\n"
        return out

    def _gallery(self, row) -> str:
        blob = col(row, "ZMERGEABLEDATA1") or col(row, "ZMERGEABLEDATA")
        children = mergeable.gallery_children(blob) if blob else []
        links = []
        for i, cid in enumerate(children, 1):
            child = self.store.row_by_identifier(cid)
            if child is None:
                continue
            w, h = col(child, "ZSIZEWIDTH"), col(child, "ZSIZEHEIGHT")
            preview = None
            if w and h:  # the cropped/deskewed page, as Notes displays it
                preview = self.store.find_file(self._account(), [
                    f"Previews/{cid}-1-{int(w)}x{int(h)}-0.jpeg", f"Previews/{cid}-1-{w}x{h}-0.jpeg"])
            src = preview or self._media(child)
            links.append(self._link(src, f"Scan page {i}", "scan page").strip("\n"))
        if not links:
            pdf = self._fallback_pdf(row)
            if pdf:
                return self._link(pdf, "Scan", "scan")
            return "\n*(scanned document could not be found)*\n"
        return "\n" + "\n".join(links) + "\n"

    def _link(self, src: Path | None, name: str, what: str) -> str:
        if src is None:
            self.ex.stats.missing_files.append(f"{self.p.rel}: {name} ({what})")
            return f"\n*(attachment not found: {_md_text(name)})*\n"
        if src not in self.copied:
            stem, ext = os.path.splitext(name)
            if not EXT.match(ext):
                stem, ext = name, src.suffix
            rel = self.ex.names.take(self.att_dir, sync.safe_name(stem, "attachment", 60), ext.lower())
            self.ex.files.append(sync.OutFile(rel, src=src))
            self.ex.stats.attachments += 1
            self.copied[src] = rel
        rel = self.copied[src]
        link = posixpath.relpath(rel, self.note_dir or ".")
        label = _md_text(posixpath.basename(rel))
        bang = "!" if posixpath.splitext(rel)[1] in IMAGE_EXTS else ""
        return f"\n{bang}[{label}]({_link_dest(link)})\n"


def _gesc(s: str) -> str:
    return glob.escape(s)


def run(source: Path, dest: Path, exclude_folders: list[str], dry_run: bool = False,
        force: bool = False, verbose: bool = False) -> str:
    with NoteStore(source) as store:
        ex = Exporter(store, exclude_folders)
        files = ex.build()
        old = sync.load_manifest(dest)

        if not old and dest.exists() and any(n not in (".DS_Store",) for n in os.listdir(dest)) and not force:
            raise ExportError(f"{dest} is not empty and was not created by this tool; "
                              "use an empty folder, or --force to write into it anyway")
        gone = set(old) - {f.rel for f in files}
        if len(old) >= MASS_DELETE_MIN and len(gone) > len(old) / 2 and not force:
            raise ExportError(f"this run would delete {len(gone)} of {len(old)} exported files "
                              "(wrong account or Notes not synced?); re-run with --force if that is intended")

        st = sync.sync(dest, files, dry_run=dry_run)

    s = ex.stats
    if verbose:
        for label, items in (("write", st.written), ("copy", st.copied), ("delete", st.deleted)):
            for rel in items:
                print(f"  {label:6} {rel}", file=sys.stderr)
    lines = [
        f"{'[dry run] ' if dry_run else ''}{s.notes} notes, {s.attachments} attachments → {dest}",
        f"  {len(st.written)} written, {len(st.copied)} attachments copied, "
        f"{st.unchanged} unchanged, {len(st.deleted)} deleted",
    ]
    if s.locked:
        lines.append(f"  {len(s.locked)} locked notes skipped (listed in INDEX.md)")
    for label, items in (("not downloaded from iCloud (open them in Notes once)", s.not_downloaded),
                         ("attachment files not found", s.missing_files + st.missing_src),
                         ("notes with rendering problems (exported as plain text)", s.render_errors)):
        if items:
            lines.append(f"  {len(items)} {label}:")
            lines += [f"    - {i}" for i in items[:20]] + ([f"    … and {len(items) - 20} more"] if len(items) > 20 else [])
    return "\n".join(lines)
