"""Turn an Apple Notes `Note` protobuf (text + attribute runs) into Markdown.

Ported from obsidian-importer's convert-note.ts (MIT), simplified for plain
Markdown output: no HTML alignment blocks, and the title line is kept.

Note { 2: note_text  5: repeated AttributeRun }
AttributeRun { 1: length (UTF-16 units)  2: ParagraphStyle  5: font_weight  6: underlined
               7: strikethrough  8: superscript  9: link  12: AttachmentInfo  14: emphasis }
ParagraphStyle { 1: style_type (default -1)  4: indent  5: Checklist { 1: uuid  2: done }  8: block_quote }
AttachmentInfo { 1: identifier  2: type_uti }
"""

from __future__ import annotations

import re
from dataclasses import dataclass, replace
from typing import Protocol

from .proto import Msg

TITLE, HEADING, SUBHEADING, MONO = 0, 1, 2, 4
DOTTED, DASHED, NUMBERED, CHECKBOX = 100, 101, 102, 103
LIST_STYLES = (DOTTED, DASHED, NUMBERED, CHECKBOX)
HEADING_STYLES = (TITLE, HEADING, SUBHEADING)
BOLD, ITALIC, BOLD_ITALIC = 1, 2, 3

SOFT_RETURN = "\u2028"
OBJ = "￼"
FRAGMENT_SPLIT = re.compile(r"(^\s+|(?:\s+)?\n(?:\s+)?|\s+\Z)")
NOTE_URI = re.compile(r"applenotes:note/([-0-9a-fA-F]+)")
NON_SPACE = re.compile(r"\S")


class Context(Protocol):
    def attachment(self, identifier: str, uti: str) -> str: ...
    def note_link(self, uuid: str, text: str | None) -> str: ...
    def table(self, identifier: str) -> list[list[Msg | None]] | None: ...


@dataclass(frozen=True)
class Attr:
    style: int = -1
    indent: int = 0
    checklist: tuple[bytes, bool] | None = None
    quote: bool = False
    weight: int = 0
    underline: bool = False
    strike: bool = False
    baseline: int = 0
    link: str = ""
    emphasis: int = 0
    att_id: str = ""
    att_uti: str = ""

    @property
    def is_list(self) -> bool:
        return self.style in LIST_STYLES

    @property
    def is_block_attachment(self) -> bool:
        return bool(self.att_id) and "com.apple.notes.inlinetextattachment" not in self.att_uti


def _attr(run: Msg) -> Attr:
    ps = run.msg(2)
    cl = ps.msg(5) if ps.has(5) else None
    ai = run.msg(12) if run.has(12) else None
    return Attr(
        style=ps.sint(1, -1) if ps.has(1) else -1,
        indent=ps.int(4),
        checklist=(cl.bytes(1), cl.int(2) == 1) if cl else None,
        quote=ps.int(8) == 1,
        weight=run.int(5),
        underline=run.int(6) == 1,
        strike=run.int(7) == 1,
        baseline=run.sint(8),
        link=run.str(9),
        emphasis=run.int(14),
        att_id=ai.str(1) if ai else "",
        att_uti=ai.str(2) if ai else "",
    )


def note_from_blob(data: bytes) -> Msg:
    """ZICNOTEDATA.ZDATA (already gunzipped) -> Note message.
    Proper path is NoteStoreProto(2) -> Document(3) -> Note; tolerate a bare Document."""
    top = Msg(data)
    if top.fields.get(2) and isinstance(top.fields[2][0], bytes):
        doc = top.msg(2)
        if doc.has(3):
            return doc.msg(3)
    return top.msg(3)


def plain_text(note: Msg) -> str:
    return note.str(2)


def title_of(note_text: str, fallback: str) -> str:
    for line in note_text.split("\n"):
        line = re.sub(r"\s+", " ", line.replace(OBJ, "")).strip()
        if line:
            line = re.sub(r"^(?:[-+*]|\d+[.)])\s+", "", line) or line
            return line[:200].rstrip()
    return fallback


