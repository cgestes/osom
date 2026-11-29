"""Read accounts, folders, notes and attachment rows from Apple Notes' NoteStore.sqlite.

Schema notes (Core Data, varies by macOS version):
- every object lives in ZICCLOUDSYNCINGOBJECT, its kind given by Z_ENT
  (looked up by entity name in Z_PRIMARYKEY);
- a note's body is a gzipped protobuf in ZICNOTEDATA.ZDATA (ZNOTE -> note Z_PK);
- files live under <container>/Accounts/<account ZIDENTIFIER>/{Media,FallbackImages,
  FallbackPDFs,Previews}/..., older versions directly under <container>/.
Columns that only exist on some versions are selected as NULL when absent.
"""

from __future__ import annotations

import shutil
import sqlite3
import tempfile
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path

CORE_DATA_EPOCH = 978307200  # 2001-01-01T00:00:00Z as a Unix timestamp

FOLDER_TRASH = 1
FOLDER_SMART = 3


def core_time(v: float | None) -> datetime | None:
    if v is None or v < 1:
        return None
    return datetime.fromtimestamp(v + CORE_DATA_EPOCH, tz=timezone.utc)


@dataclass
class Account:
    pk: int
    identifier: str
    name: str


@dataclass
class Folder:
    pk: int
    identifier: str
    name: str
    parent_pk: int | None
    account_pk: int | None
    folder_type: int
    deleted: bool

    @property
    def is_default(self) -> bool:
        return (self.identifier or "").startswith("DefaultFolder")


@dataclass
class Note:
    pk: int
    identifier: str
    stored_title: str
    folder_pk: int | None
    created: datetime | None
    modified: datetime | None
    locked: bool
    pinned: bool
    deleted: bool
    data: bytes | None  # gzipped protobuf, None if never downloaded from iCloud


