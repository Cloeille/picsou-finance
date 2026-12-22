"""One Xvnc display and one Firefox on it: what a remote login attempt runs.

Firefox is started as a plain process: no Marionette, no remote debugging, no
Playwright. Akamai refuses the login of an automated browser (#604), and a
person typing into this one, through VNC, passes.
"""

import asyncio
import logging
import os
import shutil
import signal
import stat
import tempfile
import time
from asyncio.subprocess import Process
from urllib.parse import urlsplit

import firefox_profile

log = logging.getLogger("amex-auth")

LOGIN_URL = "https://www.americanexpress.com/fr-fr/account/login/"
# Test seam: a local page standing in for AMEX. Only a file: URL is accepted, so a stray
# variable can never send a member's typed credentials to another site.
LOGIN_URL_ENV = "AMEX_LOGIN_URL"
XVNC_BINARY = "Xvnc"
FIREFOX_BINARY = "firefox"
# Maximises Firefox on the display, and again after a client resizes it (SetDesktopSize):
# without a window manager the Firefox window keeps its launch size.
WINDOW_MANAGER_BINARY = "matchbox-window-manager"
# Each attempt's VNC socket lives in its own mkdtemp directory (0700) under this one.
SOCKET_DIR = tempfile.gettempdir()
SOCKET_DIR_PREFIX = "amex-vnc-"
X_LOCK_PATTERN = "/tmp/.X{n}-lock"
X_SOCKET_PATTERN = "/tmp/.X11-unix/X{n}"
FIRST_DISPLAY = 20
LAST_DISPLAY = 199
DBUS_BINARY = "dbus-daemon"
AT_SPI_LAUNCHER = "/usr/libexec/at-spi-bus-launcher"
XVNC_READY_SECONDS = 10.0
A11Y_SETTLE_SECONDS = 1.0
STOP_GRACE_SECONDS = 5.0

# What Xvnc and Firefox inherit. Nothing else: the sidecar's own environment holds
# APP_SIDECAR_API_KEY, and `/proc/<pid>/environ` of a same-UID process is readable.
ENV_ALLOWLIST = ("HOME", "PATH", "LANG", "LC_ALL", "TZ", "DISPLAY")
ENV_ALLOWED_PREFIXES = ("MOZ_", "XDG_")

_display_numbers: set[int] = set()


def child_env(extra: dict[str, str] | None = None) -> dict[str, str]:
    """The allowlisted part of this process's environment, plus `extra`."""
    env = {
        name: value for name, value in os.environ.items()
        if name in ENV_ALLOWLIST or name.startswith(ENV_ALLOWED_PREFIXES)
    }
    env.update(extra or {})
    return env


def login_url() -> str:
    override = os.environ.get(LOGIN_URL_ENV)
    if not override:
        return LOGIN_URL
    # urlsplit drops tabs and newlines before parsing, while Firefox gets the raw value: refuse them.
    if any(ord(c) < 0x20 or ord(c) == 0x7F for c in override):
        return LOGIN_URL
    try:
        parts = urlsplit(override)
    except ValueError:
        return LOGIN_URL
    local_file = parts.scheme == "file" and parts.netloc in ("", "localhost") and parts.path.startswith("/")
    return override if local_file else LOGIN_URL


def _claim_display_number() -> int:
    for number in range(FIRST_DISPLAY, LAST_DISPLAY + 1):
        if (
            number not in _display_numbers
            and not os.path.exists(X_LOCK_PATTERN.format(n=number))
            and not os.path.exists(X_SOCKET_PATTERN.format(n=number))
        ):
            _display_numbers.add(number)
            return number
    raise RuntimeError("no free X display number")


async def stop_process(process: Process, grace: float = STOP_GRACE_SECONDS) -> None:
    """SIGTERM, up to `grace` seconds for a clean exit, then SIGKILL, and sweep the process group."""
    if process.returncode is None:
        try:
            process.terminate()
        except ProcessLookupError:
            pass
        try:
            await asyncio.wait_for(process.wait(), grace)
        except asyncio.TimeoutError:
            try:
                process.kill()
            except ProcessLookupError:
                pass
            await process.wait()
    # Firefox's content processes outlive a killed parent for a moment.
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass


