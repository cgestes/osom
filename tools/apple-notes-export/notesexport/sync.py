"""Incrementally mirror a set of output files into a destination directory.

The destination is usually the Google Drive for Desktop folder, so we avoid
touching anything that did not change (every write becomes an upload) and we
only ever delete files that a previous run created (tracked in a manifest).
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import unicodedata
from dataclasses import dataclass, field
from pathlib import Path

MANIFEST = ".apple-notes-export.json"
MANIFEST_VERSION = 1


@dataclass
class OutFile:
    rel: str                    # POSIX path relative to the destination root
    data: bytes | None = None   # generated content (markdown, index...)
    src: Path | None = None     # or: a file to copy (attachment)


@dataclass
class SyncStats:
    written: list[str] = field(default_factory=list)
    copied: list[str] = field(default_factory=list)
    unchanged: int = 0
    deleted: list[str] = field(default_factory=list)
    missing_src: list[str] = field(default_factory=list)


def _sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def load_manifest(dest: Path) -> dict[str, dict]:
    try:
        doc = json.loads((dest / MANIFEST).read_text())
        if doc.get("version") == MANIFEST_VERSION:
            return doc.get("files", {})
    except (OSError, ValueError):
        pass
    return {}


def sync(dest: Path, files: list[OutFile], dry_run: bool = False) -> SyncStats:
    stats = SyncStats()
    old = load_manifest(dest)
    new: dict[str, dict] = {}

    for f in files:
        target = dest / f.rel
        prev = old.get(f.rel, {})
        if f.data is not None:
            entry = {"sha256": _sha(f.data)}
            if prev.get("sha256") == entry["sha256"] and target.is_file():
                stats.unchanged += 1
            else:
                stats.written.append(f.rel)
                if not dry_run:
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(f.data)
        else:
            assert f.src is not None
            try:
                st = f.src.stat()
            except OSError:
                stats.missing_src.append(f.rel)
                continue
            entry = {"src_size": st.st_size, "src_mtime_ns": st.st_mtime_ns}
            same_src = all(prev.get(k) == v for k, v in entry.items())
            if same_src and target.is_file() and target.stat().st_size == st.st_size:
                stats.unchanged += 1
            else:
                stats.copied.append(f.rel)
                if not dry_run:
                    target.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(f.src, target)
        new[f.rel] = entry

    for rel in sorted(set(old) - set(new)):
        target = dest / rel
        stats.deleted.append(rel)
        if not dry_run and target.is_file():
            target.unlink()
            _prune_empty_dirs(target.parent, dest)

    if not dry_run:
        dest.mkdir(parents=True, exist_ok=True)
        doc = {"version": MANIFEST_VERSION, "files": new}
        (dest / MANIFEST).write_text(json.dumps(doc, indent=0, sort_keys=True))
    return stats


def _prune_empty_dirs(d: Path, root: Path) -> None:
    root = root.resolve()
    d = d.resolve()
    while d != root and root in d.parents:
        try:
            names = [n for n in os.listdir(d) if n != ".DS_Store"]
            if names:
                return
            for n in os.listdir(d):
                (d / n).unlink()
            d.rmdir()
        except OSError:
            return
        d = d.parent


# --- path naming ----------------------------------------------------------

_BAD = re.compile(r'[\x00-\x1f\x7f/\\:*?"<>|]')


def safe_name(name: str, fallback: str = "Untitled", max_len: int = 80, max_bytes: int = 180) -> str:
    """Turn a note/folder title into a portable file name component.
    Capped in characters for readability and in UTF-8 bytes because file systems
    limit a name to 255 bytes (leaving room for " (2)" and an extension)."""
    name = unicodedata.normalize("NFC", name or "")
    name = _BAD.sub(" ", name)
    name = re.sub(r"\s+", " ", name).strip().strip(".")
    name = name[:max_len]
    while len(name.encode("utf-8")) > max_bytes:
        name = name[:-1]
    return name.rstrip(" .") or fallback


class NameAllocator:
    """Hand out unique paths, case- and normalization-insensitively
    (APFS and Google Drive both treat `Todo.md` and `todo.md` as clashing)."""

    def __init__(self) -> None:
        self._taken: set[str] = set()

    @staticmethod
    def _key(rel: str) -> str:
        return unicodedata.normalize("NFC", rel).casefold()

    def reserve(self, rel: str) -> None:
        self._taken.add(self._key(rel))

    def take(self, directory: str, stem: str, suffix: str = "") -> str:
        prefix = f"{directory}/" if directory else ""
        n = 1
        while True:
            cand = f"{prefix}{stem}{'' if n == 1 else f' ({n})'}{suffix}"
            if self._key(cand) not in self._taken:
                self._taken.add(self._key(cand))
                return cand
            n += 1
