"""What the login watcher reads from a Firefox profile, with no automation protocol.

Firefox writes the open tabs to `sessionstore-backups/recovery.jsonlz4` about
every second (`browser.sessionstore.interval`), and its cookies to
`cookies.sqlite`. Reading those two files tells which page the card member is on
and what session they hold, without Marionette, remote debugging or Playwright
attached to the browser (which Akamai detects, #604).
"""

import json
import os
import shutil
import sqlite3
import tempfile
import time
from typing import Any
from urllib.parse import urlsplit

MOZLZ4_MAGIC = b"mozLz40\0"
# A session file is a few hundred KiB; the bound only stops a corrupt size field from allocating.
MAX_DECOMPRESSED_BYTES = 64 * 1024 * 1024

AMEX_DOMAIN = "americanexpress.com"
DASHBOARD_HOST = "global.americanexpress.com"
DASHBOARD_PATH_PREFIXES = ("/dashboard", "/overview")
SESSION_RELATIVE_PATH = os.path.join("sessionstore-backups", "recovery.jsonlz4")

USER_JS = """\
user_pref("browser.translations.enable", false);
user_pref("browser.translations.automaticallyPopup", false);
user_pref("signon.rememberSignons", false);
user_pref("signon.autofillForms", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.shell.skipDefaultBrowserCheckOnFirstRun", true);
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("startup.homepage_welcome_url", "");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("datareporting.policy.firstRunURL", "");
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("app.update.auto", false);
user_pref("app.update.enabled", false);
user_pref("browser.sessionstore.interval", 1000);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("browser.sessionstore.privacy_level", 0);
user_pref("browser.tabs.warnOnClose", false);
user_pref("intl.accept_languages", "fr-FR, fr");
"""


def lz4_block_decompress(block: bytes, size: int) -> bytes:
    """Decodes one LZ4 block (https://github.com/lz4/lz4/blob/dev/doc/lz4_Block_format.md).

    `size` is the decompressed size the container announces; a block that
    decodes to anything else is corrupt.
    """
    if not 0 <= size <= MAX_DECOMPRESSED_BYTES:
        raise ValueError("lz4 size out of range")
    out = bytearray()
    pos, end = 0, len(block)
    try:
        while pos < end:
            token = block[pos]
            pos += 1
            literals = token >> 4
            if literals == 15:
                while True:
                    extra = block[pos]
                    pos += 1
                    literals += extra
                    if extra != 255:
                        break
            out += block[pos:pos + literals]
            pos += literals
            if pos >= end:
                break
            offset = block[pos] | block[pos + 1] << 8
            pos += 2
            match = token & 15
            if match == 15:
                while True:
                    extra = block[pos]
                    pos += 1
                    match += extra
                    if extra != 255:
                        break
            match += 4
            if offset == 0 or offset > len(out):
                raise ValueError("lz4 offset out of range")
            for _ in range(match):
                out.append(out[-offset])
            if len(out) > size:
                raise ValueError("lz4 output larger than announced")
    except IndexError as exc:
        raise ValueError("lz4 block truncated") from exc
    if len(out) != size:
        raise ValueError("lz4 output smaller than announced")
    return bytes(out)


def decode_mozlz4(data: bytes) -> bytes:
    """Firefox's file container: 8-byte magic, 4-byte little-endian size, one LZ4 block."""
    if len(data) < 12 or data[:8] != MOZLZ4_MAGIC:
        raise ValueError("not a mozlz4 file")
    return lz4_block_decompress(data[12:], int.from_bytes(data[8:12], "little"))


def read_session_store(profile_dir: str, newer_than: float = 0.0) -> dict[str, Any] | None:
    """The profile's session store, or None when it is absent, unreadable or older than `newer_than`.

    The profile survives between logins: a store written by an earlier attempt
    must never count as this attempt's page.
    """
    path = os.path.join(profile_dir, SESSION_RELATIVE_PATH)
    try:
        if os.stat(path).st_mtime < newer_than:
            return None
        with open(path, "rb") as handle:
            decoded = json.loads(decode_mozlz4(handle.read()))
    except (OSError, ValueError):
        return None
    return decoded if isinstance(decoded, dict) else None


def selected_tab_url(session: dict[str, Any]) -> str | None:
    """The current URL of the selected tab of the selected window."""
    windows = session.get("windows")
    if not isinstance(windows, list) or not windows:
        return None
    selected = session.get("selectedWindow")
    window = windows[selected - 1] if isinstance(selected, int) and 1 <= selected <= len(windows) else windows[0]
    tabs = window.get("tabs") if isinstance(window, dict) else None
    if not isinstance(tabs, list) or not tabs:
        return None
    chosen = window.get("selected")
    tab = tabs[chosen - 1] if isinstance(chosen, int) and 1 <= chosen <= len(tabs) else tabs[0]
    entries = tab.get("entries") if isinstance(tab, dict) else None
    if not isinstance(entries, list) or not entries:
        return None
    index = tab.get("index")
    entry = entries[index - 1] if isinstance(index, int) and 1 <= index <= len(entries) else entries[-1]
    url = entry.get("url") if isinstance(entry, dict) else None
    return url if isinstance(url, str) else None


