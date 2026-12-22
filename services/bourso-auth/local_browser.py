"""Local operator's BoursoBank login. Start explicitly in a visible console.

The HTTP interface can exchange a locally confirmed code and read accounts.
It cannot open, navigate, or interact with the browser. Closing the bank tab
invalidates the handle. Playwright is optional for the ordinary HTTP sidecar.
"""

import argparse
import asyncio
import json
import os
import re
import secrets
import socket
import sys
import time

import httpx
from fastapi import HTTPException
from picsou_sidecar.app import KEY_ENV, create_app
from pydantic import BaseModel, ConfigDict, Field, ValidationError
from starlette.middleware.trustedhost import TrustedHostMiddleware

from accounts_parser import AccountsFormatError


ORIGIN = "https://clients.boursobank.com"
HANDLE_PREFIX = "local-browser-v1:"
PAIR_TTL = 300
MAX_BYTES = 8_000_000
ACCOUNT = r"[a-f0-9]{32}"
MOVEMENTS = re.compile(rf"/compte/(?:cav|epargne(?:/[a-z0-9-]+){{0,3}})/{ACCOUNT}/mouvements")
POSITIONS = re.compile(rf"/compte/(?:assurance-vie|per)/{ACCOUNT}/positions")
TRADING = re.compile(rf"/services/api/v[0-9]+(?:\.[0-9]+)*/_user_/_[a-zA-Z0-9-]+_/trading/accounts/summary/{ACCOUNT}")


def allowed_read(request: httpx.Request) -> bool:
    url = request.url
    if (request.method != "GET" or url.scheme != "https" or url.port is not None
            or url.userinfo or url.fragment or b"%" in url.raw_path.split(b"?")[0]):
        return False
    query = dict(url.params)
    if len(query) != len(url.params.multi_items()):
        return False
    if url.host == "api.boursobank.com":
        return bool(TRADING.fullmatch(url.path)) and query == {
            "_host": "tradingboard.boursobank.com", "position": "ACCOUNTING", "responseFormat": "true",
        }
    if url.host != "clients.boursobank.com":
        return False
    if url.path == "/dashboard/liste-comptes":
        return query == {"rumroute": "dashboard.new_accounts", "_hinclude": "1"}
    if MOVEMENTS.fullmatch(url.path):
        return (
            set(query) == {"movementSearch[fromDate]", "movementSearch[toDate]", "movementSearch[advanced]"}
            and query["movementSearch[advanced]"] == "1"
            and all(re.fullmatch(r"[0-9]{2}/[0-9]{2}/[0-9]{4}", query[key])
                    for key in ("movementSearch[fromDate]", "movementSearch[toDate]"))
        ) or (set(query) == {"rumroute", "continuationToken"} and query["rumroute"] == "accounts.bank.movements"
              and 0 < len(query["continuationToken"]) <= 4096)
    return not query and (url.path == "/" or bool(POSITIONS.fullmatch(url.path))
                          or bool(re.fullmatch(rf"/compte/{ACCOUNT}/rib", url.path)))


# Runs only after the user confirms locally. The bank's own login document,
# cookies, request headers and security challenge are never returned. Even the
# dashboard home probe returns only the fields used by the account collector.
READ = r"""async ({url, headers, maxBytes, home, expected}) => {
    if (location.origin !== "https://clients.boursobank.com" ||
        /^\/(?:connexion|securisation|infos-profil)(?:\/|$)/.test(location.pathname))
        return {reauth: true};
    function configIn(doc) {
        if (!doc.querySelector('a[href="/se-deconnecter"]')) return null;
        for (const script of doc.scripts) {
            const source = script.textContent;
            if (!source.includes("BRS_CONFIG")) continue;
            const user = source.match(/"USER_HASH"\s*:\s*"([a-zA-Z0-9-]{1,128})"/);
            const api = source.match(/"API_URL"\s*:\s*("(?:\\.|[^"\\])*")/);
            if (user && api) return {user: user[1], api: JSON.parse(api[1])};
        }
        return null;
    }
    const visible = configIn(document);
    if (!visible || (expected && expected !== visible.user)) return {reauth: true};
    const response = await fetch(url, {method: "GET", headers, credentials: "include",
        redirect: "manual", cache: "no-store", signal: AbortSignal.timeout(25000)});
    if (response.type === "opaqueredirect" || response.status === 401 || response.status === 403)
        return {reauth: true};
    if (!response.ok || !response.body) return {status: response.status, body: ""};
    const reader = response.body.getReader(), decoder = new TextDecoder();
    let size = 0, text = "";
    while (true) {
        const {done, value} = await reader.read();
        if (done) break;
        size += value.byteLength;
        if (size > maxBytes) { await reader.cancel(); return {oversized: true}; }
        text += decoder.decode(value, {stream: true});
    }
    text += decoder.decode();
    if (home) {
        const fresh = configIn(new DOMParser().parseFromString(text, "text/html"));
        if (!fresh || fresh.user !== visible.user) return {reauth: true};
        return {home: true, api: fresh.api, user: fresh.user};
    }
    return {status: response.status, body: text};
}"""


