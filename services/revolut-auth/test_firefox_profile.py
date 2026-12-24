"""Revolut's reading of a Firefox profile: the signed-in app URL and the Revolut cookies. The readers are shared and tested in services/base."""

import json
import os
import sqlite3
import tempfile
import unittest

from picsou_sidecar.remote_browser import firefox_profile as fp

import remote


def lz4_literals(data: bytes) -> bytes:
    """A valid LZ4 block of literals only: enough to build a session store without a compressor."""
    length = len(data)
    token = bytearray([min(length, 15) << 4])
    if length >= 15:
        rest = length - 15
        while rest >= 255:
            token.append(255)
            rest -= 255
        token.append(rest)
    return bytes(token) + data


def mozlz4(data: bytes) -> bytes:
    return fp.MOZLZ4_MAGIC + len(data).to_bytes(4, "little") + lz4_literals(data)


def write_session_store(profile: str, url: str, cookies: list | None = None) -> str:
    store = {
        "selectedWindow": 1,
        "windows": [{"selected": 1, "tabs": [{"index": 1, "entries": [{"url": url}]}]}],
        "cookies": cookies or [],
    }
    path = os.path.join(profile, fp.SESSION_RELATIVE_PATH)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as handle:
        handle.write(mozlz4(json.dumps(store).encode()))
    return path


class SignedInUrlTest(unittest.TestCase):
    def test_only_the_signed_in_app_counts_as_logged_in(self):
        for url, expected in (
            ("https://app.revolut.com/home", True),
            ("https://app.revolut.com/", True),
            ("https://app.revolut.com/accounts/abc?x=1", True),
            ("https://app.revolut.com/start", False),
            ("https://app.revolut.com/start?redirect=%2Fhome", False),
            ("https://app.revolut.com/session-expired", False),
            ("https://app.revolut.com/signin", False),
            ("https://sso.revolut.com/signin", False),
            ("https://sso.revolut.com/home", False),
            ("https://revolut.com/home", False),
            ("https://evil.example/app.revolut.com/home", False),
            ("https://app.revolut.com.evil.example/home", False),
            ("http://app.revolut.com/home", False),
            ("https://sso.revolut.com/signin?next=https://app.revolut.com/home", False),
            ("about:blank", False),
            ("", False),
            (None, False),
        ):
            with self.subTest(url=url):
                self.assertIs(remote.is_signed_in_url(url), expected)


class RevolutCookiesTest(unittest.TestCase):
    def test_only_revolut_domains_are_kept_and_the_session_store_wins_over_the_database(self):
        with tempfile.TemporaryDirectory() as profile:
            connection = sqlite3.connect(os.path.join(profile, "cookies.sqlite"))
            connection.execute(
                "CREATE TABLE moz_cookies (name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, "
                "isHttpOnly INTEGER, isSecure INTEGER, originAttributes TEXT NOT NULL DEFAULT '')"
            )
            connection.executemany(
                "INSERT INTO moz_cookies (name, value, host, path, expiry, isHttpOnly, isSecure, originAttributes) "
                "VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                [("sid", "old", "app.revolut.com", "/", 4_000_000_000, 1, 1, ""),
                 ("revo_device_id", "device-1", ".revolut.com", "/", 4_000_000_000, 0, 1, ""),
                 ("track", "x", ".doubleclick.net", "/", 4_000_000_000, 0, 1, "")],
            )
            connection.commit()
            connection.close()
            write_session_store(profile, "https://app.revolut.com/home", cookies=[
                {"name": "sid", "value": "new", "host": "app.revolut.com", "path": "/", "httponly": True, "secure": True},
                {"name": "evil", "value": "x", "host": "notrevolut.com", "path": "/"},
            ])
            cookies = {c["name"]: c["value"] for c in remote.revolut_cookies(profile)}
        self.assertEqual(cookies, {"sid": "new", "revo_device_id": "device-1"})


if __name__ == "__main__":
    unittest.main()
