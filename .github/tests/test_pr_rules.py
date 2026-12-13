"""Migrations on main stay untouched, and a feat or fix changing application code ships a fragment."""

import importlib.util
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / ".github/scripts/pr_rules.py"
_spec = importlib.util.spec_from_file_location("pr_rules", SCRIPT)
pr_rules = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(pr_rules)

PG = "backend-rs/migrations/V164__x.sql"
SQLITE = "backend-rs/src/db/sqlite/migrations/V40__x.sql"


CI = ROOT / ".github/workflows/ci.yml"
RULES = ROOT / ".github/workflows/pr-rules.yml"


def run(title, tsv, changed_files=None):
    env = {"TITLE": title}
    if changed_files is not None:
        env["CHANGED_FILES"] = str(changed_files)
    return subprocess.run([sys.executable, str(SCRIPT)], input=tsv, capture_output=True, text=True, env=env)


def rules_step():
    steps = yaml.safe_load(RULES.read_text(encoding="utf-8"))["jobs"]["rules"]["steps"]
    return next(step for step in steps if step.get("name") == "Check the pull request rules")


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

    def test_a_rename_out_of_application_code_needs_a_fragment(self):
        moved = ("renamed", "docs/old-tab.md", "frontend/src/pages/budget/OldTab.tsx")
        self.assertTrue(pr_rules.missing_fragment("fix: move the tab", [moved]))
        self.assertFalse(pr_rules.missing_fragment("fix: move the tab", [moved, self.FRAGMENT]))
        moved_test = ("renamed", "docs/a.md", "frontend/src/pages/a.test.tsx")
        self.assertFalse(pr_rules.missing_fragment("fix: x", [moved_test]))
        moved_in = ("renamed", "backend-rs/src/ledger/b.rs", "scripts/b.rs")
        self.assertTrue(pr_rules.missing_fragment("fix: x", [moved_in]))

    def test_only_an_added_fragment_counts(self):
        edited = ("modified", "changelog.d/1025.fixed.md", "")
        self.assertTrue(pr_rules.missing_fragment("fix: x", [self.CODE, edited]))
        renamed = ("renamed", "changelog.d/1026.fixed.md", "changelog.d/1025.fixed.md")
        self.assertTrue(pr_rules.missing_fragment("fix: x", [self.CODE, renamed]))
        self.assertFalse(pr_rules.missing_fragment("fix: x", [self.CODE, self.FRAGMENT]))

    def test_spec_files_do_not_count(self):
        spec = [("modified", "frontend/src/pages/a.spec.tsx", ""),
                ("modified", "frontend/src/lib/b.spec.ts", "")]
        self.assertFalse(pr_rules.missing_fragment("fix: x", spec))
        lookalike = ("modified", "frontend/src/lib/inspect.ts", "")
        self.assertTrue(pr_rules.missing_fragment("fix: x", [lookalike]))

    def test_the_cli_reports_both_rules(self):
        tsv = f"modified\t{PG}\t\nmodified\tbackend-rs/src/ledger/merchants.rs\t\n"
        result = run("fix(ledger): mask cards", tsv)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stdout.count("::error::"), 2)
        ok = run("fix(ledger): mask cards", "modified\tbackend-rs/src/ledger/merchants.rs\t\n"
                                            "added\tchangelog.d/1029.fixed.md\t\n")
        self.assertEqual((ok.returncode, ok.stdout), (0, ""))


class FilesApiLimitTest(unittest.TestCase):
    def test_a_list_at_the_files_api_limit_is_incomplete(self):
        self.assertFalse(pr_rules.incomplete([("added", "a", "")] * 2999, 2999))
        self.assertTrue(pr_rules.incomplete([("added", "a", "")] * 3000, 3000))
        self.assertTrue(pr_rules.incomplete([], 3500))

    def test_the_cli_fails_instead_of_checking_a_truncated_list(self):
        tsv = "added\tdocs/a.md\t\n"
        result = run("chore: big", tsv, changed_files=3200)
        self.assertEqual(result.returncode, 1)
        self.assertIn("::error::", result.stdout)
        self.assertEqual(run("chore: small", tsv, changed_files=12).returncode, 0)
        self.assertEqual(run("chore: no count", tsv).returncode, 0)


class WorkflowStepTest(unittest.TestCase):
    def test_a_title_edit_reruns_the_workflow(self):
        workflow = yaml.safe_load(RULES.read_text(encoding="utf-8"))
        self.assertIn("edited", workflow[True]["pull_request"]["types"])

    def test_an_edit_does_not_cancel_the_main_ci_run(self):
        ci = yaml.safe_load(CI.read_text(encoding="utf-8"))
        self.assertNotIn("edited", ci[True]["pull_request"]["types"])
        self.assertNotIn("pr_rules.py", CI.read_text(encoding="utf-8"))
        rules = yaml.safe_load(RULES.read_text(encoding="utf-8"))
        self.assertNotEqual(rules["concurrency"]["group"], ci["concurrency"]["group"])
        self.assertTrue(rules["concurrency"]["group"].startswith("${{ github.workflow }}-"))

    def test_the_rules_job_is_least_privilege_and_not_a_ci_ok_need(self):
        rules = yaml.safe_load(RULES.read_text(encoding="utf-8"))
        self.assertEqual(rules["permissions"], {"contents": "read"})
        self.assertEqual(rules["jobs"]["rules"]["permissions"], {"contents": "read", "pull-requests": "read"})
        ci = yaml.safe_load(CI.read_text(encoding="utf-8"))
        self.assertNotIn("rules", ci["jobs"]["ci-ok"]["needs"])

    def test_the_step_passes_the_changed_file_count(self):
        self.assertEqual(rules_step()["env"]["CHANGED_FILES"], "${{ github.event.pull_request.changed_files }}")

    def test_a_failed_gh_api_call_fails_the_step(self):
        with tempfile.TemporaryDirectory() as tmp:
            gh = Path(tmp) / "gh"
            gh.write_text("#!/bin/sh\nexit 1\n")
            gh.chmod(gh.stat().st_mode | stat.S_IEXEC)
            env = {**os.environ, "PATH": f"{tmp}:{os.environ['PATH']}", "FILES_URL": "x", "TITLE": "fix: x"}
            result = subprocess.run(["bash", "-e", "-c", rules_step()["run"]], cwd=ROOT, env=env,
                                    capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0, result.stdout)


if __name__ == "__main__":
    unittest.main()
