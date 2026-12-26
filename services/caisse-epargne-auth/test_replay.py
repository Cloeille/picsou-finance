"""Offline tests for the Caisse d'Epargne session-replay transport.

Every HTTP exchange goes through `httpx.MockTransport`: no network, no real
credentials, no bank data. All values below are invented.
"""

import asyncio
import base64
import hashlib
import json
import logging
import unittest
import urllib.parse

import httpx

from bpce import replay
import main as ce_main

AUTHORIZE_HOST = "www.as-ext-bad-ce.caisse-epargne.fr"
AUTHN_HOST = "www.icgauth.caisse-epargne.fr"
AUTHN_URL = f"https://{AUTHN_HOST}/dacswebssoissuer/AuthnRequestServlet"
CONSUME_URL = f"https://{AUTHORIZE_HOST}/api/oauth/v2/consume"

# Invented marker values: each one must never surface in a log or an error body.
SECRET_COOKIE = "cookie-secret-AAAA"
SECRET_SAML_REQUEST = "saml-request-secret-BBBB"
SECRET_SAML_RESPONSE = "saml-response-secret-CCCC"
SECRET_CODE = "auth-code-secret-DDDD"
SECRET_TOKEN = "access-token-secret-EEEE"
SECRET_PARAM = "authorize-param-secret-FFFF"
ALL_SECRETS = (
    SECRET_COOKIE,
    SECRET_SAML_REQUEST,
    SECRET_SAML_RESPONSE,
    SECRET_CODE,
    SECRET_TOKEN,
    SECRET_PARAM,
)


def make_params() -> dict:
    return {
        "client_id": "test-client-id",
        "redirect_uri": "https://www.example-app.caisse-epargne.fr/callback",
        "scope": "openid test.read",
        "response_type": "code",
        "response_mode": "form_post",
        "login_hint": SECRET_PARAM,
        "code_challenge": "stale-challenge-from-login",
        "code_challenge_method": "S256",
        "nonce": "stale-nonce-from-login",
    }


def make_cookies() -> list[dict]:
    return [
        {"name": "SSO", "value": SECRET_COOKIE, "domain": ".caisse-epargne.fr", "path": "/"},
        {
            "name": "AUTHN",
            "value": SECRET_COOKIE,
            "domain": AUTHN_HOST,
            "path": "/dacswebssoissuer",
        },
    ]


def make_state(cookies=None, params=None) -> str:
    return json.dumps(
        {
            "cookies": make_cookies() if cookies is None else cookies,
            "authorizeParams": make_params() if params is None else params,
        }
    )


class AllowListTest(unittest.TestCase):
    def test_https_caisse_epargne_subdomains_are_allowed(self):
        for url in (
            f"https://{AUTHORIZE_HOST}/api/oauth/v2/authorize",
            AUTHN_URL,
            "https://WWW.ICGAUTH.CAISSE-EPARGNE.FR/x",
            "https://a.b.caisse-epargne.fr:443/x",
        ):
            with self.subTest(url=url):
                self.assertTrue(replay.is_allowed_url(ce_main.SITE, url))

    def test_everything_else_is_refused(self):
        for url in (
            "http://www.icgauth.caisse-epargne.fr/x",
            "https://evil.example.com/x",
            "https://caisse-epargne.fr/x",  # apex is not a *.caisse-epargne.fr host
            "https://caisse-epargne.fr.evil.com/x",
            "https://evilcaisse-epargne.fr/x",
            "https://www.caisse-epargne.fr@evil.com/x",
            "https://user@www.caisse-epargne.fr/x",
            "https://evil.com\\@www.caisse-epargne.fr/x",
            "https://evil.com/?h=www.caisse-epargne.fr",
            "https://www.caisse-epargne.fr:8443/x",
            "https://www.caisse-epargne.fr./x",
            "https://127.0.0.1/x",
            "//www.caisse-epargne.fr/x",
            "ftp://www.caisse-epargne.fr/x",
            "javascript:alert(1)",
            "",
            "/relative/path",
            None,
            42,
            {"a": 1},
        ):
            with self.subTest(url=url):
                self.assertFalse(replay.is_allowed_url(ce_main.SITE, url))


class SessionStateTest(unittest.TestCase):
    def test_valid_state_is_parsed(self):
        state = replay.parse_session_state(make_state())

        self.assertEqual(state.cookies, make_cookies())
        self.assertEqual(state.authorize_params, make_params())

    def test_malformed_states_are_refused_without_echoing_the_input(self):
        good = json.loads(make_state())
        bad_states = {
            "not json": "{" + SECRET_COOKIE,
            "not an object": json.dumps([SECRET_COOKIE]),
            "no cookies": json.dumps({"authorizeParams": make_params()}),
            "empty cookies": make_state(cookies=[]),
            "cookie not an object": make_state(cookies=[SECRET_COOKIE]),
            "cookie without name": make_state(cookies=[{"value": SECRET_COOKIE}]),
            "cookie value not a string": make_state(
                cookies=[{"name": "a", "value": 1, "domain": "x.caisse-epargne.fr", "path": "/"}]
            ),
            "no params": json.dumps({"cookies": good["cookies"]}),
            "empty params": make_state(params={}),
            "params not a dict": json.dumps(
                {"cookies": good["cookies"], "authorizeParams": [SECRET_PARAM]}
            ),
            "param value not a string": make_state(params={**make_params(), "scope": 3}),
            "no client_id": make_state(
                params={k: v for k, v in make_params().items() if k != "client_id"}
            ),
            "no redirect_uri": make_state(
                params={k: v for k, v in make_params().items() if k != "redirect_uri"}
            ),
        }
        for label, raw in bad_states.items():
            with self.subTest(label=label):
                with self.assertRaises(replay.InvalidSessionState) as ctx:
                    replay.parse_session_state(raw)
                for secret in ALL_SECRETS:
                    self.assertNotIn(secret, str(ctx.exception))

    def test_non_string_input_is_refused(self):
        for raw in (None, 12, b"{}"):
            with self.subTest(raw=raw):
                with self.assertRaises(replay.InvalidSessionState):
                    replay.parse_session_state(raw)


