"""Run: python3 -m unittest discover -s tools/apple-notes-export/tests"""

from __future__ import annotations

import contextlib
import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from fixture import (CHECKBOX, DASHED, DOTTED, HEADING, MONO, NUMBERED, SUBHEADING, T0, TITLE,  # noqa: E402
                     FakeNotes, R, gallery_blob, table_blob)
from notesexport import export, sync  # noqa: E402
from notesexport.proto import Msg  # noqa: E402
from notesexport.render import Renderer, title_of  # noqa: E402
from fixture import note_proto  # noqa: E402

PNG = b"\x89PNG\r\n\x1a\n" + b"fake-image"


class NullCtx:
    def attachment(self, identifier, uti):
        return f"\n[ATT {identifier}]\n"

    def note_link(self, uuid, text):
        return f"[{text}](LINK {uuid})"

    def table(self, identifier):
        return None


def md(*runs) -> str:
    return Renderer(NullCtx()).render(Msg(note_proto(list(runs))))


class RenderTest(unittest.TestCase):
    def test_headings_and_code(self):
        self.assertEqual(md(
            R("My note\n", style=TITLE, bold=True),
            R("A heading\n", style=HEADING),
            R("A subheading\n", style=SUBHEADING),
            R("Body text.\n"),
            R("const x = 1;\nconst y = 2;\n", style=MONO),
            R("After the code."),
        ), "# My note\n## A heading\n### A subheading\nBody text.\n\n```\nconst x = 1;\nconst y = 2;\n```\nAfter the code.")

    def test_lists(self):
        self.assertEqual(md(
            R("First\n", style=DOTTED),
            R("Second\n", style=DOTTED),
            R("Nested\n", style=DOTTED, indent=1),
            R("Dashed\n", style=DASHED),
            R("One\n", style=NUMBERED),
            R("Two\n", style=NUMBERED),
            R("Done\n", style=CHECKBOX, checked=True),
            R("Not done", style=CHECKBOX, checked=False),
        ), "- First\n- Second\n\t- Nested\n- Dashed\n1. One\n2. Two\n- [x] Done\n- [ ] Not done")

    def test_numbering_survives_nested_items(self):
        self.assertEqual(md(
            R("One\n", style=NUMBERED),
            R("sub\n", style=DOTTED, indent=1),
            R("Two", style=NUMBERED),
        ), "1. One\n\t- sub\n2. Two")

    def test_inline_styles_and_links(self):
        self.assertEqual(md(
            R("plain "), R("bold", bold=True), R(" "), R("it", italic=True), R(" "),
            R("gone", strike=True), R(" "), R("u", underline=True), R(" x"), R("2", baseline=1), R(" "),
            R("site", link="https://example.com"), R(" "), R("hi", emphasis=2), R(" [x] #tag"),
        ), "plain **bold** *it* ~~gone~~ <u>u</u> x<sup>2</sup> [site](https://example.com) ==hi== \\[x\\] \\#tag")

    def test_bold_split_across_runs_is_merged(self):
        # same attributes in consecutive runs (Notes splits runs for fonts etc.) -> one span
        self.assertEqual(md(R("a"), R("bo", bold=True), R("ld", bold=True)), "a**bold**")

    def test_quote_then_normal(self):
        self.assertEqual(md(R("A quoted line.\n", quote=True), R("Back to normal.")),
                         "> A quoted line.\n\nBack to normal.")

    def test_utf16_offsets_with_emoji(self):
        # 🎉 is 2 UTF-16 units: run lengths must be counted in UTF-16, not code points
        self.assertEqual(md(R("🎉 party "), R("time", bold=True)), "🎉 party **time**")

    def test_soft_return_in_list(self):
        self.assertEqual(md(R("item\u2028continued", style=DOTTED)), "- item\n\tcontinued")

    def test_block_and_inline_attachments(self):
        self.assertEqual(md(R("see"), R("", attachment=("IMG", "public.jpeg")), R("after")),
                         "see\n[ATT IMG]\nafter")
        self.assertEqual(md(R("tag ", style=DOTTED),
                            R("", style=DOTTED, attachment=("H", "com.apple.notes.inlinetextattachment.hashtag"))),
                         "- tag \n[ATT H]")

    def test_paragraph_after_block_attachment_keeps_its_style(self):
        self.assertEqual(md(R("", attachment=("IMG", "public.jpeg")), R("Next\n", style=HEADING), R("text")),
                         "[ATT IMG]\n## Next\ntext")

    def test_blank_lines_collapsed_except_in_code(self):
        self.assertEqual(md(R("a\n\n\n\nb\n"), R("x\n\n\n\ny\n", style=MONO)), "a\n\nb\n\n```\nx\n\n\n\ny\n```")

    def test_title(self):
        self.assertEqual(title_of("\n  - Groceries \u2028list\nmore", "x"), "Groceries list")
        self.assertEqual(title_of("￼\n", "Stored"), "Stored")


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.src = Path(self.tmp.name) / "group.com.apple.notes"
        self.dest = Path(self.tmp.name) / "out"
        self.n = FakeNotes(self.src)
        self.addCleanup(self.n.db.close)
        self.acct = self.n.account()
        self.notes_folder = self.n.folder("Notes", self.acct, identifier="DefaultFolder-CloudKit")

    def export(self, **kw) -> str:
        self.n.commit()
        return export.run(self.src, self.dest, exclude_folders=kw.pop("exclude", []), **kw)

    def read(self, rel: str) -> str:
        return (self.dest / rel).read_text()

    def body(self, rel: str) -> str:
        return self.read(rel).split("---\n", 2)[2]

    def tree(self) -> set[str]:
        return {str(p.relative_to(self.dest)) for p in self.dest.rglob("*") if p.is_file()}


