"""Whose turn it is on a pull request (.github/scripts/pr_triage.py)."""

import json
from pathlib import Path
import subprocess
import sys
import unittest
from unittest import mock

import yaml

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / ".github/scripts"))
import pr_triage as triage  # noqa: E402

PUSHED, LATER, LATEST = "2026-01-02T10:00:00Z", "2026-01-03T10:00:00Z", "2026-01-04T10:00:00Z"


def nodes(*items):
    return {"nodes": list(items)}


def said(when, login="author", association="CONTRIBUTOR", kind="User", **more):
    return {"createdAt": when, "authorAssociation": association, "author": {"__typename": kind, "login": login}, **more}


def by_maintainer(when, **more):
    return said(when, "keeper", "COLLABORATOR", **more)


def check(name, conclusion, started=PUSHED):
    return {"name": name, "startedAt": started, "conclusion": conclusion}


def pull(**more):
    """A ready bug fix with green CI that no maintainer has seen yet."""
    checks = more.pop("checks", [check("ci-ok", "SUCCESS"), check("rules", "SUCCESS")])
    return {
        "id": "PR_1", "number": 1, "title": "fix: a bug", "body": "Closes #7", "isDraft": False,
        "mergeable": "MERGEABLE", "authorAssociation": "CONTRIBUTOR", "author": {"__typename": "User", "login": "author"},
        "labels": nodes(), "files": nodes({"path": "frontend/src/App.tsx"}), "closingIssuesReferences": nodes(),
        "comments": nodes(), "reviews": nodes(), "latestOpinionatedReviews": nodes(),
        "commits": nodes({"commit": {
            "oid": "head", "committedDate": "2026-01-01T10:00:00Z", "checkSuites": nodes({"createdAt": PUSHED}),
            "statusCheckRollup": {"contexts": nodes(*checks)},
        }}),
        **more,
    }


def approval(oid="head", state="APPROVED"):
    return {"state": state, "commit": {"oid": oid}}


CONNECTOR = nodes({"path": "services/some-auth/main.py"})
EMPTY_CHECK = "## Live check\n\n<!-- help -->\n\n- Sign-in works:\n- A second sync works: yes\n\n## Self-review\n"