def expired():
    # Never initiate a password retry after an interactive bank login expires.
    return HTTPException(status_code=428, detail="SESSION_EXPIRED")


class BrowserTransport(httpx.AsyncBaseTransport):
    def __init__(self, page, expected=None):
        self.page = page
        self.expected = expected

    def on_bank_page(self):
        if self.page.is_closed():
            return False
        url = httpx.URL(self.page.url)
        return (url.scheme == "https" and url.host == "clients.boursobank.com" and url.port is None
                and not url.userinfo and not re.match(r"^/(?:connexion|securisation|infos-profil)(?:/|$)", url.path))

    async def read(self, request):
        if not self.on_bank_page():
            raise expired()
        # The session lives entirely inside the browser's own origin. Never pass
        # cookies, Authorization, or other ambient headers from either HTTP client.
        headers = {key: request.headers[key] for key in ("accept", "x-requested-with") if key in request.headers}
        try:
            data = await self.page.evaluate(READ, {
                "url": str(request.url), "headers": headers, "home": request.url.path == "/", "maxBytes": MAX_BYTES,
                "expected": self.expected,
            })
        except Exception:
            if self.page.is_closed():
                raise expired() from None
            raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from None
        if not self.on_bank_page() or data.get("reauth"):
            raise expired()
        if data.get("oversized"):
            raise AccountsFormatError("UPSTREAM_FORMAT_CHANGED", "Bank account response too large")
        return data

    async def identity(self):
        data = await self.read(httpx.Request("GET", ORIGIN + "/"))
        status = data.get("status", 200)
        if status == 429 or status >= 500:
            raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
        user = data.get("user")
        if (not data.get("home") or not isinstance(user, str) or not re.fullmatch(r"[a-zA-Z0-9-]{1,128}", user)
                or (self.expected is not None and self.expected != user)):
            raise expired()
        api = data.get("api")
        if not isinstance(api, str) or not re.fullmatch(r"https://api\.boursobank\.com/services/api/v\d+(?:\.\d+)*/?", api):
            raise AccountsFormatError("UPSTREAM_FORMAT_CHANGED", "Unknown trading service")
        return api, user

    async def handle_async_request(self, request: httpx.Request) -> httpx.Response:
        if not allowed_read(request):
            raise AccountsFormatError("UPSTREAM_FORMAT_CHANGED", "Unrecognized browser account read")
        if request.url.path == "/":
            api, user = await self.identity()
            config = json.dumps({"API_URL": api, "USER_HASH": user})
            return httpx.Response(200, text=f'<a href="/se-deconnecter"></a><script>{config}</script>')
        data = await self.read(request)
        return httpx.Response(data["status"], text=data["body"])


class BrowserSession:
    def __init__(self, page):
        self.page = page
        self.code = None
        self.deadline = 0.0
        self.handle = None
        self.user = None
        self.read_lock = asyncio.Lock()

    async def confirm(self):
        """The local operator authorizes this specific signed-in customer."""
        async with self.read_lock:
            self.code = self.handle = self.user = None
            _, self.user = await BrowserTransport(self.page).identity()
            self.code = secrets.token_hex(10).upper()
            self.deadline = time.monotonic() + PAIR_TTL
            return self.code

    def pair(self, code):
        if self.page.is_closed() or (self.code is None and self.handle is None):
            raise HTTPException(status_code=409, detail="ACTION_REQUIRED")
        if (self.code is None or time.monotonic() >= self.deadline
                or not secrets.compare_digest(self.code.encode("ascii"), code.encode("utf-8"))):
            raise HTTPException(status_code=401, detail="INVALID_CREDENTIALS")
        self.code = None
        self.handle = HANDLE_PREFIX + secrets.token_urlsafe(32)
        return self.handle

    def check(self, handle):
        if self.page.is_closed() or not self.handle or not secrets.compare_digest(
            self.handle.encode("ascii"), handle.encode("utf-8")
        ):
            raise expired()

    async def collect(self, handle, collector):
        self.check(handle)
        async with self.read_lock:
            self.check(handle)
            skipped = []
            transport = BrowserTransport(self.page, self.user)
            try:
                async with httpx.AsyncClient(base_url=ORIGIN, transport=transport) as client:
                    # _collect_accounts starts with a fresh authenticated home read.
                    accounts = await collector(client, skipped=skipped)
                    await transport.identity()
            except HTTPException as error:
                if error.status_code == 428:
                    self.code = self.handle = self.user = None
                raise
            self.check(handle)
            return {"accounts": accounts, "skipped": skipped}


class PairRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")
    pairingCode: str = Field(min_length=1, max_length=128)


