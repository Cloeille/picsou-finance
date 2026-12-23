"""Say whose turn it is on every open pull request from outside the maintainers.

Reads the open pull requests of $REPO with `gh` and $GH_TOKEN, and keeps one label on each:

- `waiting: author`: CI or `rules` is red, the branch conflicts with its base, a maintainer spoke last,
  or it is a feature without an agreed issue.
- `waiting: live check`: a bank connector whose "Live check" block still has empty answers.
- `waiting: maintainer`: nothing is missing, someone has to review it.
- `waiting: queue`: the same, but its author already has $READY_LIMIT older ones waiting for a maintainer.
- `ready to merge`: a maintainer approved the current commit and CI is green.

A ready feature without an agreed issue also goes back to draft, once, with a comment that says why.
Drafts get no label, except `waiting: live check`: a customer of the bank can test a draft.

Pull requests of maintainers and bots are never touched. The titles and descriptions are data read
through the API: nothing from a pull request is checked out or run. DRY_RUN=1 prints without writing.
"""

import json
import os
import re
import subprocess
import sys
import time

AUTHOR, TESTER, MAINTAINER, QUEUE, READY = (
    "waiting: author", "waiting: live check", "waiting: maintainer", "waiting: queue", "ready to merge")
LABELS = {AUTHOR, TESTER, MAINTAINER, QUEUE, READY}
READY_LIMIT = 3
AWAITING_GO = "awaiting-go"
MAINTAINERS = {"OWNER", "MEMBER", "COLLABORATOR"}
BOT = "github-actions[bot]"
NO_ISSUE_MARKER = "<!-- pr-triage-no-agreed-issue -->"
CONNECTOR = re.compile(r"^(services/|backend-rs/src/(connectors|native_sidecars)/)")
COMMENT = re.compile(r"<!--.*?-->", re.S)

QUERY = """
query($owner: String!, $name: String!, $endCursor: String) {
  repository(owner: $owner, name: $name) {
    pullRequests(states: OPEN, first: 20, after: $endCursor) {
      pageInfo { hasNextPage endCursor }
      nodes {
        id number title body isDraft mergeable authorAssociation
        author { __typename login }
        labels(first: 50) { nodes { name } }
        files(first: 100) { nodes { path } }
        closingIssuesReferences(first: 10) { nodes { labels(first: 30) { nodes { name } } } }
        comments(last: 50) { nodes { createdAt authorAssociation author { __typename login } } }
        reviews(last: 50) { nodes { createdAt state authorAssociation author { __typename login } } }
        latestOpinionatedReviews(first: 20, writersOnly: true) { nodes { state commit { oid } } }
        commits(last: 1) { nodes { commit {
          oid committedDate
          checkSuites(first: 1) { nodes { createdAt } }
          statusCheckRollup { contexts(first: 100) { nodes {
            ... on CheckRun { name startedAt conclusion }
          } } }
        } } }
      }
    }
  }
}
"""

NO_ISSUE_MESSAGE = f"""{NO_ISSUE_MARKER}
Thank you for this pull request. It adds a feature, and it links no issue where a maintainer agreed on the approach, so it goes back to draft.

1. Open an issue that describes the need and your approach, or find the existing one.
2. Wait until a maintainer removes its `{AWAITING_GO}` label: that is the go.
3. Write `Closes #<issue>` in the description, and mark the pull request ready.

If this is a bug fix, start the title with `fix` and mark it ready again. The reason is in [CONTRIBUTING.md](https://github.com/%s/blob/main/CONTRIBUTING.md#before-you-open-a-pull-request)."""


def names(connection):
    return {node["name"] for node in connection["nodes"]}


def is_external_human(pr):
    # A deleted account has no author.
    return pr["authorAssociation"] not in MAINTAINERS and (pr["author"] or {}).get("__typename") == "User"


def head(pr):
    return pr["commits"]["nodes"][0]["commit"]


def pushed_at(pr):
    # A commit can be written long before its push: its first check suite dates the push.
    commit = head(pr)
    return max([commit["committedDate"], *(suite["createdAt"] for suite in commit["checkSuites"]["nodes"])])


def ci_state(pr):
    """'red', 'green' or 'pending', from the two checks that can block a merge."""
    latest = {}
    for run in ((head(pr)["statusCheckRollup"] or {}).get("contexts") or {"nodes": []})["nodes"]:
        if run.get("name") in ("ci-ok", "rules"):
            previous = latest.get(run["name"])
            if previous is None or (run["startedAt"] or "") >= (previous["startedAt"] or ""):
                latest[run["name"]] = run
    conclusions = {name: run["conclusion"] for name, run in latest.items()}
    # A cancelled run is one that a newer push or edit replaced: it says nothing about the code.
    if {"FAILURE", "TIMED_OUT"} & set(conclusions.values()):
        return "red"
    return "green" if conclusions.get("ci-ok") == "SUCCESS" else "pending"


def maintainer_spoke_last(pr):
    spoken = [*pr["comments"]["nodes"], *(r for r in pr["reviews"]["nodes"] if r["state"] != "APPROVED")]
    author = pr["author"]["login"]
    of_author = [c["createdAt"] for c in spoken if (c["author"] or {}).get("login") == author]
    of_maintainers = [c["createdAt"] for c in spoken if c["authorAssociation"] in MAINTAINERS
                      and (c["author"] or {}).get("__typename") == "User"]
    return bool(of_maintainers) and max(of_maintainers) > max([pushed_at(pr), *of_author])


