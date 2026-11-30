"""The Contributors snapshot (#696) keeps humans only, ranked by commits."""

import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
_spec = importlib.util.spec_from_file_location("contributors", ROOT / ".github/scripts/contributors.py")
assert _spec and _spec.loader
contributors = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(contributors)


def entry(login, total, kind="User", additions=10, deletions=2):
    weeks = [{"w": 1767225600, "a": additions, "d": deletions, "c": total}]
    author = {"login": login, "type": kind, "avatar_url": f"https://avatars.example/{login}?v=4"}
    return {"author": author, "total": total, "weeks": weeks}


PNG = b"\x89PNG\r\n\x1a\n"


class FakeGitHub:
    """Answers the URLs contributors.py asks for and records which carried the token."""

    def __init__(self, stats, pulls=(), pending=0):
        self.stats, self.pulls, self.pending = stats, list(pulls), pending
        self.calls = []

    def __call__(self, url, token):
        self.calls.append((url, token))
        if url.endswith("/stats/contributors"):
            if self.pending:
                self.pending -= 1
                return 202, b""
            return 200, json.dumps(self.stats).encode()
        if "/pulls?" in url:
            page = int(url.rsplit("page=", 1)[1])
            return 200, json.dumps(self.pulls[(page - 1) * 100:page * 100]).encode()
        if "/users/" in url:
            return 200, json.dumps({"name": url.rsplit("/", 1)[1].title()}).encode()
        return 200, PNG


class BuildTest(unittest.TestCase):
    def test_bots_agents_and_deleted_accounts_are_left_out(self):
        stats = [
            entry("dependabot[bot]", 99, kind="Bot"),
            entry("claude", 50),
            entry("cursoragent", 19),
            entry("sisyphus-dev-ai", 6),
            entry("alice", 3),
            {"author": None, "total": 4, "weeks": []},
        ]
        snapshot = contributors.build(stats, {}, {}, {}, "2026-11-30")
        self.assertEqual([c["login"] for c in snapshot["contributors"]], ["alice"])

    def test_ranks_by_commits_then_merged_pull_requests_then_login(self):
        stats = [entry("carol", 5), entry("bob", 5), entry("alice", 9), entry("dave", 5)]
        snapshot = contributors.build(stats, {"dave": 3}, {}, {}, "2026-11-30")
        self.assertEqual([c["login"] for c in snapshot["contributors"]], ["alice", "dave", "bob", "carol"])

    def test_a_row_carries_the_name_avatar_counts_and_lines(self):
        stats = [entry("alice", 2, additions=120, deletions=7), entry("bob", 1)]
        snapshot = contributors.build(
            stats, {"alice": 4}, {"alice": " Alice Martin ", "bob": "bob"}, {"alice": "alice.png"}, "2026-11-30"
        )
        self.assertEqual(snapshot["generatedAt"], "2026-11-30")
        self.assertEqual(snapshot["contributors"], [
            {"login": "alice", "name": "Alice Martin", "avatar": "alice.png", "commits": 2,
             "mergedPullRequests": 4, "additions": 120, "deletions": 7},
            {"login": "bob", "name": None, "avatar": None, "commits": 1,
             "mergedPullRequests": 0, "additions": 10, "deletions": 2},
        ])

    def test_refuses_a_login_that_could_escape_the_avatar_folder(self):
        with self.assertRaises(ValueError):
            contributors.build([entry("../etc", 1)], {}, {}, {}, "2026-11-30")

    def test_merged_counts_skip_closed_unmerged_pull_requests(self):
        pulls = [
            {"merged_at": "2026-11-01", "user": {"login": "alice"}},
            {"merged_at": None, "user": {"login": "alice"}},
            {"merged_at": "2026-11-02", "user": {"login": "alice"}},
            {"merged_at": "2026-11-03", "user": None},
        ]
        self.assertEqual(contributors.merged_counts(pulls), {"alice": 2})

    def test_avatar_type_comes_from_the_bytes(self):
        self.assertEqual(contributors.image_extension(b"\x89PNG\r\n"), "png")
        self.assertEqual(contributors.image_extension(b"\xff\xd8\xff\xe0"), "jpg")
        self.assertEqual(contributors.image_extension(b"RIFF\0\0\0\0WEBPVP8 "), "webp")
        for data in (b"<svg onload=alert(1)>", b"RIFF\0\0\0\0WAVEfmt "):
            with self.assertRaises(ValueError):
                contributors.image_extension(data)

    def test_render_is_valid_json_with_one_contributor_per_line(self):
        snapshot = contributors.build([entry("alice", 2), entry("bob", 1)], {}, {}, {}, "2026-11-30")
        text = contributors.render(snapshot)
        self.assertEqual(json.loads(text), snapshot)
        self.assertEqual(len(text.splitlines()), 7)
        self.assertEqual(json.loads(contributors.render({"generatedAt": "x", "contributors": []}))["contributors"], [])