def companion_app(session):
    import main

    app = create_app(validation_detail="INVALID_DATA", docs_url=None, redoc_url=None, openapi_url=None)
    app.add_middleware(TrustedHostMiddleware, allowed_hosts=["127.0.0.1"])

    @app.post("/browser-pair")
    async def pair(req: PairRequest):
        return {"sessionState": session.pair(req.pairingCode)}

    @app.post("/accounts", response_model=main.AccountsResponse)
    async def accounts(req: main.AccountsRequest):
        try:
            return main.AccountsResponse(**await session.collect(req.sessionState, main._collect_accounts))
        except AccountsFormatError as exc:
            raise HTTPException(status_code=502, detail=exc.code) from None
        except ValidationError:
            raise HTTPException(status_code=502, detail="INVALID_DATA") from None
        except HTTPException:
            raise
        except Exception:
            raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from None

    return app


def browser_env():
    keys = {"PATH", "PATHEXT", "SYSTEMROOT", "WINDIR", "TEMP", "TMP", "USERPROFILE", "APPDATA",
            "LOCALAPPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMDATA", "SYSTEMDRIVE",
            "HOMEDRIVE", "HOMEPATH", "COMSPEC", "USERNAME", "USERDOMAIN", "SESSIONNAME"}
    return {key: value for key, value in os.environ.items() if key.upper() in keys}


async def run(port, channel):
    from playwright.async_api import async_playwright
    import uvicorn

    if not sys.stdin.isatty() or not sys.stdout.isatty():
        raise RuntimeError("Une console interactive est nécessaire pour confirmer l’appairage.")
    key = os.environ.get("BOURSO_LOCAL_BROWSER_KEY", "").strip()
    if not key:
        raise RuntimeError("Configurez BOURSO_LOCAL_BROWSER_KEY pour partager la clé avec Picsou.")
    # This process hosts only the dedicated local companion app.
    os.environ[KEY_ENV] = key
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", port))
        sock.listen()
        async with async_playwright() as playwright:
            # Playwright launches a fresh browser via a private pipe. No debug
            # port, persistent profile, storage_state, tracing, or screen capture.
            browser = await playwright.chromium.launch(channel=channel, headless=False, chromium_sandbox=True,
                                                       env=browser_env())
            try:
                context = await browser.new_context(accept_downloads=False)
                page = await context.new_page()
                session = BrowserSession(page)
                app = companion_app(session)
                await page.goto(ORIGIN + "/connexion/", wait_until="commit")
                config = uvicorn.Config(app, host="127.0.0.1", port=port, access_log=False,
                                        log_level="warning", proxy_headers=False)
                server = uvicorn.Server(config)
                serving = asyncio.create_task(server.serve(sockets=[sock]))
                try:
                    await console_session(session, serving)
                finally:
                    server.should_exit = True
                    await serving
            finally:
                await browser.close()


async def console_session(session, serving):
    # A daemon stdin reader lets closing the browser or stopping the local
    # server end the process even if the operator never presses Enter.
    import threading

    loop = asyncio.get_running_loop()
    entered = asyncio.Queue()

    def read_console():
        for line in sys.stdin:
            if line.strip():
                continue
            if loop.is_closed():
                return
            loop.call_soon_threadsafe(entered.put_nowait, True)

    print("Connectez-vous dans la fenêtre BoursoBank. Sur son tableau de bord, revenez ici "
          "et appuyez sur Entrée pour autoriser Picsou à lire vos comptes.", flush=True)
    threading.Thread(target=read_console, daemon=True).start()
    while not serving.done() and not session.page.is_closed():
        try:
            await asyncio.wait_for(entered.get(), timeout=0.5)
        except TimeoutError:
            continue
        if session.page.is_closed():
            break
        try:
            code = await session.confirm()
        except (HTTPException, AccountsFormatError):
            print("Terminez la connexion sur le site BoursoBank et affichez le tableau de bord, "
                  "puis appuyez sur Entrée.", flush=True)
            continue
        print("Code Picsou (5 min) : " + code +
              "\nCollez-le dans Picsou. Gardez cette fenêtre et l’onglet bancaire ouverts. "
              "Appuyez de nouveau sur Entrée pour révoquer cet appairage et obtenir un autre code.", flush=True)
    if session.page.is_closed() and not serving.done():
        print("La fenêtre BoursoBank est fermée. Relancez le compagnon pour appairer une nouvelle session.", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=57154)
    parser.add_argument("--channel", choices=("msedge", "chrome"), default="msedge")
    args = parser.parse_args()
    try:
        asyncio.run(run(args.port, args.channel))
    except KeyboardInterrupt:
        pass
    except Exception:
        # Launch errors from the browser driver can contain local paths and the
        # navigation URL. Keep the console diagnostic fixed.
        sys.exit("Démarrage impossible. Vérifiez le port, la clé partagée, le navigateur, "
                 "les dépendances Python et l’ouverture dans une console interactive.")
