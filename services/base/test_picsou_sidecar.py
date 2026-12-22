"""The shared sidecar package: pending store, log hygiene, app options.

The key contract itself runs against every sidecar app (picsou_sidecar.contract);
here it runs once against a bare app so the package is covered on its own.
"""

import asyncio
import io
import logging
import os
import time
import unittest
from unittest.mock import AsyncMock, patch

import httpx
from fastapi import HTTPException
from fastapi.testclient import TestClient
from pydantic import BaseModel

from picsou_sidecar import KEY_ENV, KEY_HEADER, PendingStore, SafeFormatter, create_app, key_matches, otp_field_detail, proxy_from_env, safe
from picsou_sidecar import contract, upstream_unavailable
from picsou_sidecar.renewal import renewal_or_raise, renewed_cookies


class RenewalTest(unittest.IsolatedAsyncioTestCase):
    async def test_only_existing_first_party_values_and_expiry_can_change(self):
        stored = {"name": "s", "domain": "bank.invalid", "path": "/", "value": "original", "secure": True}
        other = dict(stored, domain="outside.invalid")
        context = AsyncMock()
        context.cookies.return_value = [
            dict(other, value="changed"), dict(stored, name="new"), dict(stored, path="/elsewhere"),
            dict(stored, value="renewed", expires=2000000000, secure=False),
        ]
        result = await renewed_cookies(context, [stored, other], in_scope=lambda c: c["domain"] == "bank.invalid")
        self.assertEqual(result, [dict(stored, value="renewed", expires=2000000000), other])
        self.assertEqual(stored["value"], "original")

    async def test_missing_blank_or_unchanged_cookies_are_not_renewals(self):
        cookie = {"name": "s", "domain": "bank.invalid", "value": "initial"}
        context = AsyncMock()
        for jar in ([], [cookie], [dict(cookie, value=" ")], [dict(cookie, expires=0)], [dict(cookie, path="/other")]):
            context.cookies.return_value = jar
            self.assertIsNone(await renewed_cookies(context, [cookie], in_scope=lambda _: True))

    async def test_refusals_and_unknown_codes_never_return_a_session(self):
        for status, code in [(401, "UPSTREAM_UNAVAILABLE"), (403, "UPSTREAM_FORMAT_CHANGED"),
                             (502, "SESSION_EXPIRED"), (502, "UNKNOWN")]:
            with self.assertRaises(HTTPException) as error:
                renewal_or_raise("replacement", HTTPException(status_code=status, detail=code))
            self.assertEqual(error.exception.detail, code)


class Body(BaseModel):
    code: str
    name: str


def _app(**kwargs):
    app = create_app(**kwargs)

    @app.post("/initiate")
    async def initiate(body: Body) -> dict:
        return {"ok": True}

    return app


class BareAppContractTest(contract.SidecarAuthContract):
    app = _app()


class UpstreamFailureTest(unittest.TestCase):
    def test_only_confirmed_outages_carry_the_transient_signal(self):
        for cause, has_delay, transient in (
            (httpx.ConnectError("offline"), None, True),
            (httpx.ReadTimeout("timeout"), None, False),
            (httpx.ConnectTimeout("timeout"), None, False),
            (429, False, False),
            (403, False, False),
            (500, False, False),
            (502, False, True),
            (503, False, True),
            (504, False, True),
            (503, True, False),
            (503, None, False),
        ):
            with self.subTest(cause=cause, has_delay=has_delay):
                error = upstream_unavailable(cause, has_retry_after=has_delay)
                self.assertEqual((error.status_code, error.detail), (502, "UPSTREAM_UNAVAILABLE"))
                self.assertEqual(error.headers or {}, {"X-Picsou-Upstream-Transient": "1"} if transient else {})


class KeyMatchesTest(unittest.TestCase):
    """`key_matches` is public: sidecars that authenticate a WebSocket use it too."""

    def test_accepts_only_the_configured_key(self):
        with patch.dict(os.environ, {KEY_ENV: " synthetic-key "}):
            self.assertTrue(key_matches("synthetic-key"))
            self.assertFalse(key_matches("other-key"))
            self.assertFalse(key_matches(""))

    def test_rejects_everything_when_no_key_is_configured(self):
        with patch.dict(os.environ, {KEY_ENV: ""}):
            self.assertFalse(key_matches(""))
            self.assertFalse(key_matches("anything"))

    def test_compares_a_non_ascii_key_as_wire_bytes(self):
        with patch.dict(os.environ, {KEY_ENV: "clé-synthétique"}):
            self.assertTrue(key_matches("clé-synthétique".encode("utf-8").decode("latin-1")))
            self.assertFalse(key_matches("clé-synthétique"))