class CookieRoundTripTest(unittest.IsolatedAsyncioTestCase):
    async def test_cookies_are_only_sent_to_matching_hosts_and_paths(self):
        seen = {}

        def handler(request: httpx.Request) -> httpx.Response:
            seen[str(request.url)] = request.headers.get("cookie", "")
            return httpx.Response(200, json={})

        client = replay.new_client(transport=httpx.MockTransport(handler))
        try:
            replay.restore_cookies(client, make_cookies())
            await client.get(AUTHN_URL)
            await client.get(f"https://{AUTHORIZE_HOST}/x")
        finally:
            await client.aclose()

        self.assertIn("AUTHN=", seen[AUTHN_URL])
        self.assertIn("SSO=", seen[AUTHN_URL])
        self.assertNotIn("AUTHN=", seen[f"https://{AUTHORIZE_HOST}/x"])
        self.assertIn("SSO=", seen[f"https://{AUTHORIZE_HOST}/x"])

    async def test_client_has_finite_timeouts_and_no_redirect_following(self):
        client = replay.new_client()
        try:
            self.assertFalse(client.follow_redirects)
            for value in (
                client.timeout.connect,
                client.timeout.read,
                client.timeout.write,
                client.timeout.pool,
            ):
                self.assertIsNotNone(value)
                self.assertLessEqual(value, 60)
        finally:
            await client.aclose()


def form_of(request: httpx.Request) -> dict:
    return {k: v[0] for k, v in urllib.parse.parse_qs(request.content.decode()).items()}


class FakeBank:
    """A MockTransport handler that plays the observed chain and records calls."""

    def __init__(
        self,
        *,
        authn_status="AUTHENTICATION_SUCCESS",
        authn_body=None,
        authn_http=200,
        action=AUTHN_URL,
        consume_action=CONSUME_URL,
        expires_in=267,
        token_body=None,
        token_http=200,
        authorize_http=200,
        consume_http=200,
        consume_body=None,
        authorize_body=None,
        authn_redirect=None,
        transaction_body=None,
    ):
        self.requests: list[httpx.Request] = []
        self.authn_status = authn_status
        self.authn_body = authn_body
        self.authn_http = authn_http
        self.action = action
        self.consume_action = consume_action
        self.expires_in = expires_in
        self.token_body = token_body
        self.token_http = token_http
        self.authorize_http = authorize_http
        self.consume_http = consume_http
        self.consume_body = consume_body
        self.authorize_body = authorize_body
        # Observed live 2026-10-07: AuthnRequestServlet answers 303 to
        # /dacsrest/api/v1u0/transaction/<ctx>; the GET there carries the JSON.
        self.authn_redirect = authn_redirect
        self.transaction_body = transaction_body

    def _authn_json(self) -> dict:
        return {
            "id": "x",
            "locale": "fr",
            "response": {
                "status": self.authn_status,
                "saml2_post": {
                    "samlResponse": SECRET_SAML_RESPONSE,
                    "action": self.consume_action,
                    "method": "POST",
                },
            },
        }

    def transport(self) -> httpx.MockTransport:
        return httpx.MockTransport(self.handle)

    def paths(self) -> list[str]:
        return [request.url.path for request in self.requests]

    def handle(self, request: httpx.Request) -> httpx.Response:
        self.requests.append(request)
        path = request.url.path
        if path == "/api/oauth/v2/authorize":
            if self.authorize_body is not None:
                return httpx.Response(self.authorize_http, content=self.authorize_body)
            return httpx.Response(
                self.authorize_http,
                json={
                    "method": "POST",
                    "enctype": "application/x-www-form-urlencoded",
                    "action": self.action,
                    "parameters": {"SAMLRequest": SECRET_SAML_REQUEST},
                },
            )
        if path == "/dacswebssoissuer/AuthnRequestServlet":
            if self.authn_redirect is not None:
                return httpx.Response(303, headers={"Location": self.authn_redirect})
            if self.authn_body is not None:
                return httpx.Response(self.authn_http, content=self.authn_body)
            return httpx.Response(self.authn_http, json=self._authn_json())
        if path.startswith("/dacsrest/api/v1u0/transaction/"):
            if self.transaction_body is not None:
                return httpx.Response(200, json=self.transaction_body)
            return httpx.Response(200, json=self._authn_json())
        if path == "/api/oauth/v2/consume":
            if self.consume_body is not None:
                return httpx.Response(self.consume_http, content=self.consume_body)
            return httpx.Response(
                self.consume_http,
                json={"method": "POST", "parameters": {"code": SECRET_CODE, "idpid": "i"}},
            )
        if path == "/api/oauth/v2/token":
            if self.token_body is not None:
                return httpx.Response(self.token_http, content=self.token_body)
            return httpx.Response(
                self.token_http,
                json={
                    "access_token": SECRET_TOKEN,
                    "token_type": "Bearer",
                    "expires_in": self.expires_in,
                    "scope": "openid",
                    "id_token": "id-token-secret-GGGG",
                },
            )
        return httpx.Response(404)


IAG_HOST = "https://10000-auth-iag.caisse-epargne.fr"
IAG_CALLBACK = "https://www.as-ext-bad-ce.caisse-epargne.fr/api/oauth/v2/callback"
SECRET_JWE = "iag-request-secret-HHHH"
SECRET_IAG_CODE = "iag-code-secret-IIII"


