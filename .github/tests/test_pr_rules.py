"""Migrations on main stay untouched, and a feat or fix changing application code ships a fragment."""

import importlib.util
from pathlib import Path
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / ".github/scripts/pr_rules.py"
_spec = importlib.util.spec_from_file_location("pr_rules", SCRIPT)
pr_rules = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(pr_rules)

PG = "backend-rs/migrations/V164__x.sql"
SQLITE = "backend-rs/src/db/sqlite/migrations/V40__x.sql"


def run(title, tsv):
    return subprocess.run([sys.executable, str(SCRIPT)], input=tsv, capture_output=True, text=True,
                          env={"TITLE": title})


class MigrationTest(unittest.TestCase):
    def test_only_added_migrations_pass(self):
        files = [("added", PG, ""), ("added", SQLITE, ""), ("modified", "backend-rs/src/db/schema.tsv", "")]
        self.assertEqual(pr_rules.migration_edits(files), [])

    def test_modified_removed_and_renamed_migrations_fail(self):
        files = [("modified", PG, ""), ("removed", SQLITE, ""),
                 ("renamed", "backend-rs/migrations/V165__x.sql", PG),
                 ("modified", "backend-rs/src/db/sqlite/migrations/README.md", "")]
        self.assertEqual(pr_rules.migration_edits(files),
                         [PG, SQLITE, "backend-rs/migrations/V165__x.sql"])


class FragmentTest(unittest.TestCase):
    CODE = ("modified", "frontend/src/pages/budget/CategorizeTab.tsx", "")
    FRAGMENT = ("added", "changelog.d/1025.fixed.md", "")

    def test_feat_and_fix_need_a_fragment(self):
        for title in ("fix(budget): wrap long rule badges", "feat: add X", "fix!: drop Y"):
            self.assertTrue(pr_rules.missing_fragment(title, [self.CODE]), title)
            self.assertFalse(pr_rules.missing_fragment(title, [self.CODE, self.FRAGMENT]), title)

    def test_other_types_tests_and_the_readme_do_not_count(self):
        self.assertFalse(pr_rules.missing_fragment("perf(db): batch reads", [self.CODE]))
        self.assertFalse(pr_rules.missing_fragment("refactor: split", [self.CODE]))
        tests_only = [("modified", "frontend/src/pages/a.test.tsx", ""),
                      ("modified", "backend-rs/tests/integration/ledger/merchants.rs", "")]
        self.assertFalse(pr_rules.missing_fragment("fix: x", tests_only))
        readme = ("modified", "changelog.d/README.md", "")
        self.assertTrue(pr_rules.missing_fragment("fix: x", [self.CODE, readme]))

    def test_rust_test_modules_and_the_test_harness_do_not_count(self):
        rust_tests = [("modified", "backend-rs/src/transfer/homebank/tests.rs", ""),
                      ("modified", "backend-rs/src/testing/mod.rs", "")]
        self.assertFalse(pr_rules.missing_fragment("fix: x", rust_tests))
        app = ("modified", "backend-rs/src/transfer/homebank/mod.rs", "")
        self.assertTrue(pr_rules.missing_fragment("fix: x", [app, *rust_tests]))
        lookalikes = [("modified", "backend-rs/src/ledger/contests.rs", ""),
                      ("modified", "backend-rs/src/ledger/attesting.rs", "")]
        for lookalike in lookalikes:
            self.assertTrue(pr_rules.missing_fragment("fix: x", [lookalike]), lookalike[1])

    def test_a_removed_application_file_needs_a_fragment_and_a_removed_fragment_does_not_count(self):
        removed = ("removed", "frontend/src/pages/budget/OldTab.tsx", "")
        self.assertTrue(pr_rules.missing_fragment("fix: drop the old tab", [removed]))
        self.assertFalse(pr_rules.missing_fragment("fix: drop the old tab", [removed, self.FRAGMENT]))
        self.assertTrue(pr_rules.missing_fragment("fix: x", [removed, ("removed", "changelog.d/1025.fixed.md", "")]))
        removed_test = ("removed", "frontend/src/pages/a.test.tsx", "")
        self.assertFalse(pr_rules.missing_fragment("fix: x", [removed_test]))

    def test_the_cli_reports_both_rules(self):
        tsv = f"modified\t{PG}\t\nmodified\tbackend-rs/src/ledger/merchants.rs\t\n"
        result = run("fix(ledger): mask cards", tsv)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stdout.count("::error::"), 2)
        ok = run("fix(ledger): mask cards", "modified\tbackend-rs/src/ledger/merchants.rs\t\n"
                                            "added\tchangelog.d/1029.fixed.md\t\n")
        self.assertEqual((ok.returncode, ok.stdout), (0, ""))


if __name__ == "__main__":
    unittest.main()
