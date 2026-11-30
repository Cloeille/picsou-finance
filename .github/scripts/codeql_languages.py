"""codeql.yml: which CodeQL languages a run analyses.

  codeql_languages.py   writes `matrix` (JSON list of {"language", "build-mode"}) to
                        $GITHUB_OUTPUT. $ALL is 'true' for push and schedule runs, and
                        for a pull request whose path filter did not run; $FILES is the
                        JSON list of the pull request's changed paths.

A pull request analyses only the languages its changed files can affect. Docs and
Markdown files affect none; changes to CodeQL itself or a file no rule names select
every language.
"""

import json
import os
import sys

LANGUAGES = ["rust", "javascript-typescript", "python", "actions"]
ALL_LANGUAGES_FILES = frozenset({
    ".github/workflows/codeql.yml",
    ".github/scripts/codeql_languages.py",
})
PREFIXES = {
    "backend-rs/scripts/": ["python"],
    "backend-rs/contract/": ["javascript-typescript"],
    "backend-rs/": ["rust"],
    "desktop/scripts/": ["python"],
    "desktop/ui/": ["javascript-typescript"],
    # desktop/src-tauri requires Linux WebKitGTK/GTK/AppIndicator dev packages and a
    # pre-created desktop/runtime/ folder for tauri-build, so CodeQL excludes it in codeql.yml.
    "desktop/src-tauri/": [],
    "frontend/": ["javascript-typescript"],
    ".design-sync/": ["javascript-typescript"],
    "services/": ["python"],
    "docker/": ["python"],
    "charts/": ["python"],
    ".github/": ["python", "actions"],
}
_PREFIX_RULES = sorted(PREFIXES.items(), key=lambda item: len(item[0]), reverse=True)


def languages(files):
    """The languages to analyse for these changed paths, or all of them when files is None."""
    if files is None:
        return list(LANGUAGES)
    selected = set()
    for path in files:
        if path.startswith("docs/") or path.endswith(".md"):
            continue
        if path in ALL_LANGUAGES_FILES:
            return list(LANGUAGES)
        for prefix, mapped in _PREFIX_RULES:
            if path.startswith(prefix):
                selected.update(mapped)
                break
        else:
            return list(LANGUAGES)
    return [language for language in LANGUAGES if language in selected]


def main():
    files = None if os.environ.get("ALL") == "true" else json.loads(os.environ.get("FILES") or "null")
    matrix = [{"language": language, "build-mode": "none"} for language in languages(files)]
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write(f"matrix={json.dumps(matrix)}\n")


if __name__ == "__main__":
    sys.exit(main())
