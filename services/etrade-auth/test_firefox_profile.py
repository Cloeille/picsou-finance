"""E*TRADE's reading of a Firefox profile: the stock-plan URL and the single session cookie."""

import json
import os
import sqlite3
import tempfile
import unittest

from picsou_sidecar.remote_browser import firefox_profile as fp

import remote
import session


def lz4_literals(data: bytes) -> bytes:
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


class StockplanUrlTest(unittest.TestCase):
    def test_only_the_etrade_stockplan_page_counts_as_signed_in(self):
        for url, expected in (
            ("https://us.etrade.com/etx/sp/stockplan", True),
            ("https://us.etrade.com/etx/sp/stockplan#/overview", True),
            ("https://us.etrade.com/etx/sp/stockplan?inav=nav:at-work", True),
            (
                "https://us.etrade.com/etx/pxy/login?TARGET=https%3A%2F%2Fus.etrade.com%2Fetx%2Fsp%2Fstockplan",
                False,
            ),
            ("https://us.etrade.com/etx/sp/exception/authenticationexception", False),
            ("https://evil.example/us.etrade.com/etx/sp/stockplan", False),
            ("https://us.etrade.com.evil.example/etx/sp/stockplan", False),
            ("http://us.etrade.com/etx/sp/stockplan", False),
            (None, False),
        ):
            with self.subTest(url=url):
                self.assertIs(remote.is_stockplan_url(url), expected)


class EtradeCookiesTest(unittest.TestCase):
    def test_only_the_smsession_cookie_of_etrade_domains_is_kept_and_the_store_wins(
        self,
    ):
        with tempfile.TemporaryDirectory() as profile:
            connection = sqlite3.connect(os.path.join(profile, "cookies.sqlite"))
            connection.execute(
                "CREATE TABLE moz_cookies (name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, "
                "isHttpOnly INTEGER, isSecure INTEGER, originAttributes TEXT NOT NULL DEFAULT '')"
            )
            connection.executemany(
                "INSERT INTO moz_cookies (name, value, host, path, expiry, isHttpOnly, isSecure, originAttributes) "
                "VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                [
                    ("SMSESSION", "old", ".etrade.com", "/", 4_000_000_000, 1, 1, ""),
                    ("_abck", "akamai", ".etrade.com", "/", 4_000_000_000, 0, 1, ""),
                    (
                        "SMSESSION",
                        "other-user",
                        ".example.com",
                        "/",
                        4_000_000_000,
                        1,
                        1,
                        "",
                    ),
                ],
            )
            connection.commit()
            connection.close()
            write_session_store(
                profile,
                "https://us.etrade.com/etx/sp/stockplan",
                cookies=[
                    {
                        "name": "SMSESSION",
                        "value": "new",
                        "host": ".etrade.com",
                        "path": "/",
                        "httponly": True,
                        "secure": True,
                    },
                    {"name": "track", "value": "x", "host": ".etrade.com", "path": "/"},
                ],
            )
            cookies = remote.etrade_cookies(profile)
        self.assertEqual(
            [(c["name"], c["value"], c["domain"]) for c in cookies],
            [("SMSESSION", "new", ".etrade.com")],
        )

    def test_only_smsession_is_a_session_state_cookie(self):
        kept = session.keep_session_cookie(
            [
                {
                    "name": "ETSESSION",
                    "value": "a",
                    "domain": ".etrade.com",
                    "path": "/",
                },
                {
                    "name": "SMSESSION",
                    "value": "b",
                    "domain": ".etrade.com",
                    "path": "/",
                },
                {
                    "name": "SMSESSION",
                    "value": "c",
                    "domain": ".example.com",
                    "path": "/",
                },
                {
                    "name": "SMSESSION",
                    "value": " ",
                    "domain": ".etrade.com",
                    "path": "/",
                },
            ]
        )
        self.assertEqual([(c["name"], c["value"]) for c in kept], [("SMSESSION", "b")])


if __name__ == "__main__":
    unittest.main()