class IagFakeBank(FakeBank):
    """The same bank for a customer of the `iag` provider: synthetic values, real shapes."""

    def __init__(self, *, authenticated=True, asks_session=True, callback=IAG_CALLBACK,
                 redirect="/authorize/callback?x=1", form=None, pending=None,
                 answer=None, answer_http=200, success_url=f"{IAG_HOST}/am/done?x=1", **kwargs):
        super().__init__(**kwargs)
        self.authenticated = authenticated
        self.asks_session = asks_session
        self.callback = callback
        self.redirect = redirect
        self.form = form
        self.pending = pending
        self.answer = answer
        self.answer_http = answer_http
        self.success_url = success_url

    def _form(self) -> httpx.Response:
        text = self.form if self.form is not None else (
            f'<form method="post" action="{self.callback}">'
            '<input type="hidden" name="iss" value="https://iag.test/am?a=1&amp;b=2"/>'
            f'<input type="hidden" name="code" value="{SECRET_IAG_CODE}"/>'
            '<input type="hidden" name="state" value="st"/>'
            '<input type="hidden" name="client_id" value="iag-client"/></form>'
        )
        return httpx.Response(200, text=text, headers={"Content-Type": "text/html"})

    def handle(self, request: httpx.Request) -> httpx.Response:
        path = request.url.path
        if path == "/api/oauth/v2/authorize":
            self.requests.append(request)
            return httpx.Response(200, json={
                "method": "GET", "action": f"{IAG_HOST}/am/oauth2/authorize",
                "parameters": {"request": SECRET_JWE, "client_id": "iag-client", "scope": "openid"},
            })
        if path == "/am/oauth2/authorize":
            self.requests.append(request)
            if self.asks_session:
                return httpx.Response(302, headers={"Location": self.redirect})
            return self._form()
        if path == "/authorize/callback":
            self.requests.append(request)
            if self.pending is not None:
                return httpx.Response(200, json=self.pending)
            return httpx.Response(200, json={"authenticate_url": f"{IAG_HOST}/am/json/authenticate?r=1"})
        if path == "/am/json/authenticate":
            self.requests.append(request)
            if self.answer is not None:
                return httpx.Response(self.answer_http, content=self.answer)
            if self.authenticated:
                return httpx.Response(200, json={"tokenId": "t", "successUrl": self.success_url})
            return httpx.Response(200, json={"authId": "a", "callbacks": [{"type": "PasswordCallback"}]})
        if path == "/am/done":
            self.requests.append(request)
            return self._form()
        if path == "/api/oauth/v2/callback":
            self.requests.append(request)
            return httpx.Response(200, json={"parameters": {"code": SECRET_CODE}})
        return super().handle(request)


class IagReplayTest(unittest.IsolatedAsyncioTestCase):
    async def run_chain(self, bank: FakeBank) -> replay.TokenResult:
        state = replay.parse_session_state(make_state())
        return await replay.replay_chain(ce_main.SITE, state, transport=bank.transport())

    async def test_a_session_presented_to_iag_mints_a_token(self):
        bank = IagFakeBank()
        self.assertEqual((await self.run_chain(bank)).access_token, SECRET_TOKEN)
        self.assertEqual(bank.paths(), [
            "/api/oauth/v2/authorize", "/am/oauth2/authorize", "/authorize/callback",
            "/am/json/authenticate", "/am/done", "/api/oauth/v2/callback", "/api/oauth/v2/token",
        ])
        authorize, authenticate, callback = bank.requests[1], bank.requests[3], bank.requests[5]
        self.assertEqual(authorize.url.params["request"], SECRET_JWE)
        self.assertEqual(authorize.url.params["response_mode"], "form_post")
        self.assertEqual((authenticate.method, authenticate.content), ("POST", b""))
        self.assertEqual(authenticate.headers["x-requested-with"], "XMLHttpRequest")
        self.assertNotIn("content-type", authenticate.headers)
        self.assertEqual(dict(callback.url.params), {
            "iss": "https://iag.test/am?a=1&b=2", "code": SECRET_IAG_CODE,
            "state": "st", "client_id": "iag-client",
        })
        self.assertIn(b"code=" + SECRET_CODE.encode(), bank.requests[6].content)

    async def test_iag_may_answer_the_form_at_once(self):
        bank = IagFakeBank(asks_session=False)
        self.assertEqual((await self.run_chain(bank)).access_token, SECRET_TOKEN)
        self.assertNotIn("/am/json/authenticate", bank.paths())

    async def test_a_factor_request_is_an_expired_session_and_is_never_answered(self):
        bank = IagFakeBank(authenticated=False)
        with self.assertRaises(replay.SessionExpired):
            await self.run_chain(bank)
        self.assertEqual(bank.paths()[-1], "/am/json/authenticate")
        self.assertEqual(bank.paths().count("/am/json/authenticate"), 1)

    async def test_iag_never_leaves_the_allowed_hosts(self):
        for bank, last in (
            (IagFakeBank(redirect="https://evil.example.com/x"), "/am/oauth2/authorize"),
            (IagFakeBank(redirect="https://www.caisse-epargne.fr/x"), "/am/oauth2/authorize"),
            (IagFakeBank(callback="https://evil.example.com/cb"), "/am/done"),
            (IagFakeBank(pending={"authenticate_url": "https://evil.example.com/a"}), "/authorize/callback"),
            (IagFakeBank(success_url="https://evil.example.com/s"), "/am/json/authenticate"),
        ):
            with self.subTest(last=last), self.assertRaises(replay.HostNotAllowed):
                await self.run_chain(bank)
            self.assertEqual(bank.paths()[-1], last)

    async def test_a_refused_session_is_expired(self):
        for status in (401, 403):
            with self.subTest(status=status), self.assertRaises(replay.SessionExpired):
                await self.run_chain(IagFakeBank(answer=b'{"code": 401}', answer_http=status))

    async def test_an_unexpected_provider_answer_keeps_the_session(self):
        for bank in (
            IagFakeBank(answer=b"<html>maintenance</html>"),
            IagFakeBank(answer=b"{}"),
            IagFakeBank(answer=b"", answer_http=503),
            IagFakeBank(pending={"error": "x"}),
        ):
            with self.subTest(), self.assertRaises(replay.ReplayError) as ctx:
                await self.run_chain(bank)
            self.assertIs(type(ctx.exception), replay.UpstreamError)

    async def test_the_rotated_session_cookie_is_kept_when_the_hint_is_cleared(self):
        host = IAG_HOST.removeprefix("https://")
        session = {"name": "10000_iag", "value": "old", "domain": f".{host}", "path": "/"}
        hint = {"name": "oidcLoginHint", "value": "h", "domain": host, "path": "/"}
        raw = json.loads(make_state())
        blank = {"name": "TEST", "value": "", "domain": ".caisse-epargne.fr", "path": "/"}
        raw["cookies"] += [session, hint, blank]

        class Rotating(IagFakeBank):
            clear = "oidcLoginHint=; Path=/; Max-Age=0"

            def handle(self, request):
                response = super().handle(request)
                if request.url.path == "/am/json/authenticate":
                    response.headers["set-cookie"] = f"10000_iag=new; Domain={host}; Path=/"
                if request.url.path == "/am/done":
                    response.headers["set-cookie"] = self.clear
                return response

        async def renewed(bank):
            state = replay.parse_session_state(json.dumps(raw))
            return (await replay.replay_chain(ce_main.SITE, state, transport=bank.transport())).renewed_state

        cookies = json.loads(await renewed(Rotating()))["cookies"]
        self.assertIn({**session, "value": "new"}, cookies)
        self.assertIn(hint, cookies)
        self.assertIn(blank, cookies)
        self.assertEqual(len(cookies), len(raw["cookies"]))

        # Any other cleared cookie may be a logout: the saved session is left as it is.
        bank = Rotating()
        bank.clear = f"10000_iag=; Domain={host}; Path=/; Max-Age=0"
        self.assertIsNone(await renewed(bank))

    async def test_an_explicit_default_port_is_the_same_host(self):
        bank = IagFakeBank(redirect=f"{IAG_HOST}:443/authorize/callback")
        self.assertEqual((await self.run_chain(bank)).access_token, SECRET_TOKEN)

    async def test_a_malformed_provider_address_is_an_upstream_error(self):
        broken = "https://[x"
        for bank in (
            IagFakeBank(redirect=broken),
            IagFakeBank(success_url=broken),
            IagFakeBank(callback=broken),
            IagFakeBank(pending={"authenticate_url": broken}),
        ):
            with self.subTest(), self.assertRaises(replay.UpstreamError):
                await self.run_chain(bank)
            self.assertNotIn("/api/oauth/v2/token", bank.paths())

    async def test_an_unreadable_form_or_a_redirect_loop_is_an_upstream_error(self):
        for bank in (IagFakeBank(form="<html></html>"), IagFakeBank(redirect="/am/oauth2/authorize")):
            with self.subTest(), self.assertRaises(replay.UpstreamError):
                await self.run_chain(bank)
            self.assertNotIn("/api/oauth/v2/token", bank.paths())

    async def test_no_iag_secret_reaches_the_logs_or_exception_text(self):
        banks = (
            IagFakeBank(token_http=500, token_body=SECRET_TOKEN.encode()),
            IagFakeBank(form=f'<form action="{IAG_CALLBACK}"><input name="code" value="{SECRET_IAG_CODE}"/>'),
            IagFakeBank(answer=SECRET_JWE.encode()),
            IagFakeBank(callback=f"https://evil.example.com/{SECRET_IAG_CODE}"),
            IagFakeBank(authenticated=False),
        )
        for bank in banks:
            with self.subTest(), self.assertLogs(level="DEBUG") as logs:
                with self.assertRaises(replay.ReplayError) as ctx:
                    await self.run_chain(bank)
            rendered = "\n".join(logs.output) + repr(ctx.exception)
            for secret in ALL_SECRETS + (SECRET_JWE, SECRET_IAG_CODE):
                self.assertNotIn(secret, rendered)


