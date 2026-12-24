"""Display launch: the argv and environment of Xvnc, the window manager and Firefox. No real process starts here."""

import asyncio
import os
import tempfile
import unittest
from unittest.mock import patch

from picsou_sidecar.remote_browser import display

START_URL = "https://bank.invalid/login"
SOCKET_PREFIX = "fake-vnc-"


class StopProcessTest(unittest.IsolatedAsyncioTestCase):
    async def test_sigterm_is_enough_for_a_process_that_exits(self):
        process = await asyncio.create_subprocess_exec("sleep", "30", start_new_session=True)
        await display.stop_process(process, grace=2)
        self.assertEqual(process.returncode, -15)

    async def test_a_process_that_ignores_sigterm_is_killed_after_the_grace_period(self):
        process = await asyncio.create_subprocess_exec(
            "sh", "-c", "trap '' TERM; echo ready; while true; do sleep 1; done",
            stdout=asyncio.subprocess.PIPE, start_new_session=True,
        )
        await process.stdout.readline()
        await display.stop_process(process, grace=0.2)
        self.assertEqual(process.returncode, -9)


class ChildEnvTest(unittest.TestCase):
    def test_only_the_allowlist_reaches_xvnc_and_firefox(self):
        parent = {
            "APP_SIDECAR_API_KEY": "sidecar-secret", "SECRET_THING": "x", "HOME": "/home/bank", "PATH": "/usr/bin",
            "LANG": "C", "LC_ALL": "C", "TZ": "UTC", "MOZ_FOO": "1", "XDG_RUNTIME_DIR": "/run", "DATABASE_URL": "postgres://",
        }
        with patch.dict(os.environ, parent, clear=True):
            env = display.child_env({"DISPLAY": ":20"})
        self.assertEqual(set(env), {"HOME", "PATH", "LANG", "LC_ALL", "TZ", "MOZ_FOO", "XDG_RUNTIME_DIR", "DISPLAY"})
        self.assertNotIn("sidecar-secret", env.values())


