"""Mirror Apple Notes into a folder of Markdown files + attachments.

Safe to re-run: only changed notes are rewritten, and notes deleted in Apple
Notes are removed from the folder (only files this tool created are touched).
"""

from __future__ import annotations

import argparse
import os
import sys
from pathlib import Path

from . import export

NOTES_CONTAINER = Path.home() / "Library/Group Containers/group.com.apple.notes"


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="apple-notes-export", description=__doc__,
                                formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("dest", help="output folder (created if missing)")
    p.add_argument("--exclude-folder", action="append", default=[], metavar="NAME",
                   help="skip a Notes folder (and its subfolders) by name; repeatable")
    p.add_argument("--source", default=str(NOTES_CONTAINER),
                   help="Notes data folder (default: %(default)s)")
    p.add_argument("--dry-run", action="store_true", help="show what would change, write nothing")
    p.add_argument("--force", action="store_true",
                   help="allow a run that would delete most of the exported files")
    p.add_argument("-v", "--verbose", action="store_true", help="list every file written/deleted")
    a = p.parse_args(argv)

    try:
        report = export.run(
            source=Path(a.source).expanduser(),
            dest=Path(a.dest).expanduser(),
            exclude_folders=a.exclude_folder,
            dry_run=a.dry_run,
            force=a.force,
            verbose=a.verbose,
        )
    except PermissionError as exc:
        print(f"error: {exc}\n\nmacOS blocks access to the Notes data. Grant Full Disk Access to the app\n"
              f"running this command (e.g. Terminal/iTerm): System Settings → Privacy & Security →\n"
              f"Full Disk Access. (Python in use: {os.path.realpath(sys.executable)})", file=sys.stderr)
        return 2
    except export.ExportError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 3
    print(report)
    return 0
