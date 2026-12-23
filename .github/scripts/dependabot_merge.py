"""Merge a green Dependabot pull request that holds minor and patch updates only.

  REPO=<owner/name> BRANCH=<head branch> SHA=<commit whose whole CI run is green> dependabot_merge.py

Merged only when every condition holds; otherwise the script says which one failed and a maintainer decides:

- the branch is one of the minor-and-patch groups of .github/dependabot.yml, from an ecosystem in
  ECOSYSTEMS. Two are left out: `pip` holds the browsers that sign in to the banks, and CI cannot see a
  bank refuse a new one; `github_actions` changes workflow files, which GitHub forbids to GITHUB_TOKEN;
- Dependabot wrote every commit, each one signed by GitHub, and only manifests and lockfiles changed;
- the tested commit is still the head: a later push needs its own green run.
"""

import json
import os
import re
import subprocess
import sys

ECOSYSTEMS = ("bun", "cargo", "docker", "docker_compose")
BOT = "dependabot[bot]"
GROUP = re.compile(rf"dependabot/({'|'.join(ECOSYSTEMS)})/.+-minor-and-patch-[0-9a-f]+")
MANIFEST = re.compile(
    r"(.*/)?(package\.json|bun\.lock|Cargo\.toml|Cargo\.lock|Dockerfile[^/]*|(docker-)?compose[^/]*\.ya?ml)")


def refusal(repo, branch, sha, pull, commits, files):
    """Why this pull request needs a maintainer, or None."""
    if not GROUP.fullmatch(branch):
        return "not a minor-and-patch group"
    if pull["user"]["login"] != BOT or (pull["head"]["repo"] or {}).get("full_name") != repo:
        return "not opened by Dependabot from this repository"
    if pull["state"] != "open" or pull["draft"] or pull["base"]["ref"] != "main":
        return "not open against main"
    if pull["head"]["sha"] != sha:
        return "a newer commit replaced the tested one"
    if not commits or any((c["author"] or {}).get("login") != BOT or not c["commit"]["verification"]["verified"] for c in commits):
        return "someone else committed to the branch"
    other = [f["filename"] for f in files if not MANIFEST.fullmatch(f["filename"])]
    return f"changes more than manifests: {', '.join(other)}" if other else None


def gh(*args):
    try:
        return subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout
    except subprocess.CalledProcessError as exc:
        print(exc.stderr, file=sys.stderr)
        raise


def pages(endpoint):
    return [item for page in json.loads(gh("api", "--paginate", "--slurp", endpoint)) for item in page]


def main():
    repo, branch, sha = os.environ["REPO"], os.environ["BRANCH"], os.environ["SHA"]
    owner = repo.split("/")[0]
    pulls = json.loads(gh("api", "--method", "GET", f"repos/{repo}/pulls", "-f", "state=open", "-f", f"head={owner}:{branch}"))
    if len(pulls) != 1:
        print(f"{branch}: {len(pulls)} open pull requests, nothing to merge")
        return
    pull = pulls[0]
    endpoint = f"repos/{repo}/pulls/{pull['number']}"
    reason = refusal(repo, branch, sha, pull, pages(f"{endpoint}/commits?per_page=100"), pages(f"{endpoint}/files?per_page=100"))
    if reason:
        print(f"#{pull['number']}: left to a maintainer, {reason}")
        return
    # `sha` makes GitHub refuse the merge if a push landed since the read above.
    gh("api", "--method", "PUT", f"{endpoint}/merge", "-f", f"sha={sha}", "-f", "merge_method=squash")
    print(f"#{pull['number']}: merged")


if __name__ == "__main__":
    sys.exit(main())