class Display:
    """The running pair. `stop()` is idempotent: Firefox first, so its profile is flushed, then Xvnc."""

    def __init__(
        self, socket_path: str, xvnc: Process, firefox: Process | None, number: int, socket_dir: str | None = None,
        helpers: list[Process] | None = None, a11y_env: dict[str, str] | None = None,
        window_manager: Process | None = None,
    ) -> None:
        self.socket_path = socket_path
        self._socket_dir = socket_dir
        self._xvnc = xvnc
        self._firefox = firefox
        self._window_manager = window_manager
        self._number = number
        # The dbus session and the AT-SPI bus launcher of an accessible display, in start order.
        self._helpers = helpers or []
        # DISPLAY and the bus address the accessibility reader needs; empty when not accessible.
        self.a11y_env = a11y_env or {}
        self._stopping: asyncio.Task | None = None

    def alive(self) -> bool:
        return self._stopping is None and self._xvnc.returncode is None and (
            self._firefox is None or self._firefox.returncode is None
        )

    async def stop(self) -> None:
        # One shielded stop for every caller: a second stop (cancel during the
        # post-login shutdown) waits for the first instead of returning early.
        if self._stopping is None:
            self._stopping = asyncio.ensure_future(self._stop())
        await asyncio.shield(self._stopping)

    async def _stop(self) -> None:
        try:
            if self._firefox is not None:
                await stop_process(self._firefox)
            for helper in reversed(self._helpers):
                await stop_process(helper, grace=1.0)
            # Reverse of the start order. The window manager keeps no state on disk: no long grace.
            if self._window_manager is not None:
                await stop_process(self._window_manager, grace=1.0)
            await stop_process(self._xvnc)
        finally:
            _display_numbers.discard(self._number)
            for path in (self.socket_path, X_SOCKET_PATTERN.format(n=self._number), X_LOCK_PATTERN.format(n=self._number)):
                try:
                    os.remove(path)
                except OSError:
                    pass
            if self._socket_dir is not None:
                shutil.rmtree(self._socket_dir, ignore_errors=True)


async def _wait_for_socket(path: str, xvnc: Process) -> None:
    deadline = time.monotonic() + XVNC_READY_SECONDS
    while time.monotonic() < deadline:
        if xvnc.returncode is not None:
            raise RuntimeError("Xvnc exited before it was ready")
        try:
            if stat.S_ISSOCK(os.stat(path).st_mode):
                _, writer = await asyncio.open_unix_connection(path)
                writer.close()
                await writer.wait_closed()
                return
        except (OSError, ConnectionError):
            pass
        await asyncio.sleep(0.1)
    raise RuntimeError("Xvnc did not open its socket in time")


async def _wait_for_path(path: str, process: Process, what: str) -> None:
    deadline = time.monotonic() + XVNC_READY_SECONDS
    while time.monotonic() < deadline:
        if process.returncode is not None:
            raise RuntimeError(f"{what} exited before it was ready")
        if os.path.exists(path):
            return
        await asyncio.sleep(0.1)
    raise RuntimeError(f"{what} was not ready in time")


async def _start_accessibility(number: int, socket_dir: str, helpers: list[Process]) -> dict[str, str]:
    """A private dbus session and AT-SPI bus for this display. Each process is appended to `helpers` as it starts.

    The bus socket lives in the attempt's 0700 directory, removed with it when the display stops.
    """
    bus_path = os.path.join(socket_dir, "dbus.sock")
    bus_address = f"unix:path={bus_path}"
    quiet = dict(stdin=asyncio.subprocess.DEVNULL, stdout=asyncio.subprocess.DEVNULL,
                 stderr=asyncio.subprocess.DEVNULL, start_new_session=True)
    env = {"DISPLAY": f":{number}", "DBUS_SESSION_BUS_ADDRESS": bus_address}
    dbus = await asyncio.create_subprocess_exec(
        DBUS_BINARY, "--session", "--nofork", "--nopidfile", f"--address={bus_address}",
        env=child_env(), **quiet,
    )
    helpers.append(dbus)
    await _wait_for_path(bus_path, dbus, "dbus")
    launcher = await asyncio.create_subprocess_exec(
        AT_SPI_LAUNCHER, "--launch-immediately", env=child_env(env), **quiet,
    )
    helpers.append(launcher)
    # It publishes the accessibility bus on the X root window: Firefox must start after that.
    await asyncio.sleep(A11Y_SETTLE_SECONDS)
    if launcher.returncode is not None:
        raise RuntimeError("at-spi bus launcher exited")
    return env