def approved(pr):
    """A maintainer approved this very commit, and none of them asks for changes."""
    reviews = pr["latestOpinionatedReviews"]["nodes"]
    return (all(r["state"] == "APPROVED" for r in reviews)
            and any((r["commit"] or {}).get("oid") == head(pr)["oid"] for r in reviews))


def lacks_live_check(pr):
    if not any(CONNECTOR.match(f["path"]) for f in pr["files"]["nodes"]):
        return False
    section = re.search(r"^## Live check\s*$(.*?)(?=^## |\Z)", COMMENT.sub("", pr["body"].replace("\r", "")), re.M | re.S)
    return bool(section and re.search(r"^- [^:\n]+:[ \t]*$", section.group(1), re.M))


def is_feature(pr):
    return re.match(r"feat\b", pr["title"], re.I) is not None


def mentioned(pr):
    """Issue numbers named in the title or the description, for a feature that closes none ("Part of #12")."""
    return sorted({int(n) for n in re.findall(r"(?<![\w/&])#(\d+)\b", COMMENT.sub("", pr["title"] + "\n" + pr["body"]))})


def decide(pr, agreed):
    """The label for one pull request, before the queue; `agreed` is False for a feature without an agreed issue."""
    if pr["isDraft"]:
        return TESTER if lacks_live_check(pr) else None
    ci = ci_state(pr)
    if ci == "red" or pr["mergeable"] == "CONFLICTING" or not agreed or maintainer_spoke_last(pr):
        return AUTHOR
    if ci == "green" and approved(pr):
        return READY
    return TESTER if lacks_live_check(pr) else MAINTAINER


def queue(decisions):
    """Keeps the oldest READY_LIMIT pull requests of each author in front of the maintainers."""
    seen = {}
    result = {}
    for (number, login), label in sorted(decisions.items()):
        if label == MAINTAINER:
            seen[login] = seen.get(login, 0) + 1
            if seen[login] > READY_LIMIT:
                label = QUEUE
        result[number] = label
    return result


def gh(*args):
    try:
        return subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout
    except subprocess.CalledProcessError as exc:
        print(exc.stderr, file=sys.stderr)
        raise


def open_pulls(repo):
    owner, name = repo.split("/")
    pages = json.loads(gh("api", "graphql", "--paginate", "--slurp", "-f", f"query={QUERY}",
                          "-f", f"owner={owner}", "-f", f"name={name}"))
    return [pr for page in pages for pr in page["data"]["repository"]["pullRequests"]["nodes"]]


def settled_pulls(repo):
    """The external pull requests, read again until GitHub says which ones conflict.

    After a merge into the base, `mergeable` is UNKNOWN until someone asks: the first read only starts
    the computation, so its answer would hide every conflict.
    """
    for wait in (10, 20, 40, 0):
        pulls = [pr for pr in open_pulls(repo) if is_external_human(pr)]
        if not wait or all(pr["isDraft"] or pr["mergeable"] != "UNKNOWN" for pr in pulls):
            return pulls
        time.sleep(wait)


def has_agreed_issue(repo, pr):
    if any(AWAITING_GO not in names(issue["labels"]) for issue in pr["closingIssuesReferences"]["nodes"]):
        return True
    for number in mentioned(pr)[:10]:
        try:
            issue = json.loads(gh("api", f"repos/{repo}/issues/{number}"))
        except subprocess.CalledProcessError:
            continue  # no such issue, or a number that never was one
        if "pull_request" not in issue and AWAITING_GO not in {label["name"] for label in issue["labels"]}:
            return True
    return False


def back_to_draft(repo, pr, write):
    """Once per pull request: an author who marks it ready again keeps it ready, with the author label."""
    comments = gh("api", "--paginate", f"repos/{repo}/issues/{pr['number']}/comments",
                  "--jq", f'.[] | select(.user.login == "{BOT}" and (.body | startswith("{NO_ISSUE_MARKER}"))) | .id')
    if comments.split():
        return False
    write("api", "--method", "POST", f"repos/{repo}/issues/{pr['number']}/comments", "-f", f"body={NO_ISSUE_MESSAGE % repo}")
    write("api", "graphql", "-f", "query=mutation($id: ID!) { convertPullRequestToDraft(input: {pullRequestId: $id}) "
          "{ clientMutationId } }", "-f", f"id={pr['id']}")
    return True


def main():
    repo = os.environ["REPO"]
    write = (lambda *args: None) if os.environ.get("DRY_RUN") else gh
    pulls = settled_pulls(repo)
    decisions = {}
    for pr in pulls:
        agreed = pr["isDraft"] or not is_feature(pr) or has_agreed_issue(repo, pr)
        label = decide(pr, agreed)
        if not agreed and back_to_draft(repo, pr, write):
            print(f"#{pr['number']}: back to draft, no agreed issue")
            label = decide({**pr, "isDraft": True}, agreed)
        decisions[pr["number"], pr["author"]["login"]] = label
    wanted = queue(decisions)
    for pr in pulls:
        number, have = pr["number"], names(pr["labels"]) & LABELS
        if not pr["isDraft"] and pr["mergeable"] == "UNKNOWN" and wanted[number] != AUTHOR:
            print(f"#{number}: conflicts still unknown, left as it is until the next run")
            continue
        want = {wanted[number]} - {None}
        print(f"#{number}: {wanted[number]}" + ("" if have == want else f" (was {', '.join(sorted(have)) or 'nothing'})"))
        for label in want - have:
            write("api", "--method", "POST", f"repos/{repo}/issues/{number}/labels", "-f", f"labels[]={label}")
        for label in have - want:
            write("api", "--method", "DELETE", f"repos/{repo}/issues/{number}/labels/{label.replace(' ', '%20')}")


if __name__ == "__main__":
    sys.exit(main())