def _tokens(note: Msg) -> list[tuple[Attr, str]]:
    utf16 = note.str(2).encode("utf-16-le")
    runs = [(_attr(r), r.int(1)) for r in note.msgs(5)]
    tokens: list[tuple[Attr, str]] = []
    pos = 0
    i = 0
    while i < len(runs):
        attr = runs[i][0]
        chunk = bytearray()
        while True:  # merge consecutive runs with identical (rendered) attributes
            n = runs[i][1]
            chunk += utf16[pos:pos + 2 * n]
            pos += 2 * n
            i += 1
            if i >= len(runs) or runs[i][0] != attr:
                break
        text = chunk.decode("utf-16-le", errors="replace")
        for frag in FRAGMENT_SPLIT.split(text):
            if frag:
                tokens.append((attr, frag))
    if pos < len(utf16):  # text not covered by any run: keep it, unstyled
        rest = utf16[pos:].decode("utf-16-le", errors="replace")
        tokens += [(Attr(), f) for f in FRAGMENT_SPLIT.split(rest) if f]
    return tokens


def _drop_heading_bold(tokens: list[tuple[Attr, str]]) -> list[tuple[Attr, str]]:
    """Headings are bold already; `# **Title**` is noise."""
    out = list(tokens)
    start = 0
    for end in range(len(out) + 1):
        if end < len(out) and "\n" not in out[end][1]:
            continue
        content = [(a, f) for a, f in out[start:end] if NON_SPACE.search(f)]
        if (content and content[0][0].style in HEADING_STYLES
                and all(SOFT_RETURN not in f for _, f in content)
                and all(a.weight in (BOLD, BOLD_ITALIC) for a, _ in content)):
            for k in range(start, end):
                a, f = out[k]
                if a.weight in (BOLD, BOLD_ITALIC):
                    out[k] = (replace(a, weight=ITALIC if a.weight == BOLD_ITALIC else 0), f)
        start = end + 1
    return out


def _collapse_blank_lines(s: str) -> str:
    """At most one blank line in a row, except inside ``` code blocks."""
    parts = re.split(r"(\n```\n.*?\n```\n)", s, flags=re.S)
    return "".join(p if i % 2 else re.sub(r"\n{3,}", "\n\n", p) for i, p in enumerate(parts))


def _dest(url: str) -> str:
    return f"<{url}>" if re.search(r"[\s()<>]", url) else url


