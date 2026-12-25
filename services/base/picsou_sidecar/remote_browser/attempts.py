"""Remote-browser login attempts: one Firefox the member drives through VNC, watched from its profile files.

The backend starts an attempt, relays the VNC view to the member's browser and
polls the status. The sidecar types nothing: it reads the profile's session
store (see firefox_profile.py) and, once the bank's signed-in page is open,
hands the profile's cookies to the bank's `complete` hook. What differs per bank
is the `Bank` below; the lifecycle, the TTL, the per-profile locking and the
cleanup are shared.

Cookie values, URLs' query strings, payloads and credentials are never logged.
"""

import asyncio
import logging
import os
import shutil
import time
import uuid
from dataclasses import dataclass
from typing import Any, Awaitable, Callable, Coroutine

from fastapi import HTTPException, WebSocket

from . import display, firefox_profile
from .models import PROFILE_KEY_RE

ATTEMPT_TTL_SECONDS = 600
# A finished attempt stays readable (a poll that lost the race with the end) this long.
FINISHED_RETENTION_SECONDS = 600
POLL_SECONDS = 1.0
# Between two `complete` calls while the signed-in page is open but the bank is not convinced yet.
FETCH_RETRY_SECONDS = 3.0
# The longest one `complete` call may run. The TTL waits for the hook, so a hook that never returns
# would keep the attempt live for good and, with MAX_LIVE_ATTEMPTS = 1, refuse every login until a restart.
COMPLETE_TIMEOUT_SECONDS = 900
SWEEP_SECONDS = 30
# One at a time: an Xvnc plus a Firefox is about 500 MB and the containers are limited to 1g (Compose) / 1Gi (Helm).
MAX_LIVE_ATTEMPTS = 1

WAITING_LOGIN, FETCHING, DONE, FAILED, CANCELLED = "WAITING_LOGIN", "FETCHING", "DONE", "FAILED", "CANCELLED"
LIVE_STATUSES = (WAITING_LOGIN, FETCHING)

_clock = time.monotonic


@dataclass(frozen=True)
class Retry:
    """The session is not proven yet: look again shortly."""


@dataclass(frozen=True)
class Done:
    """The session is proven. `result` is merged into the status body once, then the attempt is forgotten.

    No result (None or empty): the bank keeps what it harvested itself. The attempt answers
    `{"status": "DONE"}` to every read until FINISHED_RETENTION_SECONDS, like a cancelled or failed one.
    """

    result: dict[str, Any] | None = None


@dataclass(frozen=True)
class Failed:
    error_code: str


Completion = Retry | Done | Failed


class Attempt:
    def __init__(self, process_id: str, profile_key: str) -> None:
        self.process_id = process_id
        self.profile_key = profile_key
        self.created = _clock()
        self.started_at = time.time()
        self.finished: float | None = None
        self.status = WAITING_LOGIN
        # The bank's `Done.result`, kept until the status route delivers it.
        self.result: dict[str, Any] | None = None
        self.error_code: str | None = None
        self.display: Any = None
        self.task: asyncio.Task | None = None
        # True while the bank's `complete` hook runs: the TTL must not cut a read in progress.
        self.completing = False
        # The shielded `display.stop()` of an ended attempt: the profile is free once it is done.
        self.stopping: asyncio.Future | None = None
        # The one websocket showing this attempt: a newer viewer replaces it.
        self.viewer: WebSocket | None = None
        # A task the bank runs next to the watcher (AMEX: the relogin typist), cancelled when the attempt finishes.
        # An attempt with a companion is driven by the sidecar: never shown, and it never replaces a member's own.
        self.companion: asyncio.Task | None = None

    @property
    def live(self) -> bool:
        return self.status in LIVE_STATUSES

    @property
    def occupies_slot(self) -> bool:
        """Live, or its Xvnc and Firefox still stopping: either way they hold the container's memory."""
        return self.live or (self.stopping is not None and not self.stopping.done())

    @property
    def expired(self) -> bool:
        """Past the TTL while still waiting. A `complete` in progress, or Firefox stopping after it: never discarded."""
        return (
            self.live and self.stopping is None and not self.completing
            and _clock() - self.created >= ATTEMPT_TTL_SECONDS
        )


