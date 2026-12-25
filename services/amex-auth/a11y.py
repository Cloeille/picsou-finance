"""Runs the accessibility reader (a11y_scan.py) for one display and parses its JSON.

The reader needs `gi`, which only Debian's /usr/bin/python3 has, hence a helper
subprocess. What it prints is never logged.
"""

import asyncio
import json
import logging
import os
from typing import Any

from picsou_sidecar.remote_browser.display import child_env

log = logging.getLogger("amex-auth")

HELPER_PYTHON = "/usr/bin/python3"
HELPER_SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "a11y_scan.py")
SCAN_TIMEOUT_SECONDS = 20.0
EMPTY: dict[str, Any] = {"elements": [], "url": None, "titles": []}


async def _kill(process: asyncio.subprocess.Process) -> None:
    if process.returncode is None:
        process.kill()
        await process.wait()


async def scan(display: Any) -> dict[str, Any]:
    """The display's accessibility snapshot; an empty one when the reader fails (AT-SPI not ready yet)."""
    # The allowlisted environment only: the sidecar's own holds APP_SIDECAR_API_KEY.
    env = child_env(getattr(display, "a11y_env", None) or {})
    process = await asyncio.create_subprocess_exec(
        HELPER_PYTHON, "-I", "-W", "ignore", HELPER_SCRIPT,
        env=env, stdin=asyncio.subprocess.DEVNULL,
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL,
    )
    try:
        out, _ = await asyncio.wait_for(process.communicate(), SCAN_TIMEOUT_SECONDS)
    except asyncio.TimeoutError:
        # A reader stuck once (AT-SPI busy while Firefox starts) is one empty scan, not a failed relogin.
        await _kill(process)
        log.info("AMEX relogin accessibility scan timed out")
        return dict(EMPTY)
    except BaseException:
        await _kill(process)
        raise
    try:
        snapshot = json.loads(out)
    except ValueError:
        log.info("AMEX relogin accessibility scan unreadable exit=%s", process.returncode)
        return dict(EMPTY)
    if not isinstance(snapshot, dict) or not isinstance(snapshot.get("elements"), list):
        return dict(EMPTY)
    return snapshot