class FakeProcessesTestCase(unittest.IsolatedAsyncioTestCase):
    """launch_display with every subprocess faked: the calls and the terminate order are recorded."""

    accessible = False
    fail_on: str | None = None

    async def asyncSetUp(self):
        self.calls = []
        self.stopped = []
        stopped = self.stopped
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        profile_dir = os.path.join(self.tmp.name, "profile")

        async def fake_exec(*argv, **kwargs):
            self.calls.append((argv, kwargs))
            if argv[0] == self.fail_on:
                raise OSError(2, "No such file or directory")

            class Process:
                returncode = None
                pid = 0

                def terminate(self):
                    stopped.append(argv[0])
                    self.returncode = 0

                def kill(self):
                    self.returncode = -9

                async def wait(self):
                    self.returncode = self.returncode or 0

            return Process()

        async def ready(path, xvnc):
            self.socket_dir_mode = os.stat(os.path.dirname(path)).st_mode & 0o777

        async def present(path, process, what):
            pass

        for target in (
            patch.object(display, "SOCKET_DIR", self.tmp.name),
            patch.object(display.asyncio, "create_subprocess_exec", fake_exec),
            patch.object(display, "_wait_for_socket", ready),
            patch.object(display, "_wait_for_path", present),
            patch.object(display, "A11Y_SETTLE_SECONDS", 0),
            patch.object(display.os, "killpg"),
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": "sidecar-secret", "PATH": "/usr/bin", "HOME": "/home/bank"}),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.profile_dir = profile_dir
        launch = display.launch_display(
            profile_dir, 412, 860, "abc", start_url=START_URL, socket_prefix=SOCKET_PREFIX, accessible=self.accessible,
        )
        if self.fail_on is not None:
            with self.assertRaises(OSError):
                await launch
            return
        self.display = await launch
        self.addAsyncCleanup(self.display.stop)

    def display_number(self):
        argv, _ = self.calls[0]
        return argv[1]

    def call(self, binary):
        return next(call for call in self.calls if call[0][0] == binary)


class LaunchDisplayTest(FakeProcessesTestCase):
    """What launch_display passes to the processes it starts."""

    async def test_xvnc_has_no_tcp_listener_and_a_private_0600_unix_socket(self):
        argv, _ = self.calls[0]
        self.assertEqual(argv[0], "Xvnc")
        self.assertEqual(argv[argv.index("-rfbport") + 1], "-1")
        self.assertEqual(argv[argv.index("-rfbunixmode") + 1], "0600")
        self.assertEqual(argv[argv.index("-nolisten") + 1], "tcp")
        self.assertEqual(argv[argv.index("-rfbunixpath") + 1], self.display.socket_path)

    async def test_the_socket_lives_in_its_own_0700_directory_removed_with_the_display(self):
        socket_dir = os.path.dirname(self.display.socket_path)
        self.assertNotEqual(socket_dir, self.tmp.name)
        self.assertEqual(self.socket_dir_mode, 0o700)
        await self.display.stop()
        self.assertFalse(os.path.exists(socket_dir))

    async def test_neither_process_inherits_the_sidecar_key(self):
        for argv, kwargs in self.calls:
            with self.subTest(process=argv[0]):
                self.assertIn("env", kwargs)
                self.assertNotIn("APP_SIDECAR_API_KEY", kwargs["env"])
                self.assertEqual(kwargs["env"]["PATH"], "/usr/bin")
        self.assertEqual(self.calls[-1][1]["env"]["DISPLAY"], self.display_number())

    async def test_a_window_manager_keeps_firefox_maximised_on_the_same_display(self):
        argv, kwargs = self.calls[1]
        self.assertEqual(argv, ("matchbox-window-manager", "-use_titlebar", "no"))
        self.assertEqual(kwargs["env"]["DISPLAY"], self.display_number())
        self.assertEqual(self.calls[-1][0][0], "firefox")

    async def test_firefox_opens_the_start_url_on_the_profile(self):
        argv, _ = self.calls[-1]
        self.assertEqual(argv[0], "firefox")
        self.assertEqual(argv[argv.index("--profile") + 1], self.profile_dir)
        self.assertEqual(argv[-1], START_URL)

    async def test_the_socket_directory_carries_the_banks_prefix_and_the_attempt_id(self):
        name = os.path.basename(os.path.dirname(self.display.socket_path))
        self.assertTrue(name.startswith(f"{SOCKET_PREFIX}abc-"), name)

    async def test_stop_ends_every_process_in_reverse_start_order(self):
        await self.display.stop()
        self.assertEqual(self.stopped, [argv[0] for argv, _ in reversed(self.calls)])


class AccessibleLaunchDisplayTest(LaunchDisplayTest):
    """A relogin display adds a dbus session and the AT-SPI launcher, without loosening the environment."""

    accessible = True

    async def test_the_accessibility_stack_starts_between_xvnc_and_firefox(self):
        self.assertEqual([argv[0] for argv, _ in self.calls], ["Xvnc", "matchbox-window-manager", "dbus-daemon", "/usr/libexec/at-spi-bus-launcher", "firefox"])

    async def test_the_bus_socket_lives_in_the_private_directory_and_firefox_gets_the_bus(self):
        socket_dir = os.path.dirname(self.display.socket_path)
        bus = f"unix:path={os.path.join(socket_dir, 'dbus.sock')}"
        self.assertIn(f"--address={bus}", self.calls[2][0])
        firefox_env = self.calls[-1][1]["env"]
        self.assertEqual(firefox_env["DBUS_SESSION_BUS_ADDRESS"], bus)
        self.assertEqual(firefox_env["GNOME_ACCESSIBILITY"], "1")
        self.assertEqual(self.display.a11y_env["DBUS_SESSION_BUS_ADDRESS"], bus)
        await self.display.stop()
        self.assertFalse(os.path.exists(socket_dir))


class FirefoxLaunchFailureTest(FakeProcessesTestCase):
    """Firefox cannot start: what already runs is stopped, not left behind."""

    accessible = True
    fail_on = "firefox"

    async def test_what_started_is_stopped_in_reverse_order(self):
        self.assertEqual(
            self.stopped, ["/usr/libexec/at-spi-bus-launcher", "dbus-daemon", "matchbox-window-manager", "Xvnc"],
        )


class LaunchDisplayFailureTest(unittest.IsolatedAsyncioTestCase):
    async def test_a_socket_dir_that_cannot_be_made_releases_the_display_number(self):
        before = set(display._display_numbers)
        with patch.object(display.tempfile, "mkdtemp", side_effect=OSError(28, "No space left on device")):
            with self.assertRaises(OSError):
                await display.launch_display(
                    "/nonexistent", 412, 860, "abc", start_url=START_URL, socket_prefix=SOCKET_PREFIX,
                )
        self.assertEqual(display._display_numbers, before)
