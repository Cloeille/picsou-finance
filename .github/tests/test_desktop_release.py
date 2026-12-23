"""The desktop release helpers and README stable download links."""

from datetime import datetime, timezone
from fnmatch import fnmatch
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / ".github/scripts"))

import desktop_release  # noqa: E402

WORKFLOW_PATH = ROOT / ".github/workflows/desktop-release.yml"
CI_WORKFLOW_PATH = ROOT / ".github/workflows/ci.yml"
MAKEFILE_PATH = ROOT / "Makefile"
README_PATH = ROOT / "README.md"
LATEST_DOWNLOAD_RE = re.compile(r"releases/latest/download/([^\s)\"'<>]+)")
SAMPLE_RELEASE_ASSETS = (
    "Picsou_1.3.0_aarch64.dmg",
    "Picsou_1.3.0_amd64.AppImage",
    "Picsou_1.3.0_amd64.AppImage.sig",
    "Picsou_1.3.0_x64-setup.exe",
    "Picsou_1.3.0_x64-setup.exe.sig",
    "Picsou.app.tar.gz",
    "Picsou.app.tar.gz.sig",
    "latest.json",
)


def _publish_run_script():
    workflow = yaml.safe_load(WORKFLOW_PATH.read_text(encoding="utf-8"))
    for step in workflow["jobs"]["publish"]["steps"]:
        run = step.get("run", "")
        if "gh release upload" in run:
            return run
    raise AssertionError("publish job has no 'gh release upload' step")


def _extract_copy_block(run_script):
    match = re.search(r"(?ms)^shopt -s nullglob\n.*?^shopt -u nullglob$", run_script)
    if not match:
        raise AssertionError("publish step has no nullglob copy block")
    return match.group(0)


def _extract_upload_globs(run_script):
    for line in run_script.splitlines():
        tokens = shlex.split(line, comments=True)
        if tokens[:3] == ["gh", "release", "upload"]:
            globs = []
            skip_next = False
            for token in tokens[4:]:
                if skip_next:
                    skip_next = False
                    continue
                if token in ("-R", "--repo"):
                    skip_next = True
                    continue
                if token.startswith("-"):
                    continue
                globs.append(token)
            return globs
    raise AssertionError("publish step has no 'gh release upload' command")


def _run_copy_block(copy_block, asset_names):
    with tempfile.TemporaryDirectory() as tmp:
        dist = Path(tmp)
        for name in asset_names:
            (dist / name).write_bytes(b"")
        result = subprocess.run(
            ["bash", "-e", "-c", copy_block],
            cwd=dist,
            capture_output=True,
            text=True,
        )
        created = {path.name for path in dist.iterdir()} - set(asset_names)
        all_files = {path.name for path in dist.iterdir()}
        return result, created, all_files


def _readme_download_names(readme_text):
    return set(LATEST_DOWNLOAD_RE.findall(readme_text))