class Renderer:
    def __init__(self, ctx: Context):
        self.ctx = ctx
        self.mode: str | None = None   # None | "code" | "list"
        self.numbers: dict[int, int] = {}

    def render(self, note: Msg, table: bool = False) -> str:
        tokens = _drop_heading_bold(_tokens(note))
        out = ""
        in_quote = False
        for j, (attr, frag) in enumerate(tokens):
            # a block attachment (image, table...) is rendered on lines of its own
            at_line_start = j == 0 or "\n" in tokens[j - 1][1] or tokens[j - 1][0].is_block_attachment
            line_start = len(out)
            ends_quote = False
            if at_line_start and NON_SPACE.search(frag):
                ends_quote = in_quote and not attr.quote and not out.endswith("\n\n")
                in_quote = attr.quote

            out += self._mode(attr)
            if SOFT_RETURN in frag:
                frag = self._soft_returns(attr, frag, out)

            if attr.att_id and OBJ in frag:
                s = self._attachment(attr)
                out += self._paragraph(attr, s) if at_line_start and not attr.is_block_attachment else s
            elif not NON_SPACE.search(frag) or self.mode == "code":
                out += frag
            elif attr.baseline or attr.underline:
                out += self._paragraph(attr, self._html(attr, frag)) if at_line_start else self._html(attr, frag)
            else:
                s = self._md(attr, frag)
                out += self._paragraph(attr, s) if at_line_start else s

            if ends_quote and out[line_start:line_start + 1] != "\n":
                out = out[:line_start] + "\n" + out[line_start:]

        if self.mode is not None:
            out += self._mode(Attr(style=-2))
        out = _collapse_blank_lines(out).strip()
        if table:
            out = re.sub(r" *\n", "<br>", out).replace("|", "\\|")
        return out

    # -- multi-run blocks ----------------------------------------------------

    def _mode(self, attr: Attr) -> str:
        prefix = ""
        if self.mode == "list":
            if (attr.indent == 0 and not attr.is_list) or attr.is_block_attachment:
                self.mode = None
        elif self.mode == "code":
            if attr.style != MONO:
                self.mode = None
                prefix += "```\n"
        if self.mode is None:
            if attr.style == MONO:
                self.mode = "code"
                prefix += "\n```\n"
            elif attr.is_list:
                self.mode = "list"
                if attr.indent:  # Notes allows a list that starts indented
                    prefix += "\n- &nbsp;\n"
        return prefix

    def _soft_returns(self, attr: Attr, frag: str, out: str) -> str:
        nl = "\n"
        if self.mode != "code" and attr.is_list:
            nl += "\t" * (attr.indent + 1)
        on_line = bool(NON_SPACE.search(out[out.rfind("\n") + 1:]))
        res = []
        for ch in frag:
            if ch == SOFT_RETURN:
                res.append(nl if on_line else "\n")
                on_line = False
            else:
                res.append(ch)
                on_line = False if ch == "\n" else (on_line or not ch.isspace())
        return "".join(res)

    # -- inline formatting ---------------------------------------------------

    def _link(self, attr: Attr, text: str) -> str:
        m = NOTE_URI.search(attr.link)
        if m:
            return self.ctx.note_link(m.group(1), text)
        return f"[{text}]({_dest(attr.link)})"

    def _md(self, attr: Attr, frag: str) -> str:
        s = re.sub(r"([\[\]])", r"\\\1", frag)
        s = re.sub(r"(^|\s)#(?=[\w/-]*[A-Za-z_/-])", r"\1\\#", s)
        if attr.weight == BOLD:
            s = f"**{s}**"
        elif attr.weight == ITALIC:
            s = f"*{s}*"
        elif attr.weight == BOLD_ITALIC:
            s = f"***{s}***"
        if attr.strike:
            s = f"~~{s}~~"
        if attr.link and attr.link != frag:
            s = self._link(attr, s)
        return f"=={s}==" if attr.emphasis else s

    def _html(self, attr: Attr, frag: str) -> str:
        s = frag
        if attr.strike:
            s = f"<s>{s}</s>"
        if attr.underline:
            s = f"<u>{s}</u>"
        if attr.baseline > 0:
            s = f"<sup>{s}</sup>"
        elif attr.baseline < 0:
            s = f"<sub>{s}</sub>"
        if attr.weight == BOLD:
            s = f"<b>{s}</b>"
        elif attr.weight == ITALIC:
            s = f"<i>{s}</i>"
        elif attr.weight == BOLD_ITALIC:
            s = f"<b><i>{s}</i></b>"
        if attr.link:
            s = self._link(attr, s) if NOTE_URI.search(attr.link) else f'<a href="{attr.link}">{s}</a>'
        return f"=={s}==" if attr.emphasis else s

    def _paragraph(self, attr: Attr, s: str) -> str:
        indent = "\t" * attr.indent
        prelude = "> " if attr.quote else ""
        if attr.style == NUMBERED:
            n = self.numbers.get(attr.indent, 0) + 1
            self.numbers = {k: v for k, v in self.numbers.items() if k < attr.indent}
            self.numbers[attr.indent] = n
        elif attr.is_list:
            self.numbers = {k: v for k, v in self.numbers.items() if k < attr.indent}
        elif self.mode != "list":
            self.numbers = {}

        if attr.style == TITLE:
            return f"{prelude}# {s}"
        if attr.style == HEADING:
            return f"{prelude}## {s}"
        if attr.style == SUBHEADING:
            return f"{prelude}### {s}"
        if attr.style in (DOTTED, DASHED):
            return f"{prelude}{indent}- {s}"
        if attr.style == NUMBERED:
            return f"{prelude}{indent}{self.numbers[attr.indent]}. {s}"
        if attr.style == CHECKBOX:
            box = "[x]" if attr.checklist and attr.checklist[1] else "[ ]"
            return f"{prelude}{indent}- {box} {s}"
        if self.mode == "list":
            prelude += indent
        return f"{prelude}{s}"

    # -- attachments ---------------------------------------------------------

    def _attachment(self, attr: Attr) -> str:
        if attr.att_uti == "com.apple.notes.table":
            grid = self.ctx.table(attr.att_id)
            return render_table(self.ctx, grid) if grid else "\n*(table could not be decoded)*\n"
        return self.ctx.attachment(attr.att_id, attr.att_uti)


def render_table(ctx: Context, grid: list[list[Msg | None]]) -> str:
    if not grid or not grid[0]:
        return ""
    rows = [[Renderer(ctx).render(cell, table=True) if cell is not None else "" for cell in row] for row in grid]
    lines = ["| " + " | ".join(r) + " |" for r in rows]
    lines.insert(1, "|" + " --- |" * len(rows[0]))
    return "\n\n" + "\n".join(lines) + "\n\n"


def render_note(ctx: Context, note: Msg) -> str:
    return Renderer(ctx).render(note)