class LogSafetyTest(unittest.TestCase):
    def test_line_breaks_and_controls_cannot_forge_a_log_line(self):
        self.assertEqual(safe("a\r\nb\nc\rd"), "a?b?c?d")
        self.assertEqual(safe("a\u0085b\u2028c\u2029d"), "a?b?c?d")
        self.assertEqual(safe("\x1b[2Jx\x00\x7f"), "?[2Jx??")

    def test_long_values_are_bounded(self):
        self.assertEqual(safe("x" * 5000), "x" * 500 + "...")
        self.assertEqual(safe("x" * 300, 200), "x" * 200 + "...")

    def test_the_formatter_escapes_the_whole_record(self):
        record = logging.LogRecord("t", logging.INFO, __file__, 1, "path=%s", ("/a\nINFO:t:forged",), None)
        self.assertEqual(SafeFormatter("%(message)s").format(record), "path=/a\\nINFO:t:forged")


_PROXY_VARS = ("HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "NO_PROXY", "no_proxy")


class ProxyFromEnvTest(unittest.TestCase):
    def env(self, **values):
        cleared = {name: "" for name in _PROXY_VARS}
        return patch.dict(os.environ, {**cleared, **values})

    def test_no_proxy_variable_means_a_direct_browser(self):
        with self.env():
            self.assertIsNone(proxy_from_env())

    def test_https_proxy_and_its_bypass_list(self):
        with self.env(HTTPS_PROXY="http://egress:3128", NO_PROXY="localhost,127.0.0.1"):
            self.assertEqual(proxy_from_env(), {"server": "http://egress:3128", "bypass": "localhost,127.0.0.1"})

    def test_lowercase_and_http_proxy_are_read_too(self):
        for env in (
            {"http_proxy": "http://egress:3128", "no_proxy": "localhost"},
            {"http_proxy": "http://egress:3128", "NO_PROXY": "   ", "no_proxy": "localhost"},
        ):
            with self.subTest(env=env), self.env(**env):
                self.assertEqual(proxy_from_env(), {"server": "http://egress:3128", "bypass": "localhost"})

    def test_https_proxy_wins_over_http_proxy(self):
        with self.env(HTTPS_PROXY="http://secure:3128", HTTP_PROXY="http://plain:3128"):
            self.assertEqual(proxy_from_env()["server"], "http://secure:3128")

    def test_credentials_are_split_out_of_the_server(self):
        with self.env(HTTPS_PROXY="http://us%40er:p%3Ass@egress:3128"):
            self.assertEqual(
                proxy_from_env(),
                {"server": "http://egress:3128", "username": "us@er", "password": "p:ss"},
            )

    def test_a_bare_host_port_gets_a_scheme(self):
        with self.env(HTTPS_PROXY="egress:3128"):
            self.assertEqual(proxy_from_env(), {"server": "http://egress:3128"})

    def test_an_unusable_value_is_ignored(self):
        for value in ("http://", "http://egress:abc", "http://egress:99999"):
            with self.subTest(value=value), self.env(HTTPS_PROXY=value):
                self.assertIsNone(proxy_from_env())

    def test_no_proxy_star_means_a_direct_browser(self):
        for env in ({"NO_PROXY": "*"}, {"no_proxy": " * "}, {"NO_PROXY": "localhost,*"}):
            with self.subTest(env=env), self.env(HTTPS_PROXY="http://egress:3128", **env):
                self.assertIsNone(proxy_from_env())

    def test_an_ipv6_proxy_keeps_its_brackets(self):
        with self.env(HTTPS_PROXY="http://[::1]:3128"):
            self.assertEqual(proxy_from_env(), {"server": "http://[::1]:3128"})


class FakeResource:
    def __init__(self):
        self.closed = 0


async def _dispose(state):
    state["resource"].closed += 1


def _store(**kwargs):
    return PendingStore(dispose=_dispose, log=logging.getLogger("test"), **kwargs)


class PendingStoreTest(unittest.IsolatedAsyncioTestCase):
    async def test_take_returns_the_state_once(self):
        store = _store()
        state = {"created_at": time.time(), "resource": FakeResource()}
        self.assertTrue(await store.put("p", state))
        self.assertIs(await store.take("p"), state)
        self.assertIsNone(await store.take("p"))
        self.assertEqual(state["resource"].closed, 0)

    async def test_take_disposes_expired_state_without_a_sweep(self):
        store = _store(ttl_seconds=60)
        resource = FakeResource()
        with patch("picsou_sidecar.pending.time.time", return_value=100):
            await store.put("p", {"created_at": 100, "resource": resource})
        with patch("picsou_sidecar.pending.time.time", return_value=161):
            self.assertIsNone(await store.take("p"))
        self.assertIsNone(await store.take("p"))
        self.assertEqual(resource.closed, 1)

    async def test_put_reclaims_expired_capacity(self):
        store = _store(ttl_seconds=60, max_size=1)
        resource = FakeResource()
        await store.put("old", {"created_at": 0, "resource": resource})
        self.assertTrue(await store.put("new", {"created_at": time.time()}))
        self.assertEqual(resource.closed, 1)
        self.assertNotIn("old", store)
        self.assertIn("new", store)

    async def test_repark_does_not_close_unrelated_expired_resources_when_there_is_room(self):
        for max_size in (None, 2):
            with self.subTest(max_size=max_size):
                store = _store(ttl_seconds=60, max_size=max_size)
                old = FakeResource()
                retry = {"created_at": time.time(), "resource": FakeResource()}
                await store.put("old", {"created_at": 0, "resource": old})
                await store.repark("retry", retry)
                self.assertEqual(old.closed, 0)
                self.assertIs(await store.take("retry"), retry)
                await store.expire()
                self.assertEqual(old.closed, 1)

    async def test_put_rechecks_capacity_after_expired_resource_disposal(self):
        started, release = asyncio.Event(), asyncio.Event()

        async def dispose(state):
            started.set()
            await release.wait()
            await _dispose(state)

        store = PendingStore(dispose=dispose, log=logging.getLogger("test"), max_size=1)
        old = FakeResource()
        await store.put("old", {"created_at": 0, "resource": old})
        parking = asyncio.create_task(store.put("waiting", {"created_at": time.time()}))
        try:
            await asyncio.wait_for(started.wait(), timeout=1)
            self.assertTrue(await store.put("other", {"created_at": time.time()}))
        finally:
            release.set()
            parked = await parking
        self.assertFalse(parked)
        self.assertNotIn("waiting", store)
        self.assertIn("other", store)
        self.assertEqual(old.closed, 1)

    async def test_put_or_raise_preserves_detail_and_caller_resource_ownership(self):
        store = _store(max_size=1)
        await store.put_or_raise("a", {"created_at": time.time()})
        resource = FakeResource()
        for detail in ("UPSTREAM_UNAVAILABLE", "TOO_MANY_PENDING"):
            with self.subTest(detail=detail), self.assertRaises(HTTPException) as raised:
                await store.put_or_raise("b", {"created_at": time.time(), "resource": resource}, detail)
            self.assertEqual(raised.exception.status_code, 503)
            self.assertEqual(raised.exception.detail, detail)
        self.assertEqual(resource.closed, 0)
        self.assertNotIn("b", store)

    async def test_repark_keeps_resources_until_the_retry_is_taken(self):
        store = _store(max_size=1)
        resource = FakeResource()
        state = {"created_at": time.time(), "resource": resource}
        await store.put_or_raise("retry", state)
        self.assertIs(await store.take("retry"), state)
        await store.repark("retry", state)
        self.assertEqual(resource.closed, 0)
        self.assertIs(await store.take("retry"), state)
        await _dispose(state)
        self.assertEqual(resource.closed, 1)

    async def test_an_attempt_closed_while_taken_is_not_parked_again(self):
        store = _store()
        for process_id in ("cancelled", "kept"):
            await store.put(process_id, {"created_at": time.time(), "resource": FakeResource()})
        cancelled, kept = await store.take("cancelled"), await store.take("kept")
        await store.close("cancelled")
        with self.assertRaises(HTTPException) as raised:
            await store.repark("cancelled", cancelled)
        self.assertEqual((raised.exception.status_code, raised.exception.detail), (410, "AUTH_ATTEMPT_EXPIRED"))
        self.assertEqual(cancelled["resource"].closed, 1)
        self.assertNotIn("cancelled", store)
        await store.repark("kept", kept)
        self.assertIs(await store.take("kept"), kept)

    async def test_an_attempt_closed_while_taken_is_over_even_when_the_store_is_full(self):
        store = _store(max_size=1)
        state = {"created_at": time.time(), "resource": FakeResource()}
        await store.put("cancelled", state)
        await store.take("cancelled")
        await store.put("other", {"created_at": time.time()})
        await store.close("cancelled")
        with self.assertRaises(HTTPException) as raised:
            await store.repark("cancelled", state)
        self.assertEqual((raised.exception.status_code, raised.exception.detail), (410, "AUTH_ATTEMPT_EXPIRED"))
        self.assertEqual(state["resource"].closed, 1)

    async def test_repark_disposes_a_refused_retry_once_and_preserves_capacity_detail(self):
        for detail in ("UPSTREAM_UNAVAILABLE", "TOO_MANY_PENDING"):
            with self.subTest(detail=detail):
                store = _store(max_size=1)
                await store.put_or_raise("other", {"created_at": time.time()})
                resource = FakeResource()
                with self.assertRaises(HTTPException) as raised:
                    await store.repark("retry", {"created_at": time.time(), "resource": resource}, detail)
                self.assertEqual((raised.exception.status_code, raised.exception.detail), (503, detail))
                self.assertEqual(resource.closed, 1)
                self.assertNotIn("retry", store)
                self.assertIn("other", store)

    async def test_repark_disposes_on_sweep_failure_or_cancellation(self):
        for failure in (RuntimeError("sweep failed"), asyncio.CancelledError()):
            with self.subTest(failure=type(failure).__name__):
                store = _store(max_size=1)
                await store.put("other", {"created_at": time.time()})
                resource = FakeResource()
                store.expire = AsyncMock(side_effect=failure)
                with self.assertRaises(type(failure)):
                    await store.repark("retry", {"created_at": time.time(), "resource": resource})
                self.assertEqual(resource.closed, 1)
                self.assertNotIn("retry", store)

    async def test_a_full_store_refuses_without_storing(self):
        store = _store(max_size=1)
        self.assertTrue(await store.put("a", {"created_at": time.time()}))
        self.assertFalse(await store.put("b", {"created_at": time.time()}))
        self.assertNotIn("b", store)
        self.assertEqual(len(store), 1)

    async def test_expired_states_are_disposed_and_fresh_ones_kept(self):
        store = _store(ttl_seconds=60)
        old, fresh = FakeResource(), FakeResource()
        old_state = {"created_at": time.time(), "resource": old}
        await store.put("old", old_state)
        await store.put("fresh", {"created_at": time.time(), "resource": fresh})
        old_state["created_at"] -= 61
        await store.expire()
        self.assertEqual((old.closed, fresh.closed), (1, 0))
        self.assertEqual(len(store), 1)

    async def test_close_and_close_all_dispose(self):
        store = _store()
        one, two = FakeResource(), FakeResource()
        await store.put("one", {"created_at": time.time(), "resource": one})
        await store.put("two", {"created_at": time.time(), "resource": two})
        await store.close("one")
        await store.close("missing")
        self.assertEqual((one.closed, two.closed), (1, 0))
        await store.close_all()
        self.assertEqual((one.closed, two.closed), (1, 1))
        self.assertEqual(len(store), 0)

    async def test_a_failing_sweep_does_not_end_the_sweeper(self):
        store = _store(sweep_seconds=0)
        calls = 0

        async def expire():
            nonlocal calls
            calls += 1
            raise RuntimeError("sensitive https://synthetic.example/?token=secret")

        store.expire = expire
        with self.assertLogs("test", logging.WARNING) as captured:
            task = asyncio.create_task(store.sweeper())
            while calls < 3:
                await asyncio.sleep(0)
        task.cancel()
        with self.assertRaises(asyncio.CancelledError):
            await task
        for record in captured.records:
            self.assertEqual(record.getMessage(), "Pending sweep failed error_type=RuntimeError")
            self.assertIsNone(record.exc_info)
            self.assertIsNone(record.stack_info)

    async def test_disposal_failure_keeps_unvisited_states_for_later_cleanup(self):
        for operation in ("expire", "close_all"):
            with self.subTest(operation=operation):
                async def dispose(state):
                    if state["resource"] is first:
                        raise RuntimeError("cleanup failed")
                    await _dispose(state)

                store = PendingStore(dispose=dispose, log=logging.getLogger("test"))
                first, second = FakeResource(), FakeResource()
                for pid, resource in (("first", first), ("second", second)):
                    await store.put(pid, {"created_at": time.time(), "resource": resource})
                for state in store._states.values():
                    state["created_at"] = 0
                with self.assertRaisesRegex(RuntimeError, "cleanup failed"):
                    await getattr(store, operation)()
                self.assertIn("second", store)
                self.assertEqual(second.closed, 0)
                await store.close_all()
                self.assertEqual(second.closed, 1)
                self.assertEqual(len(store), 0)

    async def test_cancelled_disposal_keeps_unvisited_states_for_shutdown(self):
        for operation in ("expire", "close_all"):
            with self.subTest(operation=operation):
                started = asyncio.Event()

                async def dispose(state):
                    if state["resource"] is first:
                        started.set()
                        await asyncio.Event().wait()
                    await _dispose(state)

                store = PendingStore(dispose=dispose, log=logging.getLogger("test"))
                first, second = FakeResource(), FakeResource()
                for pid, resource in (("first", first), ("second", second)):
                    await store.put(pid, {"created_at": time.time(), "resource": resource})
                for state in store._states.values():
                    state["created_at"] = 0
                task = asyncio.create_task(getattr(store, operation)())
                await asyncio.wait_for(started.wait(), timeout=1)
                task.cancel()
                with self.assertRaises(asyncio.CancelledError):
                    await task
                self.assertIn("second", store)
                self.assertEqual(second.closed, 0)
                await store.close_all()
                self.assertEqual(second.closed, 1)
                self.assertEqual(len(store), 0)


class AppOptionsTest(unittest.TestCase):
    def setUp(self):
        key = patch.dict(os.environ, {"APP_SIDECAR_API_KEY": "k"})
        key.start()
        self.addCleanup(key.stop)

    def test_without_a_validation_detail_fastapi_answers_422(self):
        with TestClient(_app()) as client:
            self.assertEqual(client.post("/initiate", json={}, headers={KEY_HEADER: "k"}).status_code, 422)

    def test_a_fixed_validation_detail_never_echoes_the_input(self):
        with TestClient(_app(validation_detail="INVALID_REQUEST")) as client:
            response = client.post("/initiate", json={"code": 1, "name": "secret"}, headers={KEY_HEADER: "k"})
        self.assertEqual(response.status_code, 400)
        self.assertEqual(response.json(), {"detail": "INVALID_REQUEST"})

    def test_otp_field_detail_names_the_code_field(self):
        with TestClient(_app(validation_detail=otp_field_detail())) as client:
            bad_code = client.post("/initiate", json={"name": "n"}, headers={KEY_HEADER: "k"})
            bad_name = client.post("/initiate", json={"code": "1"}, headers={KEY_HEADER: "k"})
        self.assertEqual(bad_code.json(), {"detail": "INVALID_OTP"})
        self.assertEqual(bad_name.json(), {"detail": "INVALID_DATA"})

    def test_the_request_log_is_one_sanitised_line_and_skips_health(self):
        stream = io.StringIO()
        log = logging.getLogger("request-log-test")
        handler = logging.StreamHandler(stream)
        log.addHandler(handler)
        log.setLevel(logging.INFO)
        self.addCleanup(log.removeHandler, handler)
        with TestClient(_app(request_log=(log, "Bank"))) as client:
            client.get("/health")
            client.get("/x%0Aforged%20line", headers={KEY_HEADER: "k"})
            for headers in ({}, {KEY_HEADER: "wrong"}):
                response = client.get("/private-secret%0Aforged", headers=headers)
                self.assertEqual(response.status_code, 401)
        lines = stream.getvalue().splitlines()
        self.assertEqual(len(lines), 3)
        self.assertNotIn("private-secret", stream.getvalue())
        for line in lines[1:]:
            self.assertRegex(line, r"^Bank request refused \(duration=\d+\.\d\ds\)$")
        self.assertRegex(lines[0], r"^Bank request completed \(path=/x.?forged line; duration=\d+\.\d\ds\)$")

    def test_background_sweeps_while_up_and_closes_at_shutdown(self):
        events = []

        class Background:
            async def sweeper(self):
                events.append("sweep")
                await asyncio.Event().wait()

            async def close_all(self):
                events.append("close_all")

        with TestClient(_app(background=Background())):
            pass
        self.assertEqual(events, ["sweep", "close_all"])


if __name__ == "__main__":
    unittest.main()