@dataclass(frozen=True)
class Bank:
    """Everything that differs from one bank to the next."""

    # The logger the attempts write to, and the bank's name at the start of their log lines.
    log_name: str
    label: str
    # The environment variable holding the profiles directory, and its default.
    profiles_env: str
    profiles_default: str
    # Prefix of the attempt's VNC socket directory.
    socket_prefix: str
    # Where Firefox opens, read at each launch.
    start_url: Callable[[], str]
    # Whether the selected tab's URL is a page of a signed-in session.
    is_signed_in: Callable[[str | None], bool]
    # The bank's cookies of a profile (blocking: it reads files).
    cookies: Callable[[str], list[dict[str, Any]]]
    # Called with the cookies each time `is_signed_in` holds (and at most every FETCH_RETRY_SECONDS after a Retry),
    # while Firefox is still open: proves the session, may read for minutes (the TTL waits for it).
    complete: Callable[[Attempt, list[dict[str, Any]]], Awaitable[Completion]]
    # True when the profile must not outlive its attempt: a fresh profile every start, deleted on cancel,
    # failure, expiry, close and after a completed login (never keeping a trusted-device cookie).
    discard_profile: bool = False


# (profile_dir, width, height, attempt_id) and, for an accessible display, `accessible=True`.
Launcher = Callable[..., Awaitable[Any]]