class ExportTest(Base):
    def test_layout_attachments_and_links(self):
        n = self.n
        recipes = n.folder("Recipes", self.acct)
        desserts = n.folder("Desserts", self.acct, parent=recipes)
        trash = n.folder("Recently Deleted", self.acct, folder_type=1)
        target = n.note(desserts, [R("Pancakes\n", style=TITLE), R("Flour, eggs.")], identifier="AAAA-1111")

        n.media("MEDIA-1", "IMG_0001.HEIC", PNG, generation="1_GEN")
        n.attachment("ATT-IMG", "public.heic", ZMEDIA=n.next_pk - 1)
        n.media("MEDIA-2", "invoice.pdf", b"%PDF-1.4 fake")
        n.attachment("ATT-PDF", "com.adobe.pdf", ZMEDIA=n.next_pk - 1)
        n.attachment("ATT-URL", "public.url", ZTITLE="Example", ZURLSTRING="https://example.com/a b")
        n.attachment("ATT-TAG", "com.apple.notes.inlinetextattachment.hashtag", ZALTTEXT="#food")
        n.attachment("ATT-LINK", "com.apple.notes.inlinetextattachment.link", ZALTTEXT="Pancakes",
                     ZTOKENCONTENTIDENTIFIER="applenotes:note/aaaa-1111?ownerIdentifier=x")
        n.attachment("ATT-TBL", "com.apple.notes.table", ZMERGEABLEDATA1=table_blob([["Item", "Qty"], ["Eggs", "2|3"]]))
        n.attachment("ATT-DRAW", "com.apple.paper", ZFALLBACKIMAGEGENERATION="G1", ZHANDWRITINGSUMMARY="buy milk")
        n.file("FallbackImages/ATT-DRAW/G1/FallbackImage.png", PNG)
        n.attachment("PAGE-1", "public.jpeg", ZSIZEWIDTH=100, ZSIZEHEIGHT=200)
        n.file("Previews/PAGE-1-1-100x200-0.jpeg", b"page1")
        n.media("MEDIA-P2", "raw.jpg", b"page2-raw")
        n.attachment("PAGE-2", "public.jpeg", ZMEDIA=n.next_pk - 1)
        n.attachment("ATT-SCAN", "com.apple.notes.gallery",
                     ZMERGEABLEDATA1=gallery_blob([("PAGE-2", 5), ("PAGE-1", 1)]))
        n.attachment("ATT-GONE", "public.png", ZMEDIA=None)

        n.note(recipes, [
            R("Shopping: list\n", style=TITLE),
            R("", attachment=("ATT-IMG", "public.heic")),
            R("", attachment=("ATT-PDF", "com.adobe.pdf")),
            R("", attachment=("ATT-URL", "public.url")),
            R("Tagged "), R("", attachment=("ATT-TAG", "com.apple.notes.inlinetextattachment.hashtag")),
            R(" see "), R("", attachment=("ATT-LINK", "com.apple.notes.inlinetextattachment.link")),
            R(" and "), R("this", link="applenotes:note/AAAA-1111"), R("\n"),
            R("", attachment=("ATT-TBL", "com.apple.notes.table")),
            R("", attachment=("ATT-DRAW", "com.apple.paper")),
            R("", attachment=("ATT-SCAN", "com.apple.notes.gallery")),
            R("", attachment=("ATT-GONE", "public.png")),
        ], pinned=True, created=T0 + 10)
        n.note(self.notes_folder, [R("Quick thought")])
        n.note(trash, [R("Deleted thing")])
        n.note(self.notes_folder, [R("")], locked=True, title="Bank codes")
        n.note(self.notes_folder, [R("Not synced")], data=False)

        report = self.export()

        self.assertEqual(self.tree(), {
            ".apple-notes-export.json", "INDEX.md",
            "Notes/Quick thought.md",
            "Recipes/Shopping list.md",
            "Recipes/_attachments/Shopping list/IMG_0001.heic",
            "Recipes/_attachments/Shopping list/invoice.pdf",
            "Recipes/_attachments/Shopping list/Drawing.png",
            "Recipes/_attachments/Shopping list/Scan page 1.jpeg",
            "Recipes/_attachments/Shopping list/Scan page 2.jpg",
            "Recipes/Desserts/Pancakes.md",
        })
        self.assertEqual((self.dest / "Recipes/_attachments/Shopping list/IMG_0001.heic").read_bytes(), PNG)
        # pages follow the gallery's own ordering; the cropped preview wins over the raw photo
        self.assertEqual((self.dest / "Recipes/_attachments/Shopping list/Scan page 1.jpeg").read_bytes(), b"page1")
        self.assertEqual((self.dest / "Recipes/_attachments/Shopping list/Scan page 2.jpg").read_bytes(), b"page2-raw")

        doc = self.read("Recipes/Shopping list.md")
        self.assertTrue(doc.startswith('---\ntitle: "Shopping: list"\nfolder: "Recipes"\ncreated: '))
        self.assertIn("pinned: true\n", doc)
        body = self.body("Recipes/Shopping list.md")
        for expected in [
            "# Shopping: list",
            "![IMG_0001.heic](<_attachments/Shopping list/IMG_0001.heic>)",
            "[invoice.pdf](<_attachments/Shopping list/invoice.pdf>)",
            "[Example](<https://example.com/a b>)",
            "Tagged #food see [Pancakes](Desserts/Pancakes.md) and [this](Desserts/Pancakes.md)",
            "| Item | Qty |\n| --- | --- |\n| Eggs | 2\\|3 |",
            "![Drawing.png](<_attachments/Shopping list/Drawing.png>)\n> Handwriting: buy milk",
            "![Scan page 1.jpeg](<_attachments/Shopping list/Scan page 1.jpeg>)\n"
            "![Scan page 2.jpg](<_attachments/Shopping list/Scan page 2.jpg>)",
            "*(attachment not found: attachment)*",
        ]:
            self.assertIn(expected, body)

        index = self.read("INDEX.md")
        self.assertIn("## Recipes/Desserts\n\n- [Pancakes](Recipes/Desserts/Pancakes.md)", index)
        self.assertIn("## Locked notes (not exported)\n\n- Notes/Bank codes", index)
        self.assertNotIn("Deleted thing", index)
        self.assertIn("1 locked notes skipped", report)
        self.assertIn("1 not downloaded from iCloud", report)
        self.assertIn("1 attachment files not found", report)

    def test_rerun_is_a_no_op(self):
        f = self.n.folder("Work", self.acct)
        self.n.media("M1", "photo.png", PNG)
        self.n.attachment("A1", "public.png", ZMEDIA=self.n.next_pk - 1)
        self.n.note(f, [R("Meeting\n"), R("", attachment=("A1", "public.png"))])
        self.export()
        before = {p: (self.dest / p).stat().st_mtime_ns for p in self.tree()}
        manifest = self.read(sync.MANIFEST)

        report = self.export()

        self.assertIn("0 written, 0 attachments copied, 3 unchanged, 0 deleted", report)
        self.assertEqual(manifest, self.read(sync.MANIFEST))
        after = {p: (self.dest / p).stat().st_mtime_ns for p in self.tree() if p != sync.MANIFEST}
        self.assertEqual({p: t for p, t in before.items() if p != sync.MANIFEST}, after)

    def test_edit_rename_and_delete(self):
        work = self.n.folder("Work", self.acct)
        keep = self.n.note(work, [R("Keep me")])
        edit = self.n.note(work, [R("Draft\nv1")])
        self.n.media("M1", "photo.png", PNG)
        self.n.attachment("A1", "public.png", ZMEDIA=self.n.next_pk - 1)
        gone = self.n.note(work, [R("Old\n"), R("", attachment=("A1", "public.png"))])
        self.export()
        keep_mtime = (self.dest / "Work/Keep me.md").stat().st_mtime_ns

        self.n.edit_note(edit, [R("Final\nv2")], modified=T0 + 100)  # title changed -> renamed
        self.n.trash_note(gone)
        with contextlib.redirect_stderr(io.StringIO()) as err:
            report = self.export(verbose=True)
        self.assertIn("delete Work/Old.md", err.getvalue())

        self.assertEqual(self.tree(), {".apple-notes-export.json", "INDEX.md", "Work/Keep me.md", "Work/Final.md"})
        self.assertEqual(self.body("Work/Final.md"), "Final\nv2\n")
        self.assertEqual((self.dest / "Work/Keep me.md").stat().st_mtime_ns, keep_mtime)
        self.assertFalse((self.dest / "Work/_attachments").exists())  # emptied dirs are pruned
        self.assertIn("2 written, 0 attachments copied, 1 unchanged, 3 deleted", report)
        self.assertIsNotNone(keep)

    def test_title_collisions_are_case_insensitive_and_stable(self):
        f = self.n.folder("F", self.acct)
        self.n.note(f, [R("Todo")], created=T0)
        self.n.note(f, [R("todo")], created=T0 + 1)
        self.n.note(f, [R("a/b: c?")], created=T0 + 2)
        self.export()
        self.assertEqual({p for p in self.tree() if p.startswith("F/")}, {"F/Todo.md", "F/todo (2).md", "F/a b c.md"})
        # a newer note with the same title never takes over the older one's path
        self.n.note(f, [R("TODO")], created=T0 + 3)
        self.export()
        self.assertIn("F/TODO (3).md", self.tree())
        self.assertEqual(self.body("F/Todo.md"), "Todo\n")

    def test_long_emoji_title_fits_file_system_limit(self):
        self.n.note(self.notes_folder, [R("🎉" * 120)])
        self.export()
        (name,) = [p for p in self.tree() if p.startswith("Notes/")]
        self.assertLessEqual(len(Path(name).name.encode()), 255)

    def test_exclude_folder(self):
        private = self.n.folder("Private", self.acct)
        sub = self.n.folder("Sub", self.acct, parent=private)
        self.n.note(sub, [R("secret")])
        self.n.note(self.notes_folder, [R("public")])
        self.export(exclude=["private"])
        self.assertEqual(self.tree(), {".apple-notes-export.json", "INDEX.md", "Notes/public.md"})

    def test_multiple_accounts_get_their_own_level(self):
        other = self.n.account("On My Mac", "LocalAccount")
        self.n.note(self.n.folder("Notes", other), [R("local")])
        self.n.note(self.notes_folder, [R("cloud")])
        self.export()
        self.assertTrue({"iCloud/Notes/cloud.md", "On My Mac/Notes/local.md"} <= self.tree())

    def test_refuses_foreign_folder_and_mass_delete(self):
        self.dest.mkdir()
        (self.dest / "mine.txt").write_text("hello")
        with self.assertRaises(export.ExportError):
            self.export()
        self.export(force=True)
        self.assertEqual((self.dest / "mine.txt").read_text(), "hello")

        f = self.n.folder("Lots", self.acct)
        pks = [self.n.note(f, [R(f"note {i}")]) for i in range(30)]
        self.export()
        for pk in pks:
            self.n.trash_note(pk)
        with self.assertRaises(export.ExportError):
            self.export()
        self.assertIn("note 0.md", os.listdir(self.dest / "Lots"))
        self.export(force=True)
        self.assertFalse((self.dest / "Lots").exists())
        self.assertEqual((self.dest / "mine.txt").read_text(), "hello")  # never touches unknown files

    def test_dry_run_writes_nothing(self):
        self.n.note(self.notes_folder, [R("x")])
        report = self.export(dry_run=True)
        self.assertFalse(self.dest.exists())
        self.assertIn("[dry run]", report)

    def test_manifest_is_valid_json(self):
        self.n.note(self.notes_folder, [R("x")])
        self.export()
        doc = json.loads(self.read(sync.MANIFEST))
        self.assertEqual(set(doc["files"]), {"INDEX.md", "Notes/x.md"})


if __name__ == "__main__":
    unittest.main()
