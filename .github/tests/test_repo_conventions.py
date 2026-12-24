"""Repository rules that used to live only as prose in CLAUDE.md, docs/CODING_RULES.md,
docs/conventions/testing.md and the /coherence command. Each test is the rule."""

import ast
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / ".github/scripts"))
import docs_index  # noqa: E402


def tracked(*patterns):
    """Tracked files only: worktrees and ignored folders under the checkout stay out."""
    out = subprocess.run(["git", "ls-files", "--", *patterns], cwd=ROOT, capture_output=True, text=True, check=True)
    return [line for line in out.stdout.splitlines() if line]


def module_level_test_functions(tree):
    """Names of `test_*` functions defined at module level, also under a module-level if/try/with."""
    names = []
    pending = list(tree.body)
    while pending:
        node = pending.pop()
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            if node.name.startswith("test_"):
                names.append(node.name)
        elif not isinstance(node, ast.ClassDef):
            for field in ("body", "orelse", "finalbody"):
                pending.extend(getattr(node, field, []))
            for handler in getattr(node, "handlers", []):
                pending.extend(handler.body)
    return sorted(names)


# A quoted word right after a column name is a type, not a value: `(amount 'REAL'`, `, amount 'REAL'`,
# `ADD [COLUMN] amount 'REAL'`. SQLite gives it the affinity of the bare word.
COLUMN_NAME_BEFORE_TYPE = re.compile(
    r"""(?:[(,]|\bADD(?:\s+COLUMN)?)\s*(?:\w+|"[^"]*"|`[^`]*`|\[[^\]]*\])\s*$""", re.I)


def strip_sql_noise(sql):
    """Drop string literals, block comments and line comments in one left-to-right scan.

    A dropped string or block comment becomes one space so the tokens around it stay apart.
    A quoted type declaration after a column name is kept, unquoted, between spaces.
    """
    out = []
    i, n = 0, len(sql)
    while i < n:
        if sql[i] == "'":
            declares_type = COLUMN_NAME_BEFORE_TYPE.search("".join(out[-200:])) is not None
            i += 1
            literal = []
            while i < n:
                if sql.startswith("''", i):
                    literal.append("'")
                    i += 2
                elif sql[i] == "'":
                    i += 1
                    break
                else:
                    literal.append(sql[i])
                    i += 1
            out.append(" " + "".join(literal) + " " if declares_type else " ")
        elif sql.startswith("/*", i):
            end = sql.find("*/", i + 2)
            i = n if end == -1 else end + 2
            out.append(" ")
        elif sql.startswith("--", i):
            end = sql.find("\n", i)
            i = n if end == -1 else end
        else:
            out.append(sql[i])
            i += 1
    return "".join(out)


def declares_float_type(sql):
    return re.search(r"\b(REAL|FLOAT|DOUBLE|NUMERIC|DECIMAL)\b", strip_sql_noise(sql), re.I) is not None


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

    def test_every_note_has_the_header_that_the_index_reads(self):
        # docs/INDEX.md itself may miss a note merged since the last release: no pull request edits it.
        for folder in ("features", "decisions", "conventions", "lessons"):
            for name, title, fields in docs_index.notes(ROOT / "docs", folder):
                with self.subTest(note=f"docs/{folder}/{name}"):
                    self.assertTrue(title, "start the note with a `# ` title")
                    if folder == "decisions":
                        self.assertTrue(docs_index.status(fields.get("Status", "")), "give the decision a `> Status:` line")
                        self.assertIn(name[:10], fields.get("Date", ""), "the file name and the `> Date:` line differ")

    def test_the_index_is_written_from_the_notes(self):
        index = (ROOT / "docs/INDEX.md").read_text(encoding="utf-8")
        fresh = docs_index.render(index, ROOT / "docs")
        notes = tracked("docs/features/*.md", "docs/decisions/*.md", "docs/conventions/*.md", "docs/lessons/*.md")
        self.assertEqual([n for n in notes if f"](./{n.removeprefix('docs/')})" not in fresh], [])
        self.assertEqual(docs_index.render(fresh, ROOT / "docs"), fresh)
        prose = [[line for line in text.splitlines() if not line.startswith("|")] for text in (index, fresh)]
        self.assertEqual(*prose)

    def test_the_index_reads_a_wrapped_status_without_its_links(self):
        with tempfile.TemporaryDirectory() as folder:
            note = Path(folder, "note.md")
            note.write_text("# ADR: a | b\n\n> Date: 2026-01-02\n> Status: Active, amended by [another\n"
                            "> decision](./x.md). More.\n\n## Context\n\nStatus: no\n", encoding="utf-8")
            title, fields = docs_index.header(note)
        self.assertEqual((title, fields["Date"], docs_index.status(fields["Status"])),
                         ("A | b", "2026-01-02", "Active, amended by another decision"))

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
        offenders = []
        for p in self.sidecar_tests():
            text = p.read_text(encoding="utf-8")
            if re.search(r"^\s*(import pytest|from pytest\b)", text, re.M) or module_level_test_functions(ast.parse(text)):
                offenders.append(str(p.relative_to(ROOT)))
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
            if declares_float_type((ROOT / name).read_text(encoding="utf-8")):
                offenders.append(name)
        self.assertEqual(offenders, [])


