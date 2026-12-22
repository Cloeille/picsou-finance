"""A login approved in the DEGIRO app: the sidecar waits for it instead of failing on the HTTP 202 (#1042)."""

import json
import os
import unittest
from unittest.mock import patch

import httpx
from fastapi.testclient import TestClient

import main

HEADERS = {"X-Picsou-Sidecar-Key": "test-key"}
TOKEN = "synthetic-in-app-token"
NEEDED = httpx.Response(202, json={"status": 12, "statusText": "inAppTOTPNeeded", "inAppToken": TOKEN},
                        headers={"Set-Cookie": "affinity=node1; Path=/"})
# What DEGIRO answers until the member taps.
PENDING = httpx.Response(400, json={"status": 3, "statusText": "badCredentials"})
APPROVED = httpx.Response(200, json={"status": 0, "statusText": "success", "sessionId": "ABC.prod_1"})


class ApprovalTest(unittest.TestCase):
    def setUp(self):
        self.polls = []
        self.answers = []
        for patcher in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": "test-key"}),
            patch.object(main, "APPROVAL_POLL_SECONDS", 0.001),
            patch.object(main, "_client", lambda: httpx.AsyncClient(
                base_url=main.DEGIRO_BASE, transport=httpx.MockTransport(self.degiro))),
        ):
            patcher.start()
            self.addCleanup(patcher.stop)

    def degiro(self, request):
        if request.url.path == "/login/secure/login":
            return NEEDED
        if request.url.path == "/login/secure/login/in-app":
            self.polls.append(request)
            answer = self.answers.pop(0) if len(self.answers) > 1 else self.answers[0]
            if isinstance(answer, Exception):
                raise answer
            return answer
        self.assertEqual(request.url.path, "/pa/secure/client")
        return httpx.Response(200, json={"data": {"intAccount": 31415926}})

    def log_in(self):
        with TestClient(main.app) as client:
            started = client.post("/initiate", json={"username": "synthetic", "password": "synthetic"},
                                  headers=HEADERS)
            self.assertEqual(started.status_code, 200, started.text)
            process_id = started.json().pop("processId")
            self.assertEqual(started.json(),
                             {"processId": process_id, "totpRequired": False, "approvalRequired": True})
            return client.post("/complete", json={"processId": process_id, "code": None}, headers=HEADERS)

    def test_the_login_ends_once_the_member_approved(self):
        cookie = httpx.Response(200, json={"status": 0}, headers={"Set-Cookie": "JSESSIONID=ABC.prod_1; Path=/"})
        for approved in (APPROVED, cookie):
            with self.subTest(cookie=approved is cookie):
                self.polls.clear()
                self.answers = [PENDING, httpx.ReadTimeout("slow"), httpx.Response(502, text="<html>"), approved]
                answer = self.log_in()
                self.assertEqual(answer.status_code, 200, answer.text)
                self.assertEqual(json.loads(answer.json()["sessionBlob"]),
                                 {"sessionId": "ABC.prod_1", "intAccount": 31415926})
                self.assertEqual(len(self.polls), 4)
                self.assertEqual(json.loads(self.polls[0].content)["inAppToken"], TOKEN)
                self.assertIn("affinity=node1", self.polls[0].headers["cookie"])

    def test_a_refusal_in_the_app_ends_the_wait(self):
        for text in ("inAppTOTPDeclined", "inAppTOTPInvalid"):
            with self.subTest(text=text):
                self.polls.clear()
                self.answers = [httpx.Response(400, json={"statusText": text})]
                self.assertEqual(self.log_in().status_code, 401)
                self.assertEqual(len(self.polls), 1)

    def test_an_approval_that_never_comes_ends_the_wait(self):
        self.answers = [PENDING]
        with patch.object(main, "APPROVAL_TIMEOUT_SECONDS", 0.05):
            self.assertEqual(self.log_in().status_code, 401)

    def test_the_approval_token_is_not_logged(self):
        self.answers = [APPROVED]
        with self.assertLogs("degiro-auth", level="INFO") as logs:
            self.log_in()
        self.assertNotIn(TOKEN, "\n".join(logs.output))


if __name__ == "__main__":
    unittest.main()
