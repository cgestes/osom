"""Build a synthetic Apple Notes container (NoteStore.sqlite + attachment files).

Same tables, columns and protobuf encodings the exporter reads, with made-up
notes: a real database is somebody's private notes. ZCREATIONDATE2 is left out
on purpose, to exercise the "column missing on this macOS version" path.
"""

from __future__ import annotations

import gzip
import sqlite3
from pathlib import Path

from notesexport.proto import encode

ENTITIES = ["ICAccount", "ICFolder", "ICNote", "ICAttachment", "ICMedia"]
T0 = 700000000.0  # a Core Data timestamp (2023-03-07)

SCHEMA = """
CREATE TABLE Z_PRIMARYKEY (Z_ENT INTEGER, Z_NAME TEXT, Z_SUPER INTEGER, Z_MAX INTEGER);
CREATE TABLE ZICCLOUDSYNCINGOBJECT (
    Z_PK INTEGER PRIMARY KEY, Z_ENT INTEGER,
    ZTITLE1 TEXT, ZTITLE2 TEXT, ZNAME TEXT, ZIDENTIFIER TEXT,
    ZALTTEXT TEXT, ZTOKENCONTENTIDENTIFIER TEXT, ZURLSTRING TEXT, ZTITLE TEXT,
    ZFOLDER INTEGER, ZFOLDERTYPE INTEGER, ZPARENT INTEGER, ZOWNER INTEGER,
    ZNOTE INTEGER, ZMEDIA INTEGER, ZMERGEABLEDATA1 BLOB, ZHANDWRITINGSUMMARY TEXT,
    ZFILENAME TEXT, ZTYPEUTI TEXT, ZTYPEUTI1 TEXT,
    ZCREATIONDATE REAL, ZMODIFICATIONDATE REAL,
    ZCREATIONDATE1 REAL, ZCREATIONDATE3 REAL, ZMODIFICATIONDATE1 REAL,
    ZISPASSWORDPROTECTED INTEGER, ZISPINNED INTEGER, ZMARKEDFORDELETION INTEGER,
    ZFALLBACKIMAGEGENERATION TEXT, ZFALLBACKPDFGENERATION TEXT, ZGENERATION1 TEXT,
    ZSIZEWIDTH INTEGER, ZSIZEHEIGHT INTEGER
);
CREATE TABLE ZICNOTEDATA (Z_PK INTEGER PRIMARY KEY, ZNOTE INTEGER, ZDATA BLOB);
"""

# paragraph styles
TITLE, HEADING, SUBHEADING, MONO = 0, 1, 2, 4
DOTTED, DASHED, NUMBERED, CHECKBOX = 100, 101, 102, 103


def R(text: str, **kw) -> dict:
    """One attribute run. kw: style, indent, checked, quote, bold, italic, underline,
    strike, baseline, link, emphasis, attachment=(identifier, uti)."""
    return {"text": text, **kw}


