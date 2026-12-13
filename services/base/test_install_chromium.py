"""Cross-builds must never download a browser for the builder instead of the target."""

from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import install_chromium


class ChromiumDownloadTest(unittest.TestCase):
    def browsers(self, root, machine):
        for name in ("chromium-1/chrome-linux/chrome", "chromium_headless_shell-1/linux/chrome-headless-shell",
                     "ffmpeg-1/ffmpeg-linux"):
            binary = root / name
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + machine.to_bytes(2, "little"))

    @patch("install_chromium.subprocess.run")
    def test_selects_target_platform(self, run):
        for arch, suffix, machine in [("amd64", "x64", 62), ("arm64", "arm64", 183)]:
            with self.subTest(arch=arch), tempfile.TemporaryDirectory() as tmp:
                self.browsers(Path(tmp), machine)
                install_chromium.install(arch, Path(tmp))
                self.assertEqual(run.call_args.args[0], ["playwright", "install", "chromium"])
                self.assertTrue(run.call_args.kwargs["check"])
                env = run.call_args.kwargs["env"]
                self.assertEqual(env["PLAYWRIGHT_HOST_PLATFORM_OVERRIDE"], "debian12-" + suffix)
                self.assertEqual(env["PLAYWRIGHT_BROWSERS_PATH"], tmp)

    @patch("install_chromium.subprocess.run")
    def test_rejects_unsupported_missing_and_mixed_architectures(self, run):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            with self.assertRaisesRegex(ValueError, "riscv64"):
                install_chromium.install("riscv64", root)
            run.assert_not_called()
            self.browsers(root, 183)
            ffmpeg = root / "ffmpeg-1/ffmpeg-linux"
            ffmpeg.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + b"\x3e\x00")
            with self.assertRaisesRegex(ValueError, "ffmpeg"):
                install_chromium.install("arm64", root)
            ffmpeg.unlink()
            with self.assertRaisesRegex(ValueError, "ffmpeg"):
                install_chromium.install("arm64", root)
