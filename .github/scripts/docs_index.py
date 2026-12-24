"""Write the tables of docs/INDEX.md from the notes themselves (`make docs-index`).

Every pull request used to edit these tables by hand: open pull requests conflicted on them, and 68 of
the 106 dates were wrong. The title and the status now come from the header of each note, and the
release commit refreshes the file, so a pull request never touches it.
The text around the tables stays hand-written.
"""

from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
KIND = re.compile(r"^(ADR|Feature|Fix|Lesson|Convention)s?\s*[:—-]\s*")
LINK = re.compile(r"\[([^\]]+)\]\([^)]*\)")


def header(path):
    """(title, {field: value}) from the lines above the first `## ` of a note."""
    lines = path.read_text(encoding="utf-8").split("\n## ")[0].splitlines()
    title = KIND.sub("", next((line[2:].strip() for line in lines if line.startswith("# ")), ""))
    fields, name = {}, None
    for line in lines:
        text = re.sub(r"^[>\s-]+", "", line).replace("**", "").strip()
        start = re.match(r"([A-Z][a-z]+(?: [a-z]+)?):\s*(.*)", text)
        if start:
            name = start.group(1)
            fields[name] = start.group(2)
        elif name and text and not text.startswith("#"):
            fields[name] += " " + text  # a value wrapped on the next line
        else:
            name = None
    return title[:1].upper() + title[1:], fields


def status(value):
    """The first sentence, without its links: they are relative to the note, not to the index."""
    return re.split(r"\.(?:\s|$)", LINK.sub(r"\1", value))[0].strip()


def cell(text):
    return text.replace("|", "\\|")


def notes(docs, folder):
    return [(path.name, *header(path)) for path in sorted((docs / folder).glob("*.md"))]


def tables(docs):
    """{section heading: table}."""
    def link(folder, name):
        return f"./{folder}/{name}"
    decisions = [f"| {name[:10]} | [{cell(title)}]({link('decisions', name)}) | {cell(status(fields.get('Status', '')))} |"
                 for name, title, fields in notes(docs, "decisions")]
    plain = {}
    for heading, folder in (("Feature notes", "features"), ("Lessons", "lessons"), ("Conventions", "conventions")):
        rows = sorted(((title, name) for name, title, _ in notes(docs, folder)), key=lambda row: row[0].lower())
        plain[heading] = "\n".join(["| Note |", "|------|", *(f"| [{cell(title)}]({link(folder, name)}) |" for title, name in rows)])
    return {"Technical decisions (ADR)": "\n".join(["| Date | Decision | Status |", "|------|----------|--------|", *decisions]), **plain}


def render(index, docs):
    for heading, table in tables(docs).items():
        # The table of a section: the first run of `|` lines after its heading.
        index, count = re.subn(rf"(?ms)(^## {re.escape(heading)}\n(?:(?!^## |^\|).*?\n)*?)(?:^\|[^\n]*\n)+", lambda m: m.group(1) + table + "\n", index)
        if count != 1:
            raise SystemExit(f"docs/INDEX.md has no table under '## {heading}'")
    return index


def write(root=ROOT):
    path = root / "docs/INDEX.md"
    path.write_text(render(path.read_text(encoding="utf-8"), root / "docs"), encoding="utf-8")


if __name__ == "__main__":
    sys.exit(write())