@mock.patch.object(contributors.time, "sleep", lambda _: None)
class CollectTest(unittest.TestCase):
    def test_waits_while_github_computes_the_statistics(self):
        github = FakeGitHub([entry("alice", 2)], pending=3)
        with mock.patch.object(contributors, "request", github):
            snapshot, _ = contributors.collect("o/r", "tok", "2026-11-30")
        self.assertEqual([c["login"] for c in snapshot["contributors"]], ["alice"])

    def test_gives_up_when_the_statistics_never_come(self):
        with mock.patch.object(contributors, "request", FakeGitHub([], pending=99)):
            with self.assertRaises(RuntimeError):
                contributors.collect("o/r", "tok", "2026-11-30")

    def test_refuses_an_empty_contributor_list(self):
        with mock.patch.object(contributors, "request", FakeGitHub([entry("dependabot[bot]", 9, kind="Bot")])):
            with self.assertRaises(RuntimeError):
                contributors.collect("o/r", "tok", "2026-11-30")

    def test_counts_merged_pull_requests_across_pages(self):
        pulls = [{"merged_at": "2026-11-01", "user": {"login": "alice"}}] * 150
        github = FakeGitHub([entry("alice", 2)], pulls=pulls)
        with mock.patch.object(contributors, "request", github):
            snapshot, _ = contributors.collect("o/r", "tok", "2026-11-30")
        self.assertEqual(snapshot["contributors"][0]["mergedPullRequests"], 150)

    def test_sends_the_token_to_the_api_only_and_skips_authors_without_commits(self):
        github = FakeGitHub([entry("alice", 2), entry("zero", 0)])
        with mock.patch.object(contributors, "request", github):
            _, images = contributors.collect("o/r", "tok", "2026-11-30")
        self.assertEqual(list(images), ["alice.png"])
        self.assertEqual(
            [url for url, _ in github.calls if not url.startswith(contributors.API)],
            ["https://avatars.example/alice?v=4&s=96"],
        )
        self.assertFalse(any("/zero" in url for url, _ in github.calls))

    def test_refuses_non_https_avatar_url(self):
        bad = entry("alice", 2)
        bad["author"]["avatar_url"] = "file:///etc/passwd"
        with mock.patch.object(contributors, "request", FakeGitHub([bad])):
            with self.assertRaises(ValueError):
                contributors.collect("o/r", "tok", "2026-11-30")


class RequestTest(unittest.TestCase):
    def test_sends_authorization_header_only_to_api_github_com(self):
        seen = []

        class FakeResponse:
            status = 200
            def read(self):
                return b"{}"
            def __enter__(self):
                return self
            def __exit__(self, *exc):
                return False

        def fake_urlopen(req, timeout=None):
            seen.append((req.full_url, req.get_header("Authorization")))
            return FakeResponse()

        with mock.patch.object(contributors.urllib.request, "urlopen", fake_urlopen):
            contributors.request("https://api.github.com/repos/o/r/stats/contributors", "secret")
            contributors.request("https://avatars.githubusercontent.com/u/1?s=96", "secret")
            contributors.request("https://api.github.com.evil.example/steal", "secret")

        self.assertEqual(seen, [
            ("https://api.github.com/repos/o/r/stats/contributors", "Bearer secret"),
            ("https://avatars.githubusercontent.com/u/1?s=96", None),
            ("https://api.github.com.evil.example/steal", None),
        ])


