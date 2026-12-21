"""Remote-browser login: the card member drives a Firefox through VNC (`/remote/*`).

The backend starts an attempt, relays the VNC view to the member's browser
(`/remote/view/{processId}`) and polls `/remote/status/{processId}` like it
polls the Desktop WebView bridge, with the same JSON shapes. For a member
login the sidecar types nothing: it only watches the profile's files (see
firefox_profile.py) and, once the dashboard is open, replays the cookies over
plain HTTP to prove the session and hand it back.

`/remote/relogin` is the one exception, opted into by the member: the backend
sends the stored login and password and relogin.py types them over the VNC
protocol into the same Firefox. Outcomes still go through this module's watcher.

Cookie values, URLs' query strings, payloads and credentials are never logged.
"""

import asyncio
import logging
import os
import re
import shutil
import time
import unicodedata
import uuid
from typing import Annotated, Any, Awaitable, Callable

import anyio
import httpx
from fastapi import APIRouter, HTTPException, Response, WebSocket, WebSocketDisconnect
from picsou_sidecar import KEY_HEADER, key_matches
from pydantic import BaseModel, ConfigDict, Field, field_validator

import display
import firefox_profile
import a11y
import relogin
import rfb
import session

log = logging.getLogger("amex-auth")

PROFILE_KEY_PATTERN = r"^[a-z0-9-]{1,64}$"
PROFILE_KEY_RE = re.compile(PROFILE_KEY_PATTERN)
DEFAULT_VIEWPORT = (412, 860)
# A desktop-sized page: the login form is laid out as on a computer, no one watches it.
RELOGIN_VIEWPORT = (1280, 900)
WIDTH_RANGE = (320, 1920)
HEIGHT_RANGE = (480, 1200)

ATTEMPT_TTL_SECONDS = 600
# A finished attempt stays readable (a poll that lost the race with the end) this long.
FINISHED_RETENTION_SECONDS = 600
POLL_SECONDS = 1.0
# Between two member-API calls while the dashboard is open but AMEX still answers 401/403.
FETCH_RETRY_SECONDS = 3.0
SWEEP_SECONDS = 30
# One at a time: an Xvnc plus a Firefox is about 500 MB and the container is limited to 1g (Compose) / 1Gi (Helm).
MAX_LIVE_ATTEMPTS = 1
PROXY_CHUNK_BYTES = 65536
WS_POLICY_VIOLATION = 1008

WAITING_LOGIN, FETCHING, DONE, FAILED, CANCELLED = "WAITING_LOGIN", "FETCHING", "DONE", "FAILED", "CANCELLED"
LIVE_STATUSES = (WAITING_LOGIN, FETCHING)

_clock = time.monotonic


def profiles_root() -> str:
    return os.environ.get("AMEX_PROFILES_DIR", "/data/profiles")


def clamp_viewport(width: int | None, height: int | None) -> tuple[int, int]:
    width = DEFAULT_VIEWPORT[0] if width is None else width
    height = DEFAULT_VIEWPORT[1] if height is None else height
    return (
        min(max(width, WIDTH_RANGE[0]), WIDTH_RANGE[1]),
        min(max(height, HEIGHT_RANGE[0]), HEIGHT_RANGE[1]),
    )


class Viewport(BaseModel):
    model_config = ConfigDict(extra="forbid")

    width: int | None = None
    height: int | None = None


class StartRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    profileKey: str = Field(pattern=PROFILE_KEY_PATTERN)
    viewport: Viewport | None = None


class ReloginRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    profileKey: str = Field(pattern=PROFILE_KEY_PATTERN)
    login: str = Field(min_length=1, max_length=100)
    password: str = Field(min_length=1, max_length=200)

    @field_validator("login", "password")
    @classmethod
    def _typeable(cls, value: str) -> str:
        # A tab, newline or other control character would be typed as a key press, not as text.
        if any(unicodedata.category(char) == "Cc" for char in value):
            raise ValueError("control character")
        return value


class ForgetRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    profileKey: str = Field(pattern=PROFILE_KEY_PATTERN)


class ReconcileRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    # Every profile the backend still has a session for. An empty list is valid: no member keeps one.
    keep: list[Annotated[str, Field(pattern=PROFILE_KEY_PATTERN)]] = Field(max_length=10_000)


class ReconcileResponse(BaseModel):
    deleted: int


class StartResponse(BaseModel):
    processId: str
    status: str


class StatusResponse(BaseModel):
    status: str
    sessionState: str | None = None
    errorCode: str | None = None


class CancelResponse(BaseModel):
    cancelled: bool