class NoteStore:
    """Opens a private copy of NoteStore.sqlite (+ WAL, so recent edits are seen)."""

    def __init__(self, container: Path):
        self.container = container
        src = container / "NoteStore.sqlite"
        if not src.exists():
            # Path.exists() swallows EPERM; probe the folder so the TCC error surfaces.
            list(container.iterdir())
            raise FileNotFoundError(f"no NoteStore.sqlite in {container}")
        self._tmp = tempfile.TemporaryDirectory(prefix="apple-notes-export-")
        for suffix in ("", "-wal", "-shm"):
            f = container / f"NoteStore.sqlite{suffix}"
            if f.exists() or suffix == "":
                shutil.copyfile(f, Path(self._tmp.name) / f.name)
        self.db = sqlite3.connect(Path(self._tmp.name) / "NoteStore.sqlite")
        self.db.row_factory = sqlite3.Row
        self.cols = {r["name"].upper() for r in self.db.execute("PRAGMA table_info(ZICCLOUDSYNCINGOBJECT)")}
        self.ent = {r["Z_NAME"]: r["Z_ENT"] for r in self.db.execute("SELECT Z_ENT, Z_NAME FROM Z_PRIMARYKEY")}
        for name in ("ICAccount", "ICFolder", "ICNote"):
            if name not in self.ent:
                raise RuntimeError(f"unsupported NoteStore schema: no {name} entity")
        self._accounts: dict[int, Account] | None = None

    def close(self) -> None:
        self.db.close()
        self._tmp.cleanup()

    def __enter__(self) -> "NoteStore":
        return self

    def __exit__(self, *exc) -> None:
        self.close()

    def _c(self, col: str, table: str = "o") -> str:
        """`o.COL` if the column exists on this macOS version, else `NULL AS COL`."""
        return f"{table}.{col} AS {col}" if col in self.cols else f"NULL AS {col}"

    # -- objects -------------------------------------------------------------

    def accounts(self) -> dict[int, Account]:
        if self._accounts is None:
            rows = self.db.execute(
                "SELECT Z_PK, ZNAME, ZIDENTIFIER FROM ZICCLOUDSYNCINGOBJECT WHERE Z_ENT = ?",
                (self.ent["ICAccount"],))
            self._accounts = {r["Z_PK"]: Account(r["Z_PK"], r["ZIDENTIFIER"] or "", r["ZNAME"] or "Notes")
                              for r in rows}
        return self._accounts

    def folders(self) -> dict[int, Folder]:
        c = self._c
        rows = self.db.execute(
            f"SELECT o.Z_PK, o.ZTITLE2, o.ZIDENTIFIER, {c('ZPARENT')}, {c('ZOWNER')}, "
            f"{c('ZFOLDERTYPE')}, {c('ZMARKEDFORDELETION')} "
            "FROM ZICCLOUDSYNCINGOBJECT o WHERE o.Z_ENT = ? AND o.ZTITLE2 IS NOT NULL",
            (self.ent["ICFolder"],))
        return {r["Z_PK"]: Folder(r["Z_PK"], r["ZIDENTIFIER"] or "", r["ZTITLE2"], r["ZPARENT"], r["ZOWNER"],
                                  r["ZFOLDERTYPE"] or 0, bool(r["ZMARKEDFORDELETION"]))
                for r in rows}

    def notes(self) -> list[Note]:
        c = self._c
        rows = self.db.execute(
            f"SELECT o.Z_PK, o.ZIDENTIFIER, {c('ZTITLE1')}, {c('ZFOLDER')}, "
            f"{c('ZCREATIONDATE1')}, {c('ZCREATIONDATE2')}, {c('ZCREATIONDATE3')}, {c('ZMODIFICATIONDATE1')}, "
            f"{c('ZISPASSWORDPROTECTED')}, {c('ZISPINNED')}, {c('ZMARKEDFORDELETION')}, nd.ZDATA "
            "FROM ZICCLOUDSYNCINGOBJECT o LEFT JOIN ZICNOTEDATA nd ON nd.ZNOTE = o.Z_PK "
            "WHERE o.Z_ENT = ? ORDER BY o.Z_PK",
            (self.ent["ICNote"],))
        out = []
        for r in rows:
            created = r["ZCREATIONDATE3"] or r["ZCREATIONDATE2"] or r["ZCREATIONDATE1"]
            out.append(Note(
                pk=r["Z_PK"], identifier=(r["ZIDENTIFIER"] or f"PK-{r['Z_PK']}"),
                stored_title=r["ZTITLE1"] or "", folder_pk=r["ZFOLDER"],
                created=core_time(created), modified=core_time(r["ZMODIFICATIONDATE1"]),
                locked=bool(r["ZISPASSWORDPROTECTED"]), pinned=bool(r["ZISPINNED"]),
                deleted=bool(r["ZMARKEDFORDELETION"]), data=r["ZDATA"]))
        return out

    def row_by_identifier(self, identifier: str) -> sqlite3.Row | None:
        return self.db.execute("SELECT * FROM ZICCLOUDSYNCINGOBJECT WHERE ZIDENTIFIER = ? LIMIT 1",
                               (identifier,)).fetchone()

    def row_by_pk(self, pk: int | None) -> sqlite3.Row | None:
        if pk is None:
            return None
        return self.db.execute("SELECT * FROM ZICCLOUDSYNCINGOBJECT WHERE Z_PK = ?", (pk,)).fetchone()

    # -- files ---------------------------------------------------------------

    def find_file(self, account: Account | None, rels: list[str], glob: str | None = None) -> Path | None:
        """First existing candidate under the account folder, then the container root
        (pre-iCloud layout). `glob` is a last-resort pattern for unknown layouts."""
        bases = []
        if account and account.identifier:
            bases.append(self.container / "Accounts" / account.identifier)
        bases.append(self.container)
        for base in bases:
            for rel in rels:
                p = base / rel
                if p.is_file():
                    return p
        if glob:
            for base in bases:
                hits = sorted(p for p in base.glob(glob) if p.is_file())
                if hits:
                    return hits[-1]
        return None


def col(row: sqlite3.Row | None, name: str):
    """Column value, or None if the row is missing or this macOS version lacks the column."""
    if row is None:
        return None
    try:
        return row[name]
    except (IndexError, KeyError):
        return None