class DesktopReleaseTest(unittest.TestCase):
    def test_only_a_semver_tag_is_a_release(self):
        self.assertEqual(desktop_release.version("1.3.0"), "1.3.0")
        self.assertEqual(desktop_release.version("v1.3.0"), "1.3.0")
        self.assertEqual(desktop_release.version("1.3.0-rc.1"), "1.3.0-rc.1")
        for tag in ("1.3", "latest", "v01.3.0", "1.3.0 ", "1.3.0\n"):
            with self.subTest(tag=tag), self.assertRaises(SystemExit):
                desktop_release.version(tag)

    def test_the_stamp_moves_the_shell_version_and_nothing_else(self):
        with tempfile.TemporaryDirectory() as tmp:
            shell = Path(tmp)
            (shell / "Cargo.toml").write_text(
                '[package]\nname = "picsou-desktop"\nversion = "1.1.0"\n\n[dependencies]\nsemver = "1"\n', encoding="utf-8"
            )
            (shell / "Cargo.lock").write_text(
                '[[package]]\nname = "semver"\nversion = "1.0.26"\n\n[[package]]\nname = "picsou-desktop"\nversion = "1.1.0"\n',
                encoding="utf-8",
            )
            self.assertEqual(desktop_release.stamp("v1.3.0", shell), "1.3.0")
            self.assertIn('version = "1.3.0"', (shell / "Cargo.toml").read_text(encoding="utf-8"))
            self.assertIn('semver = "1"', (shell / "Cargo.toml").read_text(encoding="utf-8"))
            lock = (shell / "Cargo.lock").read_text(encoding="utf-8")
            self.assertIn('name = "picsou-desktop"\nversion = "1.3.0"', lock)
            self.assertIn('name = "semver"\nversion = "1.0.26"', lock)

    def test_the_real_shell_has_one_version_to_stamp(self):
        # tauri.conf.json carries none, so the bundle, the updater and the backups read Cargo.toml.
        self.assertNotIn('"version"', (ROOT / "desktop/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shell = root / "shell"
            backend = root / "backend"
            shell.mkdir()
            backend.mkdir()
            for name in ("Cargo.toml", "Cargo.lock"):
                (shell / name).write_text((ROOT / "desktop/src-tauri" / name).read_text(encoding="utf-8"), encoding="utf-8")
                (backend / name).write_text((ROOT / "backend-rs" / name).read_text(encoding="utf-8"), encoding="utf-8")
            self.assertEqual(desktop_release.stamp("9.9.9", shell, backend), "9.9.9")
            self.assertIn('version = "9.9.9"', (shell / "Cargo.toml").read_text(encoding="utf-8"))
            self.assertIn('name = "picsou-desktop"\nversion = "9.9.9"', (shell / "Cargo.lock").read_text(encoding="utf-8"))
            self.assertIn('name = "picsou"\nversion = "9.9.9"', (shell / "Cargo.lock").read_text(encoding="utf-8"))
            self.assertIn('version = "9.9.9"', (backend / "Cargo.toml").read_text(encoding="utf-8"))
            self.assertIn('name = "picsou"\nversion = "9.9.9"', (backend / "Cargo.lock").read_text(encoding="utf-8"))

    def test_the_stamp_moves_both_shell_and_backend_and_is_atomic_on_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shell = root / "shell"
            backend = root / "backend"
            shell.mkdir()
            backend.mkdir()
            (shell / "Cargo.toml").write_text(
                '[package]\nname = "picsou-desktop"\nversion = "1.3.4"\n\n[dependencies]\npicsou = { path = "../../backend-rs" }\nsemver = "1"\n',
                encoding="utf-8",
            )
            (shell / "Cargo.lock").write_text(
                '[[package]]\nname = "picsou"\nversion = "1.3.4"\n\n'
                '[[package]]\nname = "picsou-desktop"\nversion = "1.3.4"\n\n'
                '[[package]]\nname = "semver"\nversion = "1.0.26"\n',
                encoding="utf-8",
            )
            (backend / "Cargo.toml").write_text(
                '[package]\nname = "picsou"\nversion = "1.3.4"\n\n[dependencies]\npicsou-db-macros = { path = "macros" }\n',
                encoding="utf-8",
            )
            (backend / "Cargo.lock").write_text(
                '[[package]]\nname = "picsou-db-macros"\nversion = "0.1.0"\n',
                encoding="utf-8",
            )
            # Missing picsou in backend/Cargo.lock must fail without mutating shell/Cargo.toml.
            with self.assertRaises(SystemExit):
                desktop_release.stamp("v1.3.5", shell, backend)
            self.assertIn('version = "1.3.4"', (shell / "Cargo.toml").read_text(encoding="utf-8"))

            (backend / "Cargo.lock").write_text(
                '[[package]]\nname = "picsou"\nversion = "1.3.4"\n\n'
                '[[package]]\nname = "picsou-db-macros"\nversion = "0.1.0"\n',
                encoding="utf-8",
            )
            self.assertEqual(desktop_release.stamp("v1.3.5", shell, backend), "1.3.5")
            self.assertIn('version = "1.3.5"', (shell / "Cargo.toml").read_text(encoding="utf-8"))
            self.assertIn('version = "1.3.5"', (backend / "Cargo.toml").read_text(encoding="utf-8"))
            self.assertIn('name = "picsou-desktop"\nversion = "1.3.5"', (shell / "Cargo.lock").read_text(encoding="utf-8"))
            self.assertIn('name = "picsou"\nversion = "1.3.5"', (shell / "Cargo.lock").read_text(encoding="utf-8"))
            self.assertIn('name = "picsou"\nversion = "1.3.5"', (backend / "Cargo.lock").read_text(encoding="utf-8"))
            self.assertIn('name = "picsou-db-macros"\nversion = "0.1.0"', (backend / "Cargo.lock").read_text(encoding="utf-8"))

    def test_app_and_crate_versions_are_aligned(self):
        version = desktop_release.check_versions()
        self.assertEqual(version, desktop_release.version(version))

    def test_linux_desktop_uses_fixed_glib(self):
        # RUSTSEC-2024-0429 affects VariantStrIter. A newer direct dependency can
        # coexist with an older copy still used by GTK or the tray on Linux.
        lock = (ROOT / "desktop/src-tauri/Cargo.lock").read_text(encoding="utf-8")
        versions = desktop_release._cargo_lock_pattern("glib").findall(lock)
        self.assertTrue(versions, "expected the Linux GTK dependency in the desktop lockfile")
        for _, version in versions:
            with self.subTest(glib=version):
                major, minor, _ = version.split(".", 2)
                self.assertGreaterEqual((int(major), int(minor)), (0, 20))

    def test_check_versions_rejects_drift_in_any_manifest_or_lockfile(self):
        def make_tree(root, *, pkg="1.3.4", shell_toml="1.3.4", shell_lock_desktop="1.3.4",
                      shell_lock_backend="1.3.4", backend_toml="1.3.4", backend_lock="1.3.4"):
            (root / "frontend").mkdir(parents=True, exist_ok=True)
            (root / "desktop/src-tauri").mkdir(parents=True, exist_ok=True)
            (root / "backend-rs").mkdir(parents=True, exist_ok=True)
            (root / "frontend/package.json").write_text(f'{{"name": "picsou", "version": "{pkg}"}}\n', encoding="utf-8")
            (root / "desktop/src-tauri/Cargo.toml").write_text(
                f'[package]\nname = "picsou-desktop"\nversion = "{shell_toml}"\n', encoding="utf-8"
            )
            (root / "desktop/src-tauri/Cargo.lock").write_text(
                f'[[package]]\nname = "picsou"\nversion = "{shell_lock_backend}"\n\n'
                f'[[package]]\nname = "picsou-desktop"\nversion = "{shell_lock_desktop}"\n',
                encoding="utf-8",
            )
            (root / "backend-rs/Cargo.toml").write_text(
                f'[package]\nname = "picsou"\nversion = "{backend_toml}"\n', encoding="utf-8"
            )
            (root / "backend-rs/Cargo.lock").write_text(
                f'[[package]]\nname = "picsou"\nversion = "{backend_lock}"\n', encoding="utf-8"
            )

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_tree(root)
            self.assertEqual(desktop_release.check_versions(root=root), "1.3.4")
            self.assertEqual(desktop_release.check_versions("1.3.4", root=root), "1.3.4")
            with self.assertRaises(SystemExit):
                desktop_release.check_versions("1.3.5", root=root)

        for field in ("shell_toml", "shell_lock_desktop", "shell_lock_backend", "backend_toml", "backend_lock"):
            with self.subTest(drifted=field), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                make_tree(root, **{field: "1.2.2"})
                with self.assertRaises(SystemExit):
                    desktop_release.check_versions(root=root)

    def test_desktop_release_workflow_passes_vite_app_version_to_spa_build(self):
        workflow = yaml.safe_load(WORKFLOW_PATH.read_text(encoding="utf-8"))
        steps = workflow["jobs"]["build"]["steps"]
        by_name = {step.get("name"): (idx, step) for idx, step in enumerate(steps) if step.get("name")}
        stamp_idx, stamp_step = by_name["Stamp the release version"]
        spa_idx, spa_step = by_name["Build the SPA"]

        self.assertLess(stamp_idx, spa_idx)
        self.assertIn('VERSION=$VERSION', stamp_step["run"])
        self.assertIn("GITHUB_ENV", stamp_step["run"])
        self.assertEqual(spa_step.get("env", {}).get("VITE_APP_VERSION"), "${{ env.VERSION }}")

    def test_makefile_release_target_checks_version_alignment(self):
        makefile = MAKEFILE_PATH.read_text(encoding="utf-8")
        match = re.search(r"(?ms)^release:\n((?:\t.*\n)+)", makefile)
        self.assertIsNotNone(match, "Makefile has no release target")
        recipe = match.group(1)
        self.assertIn("desktop_release.py check-versions", recipe)
        self.assertLess(recipe.index("desktop_release.py check-versions"), recipe.index("git tag"))

    def test_ci_runs_workflow_inventory_when_version_manifests_change(self):
        workflow = yaml.safe_load(CI_WORKFLOW_PATH.read_text(encoding="utf-8"))
        filter_step = next(step for step in workflow["jobs"]["changes"]["steps"] if step.get("id") == "filter")
        filters = yaml.safe_load(filter_step["with"]["filters"])
        watched = set()
        for item in filters["workflow-inventory"]:
            if isinstance(item, list):
                watched.update(item)
            else:
                watched.add(item)
        for path in (
            "frontend/package.json",
            "desktop/src-tauri/Cargo.toml",
            "desktop/src-tauri/Cargo.lock",
            "backend-rs/Cargo.toml",
            "backend-rs/Cargo.lock",
        ):
            with self.subTest(path=path):
                self.assertIn(path, watched)

    def test_a_release_build_checks_the_latest_release(self):
        overlay = desktop_release.config(" PUBKEY\n", "o/r")
        self.assertIs(overlay["bundle"]["createUpdaterArtifacts"], True)
        self.assertEqual(overlay["plugins"]["updater"], {
            "pubkey": "PUBKEY",
            "endpoints": ["https://github.com/o/r/releases/latest/download/latest.json"],
            "windows": {"installMode": "passive"},
        })
        # Apart from `endpoints`, where a failed check of the releases would fall back to it.
        self.assertEqual(overlay["plugins"]["picsou"], {
            "nightlyEndpoint": "https://github.com/o/r/releases/download/nightly/latest.json",
        })
        with self.assertRaises(SystemExit):
            desktop_release.config("  ", "o/r")

    def test_a_nightly_sits_between_two_releases(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "frontend").mkdir()
            (root / "frontend/package.json").write_text('{"version": "1.3.16"}', encoding="utf-8")
            nightly = desktop_release.nightly_version("2026-12-23T10:16:28Z", root)
            self.assertEqual(nightly, "1.3.17-nightly.202612231016")
            # The same instant in another time zone: main has commits from several.
            self.assertEqual(desktop_release.nightly_version("2026-12-23T11:16:28+01:00", root), nightly)
            # The updater accepts it, and compares its last part as a number.
            self.assertEqual(desktop_release.version(nightly), nightly)
            self.assertTrue(nightly.rsplit(".", 1)[1].isdigit())

    def test_latest_json_points_at_each_installer_of_this_tag(self):
        with tempfile.TemporaryDirectory() as tmp:
            exe = Path(tmp) / "Picsou_1.3.0_x64-setup.exe"
            appimage = Path(tmp) / "Picsou_1.3.0_amd64.AppImage"
            app = Path(tmp) / "Picsou.app.tar.gz"
            for installer, sig in ((exe, "V0lO"), (appimage, "TElO"), (app, "TUFD")):
                installer.write_bytes(b"x")
                Path(f"{installer}.sig").write_text(sig + "\n", encoding="utf-8")
            now = datetime(2026, 11, 15, 20, 0, tzinfo=timezone.utc)
            installers = {"windows-x86_64": exe, "linux-x86_64": appimage, "darwin-aarch64": app}
            self.assertEqual(desktop_release.manifest("v1.3.0", "o/r", installers, now), {
                "version": "1.3.0",
                "notes": "https://github.com/o/r/releases/tag/v1.3.0",
                "pub_date": "2026-11-15T20:00:00Z",
                "platforms": {
                    "darwin-aarch64": {
                        "signature": "TUFD",
                        "url": "https://github.com/o/r/releases/download/v1.3.0/Picsou.app.tar.gz",
                    },
                    "linux-x86_64": {
                        "signature": "TElO",
                        "url": "https://github.com/o/r/releases/download/v1.3.0/Picsou_1.3.0_amd64.AppImage",
                    },
                    "windows-x86_64": {
                        "signature": "V0lO",
                        "url": "https://github.com/o/r/releases/download/v1.3.0/Picsou_1.3.0_x64-setup.exe",
                    },
                },
            })
            nightly = desktop_release.manifest("nightly", "o/r", installers, now, "1.3.1-nightly.202611152000")
            self.assertEqual(nightly["version"], "1.3.1-nightly.202611152000")
            self.assertEqual(nightly["platforms"]["darwin-aarch64"]["url"],
                             "https://github.com/o/r/releases/download/nightly/Picsou.app.tar.gz")
            with self.assertRaises(SystemExit):  # `nightly` is no version by itself
                desktop_release.manifest("nightly", "o/r", installers, now)
            with self.assertRaises(SystemExit):  # a release that lost one installer
                desktop_release.manifest("v1.3.0", "o/r", {"windows-x86_64": exe}, now)
            Path(f"{exe}.sig").write_text("\n", encoding="utf-8")
            with self.assertRaises(SystemExit):
                desktop_release.manifest("v1.3.0", "o/r", installers, now)

    def test_release_build_restores_bun_and_cargo_registry_caches_without_saving(self):
        release_workflow = yaml.safe_load(WORKFLOW_PATH.read_text(encoding="utf-8"))
        ci_workflow = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8"))
        steps = release_workflow["jobs"]["build"]["steps"]

        cache_steps = [
            (index, step) for index, step in enumerate(steps)
            if "actions/cache" in step.get("uses", "") or "rust-cache" in step.get("uses", "")
        ]
        self.assertTrue(cache_steps, "desktop-release.yml must restore dependency caches")
        for _, step in cache_steps:
            # Tag builds must only restore caches saved on main, never write unreachable tag-scoped caches.
            self.assertTrue(
                step["uses"].startswith("actions/cache/restore@"),
                f"unexpected cache action in desktop-release.yml: {step['uses']}",
            )

        stamp_idx = next(i for i, s in enumerate(steps) if "desktop_release.py stamp" in s.get("run", ""))
        spa_idx = next(i for i, s in enumerate(steps) if "bun install" in s.get("run", ""))
        build_idx = next(i for i, s in enumerate(steps) if "@tauri-apps/cli@" in s.get("run", ""))

        bun_idx, bun_step = next(
            (i, s) for i, s in cache_steps if s.get("with", {}).get("path") == "~/.bun/install/cache"
        )
        ci_bun_step = next(
            s for s in ci_workflow["jobs"]["desktop-macos"]["steps"]
            if s.get("uses", "").startswith("actions/cache@")
            and s.get("with", {}).get("path") == "~/.bun/install/cache"
        )
        self.assertLess(bun_idx, spa_idx)
        self.assertEqual(bun_step["with"]["path"], ci_bun_step["with"]["path"])
        self.assertEqual(bun_step["with"]["key"], ci_bun_step["with"]["key"])
        self.assertEqual(bun_step["with"]["restore-keys"], "bun-${{ runner.os }}-")

        cargo_idx, cargo_step = next(
            (i, s) for i, s in cache_steps if "~/.cargo/registry/" in s.get("with", {}).get("path", "")
        )
        ci_cargo_step = next(
            s for s in ci_workflow["jobs"]["desktop"]["steps"]
            if s.get("uses", "").startswith("actions/cache/save@")
        )
        # Must hash desktop/src-tauri/Cargo.lock before `desktop_release.py stamp` edits its version.
        self.assertLess(cargo_idx, stamp_idx)
        self.assertLess(cargo_idx, build_idx)
        self.assertEqual(cargo_step["with"]["path"], ci_cargo_step["with"]["path"])
        self.assertEqual(cargo_step["with"]["key"], ci_cargo_step["with"]["key"])
        self.assertEqual(cargo_step["with"]["restore-keys"], "cargo-registry-${{ runner.os }}-")


class NightlyReleaseTest(unittest.TestCase):
    """The publish job against a fake `gh`: a nightly replaces the previous one, a release does not."""

    SHA = "0123456789abcdef0123456789abcdef01234567"
    VERSION = "1.3.1-nightly.202611152000"

    def publish(self, *, nightly, published=True):
        """Runs the job's scripts in order and returns the `gh` calls."""
        steps = yaml.safe_load(WORKFLOW_PATH.read_text(encoding="utf-8"))["jobs"]["publish"]["steps"]
        with tempfile.TemporaryDirectory() as tmp:
            root, log = Path(tmp), Path(tmp) / "log"
            log.touch()
            (root / ".github").symlink_to(ROOT / ".github")
            dist = root / "dist"
            dist.mkdir()
            names = [name.replace("1.3.0", self.VERSION if nightly else "1.3.0") for name in SAMPLE_RELEASE_ASSETS]
            for name in names[:-1]:  # latest.json is the job's own
                (dist / name).write_text("sig", encoding="utf-8")
            for target, suffix in (("windows-x86_64", ".exe"), ("linux-x86_64", ".AppImage"), ("darwin-aarch64", ".gz")):
                installer = next(name for name in names if name.endswith(suffix))
                (dist / f"platform-{target}").write_text(f"{target}={installer}\n", encoding="utf-8")
            gh = root / "gh"
            gh.write_text(f"""#!/bin/sh
echo "$*" | tr '\\n' ' ' >> "{log}"; echo >> "{log}"
case "$*" in
  *git/ref/tags/*|"release view nightly -R"*) exit {0 if published else 1};;
  *"--json assets"*) printf '%s\\n' Picsou_1.3.1-nightly.1_x64-setup.exe latest.json Picsou.app.tar.gz;;
  *releases/latest*) echo 1.3.0;;
esac
""", encoding="utf-8")
            gh.chmod(0o755)
            for step in steps:
                if "run" not in step or (step.get("if") == "inputs.ref" and not nightly):
                    continue
                result = subprocess.run(
                    ["bash", "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", step["run"]], cwd=root,
                    env={**os.environ, "PATH": f"{root}{os.pathsep}{os.environ['PATH']}",
                         "TAG": "nightly" if nightly else "1.3.0", "REF": self.SHA if nightly else "refs/tags/1.3.0",
                         "NIGHTLY_VERSION": self.VERSION if nightly else "", "GITHUB_REPOSITORY": "o/r",
                         "GITHUB_SERVER_URL": "https://github.com"},
                    capture_output=True, text=True)
                self.assertEqual(result.returncode, 0, result.stderr)
            latest = json.loads((dist / "latest.json").read_text(encoding="utf-8"))
            return log.read_text(encoding="utf-8").splitlines(), latest

    def test_a_nightly_moves_the_tag_then_the_installers_then_the_feed(self):
        calls, latest = self.publish(nightly=True)
        self.assertEqual(latest["version"], self.VERSION)
        order = [next(i for i, call in enumerate(calls) if wanted in call) for wanted in (
            f"-X PATCH repos/o/r/git/refs/tags/nightly -f sha={self.SHA}",
            f"release upload nightly Picsou-Windows-x64.exe Picsou_{self.VERSION}_x64-setup.exe",
            "release upload nightly latest.json",
            "release delete-asset nightly Picsou_1.3.1-nightly.1_x64-setup.exe",
        )]
        self.assertEqual(order, sorted(order))
        # Only the installers of the previous nightly go.
        self.assertEqual(sum("delete-asset" in call for call in calls), 1)
        self.assertFalse(any("release create" in call for call in calls))

    def test_the_first_nightly_creates_a_prerelease_that_is_never_the_latest(self):
        calls, _ = self.publish(nightly=True, published=False)
        self.assertIn(f"api repos/o/r/git/refs -f ref=refs/tags/nightly -f sha={self.SHA} --silent",
                      [call.strip() for call in calls])
        created = next(call for call in calls if "release create" in call)
        self.assertIn("--prerelease --latest=false", created)

    def test_a_release_only_receives_its_files(self):
        calls, latest = self.publish(nightly=False)
        self.assertEqual(latest["version"], "1.3.0")
        self.assertEqual([call.split()[:3] for call in calls], [["release", "upload", "1.3.0"]] * 2)


class DesktopDownloadLinksTest(unittest.TestCase):
    def test_readme_download_links_match_workflow_outputs(self):
        run_script = _publish_run_script()
        copy_block = _extract_copy_block(run_script)
        upload_globs = _extract_upload_globs(run_script)

        # Copy block must run after latest.json is generated and before gh release upload.
        self.assertLess(run_script.index("latest.json"), run_script.index(copy_block))
        self.assertLess(run_script.index(copy_block), run_script.index("gh release upload"))

        result, created, all_files = _run_copy_block(copy_block, SAMPLE_RELEASE_ASSETS)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(created)
        self.assertTrue(set(SAMPLE_RELEASE_ASSETS).issubset(all_files))
        self.assertFalse(any(name.endswith(".sig") for name in created))

        uploaded_copies = {
            name for name in created if any(fnmatch(name, pattern) for pattern in upload_globs)
        }
        self.assertEqual(uploaded_copies, created)

        readme_links = _readme_download_names(README_PATH.read_text(encoding="utf-8"))
        self.assertTrue(readme_links, "README.md must link to at least one stable installer")
        self.assertEqual(readme_links, uploaded_copies)

    def test_mismatched_readme_link_is_detected(self):
        copy_block = _extract_copy_block(_publish_run_script())
        result, created, _ = _run_copy_block(copy_block, SAMPLE_RELEASE_ASSETS)
        self.assertEqual(result.returncode, 0, result.stderr)

        stale = _readme_download_names(
            "https://github.com/Cloeille/picsou-finance/releases/latest/download/Picsou-macOS-universal.dmg"
        )
        self.assertFalse(stale.issubset(created))

    def test_copy_block_fails_on_missing_or_duplicate_installer(self):
        copy_block = _extract_copy_block(_publish_run_script())

        missing = tuple(name for name in SAMPLE_RELEASE_ASSETS if not name.endswith(".dmg"))
        result, _, _ = _run_copy_block(copy_block, missing)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("::error::", result.stdout)

        duplicate = SAMPLE_RELEASE_ASSETS + ("Picsou_1.3.1_aarch64.dmg",)
        result, _, _ = _run_copy_block(copy_block, duplicate)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("::error::", result.stdout)


if __name__ == "__main__":
    unittest.main()
