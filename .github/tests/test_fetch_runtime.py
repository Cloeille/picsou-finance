"""The desktop runtime downloads retry a transient failure and stop on a missing file."""

import importlib.util
import io
from pathlib import Path
import unittest
from unittest import mock
import urllib.error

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

    def test_a_network_error_is_retried_until_the_attempts_run_out(self):
        error = urllib.error.URLError("reset")
        result, calls, slept = self.run_read([error, error, error])
        self.assertIs(result, error)
        self.assertEqual((calls, slept), (3, [5, 15]))

    def test_a_missing_file_fails_at_once(self):
        result, calls, slept = self.run_read([_http_error(404)])
        self.assertIsInstance(result, urllib.error.HTTPError)
        self.assertEqual((calls, slept), (1, []))


if __name__ == "__main__":
    unittest.main()
