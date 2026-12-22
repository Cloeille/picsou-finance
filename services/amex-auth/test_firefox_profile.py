"""What the login watcher reads from a Firefox profile: mozlz4, the session store, the cookies."""

import json
import os
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

import firefox_profile as fp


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


class Lz4Test(unittest.TestCase):
    def test_a_hand_built_block_with_a_match_decodes(self):
        # token 0x32: 3 literals, match length 2+4; offset 3; then a last token with 1 literal.
        block = bytes([0x32]) + b"abc" + bytes([3, 0]) + bytes([0x10]) + b"Z"
        self.assertEqual(fp.lz4_block_decompress(block, 10), b"abcabcabcZ")

    def test_an_overlapping_match_repeats_the_last_byte(self):
        # 1 literal, match length 4+4 at offset 1: the byte is repeated, then one literal.
        block = bytes([0x14]) + b"a" + bytes([1, 0]) + bytes([0x10]) + b"b"
        self.assertEqual(fp.lz4_block_decompress(block, 10), b"aaaaaaaaab")

    def test_long_literal_and_match_lengths_use_extension_bytes(self):
        literals = bytes(range(65, 65 + 20))
        # token 0xFF: literal length 15 + 5, match length 15 + 10 + 4 = 29, offset 20.
        block = bytes([0xFF, 5]) + literals + bytes([20, 0, 10]) + bytes([0x10]) + b"!"
        expected = literals + (literals * 2)[:29] + b"!"
        self.assertEqual(fp.lz4_block_decompress(block, len(expected)), expected)

    def test_corrupt_blocks_are_refused(self):
        good = bytes([0x32]) + b"abc" + bytes([3, 0]) + bytes([0x10]) + b"Z"
        for label, block, size in (
            ("wrong announced size", good, 11),
            ("offset before the start", bytes([0x12]) + b"a" + bytes([9, 0]) + bytes([0x10]) + b"Z", 7),
            ("zero offset", bytes([0x12]) + b"a" + bytes([0, 0]) + bytes([0x10]) + b"Z", 7),
            ("truncated literals", bytes([0xF0, 255]), 270),
            ("absurd size", good, 10**12),
        ):
            with self.subTest(label), self.assertRaises(ValueError):
                fp.lz4_block_decompress(block, size)

    def test_the_mozlz4_container_round_trips_and_checks_its_magic(self):
        payload = b'{"windows":[]}' * 5
        self.assertEqual(fp.decode_mozlz4(mozlz4(payload)), payload)
        with self.assertRaises(ValueError):
            fp.decode_mozlz4(b"notmozlz" + mozlz4(payload)[8:])
        with self.assertRaises(ValueError):
            fp.decode_mozlz4(b"short")


class SessionStoreTest(unittest.TestCase):
    def setUp(self):
        self.profile = tempfile.TemporaryDirectory()
        self.addCleanup(self.profile.cleanup)

    def test_the_selected_tab_current_entry_is_the_page(self):
        session = {
            "selectedWindow": 1,
            "windows": [{
                "selected": 2,
                "tabs": [
                    {"index": 1, "entries": [{"url": "https://other.example/"}]},
                    {"index": 2, "entries": [
                        {"url": "https://www.americanexpress.com/fr-fr/account/login/"},
                        {"url": "https://global.americanexpress.com/dashboard?x=1"},
                    ]},
                ],
            }],
        }
        self.assertEqual(fp.selected_tab_url(session), "https://global.americanexpress.com/dashboard?x=1")
        self.assertIsNone(fp.selected_tab_url({}))
        self.assertIsNone(fp.selected_tab_url({"windows": [{"tabs": []}]}))

    def test_only_the_servicing_dashboard_or_overview_counts_as_logged_in(self):
        for url, expected in (
            ("https://global.americanexpress.com/dashboard", True),
            ("https://global.americanexpress.com/dashboard?inav=fr_menu", True),
            ("https://global.americanexpress.com/overview/accounts", True),
            ("https://global.americanexpress.com/myca/logon/emea/action/login", False),
            ("https://www.americanexpress.com/fr-fr/account/login/", False),
            ("https://evil.example/global.americanexpress.com/dashboard", False),
            ("https://global.americanexpress.com.evil.example/dashboard", False),
            ("http://global.americanexpress.com/dashboard", False),
            ("https://www.americanexpress.com/?next=https://global.americanexpress.com/dashboard", False),
            ("about:blank", False),
            (None, False),
        ):
            with self.subTest(url=url):
                self.assertIs(fp.is_dashboard_url(url), expected)

    def test_a_store_older_than_the_attempt_is_ignored(self):
        path = write_session_store(self.profile.name, "https://global.americanexpress.com/dashboard")
        self.assertIsNotNone(fp.read_session_store(self.profile.name))
        os.utime(path, (1000, 1000))
        self.assertIsNone(fp.read_session_store(self.profile.name, newer_than=2000))
        self.assertIsNotNone(fp.read_session_store(self.profile.name, newer_than=500))

    def test_a_missing_or_corrupt_store_reads_as_nothing(self):
        self.assertIsNone(fp.read_session_store(self.profile.name))
        path = os.path.join(self.profile.name, fp.SESSION_RELATIVE_PATH)
        os.makedirs(os.path.dirname(path))
        with open(path, "wb") as handle:
            handle.write(fp.MOZLZ4_MAGIC + (5).to_bytes(4, "little") + b"\xf0")
        self.assertIsNone(fp.read_session_store(self.profile.name))