class Attempt:
    def __init__(self, process_id: str, profile_key: str) -> None:
        self.process_id = process_id
        self.profile_key = profile_key
        self.created = _clock()
        self.started_at = time.time()
        self.finished: float | None = None
        self.status = WAITING_LOGIN
        self.session_state: str | None = None
        self.error_code: str | None = None
        self.display: Any = None
        self.task: asyncio.Task | None = None
        # The shielded `display.stop()` of an ended attempt: the profile is free once it is done.
        self.stopping: asyncio.Future | None = None
        # The one websocket showing this attempt: a newer viewer replaces it.
        self.viewer: WebSocket | None = None
        # The relogin typist, for relogin attempts only. It never holds the credentials.
        self.filler: asyncio.Task | None = None

    @property
    def live(self) -> bool:
        return self.status in LIVE_STATUSES

    @property
    def expired(self) -> bool:
        """Past the TTL while still waiting. Once Firefox is stopping, the session is validated: never discarded."""
        return self.live and self.stopping is None and _clock() - self.created >= ATTEMPT_TTL_SECONDS


# (profile_dir, width, height, attempt_id) and, for a relogin, `accessible=True`.
Launcher = Callable[..., Awaitable[Any]]


class Attempts:
    """The live and recently finished login attempts. It is the app's `background`: sweeper and close_all."""

    def __init__(self) -> None:
        self.items: dict[str, Attempt] = {}
        self.launcher: Launcher = display.launch_display
        # Tests replace it; None is the real network.
        self.transport: httpx.AsyncBaseTransport | None = None
        # Relogin collaborators, replaced by tests: the accessibility reader and the RFB connection.
        self.scan = a11y.scan
        self.connect = rfb.connect
        self._start_lock = asyncio.Lock()
        # start, cancel and forget of one profile never overlap: Firefox flushes cookies.sqlite on its way out.
        self._profile_locks: dict[str, asyncio.Lock] = {}

    # ── lifecycle ───────────────────────────────────────────────────────

    def profile_dir(self, profile_key: str) -> str:
        # The request models already check the pattern; this is the last stop before a path
        # that `forget` deletes, so it checks again and confirms the result stays under the root.
        if not PROFILE_KEY_RE.fullmatch(profile_key):
            raise ValueError("invalid profile key")
        root = os.path.realpath(profiles_root())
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
        self, profile_key: str, width: int, height: int, credentials: tuple[str, str] | None = None,
    ) -> Attempt:
        """Starts an attempt. With `credentials` (login, password) it is a relogin: an accessible display and a typist."""
        # One start at a time: the cap and the one-attempt-per-profile rule would race otherwise.
        async with self._start_lock, self._profile_lock(profile_key):
            live = self._live_for(profile_key)
            if credentials is not None and any(a.filler is None for a in live):
                # The member is signing in by hand: that attempt wins, the relogin does not start.
                raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE")
            for previous in live:
                await self._end(previous, CANCELLED)
            await self._settle(profile_key)
            if sum(1 for a in self.items.values() if a.live) >= MAX_LIVE_ATTEMPTS:
                raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE")
            attempt = Attempt(uuid.uuid4().hex, profile_key)
            try:
                extra = {"accessible": True} if credentials is not None else {}
                attempt.display = await self.launcher(
                    self.profile_dir(profile_key), width, height, attempt.process_id[:12], **extra,
                )
            except Exception as exc:
                log.warning("AMEX remote browser did not start error_type=%s", type(exc).__name__)
                raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE") from exc
            self.items[attempt.process_id] = attempt
            attempt.task = asyncio.create_task(self._watch(attempt))
            if credentials is not None:
                attempt.filler = asyncio.create_task(self._fill(attempt, *credentials))
        log.info(
            "AMEX remote %s started attempt=%s",
            "relogin" if credentials is not None else "login", attempt.process_id[:8],
        )
        return attempt

    async def _end(self, attempt: Attempt, status: str, error_code: str | None = None) -> None:
        """Marks the attempt over, then stops its processes. The status is set first: nothing reads a dying display as live."""
        if not attempt.live:
            return
        attempt.status = status
        attempt.error_code = error_code
        attempt.finished = _clock()
        current = asyncio.current_task()
        for task in (attempt.task, attempt.filler):
            if task is not None and task is not current:
                task.cancel()
        if attempt.display is not None:
            if attempt.stopping is None:
                attempt.stopping = asyncio.ensure_future(attempt.display.stop())
            await asyncio.shield(attempt.stopping)
        log.info("AMEX remote login ended attempt=%s status=%s", attempt.process_id[:8], status)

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
        if attempt.status == DONE and attempt.session_state is not None:
            # Delivered once: the cookies do not stay in memory after the backend has them.
            body["sessionState"] = attempt.session_state
            del self.items[process_id]
        elif attempt.status == FAILED:
            body["errorCode"] = attempt.error_code
        return body

    async def forget(self, profile_key: str) -> None:
        """Ends the profile's attempt, waits for its Firefox to be gone, then deletes the directory.

        An error other than "already absent" is raised (HTTP 500): the caller must know a live
        session's cookies may still be on the volume.
        """
        path = self.profile_dir(profile_key)
        # `_start_lock` too: a start in flight would otherwise launch a Firefox into the directory being removed.
        async with self._start_lock, self._profile_lock(profile_key):
            for attempt in self._live_for(profile_key):
                await self._end(attempt, CANCELLED)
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
            entries = list(os.scandir(os.path.realpath(profiles_root())))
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
                if any(a.profile_key == key and (a.live or a.stopping is not None and not a.stopping.done())
                       for a in self.items.values()):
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
                    log.warning("AMEX profile reconcile could not delete one profile error_type=%s", type(exc).__name__)
        if deleted:
            log.info("AMEX profile reconcile deleted=%d", deleted)
        return deleted

    # ── background ──────────────────────────────────────────────────────

    async def sweeper(self) -> None:
        while True:
            await asyncio.sleep(SWEEP_SECONDS)
            try:
                await self.expire()
            except Exception as exc:
                log.warning("AMEX remote sweep failed error_type=%s", type(exc).__name__)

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
                if firefox_profile.is_dashboard_url(url) and _clock() >= next_fetch:
                    attempt.status = FETCHING
                    state = await self._session_state(profile_dir)
                    if state is None:
                        # Not fully logged in yet, or AMEX is slow: look again shortly.
                        if attempt.live:
                            attempt.status = WAITING_LOGIN
                        next_fetch = _clock() + FETCH_RETRY_SECONDS
                    else:
                        # Firefox stops first, gracefully, so the profile keeps the trusted-device cookie.
                        if attempt.filler is not None:
                            attempt.filler.cancel()
                        if attempt.stopping is None:
                            attempt.stopping = asyncio.ensure_future(attempt.display.stop())
                        await asyncio.shield(attempt.stopping)
                        if attempt.live:
                            attempt.session_state = state
                            attempt.status = DONE
                            attempt.finished = _clock()
                            log.info("AMEX remote login ended attempt=%s status=%s", attempt.process_id[:8], DONE)
                        return
                await asyncio.sleep(POLL_SECONDS)
        except asyncio.CancelledError:
            raise
        except Exception as exc:
            log.error("AMEX remote login watcher failed error_type=%s", type(exc).__name__)
            await self._end(attempt, FAILED, "INTERNAL_ERROR")

    async def _fill(self, attempt: Attempt, login: str, password: str) -> None:
        async def end(status: str, error_code: str) -> None:
            await self._end(attempt, status, error_code)

        # A list the typist empties: this frame must not keep the password alive during the wait.
        held = [login, password]
        del login, password
        # The typist's part ends once the watcher reaches the dashboard (FETCHING) or stops Firefox:
        # a slow session read there must never let the outcome timeout fail a login that worked.
        def typing() -> bool:
            return attempt.status == WAITING_LOGIN and attempt.stopping is None

        await relogin.run(attempt.display, typing, end, self.scan, self.connect, held)

    @staticmethod
    def _current_url(profile_dir: str, newer_than: float) -> str | None:
        stored = firefox_profile.read_session_store(profile_dir, newer_than)
        return firefox_profile.selected_tab_url(stored) if stored else None

    async def _session_state(self, profile_dir: str) -> str | None:
        """The sessionState when AMEX's member API accepts the profile's cookies, else None."""
        cookies = await asyncio.to_thread(self._cookies, profile_dir)
        if not cookies:
            return None
        client = session.new_client(cookies, session.account_token_from_cookies(cookies), self.transport)
        try:
            response = await client.get(session.MEMBER_PATH)
            if response.status_code != 200:
                log.info("AMEX remote login member check status=%s", response.status_code)
                return None
            token = session.account_token_from_member_payload(response.json())
        except (httpx.HTTPError, ValueError) as exc:
            log.info("AMEX remote login member check failed error_type=%s", type(exc).__name__)
            return None
        finally:
            await client.aclose()
        token = token or session.account_token_from_cookies(cookies)
        if not token:
            return None
        return session.serialize_cookies(cookies, token)

    @staticmethod
    def _cookies(profile_dir: str) -> list[dict[str, Any]]:
        stored = firefox_profile.read_session_store(profile_dir)
        return firefox_profile.merge_amex_cookies(
            firefox_profile.sqlite_cookies(profile_dir),
            firefox_profile.session_store_cookies(stored) if stored else [],
        )


