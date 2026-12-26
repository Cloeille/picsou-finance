"""The shared-key contract every sidecar app must keep, as one reusable test.

Each sidecar binds it to its own app in test_sidecar_auth.py:

    class SidecarAuthTest(SidecarAuthContract):
        app = main.app

A connector that lives outside the repository binds ExternalConnectorContract
instead, which adds the contract of picsou_sidecar.external to the key's.

Only tests import this module; it needs fastapi.testclient (httpx).
"""

import base64
import json
import logging
import os
import re
import unittest
from unittest.mock import patch

from fastapi import FastAPI
from fastapi.routing import APIRoute
from fastapi.testclient import TestClient

from .app import CHALLENGE, HEALTH_PATH, KEY_ENV, KEY_HEADER
from .external import (
    AUTH_ATTEMPT_EXPIRED,
    CONTRACT_VERSION,
    ERROR_CODES,
    INVALID_DATA,
    INVALID_SESSION_STATE,
    MAX_MANIFEST_BYTES,
    MAX_PROCESS_ID_BYTES,
    MAX_SESSION_BYTES,
    REVISION,
    REVISION_HEADER,
    VERSION_HEADER,
    Manifest,
    SecondFactor,
    SyncAnswer,
    encode_session,
)

TEST_KEY = "sidecar-contract-test-key"


class SidecarAuthContract(unittest.TestCase):
    app: FastAPI

    @classmethod
    def setUpClass(cls):
        if not hasattr(cls, "app"):
            raise unittest.SkipTest("abstract contract")

    def setUp(self):
        key = patch.dict(os.environ, {KEY_ENV: TEST_KEY})
        key.start()
        self.addCleanup(key.stop)

    def _client(self):
        return TestClient(self.app)

    def _routes(self):
        for route in self.app.routes:
            if isinstance(route, APIRoute) and route.path != HEALTH_PATH:
                path = re.sub(r"\{[^}]+\}", "x", route.path)
                for method in sorted(route.methods - {"HEAD"}):
                    yield method, path

    def assert_challenged(self, response):
        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "UNAUTHORIZED"})
        self.assertEqual(response.headers.get("WWW-Authenticate"), CHALLENGE)

    def test_every_route_challenges_a_missing_wrong_or_empty_key_before_routing(self):
        requests = [*self._routes(), ("GET", "/docs"), ("GET", "/openapi.json"), ("GET", "/not-a-route"),
                    ("GET", HEALTH_PATH + "/")]
        with self._client() as client:
            for method, path in requests:
                for headers in ({}, {KEY_HEADER: "wrong-key"}, {KEY_HEADER: ""}):
                    with self.subTest(method=method, path=path, headers=headers):
                        # A malformed body must not get past the key check either.
                        self.assert_challenged(client.request(method, path, headers=headers, content=b"{"))

    def test_health_is_public_and_reports_the_shared_base_when_set(self):
        with self._client() as client:
            with patch.dict(os.environ):
                os.environ.pop("PICSOU_SIDECAR_BASE", None)
                self.assertEqual(client.get(HEALTH_PATH).json(), {"status": "ok"})
            with patch.dict(os.environ, {"PICSOU_SIDECAR_BASE": "sidecar-python"}):
                response = client.get(HEALTH_PATH)
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json(), {"status": "ok", "base": "sidecar-python"})

    def test_the_right_key_reaches_the_app(self):
        with self._client() as client:
            response = client.get("/openapi.json", headers={KEY_HEADER: TEST_KEY})
        self.assertEqual(response.status_code, 200)
        self.assertNotIn("WWW-Authenticate", response.headers)

    def test_a_non_ascii_key_authenticates_as_utf8_wire_bytes(self):
        with patch.dict(os.environ, {KEY_ENV: "clé"}), self._client() as client:
            response = client.get("/openapi.json", headers=[(KEY_HEADER.encode(), "clé".encode("utf-8"))])
        self.assertEqual(response.status_code, 200)

    def test_startup_refuses_a_missing_or_blank_key(self):
        for key in ("", "   "):
            with self.subTest(key=repr(key)), patch.dict(os.environ, {KEY_ENV: key}):
                with self.assertRaisesRegex(RuntimeError, KEY_ENV):
                    with self._client():
                        self.fail("startup should refuse a missing key")


