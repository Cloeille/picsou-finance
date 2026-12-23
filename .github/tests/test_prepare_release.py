"""The release commit (.github/scripts/prepare_release.py)."""

from pathlib import Path
import shutil
import sys
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / ".github/scripts"))
import prepare_release as release  # noqa: E402

FILES = ("CHANGELOG.md", "frontend/package.json", "frontend/src/lib/whats-new-latest.ts", "frontend/src/lib/whats-new-archive.ts",
         "desktop/src-tauri/Cargo.toml", "desktop/src-tauri/Cargo.lock", "backend-rs/Cargo.toml", "backend-rs/Cargo.lock")


class PrepareReleaseTest(unittest.TestCase):
    """Runs on copies of the real files: a change of their shape must fail here, not on release day."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        for name in FILES:
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / name, self.root / name)
        shutil.copytree(ROOT / "docs", self.root / "docs", ignore=shutil.ignore_patterns("screenshots", "briefs"))
        (self.root / "docs/lessons/2030-01-01-new.md").write_text("# Lesson: a new note\n", encoding="utf-8")
        (self.root / "changelog.d").mkdir()
        (self.root / "changelog.d/x.fixed.md").write_text("- A fix.\n", encoding="utf-8")
        # On a release branch the real entry may still hold its TODO: write it here.
        latest = self.root / FILES[2]
        latest.write_text(latest.read_text(encoding="utf-8").replace(release.TODO, "Written"), encoding="utf-8")

    def read(self, name):
        return (self.root / name).read_text(encoding="utf-8")

    def state(self):
        return {path: path.read_bytes() for path in self.root.rglob("*") if path.is_file()}

    def test_it_writes_every_file_of_the_release(self):
        before = release.ENTRY.search(self.read(FILES[2])).group(1)
        self.assertEqual(release.prepare(self.root, "2030-01-02", "99.0.1"), "99.0.1")
        self.assertIn("## [99.0.1] — 2030-01-02\n\n### Fixed\n\n", self.read("CHANGELOG.md"))
        self.assertEqual(list((self.root / "changelog.d").iterdir()), [])
        self.assertIn("| [A new note](./lessons/2030-01-01-new.md) |", self.read("docs/INDEX.md"))
        entry = release.ENTRY.search(self.read(FILES[2])).group(1)
        self.assertIn("version: '99.0.1',\n  date: '2030-01-02',", entry)
        self.assertEqual(entry.count(release.TODO), 2 * len(release.LOCALES))
        moved = self.read(FILES[3]).split(release.ARCHIVE)[1].split("\n  },\n  {\n")[0]
        self.assertEqual([line.strip() for line in moved.splitlines()][1:], [line.strip() for line in before.splitlines()])

    def test_the_version_defaults_to_the_next_patch(self):
        self.assertEqual(release.next_patch("1.3.9"), "1.3.10")
        self.assertRaises(SystemExit, release.next_patch, "1.4.0-rc.1")

    def test_a_refusal_changes_nothing(self):
        release.prepare(self.root, "2030-01-02", "99.0.1")
        for name, version in (("What's New never written", "99.0.2"), ("not a version", "next")):
            before = self.state()
            with self.subTest(name), self.assertRaises(SystemExit):
                release.prepare(self.root, "2030-01-03", version)
            self.assertEqual(self.state(), before)
        latest = self.root / FILES[2]
        latest.write_text(self.read(FILES[2]).replace(release.TODO, "Written"), encoding="utf-8")
        before = self.state()
        with self.assertRaises(SystemExit):  # nothing to release
            release.prepare(self.root, "2030-01-03", "99.0.2")
        self.assertEqual(self.state(), before)

    def test_the_whats_new_texts_are_written_before_the_release_merges(self):
        entry = release.ENTRY.search((ROOT / FILES[2]).read_text(encoding="utf-8")).group(1)
        self.assertNotIn(release.TODO, entry, "write the What's New texts of this release, in every language")

    def test_the_workflow_neither_tags_nor_replaces_a_branch(self):
        workflow = yaml.safe_load((ROOT / ".github/workflows/prepare-release.yml").read_text(encoding="utf-8"))
        self.assertEqual(set(workflow[True]), {"workflow_dispatch"})
        script = workflow["jobs"]["prepare"]["steps"][-1]["run"]
        # The version comes from a form: it reaches the shell through the environment only.
        self.assertNotIn("${{", script)
        push = [line.strip() for line in script.splitlines() if line.strip().startswith("git push")]
        self.assertEqual(push, ['git push "https://x-access-token:$GH_TOKEN@github.com/$REPO.git" "$branch"'])


if __name__ == "__main__":
    unittest.main()
