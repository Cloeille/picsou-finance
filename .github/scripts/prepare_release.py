"""Prepare the release commit: everything but the What's New texts, which a person writes.

  prepare_release.py [VERSION]            (`make prepare-release [VERSION=x.y.z]`)

VERSION defaults to the next patch of frontend/package.json. Moves the changelog fragments into a
dated section, writes the version into the frontend, desktop and backend manifests, refreshes the
tables of docs/INDEX.md, archives the current What's New entry and leaves a new one filled with
TODO, which `make test-repo` refuses. Prints the version. The tag and the publication stay with the maintainer (`make release`).
"""

from datetime import datetime, timezone
import json
from pathlib import Path
import re
import sys

import changelog
import desktop_release
import docs_index

ROOT = Path(__file__).resolve().parents[2]
TODO = "TODO"
LOCALES = ("fr", "en", "de", "es")
ENTRY = re.compile(r"(?ms)^export const LATEST_WHATS_NEW: WhatsNewRelease = \{\n(.*?)^\}\n")
ARCHIVE = "export const WHATS_NEW_ARCHIVE: readonly WhatsNewRelease[] = [\n"


def next_patch(current):
    match = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)", current)
    if not match:
        raise SystemExit(f"{current!r} has no next patch: give VERSION=x.y.z")
    major, minor, patch = match.groups()
    return f"{major}.{minor}.{int(patch) + 1}"


def archive_whats_new(latest, archive, version, date):
    """The two What's New files with the current entry archived and an empty one for `version`."""
    entry = ENTRY.search(latest)
    if not entry or archive.count(ARCHIVE) != 1:
        raise SystemExit("the What's New files no longer have the expected shape")
    body = entry.group(1)
    if TODO in body:
        raise SystemExit("the current What's New entry was never written")
    moved = "  {\n" + "".join(f"  {line}\n" for line in body.splitlines()) + "  },\n"
    empty = "".join([
        f"  version: '{version}',\n  date: '{date}',\n  summary: {{\n",
        *(f"    {locale}: '{TODO}',\n" for locale in LOCALES), "  },\n  highlights: {\n",
        *(f"    {locale}: ['{TODO}'],\n" for locale in LOCALES), "  },\n"])
    return (latest[:entry.start(1)] + empty + latest[entry.end(1):],
            archive.replace(ARCHIVE, ARCHIVE + moved))


def prepare(root, date, version=None):
    package = root / "frontend/package.json"
    text = package.read_text(encoding="utf-8")
    current = json.loads(text)["version"]
    version = version or next_patch(current)
    latest, archive = (root / f"frontend/src/lib/whats-new-{name}.ts" for name in ("latest", "archive"))
    # Compute everything that can refuse before the first write: a failure leaves the tree as it was.
    entries = archive_whats_new(latest.read_text(encoding="utf-8"), archive.read_text(encoding="utf-8"), version, date)
    try:
        notes, used = changelog.release(
            (root / "CHANGELOG.md").read_text(encoding="utf-8"), root / "changelog.d", version, date)
    except ValueError as error:
        raise SystemExit(str(error)) from None
    index = root / "docs/INDEX.md"
    tables = docs_index.render(index.read_text(encoding="utf-8"), root / "docs")
    desktop_release.stamp(version, root / "desktop/src-tauri", root / "backend-rs")
    package.write_text(text.replace(f'"version": "{current}"', f'"version": "{version}"', 1), encoding="utf-8")
    (root / "CHANGELOG.md").write_text(notes, encoding="utf-8")
    index.write_text(tables, encoding="utf-8")
    for path, content in zip((latest, archive), entries):
        path.write_text(content, encoding="utf-8")
    for fragment in used:
        fragment.unlink()
    return desktop_release.check_versions(version, root)


if __name__ == "__main__":
    if len(sys.argv) > 2:
        raise SystemExit(__doc__)
    today = datetime.now(timezone.utc).strftime("%Y-%m-%d")
    print(prepare(ROOT, today, next(iter(sys.argv[1:]), None) or None))