class ExternalConnectorContract(SidecarAuthContract):
    """What Picsou expects of a connector outside the repository, call by call.

        class ContractTest(contract.ExternalConnectorContract):
            app = main.app
            login = {"email": "ada@example.org", "password": "a-password-of-the-fixtures"}
            code = "424242"

    `login` holds the values of the sign-in form that open the connector's own fixtures, and
    `code` the second factor they accept (None when nothing is typed). A connector that reads
    a provider replaces it with those fixtures in setUp: no test ever calls a real one. Choose
    values that appear nowhere else in the fixtures, since the last test looks for them in
    everything the connector says (the value of a `select` field excepted).

    A `sessionState` is expected to be one `encode_session` wrote, or a format of the
    connector's own that it can tell from a string it never wrote.
    """

    login: dict[str, str]
    code: str | None = None

    def setUp(self):
        super().setUp()
        # What Picsou sends with every call.
        self.headers = {KEY_HEADER: TEST_KEY, VERSION_HEADER: str(CONTRACT_VERSION), REVISION_HEADER: str(REVISION)}
        self.said: list[str] = []

    def post(self, client, path, body=None, *, content=None):
        """One call of Picsou. What the connector answers is kept for the last test."""
        headers = {**self.headers, "Content-Type": "application/json"}
        response = client.post(path, headers=headers, **({"content": content} if body is None else {"json": body}))
        self.said.append(f"{response.status_code} {dict(response.headers)} {response.text}")
        try:  # a session must not carry the login either, the first one or a renewed one
            session = response.json()["sessionState"]
            self.said.append(base64.urlsafe_b64decode(session + "=" * (-len(session) % 4)).decode("utf-8", "replace"))
        except (ValueError, KeyError, TypeError, AttributeError):
            pass
        return response

    def manifest(self, client) -> Manifest:
        response = client.get("/manifest", headers=self.headers)
        self.assertEqual(response.status_code, 200)
        self.assertLessEqual(len(response.content), MAX_MANIFEST_BYTES, "Picsou reads no manifest this large")
        return Manifest.read(response.json())

    def assert_coded(self, response, code=None, status=None):
        """The answer is a failure the contract knows: {"detail": "<CODE>"} and nothing else."""
        self.assertGreaterEqual(response.status_code, 400)
        answer = response.json()
        self.assertEqual(list(answer), ["detail"], "a failure is a code alone, never more fields")
        self.assertIsInstance(answer["detail"], str, "a failure is a code, never FastAPI's list of errors")
        self.assertIn(answer["detail"], ERROR_CODES)
        if code is not None:
            self.assertEqual(answer["detail"], code)
        if status is not None:
            self.assertEqual(response.status_code, status)

    def assert_bounded(self, value, limit: int):
        """A text Picsou keeps: never blank, and at most `limit` bytes."""
        self.assertIsInstance(value, str)
        self.assertTrue(value.strip())
        self.assertLessEqual(len(value.encode()), limit, "Picsou keeps no text this long")

    def sign_in(self, client, manifest: Manifest) -> str:
        """Signs in with `login`, then `code` when a second factor is asked: the session to store."""
        answer = self.post(client, "/initiate", {"fields": self.login, "locale": "en"})
        self.assertEqual(answer.status_code, 200)
        answer = answer.json()
        self.assertIsInstance(answer.get("mfaRequired"), bool)
        if answer["mfaRequired"]:
            # The app shows the step the manifest declared under that id.
            self.assertIn(answer.get("mfaType"), [factor.id for factor in manifest.login.second_factors or []])
            self.assert_bounded(answer.get("processId"), MAX_PROCESS_ID_BYTES)
            body = {"processId": answer["processId"]} | ({} if self.code is None else {"code": self.code})
            answer = self.post(client, "/complete", body)
            self.assertEqual(answer.status_code, 200)
            answer = answer.json()
        self.assert_bounded(answer.get("sessionState"), MAX_SESSION_BYTES)
        return answer["sessionState"]

    def wrong_code(self, factor: SecondFactor) -> str:
        """A code of the form this second factor asks, and not the right one."""
        length = factor.length or 8
        code = ("7391" * 3)[:length]
        return code if code != self.code else ("8642" * 3)[:length]

    def _calls(self, manifest: Manifest) -> list[str]:
        """The calls Picsou makes to this connector, from what its manifest says."""
        calls = ["/initiate", "/sync"]
        calls += ["/complete"] if manifest.login.second_factors else []
        return calls + (["/logout"] if manifest.capabilities and manifest.capabilities.logout else [])

    def test_the_manifest_is_inside_the_contract_and_describes_this_connector(self):
        with self._client() as client:
            manifest = self.manifest(client)
        routes = {path for method, path in self._routes() if method == "POST"}
        self.assertLessEqual(set(self._calls(manifest)), routes, "a call the manifest promises has no route")
        fields = {field.id: field for field in manifest.login.fields}
        self.assertLessEqual(set(self.login), set(fields), "`login` names a field the form does not have")
        for field in fields.values():
            if field.required:
                self.assertIn(field.id, self.login, "`login` lacks a required field of the form")

    def test_a_malformed_body_is_answered_400_invalid_data(self):
        with self._client() as client:
            for path in self._calls(self.manifest(client)):
                for body in (b"{", b"[]", b'"text"', b"{}", b""):
                    with self.subTest(path=path, body=body):
                        self.assert_coded(self.post(client, path, content=body), INVALID_DATA, 400)

    def test_a_session_the_connector_did_not_write_is_invalid_session_state(self):
        with self._client() as client:
            calls = [path for path in self._calls(self.manifest(client)) if path in ("/sync", "/logout")]
            for path in calls:
                for unreadable in ("not a session state", encode_session({}), encode_session({"not": "mine"})):
                    with self.subTest(path=path, unreadable=unreadable):
                        answer = self.post(client, path, {"sessionState": unreadable})
                        self.assert_coded(answer, INVALID_SESSION_STATE, 400)

    def test_a_second_factor_nobody_asked_for_is_an_expired_attempt(self):
        with self._client() as client:
            if "/complete" not in self._calls(self.manifest(client)):
                self.skipTest("the connector asks for no second factor")
            answer = self.post(client, "/complete", {"processId": "no-such-attempt", "code": "000000"})
        self.assert_coded(answer, AUTH_ATTEMPT_EXPIRED)

    def test_the_fixtures_sync_into_a_snapshot_picsou_would_write(self):
        with self._client() as client:
            manifest = self.manifest(client)
            synced = self.post(client, "/sync", {"sessionState": self.sign_in(client, manifest)})
            if "/logout" in self._calls(manifest):
                left = self.post(client, "/logout", {"sessionState": self.sign_in(client, manifest)})
                self.assertIn(left.status_code, range(200, 300))
        self.assertEqual(synced.status_code, 200)
        # Strict: an unknown field, a number where a decimal string is due or an id out of
        # bounds fails here as it would in Picsou.
        answer = SyncAnswer.read(synced.json())
        self.assertIsNone(answer.snapshot.refusal())
        self.assertTrue(answer.snapshot.accounts, "the fixtures hold no account")
        for account in answer.snapshot.accounts:
            self.assertIn(account.type, manifest.account_types, "an account type the manifest does not declare")
            if account.transactions is not None:
                self.assertTrue(manifest.capabilities and manifest.capabilities.transactions,
                                "operations are sent without the `transactions` capability")

    def test_no_credential_is_echoed_in_an_answer_or_a_log(self):
        records: list[logging.LogRecord] = []
        handler = logging.Handler(level=logging.INFO)
        handler.emit = records.append
        # The root logger, and the loggers that keep their lines from it.
        apart = [log for log in logging.root.manager.loggerDict.values()
                 if isinstance(log, logging.Logger) and not log.propagate]
        for log in (logging.root, *apart):
            log.addHandler(handler)
            self.addCleanup(log.removeHandler, handler)
        self.addCleanup(logging.root.setLevel, logging.root.level)
        logging.root.setLevel(logging.INFO)  # what a sidecar logs once started
        wrong = {field: f"wrong-{field}-marker" for field in self.login}
        typed = [self.code]
        with self._client() as client:
            manifest = self.manifest(client)
            session = self.sign_in(client, manifest)
            self.post(client, "/sync", {"sessionState": session})
            if "/logout" in self._calls(manifest):
                self.post(client, "/logout", {"sessionState": session})
            # A refusal is where an input is most easily repeated: a login the provider
            # refuses, a wrong code, and a body FastAPI's own 422 would quote back.
            self.post(client, "/initiate", {"fields": wrong, "locale": "en"})
            self.post(client, "/initiate", {"fields": list(self.login.values()), "locale": "en"})
            self.post(client, "/initiate", {"fields": {**self.login, "notAField": "x"}, "locale": "en"})
            if "/complete" in self._calls(manifest):
                started = self.post(client, "/initiate", {"fields": self.login, "locale": "en"}).json()
                # A code is only typed when this login asks for one: not for an approval in an app.
                for factor in manifest.login.second_factors or []:
                    if started["mfaRequired"] and factor.id == started.get("mfaType") and factor.type == "code":
                        # Refused by its value and not by its form, where a connector would log it.
                        typed.append(self.wrong_code(factor))
                        refused = self.post(client, "/complete", {"processId": started["processId"], "code": typed[-1]})
                        self.assert_coded(refused)
                        self.assertNotEqual(refused.json()["detail"], INVALID_DATA, "the wrong code was refused by its form")
                self.post(client, "/complete", {"processId": "no-such-attempt", "code": self.code})
                self.post(client, "/complete", {"processId": [self.code]})
        # The value of a select is one of a few public choices, not a credential.
        chosen = {field.id for field in manifest.login.fields if field.type == "select"}
        secrets = [value for sent in (self.login, wrong) for field, value in sent.items() if field not in chosen]
        said = self.said + [logging.Formatter().format(record) for record in records]
        for secret in (*secrets, *typed, TEST_KEY):
            # A session may hold it as JSON writes it: an accent or a quote escaped.
            forms = {secret, json.dumps(secret)[1:-1]} if secret else set()
            for text in said:
                self.assertFalse(any(form in text for form in forms), f"a credential is echoed in: {text[:200]}")