def note_proto(runs: list[dict]) -> bytes:
    """Runs -> Note message bytes (note_text=2, attribute_run=5)."""
    text = ""
    out_runs = []
    for r in runs:
        t = "￼" if "attachment" in r else r["text"]
        text += t
        ps = []
        if "style" in r:
            ps.append((1, r["style"]))
        if r.get("indent"):
            ps.append((4, r["indent"]))
        if "checked" in r:
            ps.append((5, encode((1, b"\x01" + t[:4].encode()), (2, 1 if r["checked"] else 0))))
        if r.get("quote"):
            ps.append((8, 1))
        fields: list[tuple[int, object]] = [(1, len(t.encode("utf-16-le")) // 2)]
        if ps:
            fields.append((2, encode(*ps)))
        weight = 3 if r.get("bold") and r.get("italic") else 1 if r.get("bold") else 2 if r.get("italic") else 0
        if weight:
            fields.append((5, weight))
        if r.get("underline"):
            fields.append((6, 1))
        if r.get("strike"):
            fields.append((7, 1))
        if r.get("baseline"):
            fields.append((8, r["baseline"]))
        if r.get("link"):
            fields.append((9, r["link"]))
        if "attachment" in r:
            ident, uti = r["attachment"]
            fields.append((12, encode((1, ident), (2, uti))))
        if r.get("emphasis"):
            fields.append((14, r["emphasis"]))
        out_runs.append(encode(*fields))
    return encode((2, text), *[(5, x) for x in out_runs])


def note_blob(runs: list[dict]) -> bytes:
    """NoteStoreProto { 2: Document { 2: version, 3: Note } }, gzipped."""
    return gzip.compress(encode((2, encode((2, 1), (3, note_proto(runs))))))


# --- mergeable data (tables, galleries) ------------------------------------

def _oid(index: int) -> bytes:
    return encode((6, index))


def table_blob(cells: list[list[str]]) -> bytes:
    """A com.apple.notes.table ZMERGEABLEDATA1 with the given cell texts."""
    nrows, ncols = len(cells), len(cells[0])
    keys = ["crRows", "crColumns", "cellColumns", "UUIDIndex"]
    types = ["com.apple.notes.ICTable", "com.apple.CRDT.NSUUID"]
    uuids = [bytes([0xA0 + i]) * 16 for i in range(nrows)] + [bytes([0xC0 + j]) * 16 for j in range(ncols)]
    entries: list[bytes] = [b""] * 4  # 0 root, 1 rows, 2 cols, 3 cellColumns

    def add(e: bytes) -> int:
        entries.append(e)
        return len(entries) - 1

    def uuid_ref(u: int) -> int:  # entry whose custom_map's first value is the uuid index
        return add(encode((13, encode((1, 1), (3, encode((1, keys.index("UUIDIndex")), (2, encode((2, u)))))))))

    row_refs = [uuid_ref(i) for i in range(nrows)]
    col_refs = [uuid_ref(nrows + j) for j in range(ncols)]

    def ordered(refs: list[int], first_uuid: int) -> bytes:
        array = encode(*[(2, encode((1, i), (2, uuids[first_uuid + i]))) for i in range(len(refs))])
        contents = encode(*[(1, encode((1, _oid(r)), (2, _oid(r)))) for r in refs])
        return encode((16, encode((1, encode((1, array), (2, contents))))))

    entries[1] = ordered(row_refs, 0)
    entries[2] = ordered(col_refs, nrows)
    col_dicts = []
    for j in range(ncols):
        cell_entries = [add(encode((10, note_proto([R(cells[i][j])])))) for i in range(nrows)]
        # store rows in reverse to prove placement comes from the ordering, not dict order
        els = [(1, encode((1, _oid(row_refs[i])), (2, _oid(cell_entries[i])))) for i in reversed(range(nrows))]
        col_dicts.append(add(encode((6, encode(*els)))))
    entries[3] = encode((6, encode(*[(1, encode((1, _oid(col_refs[j])), (2, _oid(col_dicts[j]))))
                                     for j in range(ncols)])))
    entries[0] = encode((13, encode((1, 0), *[(3, encode((1, keys.index(k)), (2, _oid(i))))
                                              for k, i in (("crRows", 1), ("crColumns", 2), ("cellColumns", 3))])))
    data = encode(*[(3, e) for e in entries], *[(4, k) for k in keys], *[(5, t) for t in types],
                  *[(6, u) for u in uuids])
    return gzip.compress(encode((2, encode((2, 1), (3, data)))))


def gallery_blob(children_with_order: list[tuple[str, int]]) -> bytes:
    entries = []
    for ident, order in children_with_order:
        entries.append(encode((13, encode((1, 0), (3, encode((1, 0), (2, encode((4, ident)))))))))
        entries.append(encode((9, encode((1, encode((1, 0), (2, order)))))))
    data = encode(*[(3, e) for e in entries], (4, "self"), (5, "com.apple.notes.ICGallery"))
    return gzip.compress(encode((2, encode((2, 1), (3, data)))))


# --- the store ---------------------------------------------------------------

class FakeNotes:
    def __init__(self, container: Path):
        self.root = container
        container.mkdir(parents=True, exist_ok=True)
        self.db = sqlite3.connect(container / "NoteStore.sqlite")
        self.db.executescript(SCHEMA)
        self.ent = {name: i + 1 for i, name in enumerate(ENTITIES)}
        self.db.executemany("INSERT INTO Z_PRIMARYKEY (Z_ENT, Z_NAME) VALUES (?, ?)",
                            [(i, n) for n, i in self.ent.items()])
        self.next_pk = 1

    def _insert(self, **cols) -> int:
        pk = self.next_pk
        self.next_pk += 1
        cols["Z_PK"] = pk
        names = ", ".join(cols)
        self.db.execute(f"INSERT INTO ZICCLOUDSYNCINGOBJECT ({names}) VALUES ({', '.join('?' * len(cols))})",
                        list(cols.values()))
        return pk

    def account(self, name: str = "iCloud", identifier: str = "ACCOUNT-1") -> int:
        return self._insert(Z_ENT=self.ent["ICAccount"], ZNAME=name, ZIDENTIFIER=identifier)

    def folder(self, name: str, account: int, parent: int | None = None, folder_type: int = 0,
               identifier: str | None = None) -> int:
        return self._insert(Z_ENT=self.ent["ICFolder"], ZTITLE2=name, ZOWNER=account, ZPARENT=parent,
                            ZFOLDERTYPE=folder_type, ZIDENTIFIER=identifier or f"FOLDER-{self.next_pk}")

    def note(self, folder: int, runs: list[dict], identifier: str | None = None, created: float = T0,
             modified: float | None = None, locked: bool = False, pinned: bool = False,
             title: str | None = None, data: bool = True) -> int:
        first = "".join(r.get("text", "") for r in runs).split("\n")[0]
        pk = self._insert(Z_ENT=self.ent["ICNote"], ZTITLE1=title or first, ZFOLDER=folder,
                          ZIDENTIFIER=identifier or f"NOTE-{self.next_pk}", ZCREATIONDATE3=created,
                          ZCREATIONDATE1=created, ZMODIFICATIONDATE1=modified or created,
                          ZISPASSWORDPROTECTED=1 if locked else 0, ZISPINNED=1 if pinned else 0)
        self.db.execute("INSERT INTO ZICNOTEDATA (ZNOTE, ZDATA) VALUES (?, ?)",
                        (pk, note_blob(runs) if data and not locked else None))
        return pk

    def edit_note(self, pk: int, runs: list[dict], modified: float) -> None:
        self.db.execute("UPDATE ZICNOTEDATA SET ZDATA = ? WHERE ZNOTE = ?", (note_blob(runs), pk))
        self.db.execute("UPDATE ZICCLOUDSYNCINGOBJECT SET ZMODIFICATIONDATE1 = ? WHERE Z_PK = ?", (modified, pk))

    def trash_note(self, pk: int) -> None:
        self.db.execute("UPDATE ZICCLOUDSYNCINGOBJECT SET ZMARKEDFORDELETION = 1 WHERE Z_PK = ?", (pk,))

    def attachment(self, identifier: str, uti: str, note: int | None = None, **cols) -> int:
        return self._insert(Z_ENT=self.ent["ICAttachment"], ZIDENTIFIER=identifier, ZTYPEUTI=uti, ZNOTE=note,
                            ZCREATIONDATE=T0, ZMODIFICATIONDATE=T0, **cols)

    def media(self, identifier: str, filename: str, content: bytes, account_identifier: str = "ACCOUNT-1",
              generation: str | None = None) -> int:
        d = self.root / "Accounts" / account_identifier / "Media" / identifier
        if generation:
            d = d / generation
        d.mkdir(parents=True, exist_ok=True)
        (d / filename).write_bytes(content)
        return self._insert(Z_ENT=self.ent["ICMedia"], ZIDENTIFIER=identifier, ZFILENAME=filename,
                            ZGENERATION1=generation)

    def file(self, rel: str, content: bytes, account_identifier: str = "ACCOUNT-1") -> Path:
        p = self.root / "Accounts" / account_identifier / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(content)
        return p

    def commit(self) -> None:
        self.db.commit()
