"""Repository rules that used to live only as prose in CLAUDE.md, docs/CODING_RULES.md,
docs/conventions/testing.md and the /coherence command. Each test is the rule."""

import ast
from pathlib import Path
import re
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[2]


def tracked(*patterns):
    """Tracked files only: worktrees and ignored folders under the checkout stay out."""
    out = subprocess.run(["git", "ls-files", "--", *patterns], cwd=ROOT, capture_output=True, text=True, check=True)
    return [line for line in out.stdout.splitlines() if line]


class AgentInstructionsTest(unittest.TestCase):
    def test_agents_md_is_the_same_file_as_claude_md(self):
        # One set of instructions for every agent: a copy would drift.
        agents = ROOT / "AGENTS.md"
        self.assertTrue(agents.is_symlink(), "AGENTS.md must be a symlink to CLAUDE.md")
        self.assertEqual(agents.resolve(), (ROOT / "CLAUDE.md").resolve())


class DocsTest(unittest.TestCase):
    LINK = re.compile(r"\]\(([^)\s]+)\)")

    def test_every_relative_markdown_link_resolves(self):
        broken = []
        for name in tracked("*.md"):
            if name == "CHANGELOG.md":
                continue  # released notes are history; their links may point at removed files
            text = (ROOT / name).read_text(encoding="utf-8")
            text = re.sub(r"```.*?```", "", text, flags=re.S)  # links inside code blocks are examples
            for target in self.LINK.findall(text):
                if re.match(r"^(https?:|mailto:|#)", target):
                    continue
                path = target.split("#")[0]
                if path and not (ROOT / name).parent.joinpath(path).exists():
                    broken.append(f"{name} -> {target}")
        self.assertEqual(broken, [])

    def test_the_index_lists_every_note_decision_convention_and_lesson(self):
        index = (ROOT / "docs/INDEX.md").read_text(encoding="utf-8")
        notes = tracked("docs/features/*.md", "docs/decisions/*.md", "docs/conventions/*.md", "docs/lessons/*.md")
        self.assertEqual([n for n in notes if n.removeprefix("docs/") not in index], [])

    def test_docs_are_written_in_english(self):
        # French UI strings may be quoted; a page written in French has ~20 % of these words.
        french = {"le", "les", "des", "est", "une", "pour", "avec", "dans", "sur", "pas", "qui", "que",
                  "du", "au", "aux", "ce", "cette", "sont", "vous", "nous"}
        for name in tracked("docs/*.md", "*.md"):
            text = (ROOT / name).read_text(encoding="utf-8")
            text = re.sub(r"```.*?```|`[^`]*`|\"[^\"\n]*\"|«[^»]*»", "", text, flags=re.S)
            words = re.findall(r"[a-zàâçéèêëîïôûùüÿœ']+", text.lower())
            if len(words) < 200:
                continue
            share = sum(w in french for w in words) / len(words)
            self.assertLess(share, 0.05, f"{name} reads as French ({share:.0%} French function words)")

    # Java file names left over from the backend rewritten in Rust (1.3.0). Decisions and briefs
    # are records of their time; a feature note describes the code as it is. Lower the budget
    # when you fix some; it may never go up.
    STALE_JAVA_BUDGET = 188

    def test_feature_notes_cite_no_more_java_files_than_before(self):
        java = re.compile(r"\b[A-Z][A-Za-z0-9_]*\.java\b")
        count = sum(len(java.findall((ROOT / n).read_text(encoding="utf-8"))) for n in tracked("docs/features/*.md"))
        self.assertLessEqual(count, self.STALE_JAVA_BUDGET, "a feature note names a Java file: name the Rust module")

    def test_instructions_and_conventions_cite_no_java_file(self):
        java = re.compile(r"\b[A-Z][A-Za-z0-9_]*\.java\b")
        files = tracked("CLAUDE.md", "CONTRIBUTING.md", "docs/ARCHITECTURE.md", "docs/conventions/*.md",
                        "frontend/CLAUDE.md", "backend-rs/README.md")
        self.assertEqual([n for n in files if java.search((ROOT / n).read_text(encoding="utf-8"))], [])


class SidecarTestLayoutTest(unittest.TestCase):
    """CI discovers each sidecar's tests with `python -m unittest discover` in its image."""

    def sidecar_tests(self):
        return [ROOT / n for n in tracked("services/*/test_*.py", "services/*/*/test_*.py")]

    def test_no_sidecar_keeps_a_tests_folder(self):
        self.assertEqual([n for n in tracked("services/*/tests/*")], [])

    def test_sidecar_tests_use_unittest_not_pytest(self):
        # unittest discover skips a bare module-level test function, so it would never run.
        offenders = [str(p.relative_to(ROOT)) for p in self.sidecar_tests()
                     if re.search(r"^\s*(import pytest|from pytest\b)|^(async )?def test_", p.read_text(encoding="utf-8"), re.M)]
        self.assertEqual(offenders, [])

    def test_only_live_scripts_edit_sys_path(self):
        # A test module runs from its folder; a live script with no TestCase may set its own path.
        offenders = []
        for path in self.sidecar_tests():
            text = path.read_text(encoding="utf-8")
            if "sys.path." not in text:
                continue
            tree = ast.parse(text)
            has_case = any(isinstance(node, ast.ClassDef) and any(
                (isinstance(b, ast.Attribute) and b.attr == "TestCase") or (isinstance(b, ast.Name) and b.id == "TestCase")
                for b in node.bases) for node in ast.walk(tree))
            if has_case:
                offenders.append(str(path.relative_to(ROOT)))
        self.assertEqual(offenders, [])


class SqliteMigrationTest(unittest.TestCase):
    def test_sqlite_migrations_store_numbers_as_text(self):
        # Money is exact: a PostgreSQL NUMERIC column is TEXT on SQLite. NUMERIC and DECIMAL get
        # numeric affinity there and round like a float.
        offenders = []
        for name in tracked("backend-rs/src/db/sqlite/migrations/*.sql"):
            sql = re.sub(r"--[^\n]*", "", (ROOT / name).read_text(encoding="utf-8"))
            if re.search(r"\b(REAL|FLOAT|DOUBLE|NUMERIC|DECIMAL)\b", sql, re.I):
                offenders.append(name)
        self.assertEqual(offenders, [])


if __name__ == "__main__":
    unittest.main()
