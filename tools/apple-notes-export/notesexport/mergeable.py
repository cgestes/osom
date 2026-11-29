"""Decode Apple Notes "mergeable data" (CRDT) blobs: tables and scan galleries.

MergableDataProto { 2: MergableDataObject { 3: Data {
    3: repeated Entry   4: repeated key_item (str)
    5: repeated type_item (str)   6: repeated uuid_item (bytes) } } }
Entry { 6: Dictionary  9: UnknownMsg  10: Note  13: Map(custom_map)  16: OrderedSet }
Map { 1: type (index into type_item)  3: repeated MapEntry { 1: key (index into key_item)  2: ObjectID } }
ObjectID { 2: uint (unsigned_integer_value)  4: string  6: object_index (index into entries) }
Dictionary { 1: repeated Element { 1: ObjectID key  2: ObjectID value } }
OrderedSet { 1: Ordering { 1: Array { 2: repeated Attachment { 1: index  2: uuid } }  2: Dictionary contents } }
"""

from __future__ import annotations

from .proto import Msg, gunzip


class _Data:
    def __init__(self, blob: bytes):
        d = Msg(gunzip(blob)).msg(2).msg(3)
        self.entries = d.msgs(3)
        self.keys = [v.decode("utf-8", "replace") for v in d.fields.get(4, [])]
        self.types = [v.decode("utf-8", "replace") for v in d.fields.get(5, [])]
        self.uuids = [bytes(v) for v in d.fields.get(6, [])]

    def entry(self, oid: Msg) -> Msg | None:
        i = oid.int(6, -1)
        return self.entries[i] if 0 <= i < len(self.entries) else None

    def target_uuid(self, oid: Msg) -> bytes | None:
        """ObjectID -> entry whose custom_map's first value indexes uuid_item."""
        ref = self.entry(oid)
        if ref is None or not ref.has(13):
            return None
        first = ref.msg(13).msgs(3)
        if not first:
            return None
        i = first[0].msg(2).int(2, -1)
        return self.uuids[i] if 0 <= i < len(self.uuids) else None


def table_cells(blob: bytes) -> list[list[Msg | None]] | None:
    """com.apple.notes.table ZMERGEABLEDATA1 -> rows of cell Note messages (or None if empty)."""
    d = _Data(blob)
    root = next((e for e in d.entries if e.has(13)
                 and _at(d.types, e.msg(13).int(1, -1)) == "com.apple.notes.ICTable"), None)
    if root is None:
        return None

    rows = cols = None
    cells = None
    direction_rtl = False
    for me in root.msg(13).msgs(3):
        key = _at(d.keys, me.int(1, -1))
        obj = d.entry(me.msg(2))
        if obj is None:
            continue
        if key == "crRows":
            rows = _locations(d, obj)
        elif key == "crColumns":
            cols = _locations(d, obj)
        elif key == "cellColumns":
            cells = obj
        elif key == "crTableColumnDirection":
            direction_rtl = _direction_rtl(d, obj)
    if rows is None or cols is None or cells is None:
        return None

    (row_idx, nrows), (col_idx, ncols) = rows, cols
    grid: list[list[Msg | None]] = [[None] * ncols for _ in range(nrows)]
    for col_el in cells.msg(6).msgs(1):
        c = col_idx.get(d.target_uuid(col_el.msg(1)))
        row_dict = d.entry(col_el.msg(2))
        if c is None or row_dict is None:
            continue
        for row_el in row_dict.msg(6).msgs(1):
            r = row_idx.get(d.target_uuid(row_el.msg(1)))
            cell = d.entry(row_el.msg(2))
            if r is None or cell is None or not cell.has(10):
                continue
            grid[r][c] = cell.msg(10)
    if direction_rtl:
        grid = [list(reversed(row)) for row in grid]
    return grid


def _locations(d: _Data, obj: Msg) -> tuple[dict[bytes, int], int]:
    ordering = obj.msg(16).msg(1)
    order = [a.bytes(2) for a in ordering.msg(1).msgs(2)]
    pos = {u: i for i, u in enumerate(order)}
    idx: dict[bytes, int] = dict(pos)
    for el in ordering.msg(2).msgs(1):
        k, v = d.target_uuid(el.msg(1)), d.target_uuid(el.msg(2))
        if k in pos and v is not None:
            idx[v] = pos[k]
    return idx, len(order)


def _direction_rtl(d: _Data, obj: Msg) -> bool:
    # A register holding the string "CRTableColumnDirectionRightToLeft".
    def strings(m: Msg, depth: int = 0):
        if depth > 4:
            return
        for vals in m.fields.values():
            for v in vals:
                if isinstance(v, bytes):
                    if b"RightToLeft" in v:
                        yield True
                    try:
                        yield from strings(Msg(v), depth + 1)
                    except ValueError:
                        pass
    return any(strings(obj))


def gallery_children(blob: bytes) -> list[str]:
    """com.apple.notes.gallery ZMERGEABLEDATA1 -> child attachment ZIDENTIFIERs, in page order."""
    d = _Data(blob)
    ordered: list[tuple[int, str]] = []
    plain: list[str] = []
    cur_uuid: str | None = None
    cur_order: int | None = None
    for e in d.entries:
        if e.has(13):
            entries = e.msg(13).msgs(3)
            if entries:
                s = entries[0].msg(2).str(4)
                if s:
                    cur_uuid = s
                    plain.append(s)
        if e.has(9):
            cur_order = e.msg(9).msg(1).int(2)
        if cur_uuid is not None and cur_order is not None:
            ordered.append((cur_order, cur_uuid))
            cur_uuid = cur_order = None
    ids = [u for _, u in sorted(ordered, key=lambda t: t[0])] if ordered else plain
    seen: set[str] = set()
    return [u for u in ids if not (u in seen or seen.add(u))]


def _at(items: list[str], i: int) -> str | None:
    return items[i] if 0 <= i < len(items) else None
