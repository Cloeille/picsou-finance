"""Soft size nudge for pull requests: warn, never block.

Counts the lines a reviewer actually reads (added + deleted) and, above the budget in
CONTRIBUTING.md, keeps one comment on the pull request saying so. The comment is updated in
place on later pushes and never duplicated.

  pr_size.py   reads the CI run from $GITHUB_EVENT_PATH and calls the GitHub API
               for $REPO with `gh` and $GH_TOKEN. For local use, set $PR_NUMBER.

Excluded from the count: lockfiles, CHANGELOG.md and changelog.d/, snapshots and fixtures.
"""

import json
import os
import re
import subprocess
import sys

BUDGET = 600
MARKER = "<!-- pr-size-check -->"
BOT = "github-actions[bot]"
EXCLUDED = re.compile(
    r"(^|/)(bun\.lockb?|package-lock\.json|pnpm-lock\.yaml|yarn\.lock|poetry\.lock|Cargo\.lock|CHANGELOG\.md)$"
    r"|\.lock$|\.snap$|(^|/)(__snapshots__|fixtures)/|^changelog\.d/"
    # fixture files that sit next to the code: fixtures.py, fixtures_synthetic.json, SomeFixture.java
    r"|(^|/)fixtures[^/]*\.(py|json)$|(^|/)[A-Za-z]*Fixture\.java$"
)


def counted(files):
    """Changed lines in `files`, a list of (path, additions, deletions)."""
    return sum(added + deleted for path, added, deleted in files if not EXCLUDED.search(path))


def render(lines, repo):
    over = lines > BUDGET
    if over:
        verdict = (
            f"This pull request changes **{lines}** lines (lockfiles, `CHANGELOG.md`, snapshots and fixtures "
            f"excluded), above the soft budget of **{BUDGET}**. Smaller pull requests are reviewed and merged "
            "faster: consider a small refactor PR first, then the feature in slices that each build and "
            "pass on their own."
        )
    else:
        verdict = f"This pull request is now within the soft budget: {lines} of {BUDGET} changed lines."
    return (
        f"{MARKER}\n{verdict}\n\n"
        "This is a nudge, not a check that blocks: generated code or a mechanical rename can justify "
        "going over, say so in the description. See "
        f"[Before you open a pull request](https://github.com/{repo}/blob/main/CONTRIBUTING.md#before-you-open-a-pull-request)."
    )


def gh(*args):
    try:
        return subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout
    except subprocess.CalledProcessError as e:
        print(e.stderr, file=sys.stderr)
        raise


def matching_pulls(repo, run):
    source = run.get("head_repository")
    branch = run.get("head_branch")
    if run["event"] != "pull_request" or not source or not branch:
        return

    # The association can be empty, especially for forks. Let gh encode the
    # branch as a query parameter and verify the live head before commenting.
    linked = {pr["number"] for pr in run.get("pull_requests") or []}
    pages = json.loads(gh(
        "api", "--method", "GET", "--paginate", "--slurp", f"repos/{repo}/pulls",
        "-f", "state=open", "-f", f"head={source['owner']['login']}:{branch}",
    ))
    for page in pages:
        for pr in page:
            if linked and pr["number"] not in linked:
                continue
            if pr["state"] != "open" or pr["draft"] or (pr["user"] or {}).get("type") != "User":
                continue
            base, head = pr["base"]["ref"], pr["head"]
            if base != "main" and not base.startswith("release/"):
                continue
            if (head["repo"] or {}).get("id") != source["id"]:
                continue
            if head["ref"] == branch and head["sha"] == run["head_sha"]:
                yield pr["number"]


def comment(repo, number):
    tsv = gh("api", "--paginate", f"repos/{repo}/pulls/{number}/files",
             "--jq", r'.[] | [.filename, .additions, .deletions] | @tsv')
    files = []
    for row in tsv.splitlines():
        path, added, deleted = row.rsplit("\t", 2)
        files.append((path, int(added), int(deleted)))
    lines = counted(files)

    existing = gh("api", "--paginate", f"repos/{repo}/issues/{number}/comments",
                  "--jq", f'.[] | select(.user.login == "{BOT}" and (.body | startswith("{MARKER}"))) | .id')
    comment_id = existing.split()[0] if existing.split() else None

    print(f"{lines} counted lines, budget {BUDGET}, existing comment: {comment_id}")
    if comment_id:
        gh("api", "--method", "PATCH", f"repos/{repo}/issues/comments/{comment_id}", "-f", f"body={render(lines, repo)}")
    elif lines > BUDGET:
        gh("api", "--method", "POST", f"repos/{repo}/issues/{number}/comments", "-f", f"body={render(lines, repo)}")


def main():
    repo = os.environ["REPO"]
    if "GITHUB_EVENT_PATH" not in os.environ:
        return comment(repo, os.environ["PR_NUMBER"])
    with open(os.environ["GITHUB_EVENT_PATH"], encoding="utf-8") as event:
        run = json.load(event)["workflow_run"]
    for number in matching_pulls(repo, run):
        comment(repo, number)


if __name__ == "__main__":
    sys.exit(main())
