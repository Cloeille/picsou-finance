"""Generate an unregistered employee savings connector in a new, standalone directory."""

import os
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent

# The registration steps use the slug as a Rust 2024 module name without
# raw identifiers. The slug "self" would also produce SidecarBank::Self.
RUST_KEYWORDS = frozenset("""
    abstract as async await become box break const continue crate do dyn else enum
    extern false final fn for gen if impl in let loop macro match mod move mut
    override priv pub ref return self static struct super trait true try type
    typeof unsafe unsized use virtual where while yield
""".split())


def generate(slug: str, destination: Path) -> Path:
    if not re.fullmatch(r"[a-z][a-z0-9]*(?:-[a-z][a-z0-9]*)*", slug) or len(slug) > 48:
        raise ValueError("Use lowercase words separated by hyphens, e.g. example-savings.")
    if slug in RUST_KEYWORDS:
        raise ValueError("This name is reserved in Rust. Add a word, e.g. self-savings.")
    title = slug.replace("-", " ").title()
    name = title.replace(" ", "")
    values = {
        "slug": slug,
        "type": name,
        "id": name[:1].lower() + name[1:],
        "key": slug.replace("-", "_"),
        "label": title,
        "env": slug.upper().replace("-", "_"),
    }
    # Keep the draft outside services/ and the registries. A new service there
    # would enter image discovery before the contributor has verified a bank.
    target = destination / slug
    drafts = {}
    for source in sorted(HERE.rglob("*.in")):
        path = source.relative_to(HERE).with_suffix("")
        drafts[path] = re.sub(
            r"@([a-z]+)@", lambda match: values[match[1]], source.read_text(encoding="utf-8")
        )
    target.mkdir(parents=True, exist_ok=False)
    for path, content in drafts.items():
        (target / path.parent).mkdir(exist_ok=True)
        (target / path).write_text(content, encoding="utf-8")
    return target


if __name__ == "__main__":
    try:
        folder = generate(os.environ.get("NAME", ""), Path("connector-starters"))
    except FileExistsError:
        sys.exit("A draft already exists. Choose another NAME to preserve your work.")
    except ValueError as exc:
        sys.exit(str(exc))
    print(f"Created {folder}. Start with {folder / 'README.md'}. No connector was registered.")
