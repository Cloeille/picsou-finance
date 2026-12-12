"""Pull request rules that used to live only in prose (CLAUDE.md, CONTRIBUTING.md, CODING_RULES.md).

  gh api --paginate repos/R/pulls/N/files --jq '.[] | [.status, .filename, .previous_filename // ""] | @tsv' \\
    | TITLE="<pull request title>" CHANGED_FILES=<changed_files of the pull request> pr_rules.py

Fails when the pull request
- modifies, renames or deletes a migration (a database that applied it refuses the new checksum,
  or runs the renamed file a second time), or
- is a `feat` or `fix` that changes application code without a `changelog.d/` fragment.

The files API returns at most 3000 files, so a pull request that reaches that count fails: the
list is incomplete and neither rule can be checked.
"""

import os
import re
import sys

MIGRATION = re.compile(r"^backend-rs/(migrations|src/db/sqlite/migrations)/V[^/]+\.sql$")
APP_CODE = re.compile(r"^(frontend/src|backend-rs/src)/")
TEST = re.compile(r"\.(test|spec)\.|/tests?/|/__tests__/|/tests\.rs$|/testing/")
FRAGMENT = re.compile(r"^changelog\.d/(?!README\.md$)[^/]+\.md$")
NEEDS_FRAGMENT = re.compile(r"^(feat|fix)(\([^)]*\))?!?:")
FILES_API_LIMIT = 3000


def migration_edits(files):
    """Migrations the pull request touches other than by adding them. files: (status, path, previous path)."""
    return [path for status, path, previous in files
            if status != "added" and (MIGRATION.match(path) or MIGRATION.match(previous))]


def missing_fragment(title, files):
    if not NEEDS_FRAGMENT.match(title):
        return False
    touches_app = any(APP_CODE.match(p) and not TEST.search(p) for _, path, previous in files for p in (path, previous))
    has_fragment = any(FRAGMENT.match(path) for status, path, _ in files if status == "added")
    return touches_app and not has_fragment


def incomplete(files, changed_files):
    """True when the files API may have dropped files: it stops at 3000, however many pages are read."""
    return max(len(files), changed_files) >= FILES_API_LIMIT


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
    errors = []
    if incomplete(files, int(os.environ.get("CHANGED_FILES") or 0)):
        errors.append(f"the pull request has {FILES_API_LIMIT} files or more, more than the files API lists, "
                      "so the migration and changelog rules cannot be checked; split it (one concern per pull request)")
    errors += [f"{path}: a migration on main is never edited, renamed or deleted; add a new V<n> file "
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