def is_dashboard_url(url: str | None) -> bool:
    """A logged-in page: the dashboard or overview on the servicing host. Path only, never the query."""
    if not url:
        return False
    parts = urlsplit(url)
    return (
        parts.scheme == "https"
        and (parts.hostname or "").lower() == DASHBOARD_HOST
        and parts.path.startswith(DASHBOARD_PATH_PREFIXES)
    )


def is_amex_domain(domain: str) -> bool:
    host = domain.lstrip(".").lower()
    return host == AMEX_DOMAIN or host.endswith("." + AMEX_DOMAIN)


def _cookie(name: str, value: str, domain: str, path: str, expires: int, http_only: bool, secure: bool) -> dict[str, Any]:
    return {
        "name": name, "value": value, "domain": domain, "path": path or "/",
        "expires": expires, "httpOnly": http_only, "secure": secure,
    }


def session_store_cookies(session: dict[str, Any]) -> list[dict[str, Any]]:
    """The cookies the session store holds: the only place session cookies (no expiry) live."""
    cookies = []
    for raw in session.get("cookies") or []:
        if not isinstance(raw, dict) or not isinstance(raw.get("name"), str) or not isinstance(raw.get("host"), str):
            continue
        cookies.append(_cookie(
            raw["name"], str(raw.get("value", "")), raw["host"], str(raw.get("path") or "/"),
            -1, bool(raw.get("httponly")), bool(raw.get("secure")),
        ))
    return cookies


def sqlite_cookies(profile_dir: str, now: float | None = None) -> list[dict[str, Any]]:
    """The unexpired cookies of `cookies.sqlite`, read from a copy.

    Firefox keeps the database open in WAL mode: the copy takes the `-wal` file
    too, so recent cookies are in it, and nothing is ever written to the profile.
    """
    source = os.path.join(profile_dir, "cookies.sqlite")
    if not os.path.exists(source):
        return []
    now = time.time() if now is None else now
    with tempfile.TemporaryDirectory(prefix="amex-cookies-") as scratch:
        target = os.path.join(scratch, "cookies.sqlite")
        # Firefox owns these files and may checkpoint, rename or delete them at any moment.
        try:
            shutil.copyfile(source, target)
        except OSError:
            return []
        try:
            shutil.copyfile(source + "-wal", target + "-wal")
        except FileNotFoundError:
            pass
        except OSError:
            # Any other failure reads like an unreadable database: no cookies yet, the watcher retries.
            return []
        try:
            connection = sqlite3.connect(target)
            try:
                rows = connection.execute(
                    "SELECT name, value, host, path, expiry, isHttpOnly, isSecure, originAttributes FROM moz_cookies"
                ).fetchall()
            finally:
                connection.close()
        except sqlite3.Error:
            return []
    cookies = []
    for name, value, host, path, expiry, http_only, secure, origin_attributes in rows:
        # Partitioned (third-party) cookies belong to another site's jar.
        if "partitionKey" in (origin_attributes or ""):
            continue
        expiry = int(expiry or 0)
        # Firefox stores seconds, newer builds milliseconds.
        if expiry > 10**11:
            expiry //= 1000
        if expiry and expiry < now:
            continue
        cookies.append(_cookie(name, value, host, path, expiry if expiry else -1, bool(http_only), bool(secure)))
    return cookies


def merge_amex_cookies(*groups: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """The `*.americanexpress.com` cookies of every group, the later group winning on name, domain and path."""
    merged: dict[tuple[str, str, str], dict[str, Any]] = {}
    for group in groups:
        for cookie in group:
            if is_amex_domain(cookie["domain"]):
                merged[(cookie["name"], cookie["domain"].lstrip("."), cookie["path"])] = cookie
    return list(merged.values())


def prepare_profile(profile_dir: str) -> None:
    """Creates the profile, writes user.js, and removes what an earlier run left behind.

    The old session store would show the previous login's dashboard before the
    new one starts; the lock files name a process of an earlier container whose
    PID may belong to something else now. Cookies and the trusted-device state stay.
    """
    os.makedirs(profile_dir, mode=0o700, exist_ok=True)
    # The profile holds the session cookies: tighten a directory that already existed too.
    os.chmod(profile_dir, 0o700)
    with open(os.path.join(profile_dir, "user.js"), "w", encoding="utf-8") as handle:
        handle.write(USER_JS)
    shutil.rmtree(os.path.join(profile_dir, "sessionstore-backups"), ignore_errors=True)
    for name in ("sessionstore.jsonlz4", "lock", ".parentlock"):
        try:
            os.remove(os.path.join(profile_dir, name))
        except FileNotFoundError:
            pass
