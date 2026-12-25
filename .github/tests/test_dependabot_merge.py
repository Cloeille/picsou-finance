"""Which Dependabot pull requests merge without a maintainer (.github/scripts/dependabot_merge.py)."""

from pathlib import Path
import sys
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / ".github/scripts"))
import dependabot_merge as merge  # noqa: E402

BRANCH = "dependabot/cargo/backend-rs/cargo-minor-and-patch-0123456789"


def refusal(branch=BRANCH, sha="tested", author=merge.BOT, committer=merge.BOT, verified=True,
            files=("backend-rs/Cargo.toml", "backend-rs/Cargo.lock"), repo="o/r", **pull):
    return merge.refusal(
        "o/r", branch, sha,
        {"state": "open", "draft": False, "base": {"ref": "main"}, "user": {"login": author},
         "head": {"sha": "tested", "repo": {"full_name": repo}}, **pull},
        [{"author": {"login": committer}, "commit": {"verification": {"verified": verified}}}],
        [{"filename": name} for name in files],
    )


class DependabotMergeTest(unittest.TestCase):
    def test_minor_and_patch_groups_merge(self):
        self.assertIsNone(refusal())
        self.assertIsNone(refusal("dependabot/bun/frontend/bun-minor-and-patch-0123456789",
                                  files=("frontend/package.json", "frontend/bun.lock")))
        self.assertIsNone(refusal("dependabot/docker/docker/docker-minor-and-patch-0123456789", files=("docker/Dockerfile",)))
        self.assertIsNone(refusal("dependabot/docker_compose/docker/docker-compose-minor-and-patch-0123456789",
                                  files=("docker/docker-compose.yml", "docker/compose.sqlite.yml")))

    def test_every_group_name_matches_the_configuration(self):
        config = yaml.safe_load((ROOT / ".github/dependabot.yml").read_text(encoding="utf-8"))
        for update in config["updates"]:
            ecosystem = update["package-ecosystem"].replace("-", "_")
            for name, group in update["groups"].items():
                merges = merge.GROUP.fullmatch(f"dependabot/{ecosystem}/some/folder/{name}-0123456789") is not None
                with self.subTest(ecosystem=ecosystem, group=name):
                    self.assertEqual(merges, ecosystem in merge.ECOSYSTEMS)
                    if merges:
                        self.assertEqual(group["update-types"], ["minor", "patch"])

    def test_a_major_update_a_browser_or_a_workflow_needs_a_maintainer(self):
        for branch in ("dependabot/cargo/backend-rs/sqlx-0.9.1", "dependabot/bun/frontend/vitest-5.1.1",
                       "dependabot/pip/services/base/pip-minor-and-patch-0123456789",
                       "dependabot/github_actions/github-actions-minor-and-patch-0123456789",
                       "someone/dependabot/cargo/x-minor-and-patch-0123456789"):
            with self.subTest(branch=branch):
                self.assertIsNotNone(refusal(branch))

    def test_a_person_in_the_loop_needs_a_maintainer(self):
        self.assertIsNotNone(refusal(author="someone"))
        self.assertIsNotNone(refusal(repo="someone/r"))
        self.assertIsNotNone(refusal(committer="someone"))
        self.assertIsNotNone(refusal(verified=False))
        self.assertIsNotNone(refusal(files=("backend-rs/Cargo.lock", "backend-rs/src/main.rs")))
        self.assertIsNotNone(refusal(files=("backend-rs/Cargo.lock", ".github/workflows/ci.yml")))

    def test_only_the_tested_commit_of_an_open_pull_request_merges(self):
        self.assertIsNotNone(refusal(sha="older"))
        self.assertIsNotNone(refusal(state="closed"))
        self.assertIsNotNone(refusal(base={"ref": "release/1.3"}))

    def test_the_job_that_can_write_runs_the_default_branch_after_a_green_run(self):
        workflow = yaml.safe_load((ROOT / ".github/workflows/dependabot-merge.yml").read_text(encoding="utf-8"))
        self.assertEqual(workflow[True], {"workflow_run": {"workflows": ["CI"], "types": ["completed"]}})
        job = workflow["jobs"]["merge"]
        self.assertIn("github.event.workflow_run.conclusion == 'success'", job["if"])
        self.assertIn("github.event.workflow_run.head_repository.full_name == github.repository", job["if"])
        self.assertNotIn("ref", job["steps"][0]["with"])


if __name__ == "__main__":
    unittest.main()