attempts = Attempts()
router = APIRouter(prefix="/remote")


@router.post("/start", response_model=StartResponse)
async def start(req: StartRequest) -> StartResponse:
    viewport = req.viewport or Viewport()
    width, height = clamp_viewport(viewport.width, viewport.height)
    attempt = await attempts.start(req.profileKey, width, height)
    return StartResponse(processId=attempt.process_id, status=attempt.status)


@router.post("/relogin", response_model=StartResponse)
async def relogin_start(req: ReloginRequest) -> StartResponse:
    attempt = await attempts.start(req.profileKey, *RELOGIN_VIEWPORT, (req.login, req.password))
    return StartResponse(processId=attempt.process_id, status=attempt.status)


@router.get("/status/{process_id}", response_model=StatusResponse, response_model_exclude_none=True)
async def status(process_id: str) -> dict[str, Any]:
    body = await attempts.status(process_id)
    if body is None:
        raise HTTPException(status_code=404, detail="NOT_FOUND")
    return body


@router.post("/cancel/{process_id}", response_model=CancelResponse)
async def cancel(process_id: str) -> CancelResponse:
    return CancelResponse(cancelled=await attempts.cancel(process_id))


@router.post("/forget", status_code=204)
async def forget(req: ForgetRequest) -> Response:
    await attempts.forget(req.profileKey)
    return Response(status_code=204)


