"""CHANGELOG fragments are checked on every pull request and assembled at release time."""

import importlib.util
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / ".github/scripts/changelog.py"
_spec = importlib.util.spec_from_file_location("changelog", SCRIPT)
changelog = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(changelog)

HEAD = "# Changelog\n\nIntro.\n\n"
OLD = "## [1.3.4] — 2026-11-20\n\n### Fixed\n\n- Old fix.\n"


class ChangelogFragmentsTest(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.folder = Path(self._tmp.name)

    def tearDown(self):
        self._tmp.cleanup()

    def write(self, name, text):
        (self.folder / name).write_text(text, encoding="utf-8")

    def test_fragments_and_unreleased_entries_land_in_one_release_section(self):
        self.write("961-local-dates.fixed.md", "- **Local dates.** Today is the local day.\n")
        self.write("950-chart.fixed.md", "- **Charts.** Axis dates are local.\n  Second line.\n")
        self.write("900-sso.added.md", "- **SSO.** Sign in with OIDC.\n")
        self.write("README.md", "How to write a fragment.\n")
        text = HEAD + "## [Unreleased]\n\n### Fixed\n\n- Inline fix.\n\n### Notes\n\n- A note.\n\n" + OLD
        new, used = changelog.release(text, self.folder, "1.3.5", "2026-12-01")
        self.assertEqual(new, HEAD + (
            "## [Unreleased]\n\n## [1.3.5] — 2026-12-01\n\n"
            "### Added\n\n- **SSO.** Sign in with OIDC.\n\n"
            "### Fixed\n\n- Inline fix.\n- **Charts.** Axis dates are local.\n  Second line.\n"
            "- **Local dates.** Today is the local day.\n\n"
            "### Notes\n\n- A note.\n\n"
        ) + OLD)
        self.assertEqual(sorted(p.name for p in used), ["900-sso.added.md", "950-chart.fixed.md", "961-local-dates.fixed.md"])

    def test_a_repeated_heading_under_unreleased_keeps_every_entry(self):
        text = HEAD + "## [Unreleased]\n\n### Fixed\n\n- First.\n\n### Added\n\n- New.\n\n### Fixed\n\n- Second.\n\n" + OLD
        new, _ = changelog.release(text, self.folder, "1.3.5", "2026-12-01")
        self.assertIn("### Added\n\n- New.\n\n### Fixed\n\n- First.\n- Second.\n\n## [1.3.4]", new)

    def test_an_unreleased_section_alone_still_releases(self):
        text = HEAD + "## [Unreleased]\n\n### Changed\n\n- A change.\n\n" + OLD
        new, used = changelog.release(text, self.folder, "1.3.5", "2026-12-01")
        self.assertIn("## [Unreleased]\n\n## [1.3.5] — 2026-12-01\n\n### Changed\n\n- A change.\n\n## [1.3.4]", new)
        self.assertEqual(used, [])

    def test_release_refuses_an_empty_release_a_known_version_and_a_bad_date(self):
        empty = HEAD + "## [Unreleased]\n\n" + OLD
        with self.assertRaisesRegex(ValueError, "nothing to release"):
            changelog.release(empty, self.folder, "1.3.5", "2026-12-01")
        self.write("a.fixed.md", "- x\n")
        with self.assertRaisesRegex(ValueError, "already has"):
            changelog.release(empty, self.folder, "1.3.4", "2026-12-01")
        with self.assertRaisesRegex(ValueError, "not a date"):
            changelog.release(empty, self.folder, "1.3.5", "tomorrow")

    def test_check_rejects_unknown_sections_headings_and_prose(self):
        self.write("ok.security.md", "- Fine.\n")
        self.write("bad.feature.md", "- Wrong section.\n")
        self.write("prose.fixed.md", "Not a list item.\n")
        self.write("heading.changed.md", "- Item\n### Changed\n")
        found, errors = changelog.fragments(self.folder)
        self.assertEqual([p.name for p, _, _ in found], ["ok.security.md"])
        self.assertEqual(sorted(e.split(":")[0] for e in errors), ["bad.feature.md", "heading.changed.md", "prose.fixed.md"])
        with self.assertRaises(ValueError):
            changelog.release(HEAD + "## [Unreleased]\n\n" + OLD, self.folder, "1.3.5", "2026-12-01")

    def test_the_repository_fragments_pass_the_check(self):
        result = subprocess.run([sys.executable, str(SCRIPT), "check"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
