"""The `/remote/*` routes and the VNC websocket relay of the remote-browser login."""

import asyncio
from typing import Any

import anyio
from fastapi import APIRouter, HTTPException, Response, WebSocket, WebSocketDisconnect

from picsou_sidecar import KEY_HEADER, key_matches

from .attempts import Attempts
from .models import (
    CancelResponse, ForgetRequest, ReconcileRequest, ReconcileResponse, StartRequest, StartResponse,
    StatusResponse, Viewport, clamp_viewport,
)

PROXY_CHUNK_BYTES = 65536
WS_POLICY_VIOLATION = 1008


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


def make_router(attempts: Attempts) -> APIRouter:
    """`/remote/{start,status,cancel,forget,reconcile}` and the websocket `/remote/view`, bound to `attempts`.

    The caller may add its own routes to the returned router (AMEX adds `/relogin`).
    """
    router = APIRouter(prefix="/remote")

    @router.post("/start", response_model=StartResponse)
    async def start(req: StartRequest) -> StartResponse:
        viewport = req.viewport or Viewport()
        width, height = clamp_viewport(viewport.width, viewport.height)
        attempt = await attempts.start(req.profileKey, width, height)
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

    @router.websocket("/view/{process_id}")
    async def view(websocket: WebSocket, process_id: str) -> None:
        # The `http` middleware that checks the key never runs for a websocket scope.
        if not key_matches(websocket.headers.get(KEY_HEADER, "")):
            await websocket.close(code=WS_POLICY_VIOLATION)
            return
        attempt = attempts.items.get(process_id)
        # An attempt the sidecar drives (a relogin) is never shown: the backend refuses it too, this holds if that slips.
        if (attempt is None or not attempt.live or attempt.companion is not None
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

    return router
