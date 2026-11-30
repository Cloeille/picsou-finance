"""Snapshot of the repository's contributors for the in-app Contributors page (#696).

    contributors.py [REPO]   writes frontend/src/pages/settings/contributors.json and the
                             avatars under frontend/public/contributors/

Reads the GitHub REST API, with GH_TOKEN or GITHUB_TOKEN when set; the token goes to
api.github.com only, never to the avatar host. stats/contributors lists the top 100 authors and
leaves out commits whose author account was deleted. The release builds run it
before building the SPA, so each version ships the contributors of its own commit and the page
makes no request at runtime. Nothing is written unless every call succeeded, and the new files
replace the old ones by rename: a failed refresh leaves the committed snapshot in place.
"""

from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import shutil
import sys
import time
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
SNAPSHOT = ROOT / "frontend/src/pages/settings/contributors.json"
AVATARS = ROOT / "frontend/public/contributors"
API = "https://api.github.com"
LOGIN = re.compile(r"^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$")
# Accounts that commit for a person or a tool, not a contributor of their own.
AGENT_LOGINS = frozenset({
    "claude",
    "copilot",
    "copilot-swe-agent",
    "cursoragent",
    "sisyphus-dev-ai",
    "web-flow",
})
IMAGE_TYPES = ((b"\x89PNG", "png"), (b"\xff\xd8\xff", "jpg"), (b"GIF8", "gif"))
AVATAR_SIZE = 96
MAX_NAME = 80


def is_automated(author):
    login = author["login"]
    return author.get("type") != "User" or login.endswith("[bot]") or login.lower() in AGENT_LOGINS


def credited(stats):
    """The entries the page lists: a human account with at least one commit and a safe login."""
    entries = []
    for entry in stats:
        author = entry.get("author")
        if not author or is_automated(author) or not entry["total"]:
            continue
        if not LOGIN.fullmatch(author["login"]):
            raise ValueError(f"unexpected GitHub login {author['login']!r}")
        entries.append(entry)
    return entries


def build(stats, merged_prs, names, avatars, generated_at):
    """The snapshot: humans only, most commits first, then merged pull requests, then login."""
    contributors = []
    for entry in credited(stats):
        login = entry["author"]["login"]
        name = (names.get(login) or "").strip()[:MAX_NAME]
        contributors.append({
            "login": login,
            "name": name if name and name != login else None,
            "avatar": avatars.get(login),
            "commits": entry["total"],
            "mergedPullRequests": merged_prs.get(login, 0),
            "additions": sum(week["a"] for week in entry["weeks"]),
            "deletions": sum(week["d"] for week in entry["weeks"]),
        })
    contributors.sort(key=lambda c: (-c["commits"], -c["mergedPullRequests"], c["login"].lower()))
    return {"generatedAt": generated_at, "contributors": contributors}


def render(snapshot):
    """One contributor per line, so a release diff reads as the people it adds or moves."""
    rows = ",\n".join("    " + json.dumps(c, ensure_ascii=False) for c in snapshot["contributors"])
    body = f"\n{rows}\n  " if rows else ""
    return f'{{\n  "generatedAt": {json.dumps(snapshot["generatedAt"])},\n  "contributors": [{body}]\n}}\n'


def merged_counts(pulls):
    counts = {}
    for pull in pulls:
        if pull.get("merged_at") and pull.get("user"):
            login = pull["user"]["login"]
            counts[login] = counts.get(login, 0) + 1
    return counts


def image_extension(data):
    for magic, extension in IMAGE_TYPES:
        if data.startswith(magic):
            return extension
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        return "webp"
    raise ValueError("avatar is not a PNG, JPEG, GIF or WebP image")


def request(url, token):
    headers = {"Accept": "application/vnd.github+json", "User-Agent": "picsou-contributors"}
    if token and url.startswith(f"{API}/"):
        headers["Authorization"] = f"Bearer {token}"
    with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=30) as response:
        return response.status, response.read()


def fetch_json(url, token):
    status, body = request(url, token)
    return status, json.loads(body) if body else None


def fetch_stats(repo, token, attempts=10):
    """GitHub answers 202 while it computes the statistics; ask again until they are ready."""
    for _ in range(attempts):
        status, body = fetch_json(f"{API}/repos/{repo}/stats/contributors", token)
        if status == 200 and isinstance(body, list):
            return body
        time.sleep(3)
    raise RuntimeError("GitHub did not compute the contributor statistics in time")


def fetch_pulls(repo, token):
    pulls, page = [], 1
    while True:
        _, batch = fetch_json(f"{API}/repos/{repo}/pulls?state=closed&per_page=100&page={page}", token)
        if not batch:
            return pulls
        pulls.extend(batch)
        page += 1


def collect(repo, token, today):
    """Every call first: the snapshot and the avatar bytes, or an exception and nothing to write."""
    stats = credited(fetch_stats(repo, token))
    if not stats:
        raise RuntimeError("GitHub returned no human contributor")
    names, images = {}, {}
    for entry in stats:
        author = entry["author"]
        login = author["login"]
        names[login] = (fetch_json(f"{API}/users/{login}", token)[1] or {}).get("name")
        url = author["avatar_url"]
        if not isinstance(url, str) or not url.startswith("https://"):
            raise ValueError(f"unexpected avatar URL {url!r}")
        _, data = request(f"{url}{'&' if '?' in url else '?'}s={AVATAR_SIZE}", token)
        images[f"{login}.{image_extension(data)}"] = data
    avatars = {name.rsplit(".", 1)[0]: name for name in images}
    return build(stats, merged_counts(fetch_pulls(repo, token)), names, avatars, today), images


def write(snapshot, images, snapshot_path=SNAPSHOT, avatars_dir=AVATARS):
    """Swap in the new avatars and snapshot whole: a failed write leaves the previous ones."""
    staged = avatars_dir.with_name(avatars_dir.name + ".new")
    old = avatars_dir.with_name(avatars_dir.name + ".old")
    pending = snapshot_path.with_name(snapshot_path.name + ".new")
    shutil.rmtree(staged, ignore_errors=True)
    shutil.rmtree(old, ignore_errors=True)
    pending.unlink(missing_ok=True)
    moved_old = False
    swapped_avatars = False
    try:
        staged.mkdir(parents=True)
        for name, data in images.items():
            (staged / name).write_bytes(data)
        pending.write_text(render(snapshot), encoding="utf-8")
        if avatars_dir.exists():
            os.replace(avatars_dir, old)
            moved_old = True
        os.replace(staged, avatars_dir)
        swapped_avatars = True
        os.replace(pending, snapshot_path)
    except BaseException:
        if swapped_avatars:
            shutil.rmtree(avatars_dir, ignore_errors=True)
        if moved_old and old.exists() and not avatars_dir.exists():
            os.replace(old, avatars_dir)
        shutil.rmtree(staged, ignore_errors=True)
        pending.unlink(missing_ok=True)
        raise
    shutil.rmtree(old, ignore_errors=True)


def main(repo):
    token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
    snapshot, images = collect(repo, token, datetime.now(timezone.utc).date().isoformat())
    write(snapshot, images)
    print(f"{len(snapshot['contributors'])} contributors written to {SNAPSHOT.relative_to(ROOT)}")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else os.environ.get("GITHUB_REPOSITORY", "Cloeille/picsou-finance"))
