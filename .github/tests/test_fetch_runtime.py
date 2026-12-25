"""The desktop runtime downloads retry a transient failure and stop on a missing file."""

import hashlib
import http.client
import importlib.util
import io
from pathlib import Path
import tempfile
import unittest
from unittest import mock
import urllib.error
import zipfile

ROOT = Path(__file__).resolve().parents[2]
_spec = importlib.util.spec_from_file_location("fetch_runtime", ROOT / "desktop/scripts/fetch_runtime.py")
fetch_runtime = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(fetch_runtime)


def _http_error(code):
    return urllib.error.HTTPError("https://example.invalid/a", code, "error", {}, io.BytesIO())


class DownloadRetryTest(unittest.TestCase):
    def run_read(self, outcomes):
        calls, slept = [], []

        def fake_open(url, timeout):
            calls.append(url)
            outcome = outcomes[len(calls) - 1]
            if isinstance(outcome, Exception):
                raise outcome
            return io.BytesIO(outcome)

        with mock.patch.object(fetch_runtime, "_open", fake_open), \
                mock.patch("sys.stderr", io.StringIO()):
            try:
                result = fetch_runtime._read("https://example.invalid/a", 5, sleep=slept.append)
            except Exception as error:  # noqa: BLE001 - the test inspects it
                result = error
        return result, len(calls), slept

    def test_an_expired_signed_url_is_asked_again(self):
        result, calls, slept = self.run_read([_http_error(618), b"body"])
        self.assertEqual((result, calls, slept), (b"body", 2, [5]))

    def test_a_body_cut_short_is_read_again(self):
        # http.client.IncompleteRead is an HTTPException, not an OSError.
        class CutResponse(io.BytesIO):
            def read(self, *args):
                raise http.client.IncompleteRead(b"par", 10)

        calls, slept = [], []

        def fake_open(url, timeout):
            calls.append(url)
            return CutResponse() if len(calls) == 1 else io.BytesIO(b"body")

        with mock.patch.object(fetch_runtime, "_open", fake_open), mock.patch("sys.stderr", io.StringIO()):
            result = fetch_runtime._read("https://example.invalid/a", 5, sleep=slept.append)
        self.assertEqual((result, len(calls), slept), (b"body", 2, [5]))

    def test_a_network_error_is_retried_until_the_attempts_run_out(self):
        error = urllib.error.URLError("reset")
        result, calls, slept = self.run_read([error, error, error])
        self.assertIs(result, error)
        self.assertEqual((calls, slept), (3, [5, 15]))

    def test_a_missing_file_fails_at_once(self):
        result, calls, slept = self.run_read([_http_error(404)])
        self.assertIsInstance(result, urllib.error.HTTPError)
        self.assertEqual((calls, slept), (1, []))


class ChecksumRetryTest(unittest.TestCase):
    GOOD = hashlib.sha256(b"body").hexdigest()

    def run_download(self, bodies):
        slept = []
        with mock.patch.object(fetch_runtime, "_read", side_effect=bodies) as read, \
                mock.patch("sys.stderr", io.StringIO()):
            try:
                result = fetch_runtime.download("https://example.invalid/a", self.GOOD, sleep=slept.append)
            except SystemExit as error:
                result = error
        return result, read.call_count, slept

    def test_a_garbled_body_is_downloaded_again(self):
        self.assertEqual(self.run_download([b"cut", b"body"]), (b"body", 2, [5]))

    def test_a_body_that_never_matches_stops_the_build(self):
        result, calls, slept = self.run_download([b"cut", b"cut", b"cut"])
        self.assertIsInstance(result, SystemExit)
        self.assertIn("checksum mismatch", str(result))
        self.assertEqual((calls, slept), (3, [5, 15]))


