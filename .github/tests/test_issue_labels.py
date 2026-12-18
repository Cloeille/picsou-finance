"""A new issue gets its type label from the title, and a contributor's proposal waits for a go."""

import importlib.util
import os
from pathlib import Path
import subprocess
import sys
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / ".github/scripts/issue_labels.py"
WORKFLOW = ROOT / ".github/workflows/issue-labels.yml"
_spec = importlib.util.spec_from_file_location("issue_labels", SCRIPT)
issue_labels = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(issue_labels)

add = issue_labels.labels_to_add


class TypeLabelTest(unittest.TestCase):
    def test_a_connector_report_is_a_bug(self):
        self.assertEqual(add("Broken bank connector: Boursorama", [], "NONE"), ["bug"])

    def test_a_fix_title_is_a_bug(self):
        self.assertEqual(add("fix(budget): wrap badges", [], "OWNER"), ["bug"])
        self.assertEqual(add("fix: crash", [], "MEMBER"), ["bug"])

    def test_a_docs_title_is_documentation(self):
        self.assertEqual(add("docs(readme): update", [], "NONE"), ["documentation"])

    def test_a_template_label_is_kept_and_nothing_is_added(self):
        self.assertEqual(add("Broken bank connector: Boursorama", ["bug"], "NONE"), [])

    def test_an_unknown_title_gets_nothing(self):
        self.assertEqual(add("Something is odd", [], "NONE"), [])
        self.assertEqual(add("Something is odd", ["question"], "NONE"), [])

    def test_a_title_does_not_override_an_existing_type(self):
        self.assertEqual(add("fix: x", ["question"], "OWNER"), [])


class AwaitingGoTest(unittest.TestCase):
    def test_a_contributor_feature_gets_enhancement_and_awaiting_go(self):
        self.assertEqual(add("feat(budget): add rollover", [], "CONTRIBUTOR"), ["awaiting-go", "enhancement"])
        self.assertEqual(add("Connector request: Qonto", [], "NONE"), ["awaiting-go", "enhancement"])
        self.assertEqual(add("connector proposal: Qonto", [], "FIRST_TIMER"), ["awaiting-go", "enhancement"])

    def test_a_feature_form_from_a_stranger_gets_awaiting_go(self):
        self.assertEqual(add("Dark mode", ["enhancement"], "NONE"), ["awaiting-go"])

    def test_a_maintainer_proposal_needs_no_go(self):
        for association in ("OWNER", "MEMBER", "COLLABORATOR"):
            self.assertEqual(add("Dark mode", ["enhancement"], association), [], association)
        self.assertEqual(add("refactor(db): split", [], "OWNER"), ["enhancement"])

    def test_an_issue_already_awaiting_go_gets_nothing(self):
        self.assertEqual(add("Dark mode", ["enhancement", "awaiting-go"], "NONE"), [])

    def test_a_bug_does_not_wait_for_a_go(self):
        self.assertEqual(add("Crash", ["bug"], "NONE"), [])


class CliTest(unittest.TestCase):
    def run_cli(self, **env):
        base = {k: v for k, v in os.environ.items() if k not in ("TITLE", "LABELS", "AUTHOR_ASSOCIATION")}
        return subprocess.run([sys.executable, str(SCRIPT)], capture_output=True, text=True, env={**base, **env})

    def test_the_labels_are_printed_comma_separated(self):
        result = self.run_cli(TITLE="feat: x", LABELS="[]", AUTHOR_ASSOCIATION="NONE")
        self.assertEqual((result.returncode, result.stdout), (0, "awaiting-go,enhancement\n"))

    def test_nothing_to_add_prints_an_empty_line(self):
        result = self.run_cli(TITLE="feat: x", LABELS='["enhancement", "awaiting-go"]', AUTHOR_ASSOCIATION="NONE")
        self.assertEqual((result.returncode, result.stdout.strip()), (0, ""))


class WorkflowTest(unittest.TestCase):
    def setUp(self):
        self.workflow = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))
        self.steps = self.workflow["jobs"]["labels"]["steps"]

    def test_it_runs_when_an_issue_is_opened_with_least_privilege(self):
        self.assertEqual(self.workflow[True], {"issues": {"types": ["opened"]}})
        self.assertEqual(self.workflow["permissions"], {"contents": "read"})
        self.assertEqual(self.workflow["jobs"]["labels"]["permissions"], {"contents": "read", "issues": "write"})

    def test_the_issue_fields_reach_the_script_only_through_env(self):
        step = next(step for step in self.steps if "run" in step)
        self.assertEqual(step["env"]["TITLE"], "${{ github.event.issue.title }}")
        for step in self.steps:
            self.assertNotIn("${{", step.get("run", ""))


if __name__ == "__main__":
    unittest.main()
