"""A minimal RFB (VNC) client that only sends input: key and pointer events.

Xvnc turns these into real X events, so Firefox sees them as trusted input
(`isTrusted: true`), exactly like a person on the VNC view. Nothing here reads
the screen: field positions come from the accessibility tree (a11y.py).

The text typed is never logged and never kept: `type_text` walks the string once.
"""

import asyncio
import random
import struct
from typing import Awaitable, Callable

KEY_EVENT, POINTER_EVENT = 4, 5
KEY_SHIFT, KEY_CTRL, KEY_TAB, KEY_ENTER = 0xFFE1, 0xFFE3, 0xFF09, 0xFF0D
BUTTON_LEFT = 1
HANDSHAKE_SECONDS = 10.0
SECURITY_NONE = 1
# Characters a US layout reaches with Shift held.
SHIFTED = frozenset('~!@#$%^&*()_+{}|:"<>?ABCDEFGHIJKLMNOPQRSTUVWXYZ')

Sleep = Callable[[float], Awaitable[None]]


class RfbError(Exception):
    pass


def keysym(char: str) -> int:
    """The X keysym of one character: Latin-1 is its code point, the rest the Unicode keysym range."""
    code = ord(char)
    if char == "\n":
        return KEY_ENTER
    if char == "\t":
        return KEY_TAB
    if code < 0x20 or 0x7F <= code < 0xA0:
        raise ValueError("unsupported control character")
    return code if code <= 0xFF else 0x01000000 + code


class RfbClient:
    def __init__(
        self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter, width: int, height: int,
        sleep: Sleep = asyncio.sleep, rng: random.Random | None = None,
    ) -> None:
        self._reader = reader
        self._writer = writer
        self.width = width
        self.height = height
        self._sleep = sleep
        self._rng = rng or random.Random()

    async def _send(self, data: bytes) -> None:
        self._writer.write(data)
        await self._writer.drain()

    async def key(self, symbol: int, down: bool) -> None:
        await self._send(struct.pack(">BBxxI", KEY_EVENT, 1 if down else 0, symbol))

    async def pointer(self, x: int, y: int, buttons: int = 0) -> None:
        x = min(max(x, 0), self.width - 1)
        y = min(max(y, 0), self.height - 1)
        await self._send(struct.pack(">BBHH", POINTER_EVENT, buttons, x, y))

    async def key_tap(self, symbol: int) -> None:
        await self.key(symbol, True)
        await self._sleep(0.04)
        await self.key(symbol, False)

    async def type_text(self, text: str) -> None:
        """Types `text` key by key, 90 to 130 ms apart, Shift held for what needs it."""
        for char in text:
            shift = char in SHIFTED
            symbol = keysym(char)
            if shift:
                await self.key(KEY_SHIFT, True)
            await self.key(symbol, True)
            await self._sleep(0.03)
            await self.key(symbol, False)
            if shift:
                await self.key(KEY_SHIFT, False)
            await self._sleep(self._rng.uniform(0.09, 0.13))

    async def select_all(self) -> None:
        await self.key(KEY_CTRL, True)
        await self.key_tap(ord("a"))
        await self.key(KEY_CTRL, False)

    async def click(self, x: int, y: int) -> None:
        """Moves the pointer to (x, y) in a few steps from a nearby point, then presses and releases button 1."""
        start_x = max(1, x - 80 + self._rng.randint(-20, 20))
        start_y = max(1, y - 40 + self._rng.randint(-10, 10))
        steps = 8
        for i in range(1, steps + 1):
            await self.pointer(start_x + (x - start_x) * i // steps, start_y + (y - start_y) * i // steps)
            await self._sleep(0.03)
        await self.pointer(x, y, BUTTON_LEFT)
        await self._sleep(0.07)
        await self.pointer(x, y, 0)

    async def close(self) -> None:
        self._writer.close()
        try:
            await self._writer.wait_closed()
        except OSError:
            pass


async def _handshake(reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> tuple[int, int]:
    await reader.readexactly(12)
    writer.write(b"RFB 003.008\n")
    count = (await reader.readexactly(1))[0]
    if count == 0:
        raise RfbError("server refused the connection")
    types = await reader.readexactly(count)
    if SECURITY_NONE not in types:
        raise RfbError("server requires authentication")
    writer.write(bytes([SECURITY_NONE]))
    if struct.unpack(">I", await reader.readexactly(4))[0] != 0:
        raise RfbError("security handshake failed")
    writer.write(b"\x01")  # ClientInit: shared, the member's own view stays connected
    init = await reader.readexactly(24)
    width, height = struct.unpack(">HH", init[:4])
    await reader.readexactly(struct.unpack(">I", init[20:24])[0])
    await writer.drain()
    return width, height


async def connect(path: str, sleep: Sleep = asyncio.sleep) -> RfbClient:
    reader, writer = await asyncio.open_unix_connection(path)
    try:
        width, height = await asyncio.wait_for(_handshake(reader, writer), HANDSHAKE_SECONDS)
    except BaseException:
        writer.close()
        raise
    return RfbClient(reader, writer, width, height, sleep)