class Attempts:
    """The live and recently finished login attempts. It is the app's `background`: sweeper and close_all.

    A bank that keeps state tied to its attempts (Revolut's snapshots) subclasses this and extends
    `forget`, `expire` and `close_all`.
    """

    def __init__(self, bank: Bank) -> None:
        self.bank = bank
        self.log = logging.getLogger(bank.log_name)
        self.items: dict[str, Attempt] = {}
        self.launcher: Launcher = self._launch
        self._start_lock = asyncio.Lock()
        # start, cancel and forget of one profile never overlap: Firefox flushes cookies.sqlite on its way out.
        self._profile_locks: dict[str, asyncio.Lock] = {}

    async def _launch(self, profile_dir: str, width: int, height: int, attempt_id: str, **extra: Any) -> Any:
        return await display.launch_display(
            profile_dir, width, height, attempt_id,
            start_url=self.bank.start_url(), socket_prefix=self.bank.socket_prefix, **extra,
        )

    # ── lifecycle ───────────────────────────────────────────────────────

    def profiles_root(self) -> str:
        return os.environ.get(self.bank.profiles_env, self.bank.profiles_default)

    def profile_dir(self, profile_key: str) -> str:
        # The request models already check the pattern; this is the last stop before a path
        # that `forget` deletes, so it checks again and confirms the result stays under the root.
        if not PROFILE_KEY_RE.fullmatch(profile_key):
            raise ValueError("invalid profile key")
        root = os.path.realpath(self.profiles_root())
        path = os.path.realpath(os.path.join(root, profile_key))
        if not path.startswith(root + os.sep) or os.path.dirname(path) != root:
            raise ValueError("invalid profile key")
        return path

    def _live_for(self, profile_key: str) -> list[Attempt]:
        return [a for a in self.items.values() if a.live and a.profile_key == profile_key]

    def _profile_lock(self, profile_key: str) -> asyncio.Lock:
        return self._profile_locks.setdefault(profile_key, asyncio.Lock())

    async def _settle(self, profile_key: str) -> None:
        """Waits until no Firefox of this profile is still stopping, whoever ended it."""
        pending = [a.stopping for a in self.items.values() if a.profile_key == profile_key and a.stopping is not None]
        for stopping in pending:
            await asyncio.gather(asyncio.shield(stopping), return_exceptions=True)

    async def start(
        self, profile_key: str, width: int, height: int, *,
        accessible: bool = False, kind: str = "login",
        companion: Callable[[Attempt], Coroutine[Any, Any, None]] | None = None,
    ) -> Attempt:
        """Starts an attempt.

        `accessible` asks the display for the accessibility stack. `companion(attempt)` is started once the
        display is up and cancelled when the attempt finishes. `kind` only words the log line.
        """
        # One start at a time: the cap and the one-attempt-per-profile rule would race otherwise.
        async with self._start_lock, self._profile_lock(profile_key):
            live = self._live_for(profile_key)
            if companion is not None and any(a.companion is None for a in live):
                # The member is signing in by hand: that attempt wins, the automatic one does not start.
                raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE")
            for previous in live:
                await self._end(previous, CANCELLED, cleanup_profile=False)
            await self._settle(profile_key)
            if self.bank.discard_profile:
                try:
                    self._delete_profile_dir(profile_key)
                except (OSError, ValueError) as exc:
                    self.log.warning(
                        "%s profile cleanup failed error_type=%s",
                        self.bank.label, type(exc).__name__,
                    )
                    raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE") from exc
            # A display still stopping holds its memory: it counts until its processes are gone.
            if sum(1 for a in self.items.values() if a.occupies_slot) >= MAX_LIVE_ATTEMPTS:
                raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE")
            attempt = Attempt(uuid.uuid4().hex, profile_key)
            try:
                extra = {"accessible": True} if accessible else {}
                attempt.display = await self.launcher(
                    self.profile_dir(profile_key), width, height, attempt.process_id[:12], **extra,
                )
            except Exception as exc:
                self.log.warning("%s remote browser did not start error_type=%s", self.bank.label, type(exc).__name__)
                raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE") from exc
            self.items[attempt.process_id] = attempt
            attempt.task = asyncio.create_task(self._watch(attempt))
            if companion is not None:
                attempt.companion = asyncio.create_task(companion(attempt))
        self.log.info("%s remote %s started attempt=%s", self.bank.label, kind, attempt.process_id[:8])
        return attempt

    async def _end(
        self, attempt: Attempt, status: str, error_code: str | None = None, *,
        cleanup_profile: bool = True,
    ) -> None:
        """Marks the attempt over, then stops its processes. The status is set first: nothing reads a dying display as live."""
        if not attempt.live:
            return
        attempt.status = status
        attempt.error_code = error_code
        attempt.finished = _clock()
        current = asyncio.current_task()
        for task in (attempt.task, attempt.companion):
            if task is not None and task is not current:
                task.cancel()
        if attempt.display is not None:
            if attempt.stopping is None:
                attempt.stopping = asyncio.ensure_future(attempt.display.stop())
            await asyncio.shield(attempt.stopping)
        if cleanup_profile and self.bank.discard_profile:
            await self._discard_profile(attempt.profile_key)
        self.log.info("%s remote login ended attempt=%s status=%s", self.bank.label, attempt.process_id[:8], status)

    async def cancel(self, process_id: str) -> bool:
        attempt = self.items.get(process_id)
        if attempt is None or not attempt.live:
            return False
        await self._end(attempt, CANCELLED)
        return True

    async def status(self, process_id: str) -> dict[str, Any] | None:
        attempt = self.items.get(process_id)
        if attempt is None:
            return None
        if attempt.expired:
            await self._end(attempt, FAILED, "AUTH_ATTEMPT_EXPIRED")
        body: dict[str, Any] = {"status": attempt.status}
        if attempt.status == DONE and attempt.result:
            # Delivered once: the result does not stay in memory after the backend has it.
            body.update(attempt.result)
            del self.items[process_id]
        elif attempt.status == FAILED:
            body["errorCode"] = attempt.error_code
        return body

    def _delete_profile_dir(self, profile_key: str) -> None:
        try:
            shutil.rmtree(self.profile_dir(profile_key))
        except FileNotFoundError:
            pass

    async def _discard_profile(self, profile_key: str, *, permit: Attempt | None = None) -> None:
        """Deletes the profile under its lock unless another attempt still occupies it."""
        # `_start_lock` too: a start in flight would otherwise launch a Firefox into the directory being removed.
        async with self._start_lock, self._profile_lock(profile_key):
            await self._settle(profile_key)
            if any(
                a is not permit and a.profile_key == profile_key and a.occupies_slot
                for a in self.items.values()
            ):
                return
            try:
                self._delete_profile_dir(profile_key)
            except (OSError, ValueError) as exc:
                self.log.warning(
                    "%s profile cleanup failed error_type=%s",
                    self.bank.label, type(exc).__name__,
                )

    async def forget(self, profile_key: str) -> None:
        """Ends the profile's attempt, waits for its Firefox to be gone, then deletes the directory.

        An error other than "already absent" is raised (HTTP 500): the caller must know a live
        session's cookies may still be on the volume.
        """
        path = self.profile_dir(profile_key)
        # `_start_lock` too: a start in flight would otherwise launch a Firefox into the directory being removed.
        async with self._start_lock, self._profile_lock(profile_key):
            for attempt in self._live_for(profile_key):
                await self._end(attempt, CANCELLED, cleanup_profile=False)
            await self._settle(profile_key)
            try:
                shutil.rmtree(path)
            except FileNotFoundError:
                pass

    def _stray_profiles(self, keep: set[str]) -> list[str]:
        """Keys of the profile directories under the root that are not in `keep`.

        Only real directories whose name is a valid profile key: a symlink, a file or a
        foreign name is never ours to delete.
        """
        try:
            entries = list(os.scandir(os.path.realpath(self.profiles_root())))
        except FileNotFoundError:
            return []
        return sorted(
            e.name for e in entries
            if e.name not in keep and PROFILE_KEY_RE.fullmatch(e.name)
            and not e.is_symlink() and e.is_dir(follow_symlinks=False)
        )

    @staticmethod
    def _recently_touched(path: str) -> bool:
        """True when the directory or one of its direct entries changed within an attempt's lifetime.

        A login can be running (or just done) for a member whose session row the backend has not
        written yet, in a profile this process no longer tracks (a restart in between).
        """
        threshold = time.time() - ATTEMPT_TTL_SECONDS
        try:
            newest = os.lstat(path).st_mtime
            with os.scandir(path) as entries:
                for entry in entries:
                    newest = max(newest, entry.stat(follow_symlinks=False).st_mtime)
        except FileNotFoundError:
            return False
        return newest >= threshold

    async def reconcile(self, keep: list[str]) -> int:
        """Deletes every profile directory whose key is not in `keep`; returns how many went.

        Idempotent, so the backend can call it as often as it likes: it retries the deletions
        `forget` could not make. A profile is left for the next call while it is busy (a live
        attempt, a start or stop in flight) or was touched within the attempt TTL. A directory
        that cannot be deleted is logged (no path, no name) and does not stop the others.
        """
        wanted = set(keep)
        deleted = 0
        for key in await asyncio.to_thread(self._stray_profiles, wanted):
            lock = self._profile_lock(key)
            if self._start_lock.locked() or lock.locked():
                continue
            async with self._start_lock, lock:
                if any(a.profile_key == key and a.occupies_slot for a in self.items.values()):
                    continue
                try:
                    path = self.profile_dir(key)
                    if os.path.islink(path) or await asyncio.to_thread(self._recently_touched, path):
                        continue
                    shutil.rmtree(path)
                    deleted += 1
                except FileNotFoundError:
                    pass
                except (OSError, ValueError) as exc:
                    self.log.warning(
                        "%s profile reconcile could not delete one profile error_type=%s",
                        self.bank.label, type(exc).__name__,
                    )
        if deleted:
            self.log.info("%s profile reconcile deleted=%d", self.bank.label, deleted)
        return deleted

    # ── background ──────────────────────────────────────────────────────

    async def sweeper(self) -> None:
        while True:
            await asyncio.sleep(SWEEP_SECONDS)
            try:
                await self.expire()
            except Exception as exc:
                self.log.warning("%s remote sweep failed error_type=%s", self.bank.label, type(exc).__name__)

    async def expire(self) -> None:
        now = _clock()
        for attempt in list(self.items.values()):
            if attempt.expired:
                await self._end(attempt, FAILED, "AUTH_ATTEMPT_EXPIRED")
            elif attempt.finished is not None and now - attempt.finished >= FINISHED_RETENTION_SECONDS:
                self.items.pop(attempt.process_id, None)

    async def close_all(self) -> None:
        for attempt in list(self.items.values()):
            await self._end(attempt, CANCELLED)
        self.items.clear()

    # ── login detection ─────────────────────────────────────────────────

    async def _watch(self, attempt: Attempt) -> None:
        next_fetch = 0.0
        profile_dir = self.profile_dir(attempt.profile_key)
        try:
            while attempt.live:
                if attempt.expired:
                    await self._end(attempt, FAILED, "AUTH_ATTEMPT_EXPIRED")
                    return
                if not attempt.display.alive():
                    await self._end(attempt, FAILED, "UPSTREAM_UNAVAILABLE")
                    return
                url = await asyncio.to_thread(self._current_url, profile_dir, attempt.started_at - 1)
                if self.bank.is_signed_in(url) and _clock() >= next_fetch:
                    attempt.status = FETCHING
                    # From here to the end of `complete` the TTL must not end the attempt.
                    attempt.completing = True
                    try:
                        async with asyncio.timeout(COMPLETE_TIMEOUT_SECONDS) as deadline:
                            cookies = await asyncio.to_thread(self.bank.cookies, profile_dir)
                            outcome = await self.bank.complete(attempt, cookies)
                    except TimeoutError:
                        # A timeout of the hook's own is the hook failing, not the bound: INTERNAL_ERROR below.
                        if not deadline.expired():
                            raise
                        self.log.warning("%s remote login cookie read or hook timed out attempt=%s", self.bank.label, attempt.process_id[:8])
                        outcome = Failed("AUTH_ATTEMPT_EXPIRED")
                    finally:
                        attempt.completing = False
                    if isinstance(outcome, Failed):
                        await self._end(attempt, FAILED, outcome.error_code)
                        return
                    if isinstance(outcome, Done):
                        await self._finish(attempt, outcome)
                        return
                    # Not fully signed in yet, or the bank is slow: look again shortly.
                    if attempt.live:
                        attempt.status = WAITING_LOGIN
                    next_fetch = _clock() + FETCH_RETRY_SECONDS
                await asyncio.sleep(POLL_SECONDS)
        except asyncio.CancelledError:
            raise
        except Exception as exc:
            self.log.error("%s remote login watcher failed error_type=%s", self.bank.label, type(exc).__name__)
            await self._end(attempt, FAILED, "INTERNAL_ERROR")

    async def _finish(self, attempt: Attempt, outcome: Done) -> None:
        """Stops Firefox gracefully (the profile keeps its device cookies), then marks the attempt done."""
        if attempt.companion is not None:
            attempt.companion.cancel()
        if attempt.stopping is None:
            attempt.stopping = asyncio.ensure_future(attempt.display.stop())
        await asyncio.shield(attempt.stopping)
        if attempt.live and self.bank.discard_profile:
            await self._discard_profile(attempt.profile_key, permit=attempt)
        if attempt.live:
            attempt.result = outcome.result
            attempt.status = DONE
            attempt.finished = _clock()
            self.log.info("%s remote login ended attempt=%s status=%s", self.bank.label, attempt.process_id[:8], DONE)

    @staticmethod
    def _current_url(profile_dir: str, newer_than: float) -> str | None:
        stored = firefox_profile.read_session_store(profile_dir, newer_than)
        return firefox_profile.selected_tab_url(stored) if stored else None
