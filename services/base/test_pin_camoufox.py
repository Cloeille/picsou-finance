"""Tests for architecture-specific Camoufox release pinning and digest verification."""

import ast
import hashlib
import io
import os
import platform
import stat
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

import pin_camoufox


SHA256_RE = r"^[0-9a-f]{64}$"


def make_zip_bytes(entries):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as zf:
        for name, data in entries.items():
            zf.writestr(name, data)
    return buf.getvalue()


class PinCamoufoxTest(unittest.TestCase):
    def test_pins_use_fixed_urls_and_sha256_digests(self):
        self.assertEqual(set(pin_camoufox.CAMOUFOX_SHA256), {"x86_64", "arm64"})
        for arch, digest in pin_camoufox.CAMOUFOX_SHA256.items():
            with self.subTest(arch=arch):
                self.assertRegex(digest, SHA256_RE)

        self.assertEqual(set(pin_camoufox.PINNED_ADDONS), set(pin_camoufox.DefaultAddons))
        for addon, (url, digest) in pin_camoufox.PINNED_ADDONS.items():
            with self.subTest(addon=addon.name):
                self.assertNotIn("/latest/", url)
                self.assertNotIn("latest.xpi", url)
                self.assertRegex(digest, SHA256_RE)

    def test_pinned_download_file_verifies_camoufox_archive_sha256(self):
        payload = make_zip_bytes({"camoufox-bin": b"fake-elf"})
        expected = hashlib.sha256(payload).hexdigest()

        def fake_webdl(url, desc=None, buffer=None, bar=True):
            buffer.write(payload)
            buffer.seek(0)
            return buffer

        for machine, arch in (("x86_64", "x86_64"), ("aarch64", "arm64")):
            with self.subTest(arch=arch):
                with (
                    patch.object(platform, "machine", return_value=machine),
                    patch.dict(pin_camoufox.CAMOUFOX_SHA256, {arch: expected}),
                    patch.object(pin_camoufox, "webdl", side_effect=fake_webdl),
                ):
                    fetcher = pin_camoufox.Pinned()
                    buf = io.BytesIO()
                    result = fetcher.download_file(buf, fetcher.url)
                    self.assertIs(result, buf)
                    self.assertEqual(buf.tell(), 0)
                    self.assertEqual(buf.read(), payload)

    def test_pinned_download_file_rejects_tampered_camoufox_archive(self):
        def fake_webdl(url, desc=None, buffer=None, bar=True):
            buffer.write(b"tampered-camoufox-zip")
            buffer.seek(0)
            return buffer

        for machine, arch in (("x86_64", "x86_64"), ("aarch64", "arm64")):
            with self.subTest(arch=arch):
                with (
                    patch.object(platform, "machine", return_value=machine),
                    patch.object(pin_camoufox, "webdl", side_effect=fake_webdl),
                ):
                    fetcher = pin_camoufox.Pinned()
                    with self.assertRaisesRegex(ValueError, f"SHA-256 mismatch.*{arch}"):
                        fetcher.download_file(io.BytesIO(), fetcher.url)

    def test_pinned_install_aborts_before_extraction_on_digest_mismatch(self):
        def fake_webdl(url, desc=None, buffer=None, bar=True):
            buffer.write(b"tampered-camoufox-zip")
            buffer.seek(0)
            return buffer

        with tempfile.TemporaryDirectory() as tmpdir:
            install_dir = Path(tmpdir) / "camoufox"
            with (
                patch.object(platform, "machine", return_value="x86_64"),
                patch("camoufox.pkgman.INSTALL_DIR", install_dir),
                patch.object(pin_camoufox, "webdl", side_effect=fake_webdl),
                patch.object(pin_camoufox.Pinned, "extract_zip") as extract_zip,
            ):
                fetcher = pin_camoufox.Pinned()
                with self.assertRaisesRegex(ValueError, "SHA-256 mismatch.*x86_64"):
                    fetcher.install()

            extract_zip.assert_not_called()
            self.assertFalse(install_dir.exists())

    def test_download_addons_verifies_sha256_and_extracts_verified_xpi(self):
        xpi_bytes = make_zip_bytes({"manifest.json": b'{"manifest_version": 2, "version": "1.0.0"}'})
        expected = hashlib.sha256(xpi_bytes).hexdigest()
        pinned_url = "https://addons.mozilla.org/firefox/downloads/file/1/addon-1.0.0.xpi"

        def fake_webdl(url, desc=None, buffer=None, bar=True):
            self.assertEqual(url, pinned_url)
            buffer.write(xpi_bytes)
            buffer.seek(0)
            return buffer

        with tempfile.TemporaryDirectory() as tmpdir:
            ref_dir = Path(tmpdir) / "ref_dir"
            ref_dir.mkdir()
            expected_mode = stat.S_IMODE(ref_dir.stat().st_mode)

            addon_dir = Path(tmpdir) / "addons" / "UBO"
            with (
                patch.dict(pin_camoufox.PINNED_ADDONS, {pin_camoufox.DefaultAddons.UBO: (pinned_url, expected)}),
                patch.object(pin_camoufox, "get_addon_path", return_value=str(addon_dir)),
                patch.object(pin_camoufox, "webdl", side_effect=fake_webdl),
                patch.object(pin_camoufox.os, "chmod") as chmod_mock,
            ):
                pin_camoufox.download_addons([pin_camoufox.DefaultAddons.UBO])

            chmod_mock.assert_not_called()
            self.assertTrue((addon_dir / "manifest.json").is_file())
            self.assertEqual(stat.S_IMODE(addon_dir.stat().st_mode), expected_mode)
            self.assertEqual(stat.S_IMODE(addon_dir.stat().st_mode) & 0o555, 0o555)
            self.assertEqual(os.listdir(addon_dir.parent), ["UBO"])

    def test_download_addons_refuses_existing_staging_dir_without_deleting_it(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            addons_root = Path(tmpdir) / "addons"
            addons_root.mkdir()
            addon_dir = addons_root / "UBO"
            existing = addons_root / ".UBO.deadbeef.tmp"
            existing.mkdir()
            marker = existing / "keep"
            marker.write_bytes(b"preexisting")
            with (
                patch.object(pin_camoufox, "get_addon_path", return_value=str(addon_dir)),
                patch.object(pin_camoufox.secrets, "token_hex", return_value="deadbeef"),
            ):
                with self.assertRaises(FileExistsError):
                    pin_camoufox.download_addons([pin_camoufox.DefaultAddons.UBO])

            self.assertEqual(marker.read_bytes(), b"preexisting")
            self.assertFalse(addon_dir.exists())

    def test_download_addons_rejects_digest_mismatch_without_extracting(self):
        xpi_bytes = make_zip_bytes({"manifest.json": b'{"manifest_version": 2}'})

        def fake_webdl(url, desc=None, buffer=None, bar=True):
            buffer.write(xpi_bytes)
            buffer.seek(0)
            return buffer

        with tempfile.TemporaryDirectory() as tmpdir:
            addon_dir = Path(tmpdir) / "addons" / "UBO"
            with (
                patch.dict(
                    pin_camoufox.PINNED_ADDONS,
                    {pin_camoufox.DefaultAddons.UBO: ("https://example.test/ubo.xpi", "0" * 64)},
                ),
                patch.object(pin_camoufox, "get_addon_path", return_value=str(addon_dir)),
                patch.object(pin_camoufox, "webdl", side_effect=fake_webdl),
            ):
                with self.assertRaisesRegex(ValueError, "SHA-256 mismatch.*UBO"):
                    pin_camoufox.download_addons([pin_camoufox.DefaultAddons.UBO])

            self.assertFalse(addon_dir.exists())
            self.assertEqual(list((Path(tmpdir) / "addons").iterdir()), [])

    def test_download_addons_rejects_unpinned_addon(self):
        class FakeAddon:
            name = "UNKNOWN"

        with self.assertRaisesRegex(KeyError, "Unpinned Camoufox addon.*UNKNOWN"):
            pin_camoufox.download_addons([FakeAddon()])

    def test_install_uses_pinned_helpers_without_unverified_upstream_discovery(self):
        with (
            patch.object(pin_camoufox.Pinned, "install") as browser_install,
            patch.object(pin_camoufox, "drop_unused_fonts"),
            patch.object(pin_camoufox, "download_addons") as addons_download,
            patch("camoufox.locale.MaxMindDownloader.get_asset") as get_asset,
            patch("camoufox.addons.maybe_download_addons") as unverified_addons,
        ):
            pin_camoufox.install()

        browser_install.assert_called_once_with()
        addons_download.assert_called_once_with()
        get_asset.assert_not_called()
        unverified_addons.assert_not_called()

    def test_install_downloads_no_ip_location_database(self):
        with (
            patch.object(pin_camoufox.Pinned, "install") as browser_install,
            patch.object(pin_camoufox, "drop_unused_fonts"),
            patch.object(pin_camoufox, "download_addons") as addons_download,
            patch.object(pin_camoufox, "webdl") as direct_download,
            patch("camoufox.locale.MaxMindDownloader.get_asset") as maxmind_asset,
        ):
            pin_camoufox.install()

        browser_install.assert_called_once_with()
        addons_download.assert_called_once_with()
        direct_download.assert_not_called()
        maxmind_asset.assert_not_called()

    def test_install_keeps_only_the_linux_fonts(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            fonts = Path(tmpdir) / "fonts"
            for system in ("linux", "macos", "windows"):
                (fonts / system).mkdir(parents=True)
                (fonts / system / "font.ttf").write_bytes(b"font")
            (fonts / "TwemojiMozilla.ttf").write_bytes(b"font")
            with (
                patch("camoufox.pkgman.INSTALL_DIR", Path(tmpdir)),
                patch.object(pin_camoufox.Pinned, "install"),
                patch.object(pin_camoufox, "download_addons"),
            ):
                pin_camoufox.install()

            left = sorted(str(path.relative_to(fonts)) for path in fonts.rglob("*") if path.is_file())
            self.assertEqual(left, ["TwemojiMozilla.ttf", "linux/font.ttf"])

    def test_dropping_fonts_refuses_an_unknown_archive_layout(self):
        for present in (("macos", "windows"), ("linux", "windows")):
            with self.subTest(present=present), tempfile.TemporaryDirectory() as tmpdir:
                for system in present:
                    folder = Path(tmpdir) / "fonts" / system
                    folder.mkdir(parents=True)
                    (folder / "font.ttf").write_bytes(b"font")
                with patch("camoufox.pkgman.INSTALL_DIR", Path(tmpdir)):
                    with self.assertRaises(FileNotFoundError):
                        pin_camoufox.drop_unused_fonts()

    def test_every_launch_imitates_linux(self):
        # The image has no other fonts: imitating macOS or Windows would announce fonts a page cannot find.
        launches = {}
        for source in Path(__file__).resolve().parent.parent.rglob("*.py"):
            if source.name.startswith("test"):
                continue
            for node in ast.walk(ast.parse(source.read_text())):
                if isinstance(node, ast.Call) and ast.unparse(node.func).split(".")[-1] in ("AsyncCamoufox", "Camoufox"):
                    system = next((ast.unparse(k.value) for k in node.keywords if k.arg == "os"), None)
                    launches[f"{source.parent.name}/{source.name}:{node.lineno}"] = system

        self.assertGreaterEqual(len(launches), 4)
        self.assertEqual({where: system for where, system in launches.items() if system != "'linux'"}, {})

    def test_fetch_latest_selects_x86_64_archive_and_pins_version(self):
        with patch.object(platform, "machine", return_value="x86_64"):
            fetcher = pin_camoufox.Pinned()
            fetcher.fetch_latest()

        self.assertEqual(
            fetcher._url,
            "https://github.com/daijro/camoufox/releases/download/v152.0.4-beta.30/camoufox-152.0.4-beta.30-lin.x86_64.zip",
        )
        self.assertEqual(fetcher._version_obj.release, "beta.30")
        self.assertEqual(fetcher._version_obj.version, "152.0.4")

    def test_fetch_latest_selects_arm64_archive(self):
        with patch.object(platform, "machine", return_value="aarch64"):
            fetcher = pin_camoufox.Pinned()
            fetcher.fetch_latest()

        self.assertEqual(
            fetcher._url,
            "https://github.com/daijro/camoufox/releases/download/v152.0.4-beta.30/camoufox-152.0.4-beta.30-lin.arm64.zip",
        )

    def test_fetch_latest_accepts_amd64_and_arm64_machine_aliases(self):
        expected_archives = {
            "amd64": "x86_64",
            "arm64": "arm64",
        }
        for machine, archive in expected_archives.items():
            with self.subTest(machine=machine):
                with patch.object(platform, "machine", return_value=machine):
                    fetcher = pin_camoufox.Pinned()
                    fetcher.fetch_latest()

                self.assertTrue(fetcher._url.endswith(f"-lin.{archive}.zip"))

    def test_fetch_latest_rejects_unknown_architecture(self):
        with patch.object(platform, "machine", return_value="riscv64"):
            with self.assertRaisesRegex(RuntimeError, "(?i)unsupported.*riscv64"):
                pin_camoufox.Pinned()


if __name__ == "__main__":
    unittest.main()
