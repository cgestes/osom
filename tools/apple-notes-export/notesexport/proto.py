"""Minimal protobuf wire-format decoder (no schema, no dependencies).

Apple Notes stores note bodies and tables as gzipped protobuf blobs. We only
ever *read* them, and only a handful of fields matter, so a schema-less
decoder plus field-number lookups is enough.
"""

from __future__ import annotations

import gzip
import struct
import zlib
from typing import Iterator, Union

Value = Union[int, bytes]

VARINT, FIXED64, LEN, START_GROUP, END_GROUP, FIXED32 = 0, 1, 2, 3, 4, 5


class DecodeError(ValueError):
    pass


def _varint(buf: bytes, pos: int) -> tuple[int, int]:
    result = shift = 0
    while True:
        if pos >= len(buf):
            raise DecodeError("truncated varint")
        b = buf[pos]
        pos += 1
        result |= (b & 0x7F) << shift
        if not b & 0x80:
            return result, pos
        shift += 7
        if shift > 70:
            raise DecodeError("varint too long")


def iter_fields(buf: bytes) -> Iterator[tuple[int, int, Value]]:
    """Yield (field_number, wire_type, value) for every field in `buf`."""
    pos = 0
    end = len(buf)
    while pos < end:
        key, pos = _varint(buf, pos)
        field, wire = key >> 3, key & 7
        if wire == VARINT:
            value, pos = _varint(buf, pos)
        elif wire == FIXED64:
            value = int.from_bytes(buf[pos:pos + 8], "little")
            pos += 8
        elif wire == LEN:
            n, pos = _varint(buf, pos)
            if pos + n > end:
                raise DecodeError("truncated length-delimited field")
            value = bytes(buf[pos:pos + n])
            pos += n
        elif wire == FIXED32:
            value = int.from_bytes(buf[pos:pos + 4], "little")
            pos += 4
        elif wire in (START_GROUP, END_GROUP):
            continue  # deprecated groups: never used by Notes, skip the marker
        else:
            raise DecodeError(f"unknown wire type {wire}")
        if pos > end:
            raise DecodeError("truncated field")
        yield field, wire, value


class Msg:
    """A decoded message: field number -> list of raw values (repeated-safe)."""

    __slots__ = ("fields",)

    def __init__(self, buf: bytes = b""):
        self.fields: dict[int, list[Value]] = {}
        for field, _wire, value in iter_fields(buf):
            self.fields.setdefault(field, []).append(value)

    def has(self, n: int) -> bool:
        return n in self.fields

    def int(self, n: int, default: int = 0) -> int:
        v = self.fields.get(n)
        return v[-1] if v and isinstance(v[-1], int) else default

    def sint(self, n: int, default: int = 0) -> int:
        """Varint read as a signed int64 (two's complement, e.g. -1)."""
        v = self.int(n, default)
        return v - (1 << 64) if v >= 1 << 63 else v

    def double(self, n: int, default: float = 0.0) -> float:
        v = self.fields.get(n)
        return struct.unpack("<d", v[-1].to_bytes(8, "little"))[0] if v else default

    def bytes(self, n: int) -> bytes:
        v = self.fields.get(n)
        return v[-1] if v and isinstance(v[-1], bytes) else b""

    def str(self, n: int) -> str:
        return self.bytes(n).decode("utf-8", errors="replace")

    def msg(self, n: int) -> "Msg":
        return Msg(self.bytes(n))

    def msgs(self, n: int) -> list["Msg"]:
        return [Msg(v) for v in self.fields.get(n, []) if isinstance(v, bytes)]

    def ints(self, n: int) -> list[int]:
        """Repeated varint field, accepting both packed and unpacked encodings."""
        out: list[int] = []
        for v in self.fields.get(n, []):
            if isinstance(v, int):
                out.append(v)
            else:
                pos = 0
                while pos < len(v):
                    x, pos = _varint(v, pos)
                    out.append(x)
        return out

    def __repr__(self) -> str:  # debugging aid
        return f"Msg({ {k: v if len(v) > 1 else v[0] for k, v in self.fields.items()} })"


def gunzip(blob: bytes) -> bytes:
    """Notes blobs are gzip; tolerate raw zlib/deflate just in case."""
    if not blob:
        return b""
    try:
        return gzip.decompress(blob)
    except (OSError, EOFError):
        for wbits in (zlib.MAX_WBITS, -zlib.MAX_WBITS):
            try:
                return zlib.decompress(blob, wbits)
            except zlib.error:
                pass
        raise DecodeError("blob is neither gzip nor zlib")


# --- encoder (used only by tests to build synthetic NoteStore fixtures) -----

def _enc_varint(n: int) -> bytes:
    if n < 0:
        n += 1 << 64
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def encode(*fields: tuple[int, object]) -> bytes:
    """encode((1, 5), (2, b"..."), (3, "text"), (4, 1.5)) -> protobuf bytes."""
    out = bytearray()
    for n, v in fields:
        if isinstance(v, bool) or isinstance(v, int):
            out += _enc_varint(n << 3 | VARINT) + _enc_varint(int(v))
        elif isinstance(v, float):
            out += _enc_varint(n << 3 | FIXED64) + struct.pack("<d", v)
        else:
            data = v.encode() if isinstance(v, str) else bytes(v)
            out += _enc_varint(n << 3 | LEN) + _enc_varint(len(data)) + data
    return bytes(out)
