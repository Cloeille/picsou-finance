"""Pull request rules that used to live only in prose (CLAUDE.md, CONTRIBUTING.md, CODING_RULES.md).

  gh api --paginate repos/R/pulls/N/files --jq '.[] | [.status, .filename, .previous_filename // ""] | @tsv' \\
    | TITLE="<pull request title>" pr_rules.py

Fails when the pull request
- modifies, renames or deletes a migration (a database that applied it refuses the new checksum,
  or runs the renamed file a second time), or
- is a `feat` or `fix` that changes application code without a `changelog.d/` fragment.
"""

import os
import re
import sys

MIGRATION = re.compile(r"^backend-rs/(migrations|src/db/sqlite/migrations)/V[^/]+\.sql$")
APP_CODE = re.compile(r"^(frontend/src|backend-rs/src)/")
TEST = re.compile(r"\.test\.|/tests?/|/__tests__/|/tests\.rs$|/testing/")
FRAGMENT = re.compile(r"^changelog\.d/(?!README\.md$)[^/]+\.md$")
NEEDS_FRAGMENT = re.compile(r"^(feat|fix)(\([^)]*\))?!?:")


def migration_edits(files):
    """Migrations the pull request touches other than by adding them. files: (status, path, previous path)."""
    return [path for status, path, previous in files
            if status != "added" and (MIGRATION.match(path) or MIGRATION.match(previous))]


def missing_fragment(title, files):
    if not NEEDS_FRAGMENT.match(title):
        return False
    touches_app = any(APP_CODE.match(path) and not TEST.search(path) for _, path, _ in files)
    has_fragment = any(FRAGMENT.match(path) for status, path, _ in files if status != "removed")
    return touches_app and not has_fragment


def parse(lines):
    files = []
    for line in lines:
        if line.strip():
            status, path, previous = (line.rstrip("\n").split("\t") + ["", ""])[:3]
            files.append((status, path, previous))
    return files


def main():
    files = parse(sys.stdin)
    title = os.environ.get("TITLE", "")
    errors = [f"{path}: a migration on main is never edited, renamed or deleted; add a new V<n> file "
              "(make new-migration NAME=...)" for path in migration_edits(files)]
    if missing_fragment(title, files):
        errors.append("a feat or fix pull request that changes frontend/src or backend-rs/src adds one "
                      "changelog.d/<number or slug>.<section>.md fragment (see changelog.d/README.md); "
                      "if the change is not user-visible, use another Conventional Commits type in the title "
                      "and push again")
    for error in errors:
        print(f"::error::{error}")
    sys.exit(1 if errors else 0)


if __name__ == "__main__":
    main()