class DecisionTest(unittest.TestCase):
    def assertTurn(self, label, agreed=True, **more):
        self.assertEqual(triage.decide(pull(**more), agreed), label)

    def test_a_complete_pull_request_waits_for_a_maintainer(self):
        self.assertTurn(triage.MAINTAINER)
        # A first contribution whose CI waits for a maintainer's approval has no result yet.
        self.assertTurn(triage.MAINTAINER, checks=[])

    def test_red_checks_and_conflicts_wait_for_the_author(self):
        self.assertTurn(triage.AUTHOR, checks=[check("ci-ok", "FAILURE")])
        self.assertTurn(triage.AUTHOR, checks=[check("ci-ok", "SUCCESS"), check("rules", "FAILURE")])
        self.assertTurn(triage.AUTHOR, mergeable="CONFLICTING")

    def test_only_the_latest_run_of_a_check_counts_and_a_replaced_run_is_not_a_failure(self):
        self.assertTurn(triage.MAINTAINER, checks=[check("ci-ok", "SUCCESS", LATER), check("ci-ok", "FAILURE")])
        self.assertTurn(triage.MAINTAINER, checks=[check("ci-ok", "CANCELLED")])
        # A job that does not gate a merge, such as the desktop build, changes nothing.
        self.assertTurn(triage.MAINTAINER, checks=[check("ci-ok", "SUCCESS"), check("desktop-macos", "FAILURE")])

    def test_the_last_word_decides_whose_turn_it_is(self):
        self.assertTurn(triage.AUTHOR, comments=nodes(by_maintainer(LATER)))
        self.assertTurn(triage.AUTHOR, reviews=nodes(by_maintainer(LATER, state="CHANGES_REQUESTED")))
        self.assertTurn(triage.MAINTAINER, comments=nodes(by_maintainer(LATER), said(LATEST)))
        # A push after the review answers it; a commit is dated by its push, not by when it was written.
        self.assertTurn(triage.MAINTAINER, reviews=nodes(by_maintainer("2026-01-01T12:00:00Z", state="CHANGES_REQUESTED")))
        # Neither a bot nor another contributor speaks for the maintainers.
        self.assertTurn(triage.MAINTAINER, comments=nodes(
            said(LATER, "robot", "COLLABORATOR", kind="Bot"), said(LATER, "someone")))

    def test_an_approval_of_the_current_commit_makes_it_ready_to_merge(self):
        self.assertTurn(triage.READY, latestOpinionatedReviews=nodes(approval()))
        self.assertTurn(triage.MAINTAINER, latestOpinionatedReviews=nodes(approval("an older commit")))
        self.assertTurn(triage.MAINTAINER, latestOpinionatedReviews=nodes(approval()), checks=[])
        self.assertTurn(triage.MAINTAINER, latestOpinionatedReviews=nodes(approval(), approval(state="CHANGES_REQUESTED")))

    def test_an_unanswered_live_check_waits_for_a_customer_of_the_bank(self):
        self.assertTurn(triage.TESTER, files=CONNECTOR, body=EMPTY_CHECK)
        self.assertTurn(triage.TESTER, files=CONNECTOR, body=EMPTY_CHECK.replace("\n", "\r\n"), isDraft=True)
        self.assertTurn(triage.MAINTAINER, files=CONNECTOR, body=EMPTY_CHECK.replace("works:\n", "works: not tried\n"))
        self.assertTurn(triage.MAINTAINER, files=CONNECTOR, body="## Live check\n\nNobody could run it.\n")
        self.assertTurn(triage.MAINTAINER, files=CONNECTOR, body="No such block.")
        self.assertTurn(triage.MAINTAINER, body=EMPTY_CHECK)

    def test_a_draft_and_a_feature_without_an_agreed_issue_never_reach_the_maintainers(self):
        self.assertTurn(None, isDraft=True)
        self.assertTurn(triage.AUTHOR, agreed=False, title="feat: more", latestOpinionatedReviews=nodes(approval()))


class QueueTest(unittest.TestCase):
    def test_the_oldest_three_of_an_author_stay_in_front_of_the_maintainers(self):
        turn = triage.MAINTAINER
        self.assertEqual(
            triage.queue({(9, "a"): turn, (1, "a"): turn, (2, "a"): triage.AUTHOR, (3, "a"): turn, (4, "a"): turn,
                          (8, "b"): turn, (10, "a"): triage.READY, (11, "a"): None}),
            {1: turn, 2: triage.AUTHOR, 3: turn, 4: turn, 9: triage.QUEUE, 8: turn, 10: triage.READY, 11: None})


class AgreedIssueTest(unittest.TestCase):
    def agreed(self, issue=None, **more):
        answer = mock.Mock(return_value=json.dumps(issue)) if issue else mock.Mock(
            side_effect=subprocess.CalledProcessError(1, "gh"))
        with mock.patch.object(triage, "gh", answer):
            return triage.has_agreed_issue("o/r", pull(title="feat: more", **more))

    def test_a_linked_issue_counts_once_a_maintainer_gave_the_go(self):
        go, waiting = {"labels": nodes({"name": "enhancement"})}, {"labels": nodes({"name": "awaiting-go"})}
        self.assertTrue(self.agreed(body="", closingIssuesReferences=nodes(go)))
        self.assertFalse(self.agreed(body="", closingIssuesReferences=nodes(waiting)))
        self.assertFalse(self.agreed(body=""))

    def test_an_issue_that_is_only_mentioned_counts_too(self):
        self.assertTrue(self.agreed({"labels": []}, body="Part of #12."))
        self.assertFalse(self.agreed({"labels": [{"name": "awaiting-go"}]}, body="Part of #12."))
        self.assertFalse(self.agreed({"labels": [], "pull_request": {}}, body="After #12."))
        self.assertFalse(self.agreed(body="Part of #999999."))
        self.assertEqual(triage.mentioned(pull(title="feat: x", body="<!-- Closes #123 --> a/b#4 &#39; #12")), [12])