async def launch_display(
    profile_dir: str, width: int, height: int, attempt_id: str, accessible: bool = False,
) -> Display:
    """Starts Xvnc, then Firefox in kiosk mode on it with the persistent profile.

    `accessible` (relogin attempts only) also starts a private dbus session and AT-SPI bus
    and starts Firefox with its accessibility tree on, for the field-position reader.
    """
    number = _claim_display_number()
    socket_dir: str | None = None
    socket_path = ""
    xvnc: Process | None = None
    firefox: Process | None = None
    window_manager: Process | None = None
    helpers: list[Process] = []
    a11y_env: dict[str, str] = {}
    try:
        # mkdtemp creates the directory 0700: no other user of the container can reach the socket.
        # Inside the try: a full or read-only temp dir must not keep the display number claimed.
        socket_dir = tempfile.mkdtemp(prefix=f"{SOCKET_DIR_PREFIX}{attempt_id}-", dir=SOCKET_DIR)
        socket_path = os.path.join(socket_dir, "vnc.sock")
        xvnc = await asyncio.create_subprocess_exec(
            XVNC_BINARY, f":{number}",
            "-geometry", f"{width}x{height}", "-depth", "24",
            # `-rfbport -1` turns the TCP listener off (0 would still bind one); the unix socket is 0600.
            "-rfbport", "-1", "-rfbunixpath", socket_path, "-rfbunixmode", "0600",
            "-SecurityTypes", "None", "-UseBlacklist=0", "-AlwaysShared", "-nolisten", "tcp",
            stdin=asyncio.subprocess.DEVNULL, stdout=asyncio.subprocess.DEVNULL, stderr=asyncio.subprocess.DEVNULL,
            env=child_env(),
            start_new_session=True,
        )
        await _wait_for_socket(socket_path, xvnc)
        window_manager = await asyncio.create_subprocess_exec(
            WINDOW_MANAGER_BINARY, "-use_titlebar", "no",
            env=child_env({"DISPLAY": f":{number}"}),
            stdin=asyncio.subprocess.DEVNULL, stdout=asyncio.subprocess.DEVNULL, stderr=asyncio.subprocess.DEVNULL,
            start_new_session=True,
        )
        if accessible:
            a11y_env = await _start_accessibility(number, socket_dir, helpers)
        firefox_profile.prepare_profile(profile_dir)
        firefox = await asyncio.create_subprocess_exec(
            FIREFOX_BINARY, "--kiosk", "--no-remote", "--new-instance",
            "--width", str(width), "--height", str(height),
            "--profile", profile_dir, login_url(),
            env=child_env({
                "DISPLAY": f":{number}",
                # No crash-report or safe-mode prompt on a screen nobody can dismiss it from but the member.
                "MOZ_CRASHREPORTER_DISABLE": "1",
                "MOZ_DISABLE_AUTO_SAFE_MODE": "1",
                "MOZ_ENABLE_WAYLAND": "0",
                **({"GNOME_ACCESSIBILITY": "1", **a11y_env} if accessible else {}),
            }),
            stdin=asyncio.subprocess.DEVNULL, stdout=asyncio.subprocess.DEVNULL, stderr=asyncio.subprocess.DEVNULL,
            start_new_session=True,
        )
    except BaseException:
        # Whatever started must not outlive a failed launch (or a cancelled request).
        partial = (
            Display(socket_path, xvnc, firefox, number, socket_dir, helpers, a11y_env, window_manager)
            if xvnc is not None else None
        )
        if partial is not None:
            await partial.stop()
        else:
            _display_numbers.discard(number)
            if socket_dir is not None:
                shutil.rmtree(socket_dir, ignore_errors=True)
        raise
    return Display(socket_path, xvnc, firefox, number, socket_dir, helpers, a11y_env, window_manager)