class ReplayChainTest(unittest.IsolatedAsyncioTestCase):
    async def run_chain(self, bank: FakeBank, **kwargs) -> replay.TokenResult:
        state = replay.parse_session_state(make_state())
        return await replay.replay_chain(ce_main.SITE, state, transport=bank.transport(), **kwargs)

    async def test_happy_chain_returns_the_token_and_its_lifetime(self):
        bank = FakeBank()

        result = await self.run_chain(bank)

        self.assertEqual(result.access_token, SECRET_TOKEN)
        self.assertEqual(result.expires_in, 267)
        self.assertEqual(
            bank.paths(),
            [
                "/api/oauth/v2/authorize",
                "/dacswebssoissuer/AuthnRequestServlet",
                "/api/oauth/v2/consume",
                "/api/oauth/v2/token",
            ],
        )
        authorize, authn, consume, token = bank.requests
        self.assertEqual([r.method for r in bank.requests], ["POST"] * 4)
        self.assertEqual(str(authn.url), AUTHN_URL)
        self.assertEqual(form_of(authn), {"SAMLRequest": SECRET_SAML_REQUEST})
        self.assertEqual(form_of(consume), {"SAMLResponse": SECRET_SAML_RESPONSE})
        for request in (authn, consume, token):
            self.assertEqual(
                request.headers["content-type"], "application/x-www-form-urlencoded"
            )
        self.assertEqual(authorize.content, b"")
        self.assertEqual(authorize.url.host, AUTHORIZE_HOST)
        self.assertEqual(token.url.host, AUTHORIZE_HOST)

    async def test_authn_303_to_the_transaction_context_is_followed_once_with_get(self):
        bank = FakeBank(authn_redirect="/dacsrest/api/v1u0/transaction/CtxTEST")

        result = await self.run_chain(bank)

        self.assertEqual(result.access_token, SECRET_TOKEN)
        self.assertEqual(
            [(r.method, r.url.path) for r in bank.requests],
            [
                ("POST", "/api/oauth/v2/authorize"),
                ("POST", "/dacswebssoissuer/AuthnRequestServlet"),
                ("GET", "/dacsrest/api/v1u0/transaction/CtxTEST"),
                ("POST", "/api/oauth/v2/consume"),
                ("POST", "/api/oauth/v2/token"),
            ],
        )
        self.assertEqual(bank.requests[2].url.host, AUTHN_HOST)

    async def test_authn_303_to_a_new_validation_step_means_session_expired(self):
        # Observed live: once the SSO session is gone the context asks for a new
        # authentication (`step.validationUnits`) instead of a SAML response.
        bank = FakeBank(
            authn_redirect="/dacsrest/api/v1u0/transaction/CtxTEST",
            transaction_body={"id": "x", "locale": "fr", "context": {}, "step": {"phase": {}, "validationUnits": []}},
        )

        with self.assertRaises(replay.SessionExpired):
            await self.run_chain(bank)
        self.assertNotIn("/api/oauth/v2/consume", bank.paths())

    async def test_authn_303_to_another_host_is_refused_without_following(self):
        for location in (
            "https://evil.example.com/dacsrest/api/v1u0/transaction/CtxTEST",
            f"https://{AUTHORIZE_HOST}/dacsrest/api/v1u0/transaction/CtxTEST",
            f"http://{AUTHN_HOST}/dacsrest/api/v1u0/transaction/CtxTEST",
        ):
            with self.subTest(location=location):
                bank = FakeBank(authn_redirect=location)
                with self.assertRaises(replay.UpstreamError):
                    await self.run_chain(bank)
                self.assertEqual(len(bank.requests), 2)

    async def test_a_second_redirect_is_not_followed(self):
        bank = FakeBank(authn_redirect="/dacsrest/api/v1u0/transaction/CtxTEST")
        original = bank.handle

        def handle(request):
            if request.url.path.startswith("/dacsrest/"):
                bank.requests.append(request)
                return httpx.Response(303, headers={"Location": "/dacsrest/api/v1u0/transaction/CtxAGAIN"})
            return original(request)

        bank.handle = handle
        with self.assertRaises(replay.UpstreamError):
            await self.run_chain(bank)
        self.assertEqual(len(bank.requests), 3)

    async def test_authorize_replays_the_captured_params_with_fresh_pkce_and_nonce(self):
        bank = FakeBank()
        await self.run_chain(bank)

        authorize_query = dict(urllib.parse.parse_qsl(bank.requests[0].url.query.decode()))
        token_form = form_of(bank.requests[3])
        params = make_params()

        for key in ("client_id", "redirect_uri", "scope", "response_type", "login_hint"):
            self.assertEqual(authorize_query[key], params[key])
        self.assertEqual(authorize_query["code_challenge_method"], "S256")
        self.assertNotEqual(authorize_query["code_challenge"], params["code_challenge"])
        self.assertNotEqual(authorize_query["nonce"], params["nonce"])

        verifier = token_form["code_verifier"]
        expected = (
            base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest())
            .decode()
            .rstrip("=")
        )
        self.assertEqual(authorize_query["code_challenge"], expected)
        self.assertGreaterEqual(len(verifier), 43)
        self.assertRegex(verifier, r"^[A-Za-z0-9_-]+$")

    async def test_token_request_carries_the_authorization_code_grant(self):
        bank = FakeBank()
        await self.run_chain(bank)

        form = form_of(bank.requests[3])

        self.assertEqual(form["grant_type"], "authorization_code")
        self.assertEqual(form["client_id"], make_params()["client_id"])
        self.assertEqual(form["code"], SECRET_CODE)
        self.assertEqual(form["redirect_uri"], make_params()["redirect_uri"])
        self.assertEqual(set(form), {"grant_type", "client_id", "code", "code_verifier", "redirect_uri"})

    async def test_pkce_and_nonce_are_fresh_on_every_replay(self):
        first, second = FakeBank(), FakeBank()
        await self.run_chain(first)
        await self.run_chain(second)

        query = lambda bank: dict(urllib.parse.parse_qsl(bank.requests[0].url.query.decode()))
        self.assertNotEqual(query(first)["code_challenge"], query(second)["code_challenge"])
        self.assertNotEqual(query(first)["nonce"], query(second)["nonce"])

    async def test_sso_cookies_travel_to_the_authn_host(self):
        bank = FakeBank()
        await self.run_chain(bank)

        self.assertIn(SECRET_COOKIE, bank.requests[1].headers.get("cookie", ""))

    async def test_any_other_saml_status_means_session_expired(self):
        for status in ("AUTHENTICATION_FAILED", "AUTHENTICATION_REQUIRED", "", None, 3):
            with self.subTest(status=status):
                bank = FakeBank(authn_status=status)
                with self.assertRaises(replay.SessionExpired):
                    await self.run_chain(bank)
                self.assertEqual(len(bank.requests), 2)  # stops before consume/token

    async def test_empty_or_unusable_authn_body_means_session_expired(self):
        for body in (b"", b"   ", b"null", b"[]", b"{}", b"<html>login</html>", b'{"response":{}}'):
            with self.subTest(body=body):
                bank = FakeBank(authn_body=body)
                with self.assertRaises(replay.SessionExpired):
                    await self.run_chain(bank)
                self.assertEqual(len(bank.requests), 2)

    async def test_success_status_without_saml2_post_means_session_expired(self):
        body = json.dumps({"response": {"status": "AUTHENTICATION_SUCCESS"}}).encode()
        bank = FakeBank(authn_body=body)

        with self.assertRaises(replay.SessionExpired):
            await self.run_chain(bank)

    async def test_authn_http_errors_are_split_between_expired_and_upstream(self):
        for http_status, expected in (
            (401, replay.SessionExpired),
            (403, replay.SessionExpired),
            (500, replay.UpstreamError),
            (503, replay.UpstreamError),
            (429, replay.UpstreamError),
        ):
            with self.subTest(http_status=http_status):
                bank = FakeBank(authn_http=http_status, authn_body=b"")
                with self.assertRaises(expected):
                    await self.run_chain(bank)

    async def test_non_allow_listed_authn_action_is_rejected_with_no_further_request(self):
        for action in (
            "https://evil.example.com/dacswebssoissuer/AuthnRequestServlet",
            "http://www.icgauth.caisse-epargne.fr/dacswebssoissuer/AuthnRequestServlet",
            "https://www.caisse-epargne.fr.evil.com/x",
            "https://127.0.0.1/x",
            "/relative",
            "",
            None,
            7,
        ):
            with self.subTest(action=action):
                bank = FakeBank(action=action)
                with self.assertRaises(replay.HostNotAllowed):
                    await self.run_chain(bank)
                self.assertEqual(bank.paths(), ["/api/oauth/v2/authorize"])

    async def test_non_allow_listed_saml_post_action_is_rejected_before_posting_the_response(self):
        for action in ("https://evil.example.com/consume", "http://www.as-ext-bad-ce.caisse-epargne.fr/x", None, ""):
            with self.subTest(action=action):
                bank = FakeBank(consume_action=action)
                with self.assertRaises(replay.HostNotAllowed):
                    await self.run_chain(bank)
                self.assertEqual(
                    bank.paths(),
                    ["/api/oauth/v2/authorize", "/dacswebssoissuer/AuthnRequestServlet"],
                )
                self.assertNotIn(SECRET_SAML_RESPONSE.encode(), b"".join(r.content for r in bank.requests))

    async def test_non_allow_listed_authorize_or_token_url_is_rejected_before_any_request(self):
        for kwargs in (
            {"authorize_url": "https://evil.example.com/api/oauth/v2/authorize"},
            {"token_url": "https://evil.example.com/api/oauth/v2/token"},
            {"authorize_url": "http://www.as-ext-bad-ce.caisse-epargne.fr/a"},
        ):
            with self.subTest(kwargs=kwargs):
                bank = FakeBank()
                with self.assertRaises(replay.HostNotAllowed):
                    await self.run_chain(bank, **kwargs)
                self.assertEqual(bank.requests, [])

    async def test_redirects_are_never_followed(self):
        def handler(request: httpx.Request) -> httpx.Response:
            seen.append(str(request.url))
            return httpx.Response(302, headers={"location": "https://evil.example.com/steal"})

        seen: list[str] = []
        state = replay.parse_session_state(make_state())

        with self.assertRaises(replay.UpstreamError):
            await replay.replay_chain(ce_main.SITE, state, transport=httpx.MockTransport(handler))

        self.assertEqual(len(seen), 1)

    async def test_upstream_failures_map_to_upstream_error(self):
        cases = {
            "authorize 500": FakeBank(authorize_http=500, authorize_body=b""),
            "authorize not json": FakeBank(authorize_body=b"<html>"),
            "authorize no SAMLRequest": FakeBank(
                authorize_body=json.dumps({"action": AUTHN_URL, "parameters": {}}).encode()
            ),
            "consume 500": FakeBank(consume_http=500, consume_body=b""),
            "consume no code": FakeBank(consume_body=b'{"parameters":{}}'),
            "token 400": FakeBank(token_http=400, token_body=b'{"error":"invalid_grant"}'),
            "token not json": FakeBank(token_body=b"nope"),
            "token no access_token": FakeBank(token_body=b'{"token_type":"Bearer","expires_in":267}'),
            "token not bearer": FakeBank(
                token_body=b'{"access_token":"a","token_type":"MAC","expires_in":267}'
            ),
            "token bad expires_in": FakeBank(
                token_body=b'{"access_token":"a","token_type":"Bearer","expires_in":"soon"}'
            ),
            "token zero expires_in": FakeBank(
                token_body=b'{"access_token":"a","token_type":"Bearer","expires_in":0}'
            ),
        }
        for label, bank in cases.items():
            with self.subTest(label=label):
                with self.assertRaises(replay.UpstreamError) as ctx:
                    await self.run_chain(bank)
                self.assertNotIsInstance(ctx.exception, replay.SessionExpired)

    async def test_transport_errors_map_to_upstream_error(self):
        def handler(request: httpx.Request) -> httpx.Response:
            raise httpx.ConnectTimeout("boom " + SECRET_COOKIE, request=request)

        state = replay.parse_session_state(make_state())
        with self.assertRaises(replay.UpstreamError) as ctx:
            await replay.replay_chain(ce_main.SITE, state, transport=httpx.MockTransport(handler))

        self.assertNotIn(SECRET_COOKIE, str(ctx.exception))

    async def test_oversized_response_is_refused(self):
        bank = FakeBank(authorize_body=b"x" * (replay.MAX_RESPONSE_BYTES + 1))

        with self.assertRaises(replay.UpstreamError):
            await self.run_chain(bank)

    async def test_client_is_always_closed(self):
        closed = []
        original = httpx.AsyncClient.aclose

        async def spy(self_):
            closed.append(True)
            await original(self_)

        for bank in (FakeBank(), FakeBank(authn_status="NOPE"), FakeBank(token_http=500)):
            closed.clear()
            httpx.AsyncClient.aclose = spy
            try:
                try:
                    await self.run_chain(bank)
                except replay.ReplayError:
                    pass
            finally:
                httpx.AsyncClient.aclose = original
            self.assertEqual(closed, [True])