class WriteTest(unittest.TestCase):
    def test_replaces_the_avatars_and_the_snapshot_whole(self):
        with tempfile.TemporaryDirectory() as tmp:
            avatars, snapshot_path = Path(tmp, "contributors"), Path(tmp, "contributors.json")
            avatars.mkdir()
            (avatars / "gone.png").write_bytes(PNG)
            snapshot = contributors.build([entry("alice", 2)], {}, {}, {"alice": "alice.png"}, "2026-11-30")
            contributors.write(snapshot, {"alice.png": PNG}, snapshot_path, avatars)
            self.assertEqual(sorted(p.name for p in Path(tmp).iterdir()), ["contributors", "contributors.json"])
            self.assertEqual([p.name for p in avatars.iterdir()], ["alice.png"])
            self.assertEqual(json.loads(snapshot_path.read_text()), snapshot)

    def test_a_failed_write_leaves_the_previous_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            avatars, snapshot_path = Path(tmp, "contributors"), Path(tmp, "contributors.json")
            avatars.mkdir()
            (avatars / "old.png").write_bytes(PNG)
            snapshot_path.write_text("previous")
            with mock.patch.object(contributors, "render", side_effect=OSError("disk full")):
                with self.assertRaises(OSError):
                    contributors.write({"contributors": []}, {"new.png": PNG}, snapshot_path, avatars)
            self.assertEqual(sorted(p.name for p in Path(tmp).iterdir()), ["contributors", "contributors.json"])
            self.assertEqual([p.name for p in avatars.iterdir()], ["old.png"])
            self.assertEqual(snapshot_path.read_text(), "previous")

    def test_a_failed_snapshot_swap_rolls_back_avatars_and_cleans_staging(self):
        with tempfile.TemporaryDirectory() as tmp:
            avatars, snapshot_path = Path(tmp, "contributors"), Path(tmp, "contributors.json")
            avatars.mkdir()
            (avatars / "old.png").write_bytes(PNG)
            snapshot_path.write_text("previous")
            snapshot = contributors.build([entry("alice", 2)], {}, {}, {"alice": "alice.png"}, "2026-11-30")
            real_replace = contributors.os.replace

            def fail_on_snapshot(src, dst):
                if Path(dst) == snapshot_path:
                    raise OSError("rename failed")
                return real_replace(src, dst)

            with mock.patch.object(contributors.os, "replace", side_effect=fail_on_snapshot):
                with self.assertRaises(OSError):
                    contributors.write(snapshot, {"alice.png": PNG}, snapshot_path, avatars)
            self.assertEqual(sorted(p.name for p in Path(tmp).iterdir()), ["contributors", "contributors.json"])
            self.assertEqual([p.name for p in avatars.iterdir()], ["old.png"])
            self.assertEqual(snapshot_path.read_text(), "previous")


class CommittedSnapshotTest(unittest.TestCase):
    def test_the_bundled_avatars_are_exactly_those_the_snapshot_names(self):
        snapshot = json.loads(contributors.SNAPSHOT.read_text(encoding="utf-8"))
        named = {c["avatar"] for c in snapshot["contributors"] if c["avatar"]}
        self.assertEqual({p.name for p in contributors.AVATARS.iterdir()}, named)

    def test_the_committed_snapshot_contains_no_automated_accounts(self):
        snapshot = json.loads(contributors.SNAPSHOT.read_text(encoding="utf-8"))
        automated = [
            c["login"]
            for c in snapshot["contributors"]
            if contributors.is_automated({"login": c["login"], "type": "User"})
        ]
        self.assertEqual(automated, [])


if __name__ == "__main__":
    unittest.main()