class SweepTest(unittest.TestCase):
    def sweep(self, *pulls, marked=False, later=()):
        """`later`: what the reads after the first one answer, the last one for good."""
        calls, reads = [], [list(pulls), *later]

        def gh(*args):
            calls.append(args)
            return "1\n" if marked and args[-1].startswith(".[]") else ""

        with (mock.patch.object(triage, "open_pulls", lambda repo: reads.pop(0) if len(reads) > 1 else reads[0]),
              mock.patch.object(triage, "gh", gh), mock.patch.object(triage.time, "sleep"),
              mock.patch.dict("os.environ", {"REPO": "o/r"}), mock.patch("builtins.print")):
            triage.main()
        return [" ".join(args) for args in calls]

    def test_it_replaces_only_its_own_labels_and_only_when_they_change(self):
        labelled = {"labels": nodes({"name": "area: ui"}, {"name": triage.AUTHOR})}
        self.assertEqual(self.sweep(pull(**labelled)), [
            "api --method POST repos/o/r/issues/1/labels -f labels[]=waiting: maintainer",
            "api --method DELETE repos/o/r/issues/1/labels/waiting:%20author",
        ])
        self.assertEqual(self.sweep(pull(labels=nodes({"name": triage.MAINTAINER}))), [])

    def test_it_reads_again_until_the_conflicts_are_known(self):
        # GitHub answers UNKNOWN to the first read that follows a merge into the base.
        unknown = pull(mergeable="UNKNOWN")
        self.assertEqual(self.sweep(unknown, later=[[unknown], [pull(mergeable="CONFLICTING")]]),
                         ["api --method POST repos/o/r/issues/1/labels -f labels[]=waiting: author"])
        # Never known: the label of the last run stays.
        self.assertEqual(self.sweep(pull(mergeable="UNKNOWN", labels=nodes({"name": triage.AUTHOR}))), [])
        # A red check needs no answer on conflicts.
        self.assertEqual(self.sweep(pull(mergeable="UNKNOWN", checks=[check("ci-ok", "FAILURE")])),
                         ["api --method POST repos/o/r/issues/1/labels -f labels[]=waiting: author"])

    def test_it_never_touches_maintainers_bots_or_a_deleted_account(self):
        self.assertEqual(self.sweep(
            pull(authorAssociation="COLLABORATOR"), pull(author={"__typename": "Bot", "login": "dependabot"}), pull(author=None)), [])

    def test_a_feature_without_an_agreed_issue_goes_back_to_draft_once(self):
        feature = pull(title="feat(ui): more", body="")
        first = self.sweep(feature)
        self.assertTrue(any("convertPullRequestToDraft" in call for call in first))
        self.assertTrue(any(triage.NO_ISSUE_MARKER in call for call in first))
        self.assertFalse(any("labels[]" in call for call in first))
        # Marked ready again by its author: no second comment, the author label says it all.
        again = self.sweep(feature, marked=True)
        self.assertFalse(any("convertPullRequestToDraft" in call or "body=" in call for call in again))
        self.assertIn("api --method POST repos/o/r/issues/1/labels -f labels[]=waiting: author", again)


class WorkflowTest(unittest.TestCase):
    def test_the_job_that_can_write_never_runs_code_from_a_pull_request(self):
        workflow = yaml.safe_load((ROOT / ".github/workflows/pr-triage.yml").read_text(encoding="utf-8"))
        self.assertEqual(set(workflow[True]), {"schedule", "workflow_dispatch"})
        checkout, run = workflow["jobs"]["triage"]["steps"]
        self.assertNotIn("ref", checkout["with"])
        self.assertEqual(run["run"], "python3 .github/scripts/pr_triage.py")


if __name__ == "__main__":
    unittest.main()