@router.post("/reconcile", response_model=ReconcileResponse)
async def reconcile(req: ReconcileRequest) -> ReconcileResponse:
    return ReconcileResponse(deleted=await attempts.reconcile(req.keep))


async def _pump_to_vnc(websocket: WebSocket, writer: asyncio.StreamWriter) -> None:
    while True:
        message = await websocket.receive()
        if message["type"] == "websocket.disconnect":
            return
        data = message.get("bytes")
        if data is None and message.get("text") is not None:
            data = message["text"].encode()
        if data:
            writer.write(data)
            await writer.drain()


async def _pump_from_vnc(websocket: WebSocket, reader: asyncio.StreamReader) -> None:
    while True:
        data = await reader.read(PROXY_CHUNK_BYTES)
        if not data:
            return
        await websocket.send_bytes(data)


@router.websocket("/view/{process_id}")
async def view(websocket: WebSocket, process_id: str) -> None:
    # The `http` middleware that checks the key never runs for a websocket scope.
    if not key_matches(websocket.headers.get(KEY_HEADER, "")):
        await websocket.close(code=WS_POLICY_VIOLATION)
        return
    attempt = attempts.items.get(process_id)
    # A relogin is never shown: the backend refuses it too, this holds even if that check slips.
    if (attempt is None or not attempt.live or attempt.filler is not None
            or attempt.display is None or not attempt.display.alive()):
        await websocket.close(code=WS_POLICY_VIOLATION)
        return
    try:
        reader, writer = await asyncio.open_unix_connection(attempt.display.socket_path)
    except OSError:
        await websocket.close(code=WS_POLICY_VIOLATION)
        return
    offered = websocket.scope.get("subprotocols", [])
    await websocket.accept(subprotocol="binary" if "binary" in offered else None)
    # One viewer per attempt: a reconnect (or a second tab) replaces the previous socket.
    previous, attempt.viewer = attempt.viewer, websocket
    if previous is not None:
        try:
            await previous.close(code=WS_POLICY_VIOLATION)
        except (RuntimeError, WebSocketDisconnect):
            pass
    # An anyio task group, not bare asyncio tasks: Starlette cancels the session
    # through an anyio cancel scope, which must reach both pumps.
    try:
        async with anyio.create_task_group() as pumps:

            async def run(pump, *args) -> None:
                try:
                    await pump(*args)
                except (RuntimeError, WebSocketDisconnect, ConnectionError, OSError):
                    # A viewer that left, one a newer viewer replaced (Starlette raises RuntimeError on a
                    # closed socket), or a VNC socket that closed: the end of the relay, not an error.
                    pass
                pumps.cancel_scope.cancel()

            pumps.start_soon(run, _pump_to_vnc, websocket, writer)
            pumps.start_soon(run, _pump_from_vnc, websocket, reader)
    finally:
        if attempt.viewer is websocket:
            attempt.viewer = None
        writer.close()
        with anyio.CancelScope(shield=True):
            try:
                await websocket.close()
            except (RuntimeError, WebSocketDisconnect):
                pass