class TokenCacheTest(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.now = 1000.0
        self.cache = replay.TokenCache(ce_main.SITE, clock=lambda: self.now)

    async def get(self, bank, raw=None):
        return await self.cache.get(raw or make_state(), transport=bank.transport())

    async def test_token_is_cached_before_expiry_minus_safety_margin(self):
        bank = FakeBank(expires_in=267)
        first = await self.get(bank)
        self.now += 267 - 30 - 1  # still inside the usable window
        second = await self.get(bank)

        self.assertEqual(len(bank.requests), 4)  # one chain only
        self.assertEqual(first.access_token, second.access_token)
        self.assertAlmostEqual(second.expires_in, 267 - 236, delta=0.01)  # real remaining lifetime

    async def test_token_is_not_served_after_expires_in_minus_30_seconds(self):
        bank = FakeBank(expires_in=267)
        await self.get(bank)
        self.now += 267 - 30  # exactly at the margin: no longer usable
        await self.get(bank)

        self.assertEqual(len(bank.requests), 8)  # a second full chain

    async def test_cache_hit_reports_the_remaining_lifetime(self):
        bank = FakeBank(expires_in=267)
        first = await self.get(bank)
        self.now += 100
        second = await self.get(bank)

        self.assertEqual(first.expires_in, 267)
        self.assertAlmostEqual(second.expires_in, 267 - 100, delta=0.01)

    async def test_short_lived_token_is_never_cached(self):
        bank = FakeBank(expires_in=30)
        await self.get(bank)
        await self.get(bank)

        self.assertEqual(len(bank.requests), 8)

    async def test_different_sessions_do_not_share_a_token(self):
        bank = FakeBank()
        await self.get(bank)
        other = make_state(cookies=[{"name": "SSO", "value": "other-cookie", "domain": ".caisse-epargne.fr", "path": "/"}])
        await self.get(bank, other)

        self.assertEqual(len(bank.requests), 8)

    async def test_failures_are_not_cached(self):
        bank = FakeBank(authn_status="AUTHENTICATION_FAILED")
        for _ in range(2):
            with self.assertRaises(replay.SessionExpired):
                await self.get(bank)

        self.assertEqual(len(bank.requests), 4)  # two attempts, two requests each

    async def test_cache_is_bounded(self):
        bank = FakeBank(expires_in=3000)
        for i in range(replay.MAX_CACHED_TOKENS + 5):
            await self.get(
                bank,
                make_state(cookies=[{"name": "SSO", "value": f"c{i}", "domain": ".caisse-epargne.fr", "path": "/"}]),
            )

        self.assertLessEqual(len(self.cache), replay.MAX_CACHED_TOKENS)

    async def test_invalid_state_is_refused_before_any_request(self):
        bank = FakeBank()
        with self.assertRaises(replay.InvalidSessionState):
            await self.get(bank, "{")

        self.assertEqual(bank.requests, [])

    async def test_concurrent_calls_with_the_same_session_run_the_chain_once(self):
        bank = FakeBank()

        async def slow(request: httpx.Request) -> httpx.Response:
            await asyncio.sleep(0.01)  # let the second caller interleave with the first
            return bank.handle(request)

        transport = httpx.MockTransport(slow)
        raw = make_state()
        first, second = await asyncio.gather(
            self.cache.get(raw, transport=transport), self.cache.get(raw, transport=transport)
        )

        authorize = [r for r in bank.requests if r.url.path == "/api/oauth/v2/authorize"]
        self.assertEqual(len(authorize), 1)
        self.assertEqual(len(bank.requests), 4)
        self.assertEqual(first.access_token, second.access_token)

    async def test_concurrent_calls_with_different_sessions_do_not_block_each_other(self):
        bank = FakeBank()

        async def slow(request: httpx.Request) -> httpx.Response:
            await asyncio.sleep(0.01)
            return bank.handle(request)

        transport = httpx.MockTransport(slow)
        other = make_state(
            cookies=[{"name": "SSO", "value": "other-cookie", "domain": ".caisse-epargne.fr", "path": "/"}]
        )
        await asyncio.gather(
            self.cache.get(make_state(), transport=transport),
            self.cache.get(other, transport=transport),
        )

        self.assertEqual(len(bank.requests), 8)

    async def test_evict_drops_only_that_session_token(self):
        bank = FakeBank()
        await self.get(bank)
        self.cache.evict(make_state())
        await self.get(bank)

        self.assertEqual(len(bank.requests), 8)  # a second full chain after the eviction


def params_with_claims() -> dict:
    # The main chain's captured query carries `claims`; the loan chain must not.
    return {**make_params(), "claims": '{"id_token":{"x":null}}', "bpcesta": "{}", "display": "page"}


def authorize_query_of(bank: FakeBank) -> dict:
    return dict(urllib.parse.parse_qsl(bank.requests[0].url.query.decode()))


class LoanChainTest(unittest.IsolatedAsyncioTestCase):
    """Second OAuth chain (personal-loan detail): same captured query, three overrides."""

    async def run_chain(self, bank: FakeBank, **kwargs) -> replay.TokenResult:
        state = replay.parse_session_state(make_state(params=params_with_claims()))
        return await replay.replay_chain(ce_main.SITE, state, transport=bank.transport(), **kwargs)

    async def test_loan_authorize_carries_the_overrides_and_no_claims(self):
        bank = FakeBank()
        await self.run_chain(bank, chain=ce_main.LOAN_CHAIN)

        query = authorize_query_of(bank)
        self.assertEqual(query["client_id"], dict(ce_main.LOAN_CHAIN.overrides)["client_id"])
        self.assertEqual(query["scope"], dict(ce_main.LOAN_CHAIN.overrides)["scope"])
        self.assertEqual(query["redirect_uri"], dict(ce_main.LOAN_CHAIN.overrides)["redirect_uri"])
        self.assertNotIn("claims", query)

    async def test_loan_authorize_keeps_every_other_captured_param(self):
        bank = FakeBank()
        await self.run_chain(bank, chain=ce_main.LOAN_CHAIN)

        query = authorize_query_of(bank)
        captured = params_with_claims()
        for key in ("bpcesta", "display", "login_hint", "response_mode", "response_type"):
            self.assertEqual(query[key], captured[key])
        self.assertEqual(query["code_challenge_method"], "S256")
        self.assertNotEqual(query["code_challenge"], captured["code_challenge"])
        self.assertNotEqual(query["nonce"], captured["nonce"])
        overridden = {"client_id", "scope", "redirect_uri", "claims"}
        fresh = {"code_challenge", "nonce"}
        self.assertEqual(set(query) - fresh, set(captured) - overridden - fresh | {"client_id", "scope", "redirect_uri"})

    async def test_loan_token_request_uses_the_overridden_client_and_redirect(self):
        bank = FakeBank()
        await self.run_chain(bank, chain=ce_main.LOAN_CHAIN)

        form = form_of(bank.requests[3])
        self.assertEqual(form["client_id"], dict(ce_main.LOAN_CHAIN.overrides)["client_id"])
        self.assertEqual(form["redirect_uri"], dict(ce_main.LOAN_CHAIN.overrides)["redirect_uri"])
        query = authorize_query_of(bank)
        expected = (
            base64.urlsafe_b64encode(hashlib.sha256(form["code_verifier"].encode()).digest())
            .decode()
            .rstrip("=")
        )
        self.assertEqual(query["code_challenge"], expected)

    async def test_main_chain_is_unchanged_and_keeps_claims(self):
        default, explicit = FakeBank(), FakeBank()
        await self.run_chain(default)
        await self.run_chain(explicit, chain=replay.MAIN_CHAIN)

        captured = params_with_claims()
        for bank in (default, explicit):
            query = authorize_query_of(bank)
            for key in ("client_id", "scope", "redirect_uri", "claims", "login_hint"):
                self.assertEqual(query[key], captured[key])
            form = form_of(bank.requests[3])
            self.assertEqual(form["client_id"], captured["client_id"])
            self.assertEqual(form["redirect_uri"], captured["redirect_uri"])

    def test_loan_redirect_and_detail_path_are_allow_listed(self):
        self.assertTrue(replay.is_allowed_url(ce_main.SITE, dict(ce_main.LOAN_CHAIN.overrides)["redirect_uri"]))
        self.assertTrue(
            replay.is_allowed_url(ce_main.SITE,
                "https://www.rs-ext-bad-ce.caisse-epargne.fr"
                "/bapi/personalLoanPrd/v1/personalLoanPrdSynthesisView/TESTLOAN0001"
            )
        )


class PerChainTest(unittest.IsolatedAsyncioTestCase):
    """Third OAuth chain (insurer app, observed live 2026-10-15)."""

    async def run_chain(self, bank: FakeBank) -> replay.TokenResult:
        state = replay.parse_session_state(make_state(params=params_with_claims()))
        return await replay.replay_chain(ce_main.SITE, state, transport=bank.transport(), chain=ce_main.PER_CHAIN)

    async def test_per_authorize_carries_the_insurer_client_an_empty_scope_and_no_claims(self):
        bank = FakeBank()
        await self.run_chain(bank)

        query = dict(urllib.parse.parse_qsl(bank.requests[0].url.query.decode(), keep_blank_values=True))
        self.assertEqual(query["client_id"], dict(ce_main.PER_CHAIN.overrides)["client_id"])
        self.assertEqual(query["scope"], "")  # sent empty, as the insurer app does
        self.assertEqual(query["redirect_uri"], dict(ce_main.PER_CHAIN.overrides)["redirect_uri"])
        self.assertNotIn("claims", query)
        captured = params_with_claims()
        for key in ("bpcesta", "display", "login_hint", "response_mode", "response_type"):
            self.assertEqual(query[key], captured[key])

    async def test_per_token_request_uses_the_insurer_client_and_redirect(self):
        bank = FakeBank()
        await self.run_chain(bank)

        form = form_of(bank.requests[3])
        self.assertEqual(form["client_id"], dict(ce_main.PER_CHAIN.overrides)["client_id"])
        self.assertEqual(form["redirect_uri"], dict(ce_main.PER_CHAIN.overrides)["redirect_uri"])

    def test_per_cache_key_is_distinct_from_main_and_loan(self):
        state = replay.parse_session_state(make_state())
        keys = {replay.TokenCache._key(state, chain)
                for chain in (replay.MAIN_CHAIN, ce_main.LOAN_CHAIN, ce_main.PER_CHAIN)}
        self.assertEqual(len(keys), 3)

    def test_per_redirect_and_insurer_urls_are_allow_listed(self):
        for url in (
            dict(ce_main.PER_CHAIN.overrides)["redirect_uri"],
            "https://www.rs-ext-bad-ce.caisse-epargne.fr/natixis/assurance/assuranceVieAuth/v1/clientToken/PERIC1",
            "https://www.espace-assurances-de-personnes.caisse-epargne.fr/etna-web/rest/v2/contratVie/load/PER/IC/1",
        ):
            self.assertTrue(replay.is_allowed_url(ce_main.SITE, url), url)


class LoanTokenCacheTest(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.now = 1000.0
        self.cache = replay.TokenCache(ce_main.SITE, clock=lambda: self.now)

    async def test_loan_and_main_tokens_are_cached_under_distinct_keys(self):
        bank = FakeBank()
        raw = make_state()
        main = await self.cache.get(raw, transport=bank.transport())
        loan = await self.cache.get(raw, transport=bank.transport(), chain=ce_main.LOAN_CHAIN)
        # Each one is served from its own entry afterwards.
        await self.cache.get(raw, transport=bank.transport())
        await self.cache.get(raw, transport=bank.transport(), chain=ce_main.LOAN_CHAIN)

        self.assertEqual(len(bank.requests), 8)  # exactly two chains, one per token
        self.assertEqual(len(self.cache), 2)
        self.assertEqual(authorize_query_of(bank)["client_id"], make_params()["client_id"])
        loan_authorize = bank.requests[4]
        self.assertEqual(
            dict(urllib.parse.parse_qsl(loan_authorize.url.query.decode()))["client_id"],
            dict(ce_main.LOAN_CHAIN.overrides)["client_id"],
        )
        self.assertEqual(main.access_token, loan.access_token)  # same fake bank, distinct entries

    def test_cache_keys_differ_per_chain(self):
        state = replay.parse_session_state(make_state())
        self.assertNotEqual(
            replay.TokenCache._key(state, replay.MAIN_CHAIN),
            replay.TokenCache._key(state, ce_main.LOAN_CHAIN),
        )

    async def test_evicting_the_loan_token_keeps_the_main_one(self):
        bank = FakeBank()
        raw = make_state()
        await self.cache.get(raw, transport=bank.transport())
        await self.cache.get(raw, transport=bank.transport(), chain=ce_main.LOAN_CHAIN)
        self.cache.evict(raw, chain=ce_main.LOAN_CHAIN)
        await self.cache.get(raw, transport=bank.transport())

        self.assertEqual(len(bank.requests), 8)  # main token still served from the cache
        await self.cache.get(raw, transport=bank.transport(), chain=ce_main.LOAN_CHAIN)
        self.assertEqual(len(bank.requests), 12)  # the loan one is replayed


class LogHygieneTest(unittest.IsolatedAsyncioTestCase):
    async def test_no_secret_reaches_the_logs_or_exception_text(self):
        scenarios = [
            FakeBank(),
            FakeBank(authn_status="AUTHENTICATION_FAILED"),
            FakeBank(authn_body=b""),
            FakeBank(action="https://evil.example.com/x"),
            FakeBank(token_http=500, token_body=SECRET_TOKEN.encode()),
            FakeBank(consume_body=b"<html>" + SECRET_CODE.encode()),
        ]
        records: list[logging.LogRecord] = []

        class Capture(logging.Handler):
            def emit(self, record):
                records.append(record)

        root = logging.getLogger()
        handler = Capture(level=logging.DEBUG)
        old_level = root.level
        root.addHandler(handler)
        root.setLevel(logging.DEBUG)
        # Third-party loggers are part of what a real deployment would emit.
        texts = []
        try:
            for bank in scenarios:
                try:
                    await replay.replay_chain(ce_main.SITE,
                        replay.parse_session_state(make_state()), transport=bank.transport()
                    )
                except replay.ReplayError as exc:
                    texts.append(str(exc))
                    texts.append(repr(exc))
        finally:
            root.removeHandler(handler)
            root.setLevel(old_level)

        rendered = "\n".join(record.getMessage() for record in records) + "\n".join(texts)
        for secret in ALL_SECRETS + ("id-token-secret-GGGG",):
            self.assertNotIn(secret, rendered)
        self.assertNotIn("login_hint", rendered)
        self.assertNotIn("code_verifier", rendered)

    def test_session_state_repr_hides_its_content(self):
        state = replay.parse_session_state(make_state())

        for secret in ALL_SECRETS:
            self.assertNotIn(secret, repr(state))
        result = replay.TokenResult(access_token=SECRET_TOKEN, expires_in=267)
        self.assertNotIn(SECRET_TOKEN, repr(result))

if __name__ == "__main__":
    unittest.main()
