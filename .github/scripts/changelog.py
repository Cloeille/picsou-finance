"""CHANGELOG fragments: one file per change, assembled at release time.

Every pull request used to add its line under `## [Unreleased]` in CHANGELOG.md, at the same
spot, so each merge put the open pull requests in conflict. A fragment is a new file instead:

  changelog.d/<name>.<section>.md   one or more Markdown list items, `- ` first; <section> is
                                    added, changed, deprecated, removed, fixed or security

  changelog.py check                     every fragment has a known section and a list item
  changelog.py release VERSION DATE      moves the `[Unreleased]` entries and the fragments into
                                         a new `## [VERSION] — DATE` section, then deletes the
                                         fragments (`make changelog VERSION=x.y.z`)
"""

from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
SECTIONS = ["Added", "Changed", "Deprecated", "Removed", "Fixed", "Security"]
FRAGMENT = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*\.(" + "|".join(s.lower() for s in SECTIONS) + r")\.md")
UNRELEASED = "## [Unreleased]"
IGNORED = {"README.md", ".gitkeep"}


def fragments(folder):
    """(path, section, body) for every fragment, sorted by file name; errors as a list."""
    found, errors = [], []
    if not folder.is_dir():
        return found, errors
    for path in sorted(folder.iterdir()):
        if path.name in IGNORED:
            continue
        match = FRAGMENT.fullmatch(path.name)
        if not path.is_file() or not match:
            errors.append(f"{path.name}: name it <name>.<section>.md, section one of "
                          + ", ".join(s.lower() for s in SECTIONS))
            continue
        body = path.read_text(encoding="utf-8").strip("\n")
        if not body.startswith("- "):
            errors.append(f"{path.name}: write one or more list items, each starting with '- '")
            continue
        if re.search(r"(?m)^#", body):
            errors.append(f"{path.name}: no headings, the file name gives the section")
            continue
        found.append((path, match.group(1).capitalize(), body))
    return found, errors


def _sections(text):
    """The `### Name` subsections of a release section, in order, as {name: body}."""
    parts = re.split(r"(?m)^### (.+)$", text)
    sections = {}
    for name, body in zip(parts[1::2], parts[2::2]):
        body, name = body.strip("\n"), name.strip()
        if body:
            # A heading can repeat (two merges each added its own `### Fixed`): keep both.
            sections[name] = sections[name] + "\n" + body if name in sections else body
    return sections


def release(changelog, folder, version, date):
    """The new CHANGELOG text and the fragments it consumed."""
    if not re.fullmatch(r"\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?", version):
        raise ValueError(f"not a version: {version}")
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}", date):
        raise ValueError(f"not a date: {date}")
    if re.search(r"(?m)^## \[" + re.escape(version) + r"\]", changelog):
        raise ValueError(f"CHANGELOG.md already has a [{version}] section")
    found, errors = fragments(folder)
    if errors:
        raise ValueError("\n".join(errors))
    start = changelog.find(UNRELEASED)
    if start < 0:
        raise ValueError("CHANGELOG.md has no '## [Unreleased]' section")
    body_start = start + len(UNRELEASED)
    following = re.search(r"(?m)^## \[", changelog[body_start:])
    end = body_start + following.start() if following else len(changelog)
    unreleased = changelog[body_start:end]
    preamble = re.split(r"(?m)^### ", unreleased, maxsplit=1)[0].strip("\n")
    sections = _sections(unreleased)
    for _, section, body in found:
        sections[section] = (sections[section] + "\n" + body) if section in sections else body
    if not sections and not preamble:
        raise ValueError("nothing to release: [Unreleased] is empty and changelog.d has no fragment")
    order = [s for s in SECTIONS if s in sections] + [s for s in sections if s not in SECTIONS]
    out = [UNRELEASED, "", f"## [{version}] — {date}", ""]
    if preamble:
        out += [preamble, ""]
    for name in order:
        out += [f"### {name}", "", sections[name], ""]
    text = changelog[:start] + "\n".join(out) + "\n" + changelog[end:].lstrip("\n")
    return text, [path for path, _, _ in found]


def main(args):
    folder = ROOT / "changelog.d"
    if args == ["check"]:
        _, errors = fragments(folder)
        for error in errors:
            print(f"changelog.d/{error}", file=sys.stderr)
        sys.exit(1 if errors else 0)
    if len(args) == 3 and args[0] == "release":
        path = ROOT / "CHANGELOG.md"
        try:
            text, used = release(path.read_text(encoding="utf-8"), folder, args[1], args[2])
        except ValueError as error:
            sys.exit(str(error))
        path.write_text(text, encoding="utf-8")
        for fragment in used:
            fragment.unlink()
        print(f"CHANGELOG.md: [{args[1]}] — {args[2]}, {len(used)} fragment(s) moved in")
        return
    sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
