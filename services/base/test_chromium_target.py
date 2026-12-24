"""Cross-builds must never download a browser for the builder instead of the target."""

from pathlib import Path
import tempfile
import unittest

import chromium_target


class ChromiumDownloadTest(unittest.TestCase):
    def browsers(self, root, machine):
        for name in ("chromium_headless_shell-1/linux/chrome-headless-shell", "ffmpeg-1/ffmpeg-linux"):
            binary = root / name
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + machine.to_bytes(2, "little"))

    def test_selects_target_platform(self):
        for arch, suffix, machine in [("amd64", "x64", 62), ("arm64", "arm64", 183)]:
            with self.subTest(arch=arch), tempfile.TemporaryDirectory() as tmp:
                self.assertEqual(chromium_target.platform_for(arch), "debian12-" + suffix)
                self.browsers(Path(tmp), machine)
                chromium_target.verify(arch, Path(tmp))

    def test_rejects_unsupported_missing_and_mixed_architectures(self):
        with self.assertRaisesRegex(ValueError, "riscv64"):
            chromium_target.platform_for("riscv64")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.browsers(root, 183)
            ffmpeg = root / "ffmpeg-1/ffmpeg-linux"
            ffmpeg.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + b"\x3e\x00")
            with self.assertRaisesRegex(ValueError, "ffmpeg"):
                chromium_target.verify("arm64", root)
            ffmpeg.unlink()
            with self.assertRaisesRegex(ValueError, "ffmpeg"):
                chromium_target.verify("arm64", root)

    def test_rejects_invalid_or_ambiguous_payloads(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.browsers(root, 62)
            shell = root / "chromium_headless_shell-1/linux/chrome-headless-shell"
            for header in (b"", b"not an ELF", b"\x7fELF\x01\x01", b"\x7fELF\x02\x02"):
                with self.subTest(header=header):
                    shell.write_bytes(header.ljust(18, b"\0") + b"\x3e\x00")
                    with self.assertRaisesRegex(ValueError, "headless"):
                        chromium_target.verify("amd64", root)
            duplicate = root / "chromium_headless_shell-2/linux/chrome-headless-shell"
            duplicate.parent.mkdir(parents=True)
            duplicate.touch()
            with self.assertRaisesRegex(ValueError, "found 2"):
                chromium_target.verify("amd64", root)

    def test_rejects_the_full_browser_no_sidecar_runs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.browsers(root, 62)
            (root / "chromium-1/chrome-linux").mkdir(parents=True)
            with self.assertRaisesRegex(ValueError, "full Chromium"):
                chromium_target.verify("amd64", root)
