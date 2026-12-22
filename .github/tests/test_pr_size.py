"""The pull-request size nudge counts reviewable lines and speaks only above the budget."""

import importlib.util
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import yaml

ROOT = Path(__file__).resolve().parents[2]
_spec = importlib.util.spec_from_file_location("pr_size", ROOT / ".github/scripts/pr_size.py")
pr_size = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(pr_size)


class PrSizeTest(unittest.TestCase):
    def test_lockfiles_changelog_snapshots_and_fixtures_are_not_counted(self):
        files = [
            ("backend/src/main/java/com/picsou/A.java", 100, 20),
            ("frontend/bun.lock", 5000, 4000),
            ("services/tr-auth/requirements.lock", 300, 0),
            ("CHANGELOG.md", 40, 0),
            ("changelog.d/961.fixed.md", 3, 0),
            ("frontend/src/__snapshots__/Chart.test.tsx.snap", 900, 0),
            ("backend/src/test/resources/fixtures/sync.json", 700, 0),
            ("services/bourso-auth/tests/fixtures/page.html", 500, 0),
        ]
        self.assertEqual(pr_size.counted(files), 120)

    def test_fixture_files_next_to_the_code_are_not_counted(self):
        files = [
            ("services/cic-auth/fixtures.py", 400, 0),
            ("services/caisse-epargne-auth/fixtures_synthetic.json", 800, 0),
            ("backend/src/test/java/com/picsou/imports/actual/ActualBudgetFixture.java", 300, 0),
            ("services/cic-auth/cic_auth.py", 25, 5),
        ]
        self.assertEqual(pr_size.counted(files), 30)

    def test_documentation_and_tests_are_counted(self):
        files = [("docs/features/x.md", 30, 0), ("backend/src/test/java/com/picsou/AT.java", 50, 10),
                 ("frontend/src/demo/fixtures.test.ts", 20, 0)]
        self.assertEqual(pr_size.counted(files), 110)

    def test_comment_flags_only_what_is_over_the_budget(self):
        over = pr_size.render(pr_size.BUDGET + 1, "o/r")
        self.assertIn(f"**{pr_size.BUDGET + 1}** lines", over)
        self.assertIn("nudge, not a check that blocks", over)
        self.assertIn("https://github.com/o/r/blob/main/CONTRIBUTING.md#before-you-open-a-pull-request", over)
        self.assertTrue(over.startswith(pr_size.MARKER))
        under = pr_size.render(pr_size.BUDGET, "o/r")
        self.assertIn("within the soft budget", under)
        self.assertTrue(under.startswith(pr_size.MARKER))


class PrSizeWorkflowTest(unittest.TestCase):
    def test_only_the_default_branch_handles_the_ci_request_with_write_access(self):
        workflows = ROOT / ".github/workflows"
        size = yaml.safe_load((workflows / "pr-size.yml").read_text())
        ci = yaml.safe_load((workflows / "ci.yml").read_text())
        # PyYAML reads an unquoted "on" as True.
        trigger = size.get("on", size.get(True))
        events = ci.get("on", ci.get(True))["pull_request"]["types"]
        self.assertEqual(trigger, {"workflow_run": {"workflows": [ci["name"]], "types": ["requested"]}})
        self.assertTrue({"opened", "synchronize", "reopened", "ready_for_review"} <= set(events))
        job = size["jobs"]["size"]
        self.assertIn("github.event.workflow_run.event == 'pull_request'", job["if"])
        self.assertEqual(job["permissions"], {"contents": "read", "pull-requests": "write"})
        checkout, comment = job["steps"]
        self.assertRegex(checkout["uses"], r"^actions/checkout@[a-f0-9]{40}$")
        self.assertNotIn("ref", checkout["with"])
        self.assertNotIn("repository", checkout["with"])
        self.assertFalse(checkout["with"]["persist-credentials"])
        self.assertEqual(comment["run"], "python3 .github/scripts/pr_size.py")
        self.assertTrue(all(step["continue-on-error"] for step in job["steps"]))

    def setUp(self):
        self.run_data = {
            "event": "pull_request", "head_sha": "abc", "head_branch": "work/a&b",
            "head_repository": {"id": 8, "owner": {"login": "contributor"}},
            "pull_requests": [],
        }
        self.pull = {
            "number": 42, "state": "open", "draft": False, "user": {"type": "User"},
            "base": {"ref": "main"}, "head": {"repo": {"id": 8}, "ref": "work/a&b", "sha": "abc"},
        }

    def run_event(self, pulls, lines=601, existing=""):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "event.json"
            path.write_text(json.dumps({"workflow_run": self.run_data}))
            env = {"REPO": "o/r", "GITHUB_EVENT_PATH": str(path)}
            with patch.dict(os.environ, env, clear=True), patch.object(pr_size, "gh") as gh:
                gh.side_effect = [json.dumps(pulls), f"src/file.py\t{lines}\t0", existing, ""]
                pr_size.main()
                return [call.args for call in gh.call_args_list]

    def test_fork_with_no_linked_number_posts_once_on_the_matching_pull(self):
        calls = self.run_event([[], [self.pull]])
        self.assertIn("head=contributor:work/a&b", calls[0])
        self.assertIn("repos/o/r/pulls/42/files", calls[1])
        self.assertIn("repos/o/r/issues/42/comments", calls[2])
        self.assertIn("POST", calls[3])
        self.assertIn("repos/o/r/issues/42/comments", calls[3])
        self.assertIn(pr_size.MARKER, calls[3][-1])
        self.assertEqual(len(calls), 4)

    def test_release_pull_updates_the_existing_comment_when_it_shrinks(self):
        self.run_data["pull_requests"] = [{"number": 42}]
        self.pull["base"]["ref"] = "release/1.2"
        calls = self.run_event([[self.pull]], lines=600, existing="101")
        self.assertIn("PATCH", calls[-1])
        self.assertIn("repos/o/r/issues/comments/101", calls[-1])
        self.assertIn("within the soft budget", calls[-1][-1])
        self.assertEqual(len(self.run_event([[self.pull]], lines=600)), 3)

    def test_ineligible_or_stale_pull_never_reaches_the_comment_api(self):
        head = self.pull["head"]
        for change in (
            {"draft": True}, {"user": {"type": "Bot"}}, {"user": None}, {"state": "closed"},
            {"base": {"ref": "develop"}}, {"head": {**head, "sha": "new"}},
            {"head": {**head, "ref": "other"}}, {"head": {**head, "repo": {"id": 9}}},
            {"head": {**head, "repo": None}},
        ):
            with self.subTest(change=change):
                self.assertEqual(len(self.run_event([[{**self.pull, **change}]])), 1)
        self.run_data["pull_requests"] = [{"number": 77}]
        self.assertEqual(len(self.run_event([[self.pull]])), 1)

    def test_pushes_and_deleted_source_repositories_do_not_make_api_calls(self):
        self.run_data["event"] = "push"
        self.assertEqual(self.run_event([]), [])
        self.run_data.update(event="pull_request", head_repository=None)
        self.assertEqual(self.run_event([]), [])

    def test_local_invocation_still_accepts_an_explicit_pr_number(self):
        with patch.dict(os.environ, {"REPO": "o/r", "PR_NUMBER": "42"}, clear=True):
            with patch.object(pr_size, "gh", side_effect=["src/file.py\t1\t2", ""]) as gh:
                pr_size.main()
                self.assertIn("repos/o/r/pulls/42/files", gh.call_args_list[0].args)


if __name__ == "__main__":
    unittest.main()