class NsisToolsetTest(unittest.TestCase):
    """Tauri skips its own NSIS download when these files are already in its cache folder."""

    @staticmethod
    def nsis_zip():
        archive = io.BytesIO()
        with zipfile.ZipFile(archive, "w") as zipped:
            zipped.writestr("nsis-3.13/makensis.exe", b"exe")
            zipped.writestr("nsis-3.13/Include/MUI2.nsh", b"nsh")
        return archive.getvalue()

    def test_places_the_toolset_where_tauri_looks_for_it(self):
        bodies = {fetch_runtime.NSIS_ZIP[0]: self.nsis_zip(), fetch_runtime.NSIS_TAURI_UTILS[0]: b"dll"}
        with tempfile.TemporaryDirectory() as tmp, \
                mock.patch.object(fetch_runtime, "download", side_effect=lambda url, sha: bodies[url]):
            fetch_runtime.nsis_toolset(Path(tmp))
            nsis = Path(tmp) / "NSIS"
            self.assertEqual((nsis / "makensis.exe").read_bytes(), b"exe")
            self.assertEqual((nsis / "Include/MUI2.nsh").read_bytes(), b"nsh")
            self.assertEqual((nsis / "Plugins/x86-unicode/additional/nsis_tauri_utils.dll").read_bytes(), b"dll")

    @staticmethod
    def cache(nsis, dll, exe=b"nsis"):
        for name in (*fetch_runtime.NSIS_REQUIRED_FILES, "NSIS.exe"):
            path = nsis / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"x")
        (nsis / "NSIS.exe").write_bytes(exe)
        (nsis / "Plugins/x86-unicode/additional/nsis_tauri_utils.dll").write_bytes(dll)

    @staticmethod
    def pinned():
        """Pin the test's own bytes: the real NSIS is 8 MB and not in the repo."""
        return mock.patch.multiple(
            fetch_runtime,
            NSIS_EXE_SHA256=hashlib.sha256(b"nsis").hexdigest(),
            NSIS_TAURI_UTILS=(fetch_runtime.NSIS_TAURI_UTILS[0], hashlib.sha256(b"dll").hexdigest()))

    def test_a_complete_toolset_is_not_downloaded_again(self):
        with tempfile.TemporaryDirectory() as tmp, self.pinned(), \
                mock.patch.object(fetch_runtime, "download") as download:
            self.cache(Path(tmp) / "NSIS", b"dll")
            fetch_runtime.nsis_toolset(Path(tmp))
        download.assert_not_called()

    def test_a_cut_cached_dll_is_provisioned_again(self):
        bodies = {fetch_runtime.NSIS_ZIP[0]: self.nsis_zip(), fetch_runtime.NSIS_TAURI_UTILS[0]: b"dll"}
        with tempfile.TemporaryDirectory() as tmp, self.pinned(), \
                mock.patch.object(fetch_runtime, "download", side_effect=lambda url, sha: bodies[url]):
            self.cache(Path(tmp) / "NSIS", b"cu")
            fetch_runtime.nsis_toolset(Path(tmp))
            dll = Path(tmp) / "NSIS/Plugins/x86-unicode/additional/nsis_tauri_utils.dll"
            self.assertEqual(dll.read_bytes(), b"dll")

    def test_an_older_nsis_with_the_current_dll_is_provisioned_again(self):
        # Tauri CLI 2.11.0 left NSIS 3.11 with the same v0.5.3 DLL: Tauri 2.12.4 would reject its
        # NSIS.exe and download alone, without the retry.
        bodies = {fetch_runtime.NSIS_ZIP[0]: self.nsis_zip(), fetch_runtime.NSIS_TAURI_UTILS[0]: b"dll"}
        with tempfile.TemporaryDirectory() as tmp, self.pinned(), \
                mock.patch.object(fetch_runtime, "download", side_effect=lambda url, sha: bodies[url]) as download:
            self.cache(Path(tmp) / "NSIS", b"dll", exe=b"nsis-3.11")
            fetch_runtime.nsis_toolset(Path(tmp))
            self.assertEqual(download.call_count, 2)
            self.assertEqual((Path(tmp) / "NSIS/makensis.exe").read_bytes(), b"exe")

    def test_a_cache_missing_a_file_tauri_requires_is_provisioned_again(self):
        bodies = {fetch_runtime.NSIS_ZIP[0]: self.nsis_zip(), fetch_runtime.NSIS_TAURI_UTILS[0]: b"dll"}
        for missing in fetch_runtime.NSIS_REQUIRED_FILES:
            with self.subTest(missing=missing), tempfile.TemporaryDirectory() as tmp, self.pinned(), \
                    mock.patch.object(fetch_runtime, "download", side_effect=lambda url, sha: bodies[url]) as download:
                self.cache(Path(tmp) / "NSIS", b"dll")
                (Path(tmp) / "NSIS" / missing).unlink()
                fetch_runtime.nsis_toolset(Path(tmp))
                self.assertEqual(download.call_count, 2)

    def test_a_failed_second_download_keeps_the_existing_toolset(self):
        def fake_download(url, sha):
            if url == fetch_runtime.NSIS_ZIP[0]:
                return self.nsis_zip()
            raise SystemExit("checksum mismatch")

        with tempfile.TemporaryDirectory() as tmp, self.pinned(), \
                mock.patch.object(fetch_runtime, "download", side_effect=fake_download):
            self.cache(Path(tmp) / "NSIS", b"old")
            with self.assertRaises(SystemExit):
                fetch_runtime.nsis_toolset(Path(tmp))
            nsis = Path(tmp) / "NSIS"
            self.assertEqual((nsis / "makensis.exe").read_bytes(), b"x")
            self.assertEqual((nsis / "Plugins/x86-unicode/additional/nsis_tauri_utils.dll").read_bytes(), b"old")
            self.assertEqual((nsis / "Include/MUI2.nsh").read_bytes(), b"x")


class SidecarFilesTest(unittest.TestCase):
    """Pull requests that only touch a sidecar skip the Windows and macOS builds, so a Dockerfile
    the runtime script cannot read would only fail once merged."""

    def test_every_chromium_sidecar_names_the_files_the_desktop_ships(self):
        services = [s["service"] for s in fetch_runtime.pins()["sidecars"] if s["desktop"] and s["base"] == "chromium"]
        self.assertTrue(services)
        for service in services:
            with self.subTest(service=service):
                folder = ROOT / "services" / service
                for name in fetch_runtime.image_files(folder / "Dockerfile"):
                    self.assertTrue((folder / name).is_file(), name)