class RuleHelpersTest(unittest.TestCase):
    def test_module_level_test_functions_finds_nested_definitions(self):
        source = "\n".join([
            "def test_a(): pass",
            "async def test_b(): pass",
            "def helper(): pass",
            "if True:",
            "    def test_c(): pass",
            "else:",
            "    def test_d(): pass",
            "try:",
            "    pass",
            "except ImportError:",
            "    def test_e(): pass",
            "finally:",
            "    def test_f(): pass",
            "class Case:",
            "    def test_method(self): pass",
            "def outer():",
            "    def test_inner(): pass",
            'TEXT = "def test_in_string(): pass"',
        ])
        self.assertEqual(module_level_test_functions(ast.parse(source)),
                         ["test_a", "test_b", "test_c", "test_d", "test_e", "test_f"])

    def test_strip_sql_noise(self):
        cases = {
            "a REAL -- note\nb": "a REAL \nb",
            "x 'a -- b' y": "x   y",
            "x 'NUMERIC' y": "x   y",
            "x 'it''s DECIMAL' y": "x   y",
            "x /* FLOAT\nDECIMAL */ y": "x   y",
            "x /* a */ y -- b\nz": "x   y \nz",
            "x -- 'open\ny": "x \ny",
            "x 'open": "x  ",
            "x /* open": "x  ",
            "DEFAULT '--' REAL": "DEFAULT   REAL",
            "(a 'REAL', b)": "(a  REAL , b)",
            "VALUES ('REAL')": "VALUES ( )",
        }
        for sql, expected in cases.items():
            with self.subTest(sql=sql):
                self.assertEqual(strip_sql_noise(sql), expected)

    def test_float_type_guard_rejects_quoted_declarations_but_not_values(self):
        # SQLite accepts a quoted type name and gives it the same affinity as the bare one.
        cases = {
            "CREATE TABLE demo(amount 'REAL');": True,
            "CREATE TABLE demo(id INTEGER, amount 'NUMERIC(20,8)');": True,
            "CREATE TABLE demo(id INTEGER,\n  amount  'it''s DECIMAL' NOT NULL);": True,
            'CREATE TABLE demo("amount" \'REAL\');': True,
            "ALTER TABLE demo ADD COLUMN amount 'REAL';": True,
            "ALTER TABLE demo ADD amount 'FLOAT';": True,
            "CREATE TABLE demo(amount REAL);": True,
            "INSERT INTO labels VALUES ('decimal');": False,
            "INSERT INTO labels(a, b) VALUES ('x', 'decimal'), ('real', 'y');": False,
            "CREATE TABLE demo(amount TEXT DEFAULT 'real');": False,
            "CREATE TABLE demo(amount DEFAULT 'real');": False,
            "CREATE TABLE demo(kind TEXT CHECK (kind IN ('REAL', 'NUMERIC')));": False,
            "CREATE TABLE demo(kind TEXT CHECK (kind = 'DECIMAL'));": False,
            "CREATE TABLE demo(amount TEXT); -- 'REAL'": False,
        }
        for sql, expected in cases.items():
            with self.subTest(sql=sql):
                self.assertEqual(declares_float_type(sql), expected)


if __name__ == "__main__":
    unittest.main()