class CookiesTest(unittest.TestCase):
    def setUp(self):
        self.profile = tempfile.TemporaryDirectory()
        self.addCleanup(self.profile.cleanup)

    def make_db(self, rows):
        connection = sqlite3.connect(os.path.join(self.profile.name, "cookies.sqlite"))
        connection.execute(
            "CREATE TABLE moz_cookies (name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, "
            "isHttpOnly INTEGER, isSecure INTEGER, originAttributes TEXT NOT NULL DEFAULT '')"
        )
        connection.executemany(
            "INSERT INTO moz_cookies (name, value, host, path, expiry, isHttpOnly, isSecure, originAttributes) "
            "VALUES (?, ?, ?, ?, ?, ?, ?, ?)", rows,
        )
        connection.commit()
        connection.close()

    def test_unexpired_cookies_are_read_from_a_copy_and_others_dropped(self):
        self.make_db([
            ("a", "1", ".americanexpress.com", "/", 4_000_000_000, 1, 1, ""),
            ("expired", "2", ".americanexpress.com", "/", 100, 0, 1, ""),
            ("msec", "3", "global.americanexpress.com", "/", 4_000_000_000_000, 0, 1, ""),
            ("session", "4", "global.americanexpress.com", "/", 0, 0, 1, ""),
            ("partitioned", "5", ".americanexpress.com", "/", 4_000_000_000, 0, 1, "^partitionKey=%28https%2Cexample.com%29"),
        ])
        before = os.stat(os.path.join(self.profile.name, "cookies.sqlite")).st_mtime_ns
        cookies = {c["name"]: c for c in fp.sqlite_cookies(self.profile.name, now=1_000_000)}
        self.assertEqual(set(cookies), {"a", "msec", "session"})
        self.assertEqual(cookies["a"], {
            "name": "a", "value": "1", "domain": ".americanexpress.com", "path": "/",
            "expires": 4_000_000_000, "httpOnly": True, "secure": True,
        })
        self.assertEqual(cookies["msec"]["expires"], 4_000_000_000)
        self.assertEqual(cookies["session"]["expires"], -1)
        self.assertEqual(os.stat(os.path.join(self.profile.name, "cookies.sqlite")).st_mtime_ns, before)
        self.assertEqual(sorted(os.listdir(self.profile.name)), ["cookies.sqlite"])

    def test_a_wal_that_vanishes_between_the_check_and_the_copy_is_not_fatal(self):
        self.make_db([("a", "1", ".americanexpress.com", "/", 4_000_000_000, 1, 1, "")])
        # The -wal exists when the code looks, and is gone when it copies it.
        open(os.path.join(self.profile.name, "cookies.sqlite-wal"), "wb").close()
        real_copy = fp.shutil.copyfile

        def copy(source, target):
            if source.endswith("-wal"):
                raise FileNotFoundError(source)
            return real_copy(source, target)

        with patch.object(fp.shutil, "copyfile", copy):
            cookies = fp.sqlite_cookies(self.profile.name, now=1_000_000)
        self.assertEqual([c["name"] for c in cookies], ["a"])

    def test_a_wal_that_cannot_be_copied_reads_as_no_cookies_instead_of_raising(self):
        self.make_db([("a", "1", ".americanexpress.com", "/", 4_000_000_000, 1, 1, "")])
        open(os.path.join(self.profile.name, "cookies.sqlite-wal"), "wb").close()
        real_copy = fp.shutil.copyfile

        def copy(source, target):
            if source.endswith("-wal"):
                raise PermissionError(source)
            return real_copy(source, target)

        with patch.object(fp.shutil, "copyfile", copy):
            self.assertEqual(fp.sqlite_cookies(self.profile.name, now=1_000_000), [])

    def test_a_cookie_still_only_in_the_wal_is_read(self):
        # Firefox keeps cookies.sqlite in WAL mode: a fresh login's cookies sit in the -wal until a checkpoint.
        path = os.path.join(self.profile.name, "cookies.sqlite")
        self.make_db([])
        writer = sqlite3.connect(path)
        self.addCleanup(writer.close)
        writer.execute("PRAGMA journal_mode=WAL")
        writer.execute("PRAGMA wal_autocheckpoint=0")
        writer.execute(
            "INSERT INTO moz_cookies (name, value, host, path, expiry, isHttpOnly, isSecure, originAttributes) "
            "VALUES ('fresh', '1', '.americanexpress.com', '/', 4000000000, 1, 1, '')"
        )
        writer.commit()
        self.assertGreater(os.path.getsize(path + "-wal"), 0)
        self.assertEqual([c["name"] for c in fp.sqlite_cookies(self.profile.name, now=1_000_000)], ["fresh"])

    def test_a_database_that_cannot_be_copied_reads_as_no_cookies(self):
        self.make_db([("a", "1", ".americanexpress.com", "/", 4_000_000_000, 1, 1, "")])
        with patch.object(fp.shutil, "copyfile", side_effect=PermissionError("denied")):
            self.assertEqual(fp.sqlite_cookies(self.profile.name, now=1_000_000), [])

    def test_no_database_reads_as_no_cookies(self):
        self.assertEqual(fp.sqlite_cookies(self.profile.name), [])

    def test_session_store_cookies_and_the_merge_keep_only_amex_with_the_store_winning(self):
        stored = fp.session_store_cookies({"cookies": [
            {"name": "sid", "value": "new", "host": "global.americanexpress.com", "path": "/", "httponly": True, "secure": True},
            {"name": "track", "value": "x", "host": ".doubleclick.net", "path": "/"},
            {"name": "evil", "value": "x", "host": "notamericanexpress.com", "path": "/"},
            {"broken": True},
        ]})
        database = [{
            "name": "sid", "value": "old", "domain": "global.americanexpress.com", "path": "/",
            "expires": 4_000_000_000, "httpOnly": True, "secure": True,
        }]
        merged = fp.merge_amex_cookies(database, stored)
        self.assertEqual([(c["name"], c["value"]) for c in merged], [("sid", "new")])


class PrepareProfileTest(unittest.TestCase):
    def test_user_js_is_written_and_stale_state_removed_but_cookies_kept(self):
        with tempfile.TemporaryDirectory() as root:
            profile = os.path.join(root, "member-1")
            write_session_store(os.path.join(root, "member-1"), "https://global.americanexpress.com/dashboard")
            for name in ("cookies.sqlite", "lock", ".parentlock", "sessionstore.jsonlz4"):
                open(os.path.join(profile, name), "w").close()
            fp.prepare_profile(profile)
            self.assertEqual(sorted(os.listdir(profile)), ["cookies.sqlite", "user.js"])
            with open(os.path.join(profile, "user.js"), encoding="utf-8") as handle:
                prefs = handle.read()
            for expected in (
                'user_pref("browser.translations.enable", false);',
                'user_pref("signon.rememberSignons", false);',
                'user_pref("browser.sessionstore.interval", 1000);',
                'user_pref("browser.sessionstore.resume_from_crash", false);',
                'user_pref("browser.shell.checkDefaultBrowser", false);',
            ):
                self.assertIn(expected, prefs)
            self.assertEqual(os.stat(profile).st_mode & 0o777, 0o700)


if __name__ == "__main__":
    unittest.main()
