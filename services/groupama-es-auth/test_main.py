"""Drive a synthetic portal in Chromium. No bank request leaves the browser."""

import json
import os
import unittest
from unittest.mock import patch

from fastapi.testclient import TestClient
from picsou_sidecar import KEY_ENV, KEY_HEADER

import main
from test_portfolio import plan, ROW

LOGIN = """<div id="cookieLB"><button onclick="this.parentNode.remove()">Refuser les cookies</button></div>
<form id="bloc_ident" method="post">
<input name="_cm_user"><input name="_cm_pwd" type="password">
<span id="login-submit"><a href="#" onclick="document.forms[0].submit();return false">Connexion</a></span>
</form>"""
MFA_PATH = main.ORIGIN + main.SAVER + "premiers-pas/authentification-forte/index.html"
MFA = """<form method="post"><input name="otp_password"><input type="submit" value="Valider"></form>"""


class PortalTest(unittest.TestCase):
    def setUp(self):
        self.home = main.ORIGIN + main.SAVER + "index.html"
        self.landing = MFA_PATH
        self.login_form = LOGIN
        self.otp_form = MFA
        self.posts = []
        self.expired = False
        real_open = main.open_page

        async def offline_browser(resources, cookies=None):
            page = await real_open(resources, cookies)
            await page.context.set_offline(True)
            await page.context.route("**/*", self.portal)
            return page

        self.enterContext(patch.object(main, "open_page", offline_browser))
        self.enterContext(patch.dict(os.environ, {KEY_ENV: "test-key"}))
        self.client = self.enterContext(TestClient(main.app, headers={KEY_HEADER: "test-key"}))

    async def portal(self, route):
        url = route.request.url
        post = route.request.method == "POST"
        if post:
            self.posts.append(url)
        # Playwright only intercepts the first leg of an HTTP redirect.
        # Keep every document local, including the page after the POST.
        target = url
        if url == main.LOGIN and post:
            target = self.landing
        if url == MFA_PATH and post and route.request.post_data == "otp_password=001234":
            target = self.home
        if url == main.POSITIONS and self.expired:
            return await route.fulfill(status=401)
        navigation = f"<script>history.replaceState(null, '', '{target}')</script>"
        url = target
        if url == main.POSITIONS:
            headers = await route.request.all_headers()
            if "IdSes=active" not in headers.get("cookie", ""):
                return await route.fulfill(status=401)
            body = plan(ROW)
        elif url == main.LOGIN:
            body = self.login_form
        elif url == MFA_PATH:
            body = self.otp_form + ('<p role="alert">Code invalide</p>' if post and route.request.url == MFA_PATH else '')
        elif url == self.home:
            body = "Tableau de bord"
        else:
            return await route.abort()
        cookie = "active" if url == self.home else "anonymous"
        await route.fulfill(content_type="text/html; charset=utf-8", body=navigation + body,
                            headers={"Set-Cookie": f"IdSes={cookie}; Secure; HttpOnly; Path=/"})

    def start(self):
        return self.client.post("/initiate", json={"login": "fixture", "password": "example"}).json()

    def test_anonymous_cookie_is_not_login_and_only_the_correct_code_unlocks_reads(self):
        start = self.start()
        self.assertTrue(start["mfaRequired"])
        self.assertNotIn("sessionState", start)
        data = {"processId": start["processId"], "code": "0000"}
        self.assertEqual(self.client.post("/complete", json=data).json(), {"detail": "INVALID_OTP"})
        data["code"] = "001234"
        session = self.client.post("/complete", json=data).json()
        self.assertEqual(self.client.post("/complete", json=data).status_code, 410)
        self.assertEqual(self.client.post("/positions", json=session).json()[0]["balanceEur"], "1200.50")
        self.expired = True
        self.assertEqual(self.client.post("/positions", json=session).json(), {"detail": "SESSION_EXPIRED"})
        self.assertEqual(self.posts, [main.LOGIN, MFA_PATH, MFA_PATH])

    def test_direct_login_only_keeps_the_portal_cookies(self):
        self.landing = self.home
        result = self.start()
        self.assertFalse(result["mfaRequired"])
        self.assertEqual([c["name"] for c in json.loads(result["sessionState"])], ["IdSes"])
        self.assertNotIn("example", str(result))

    def test_pending_logins_cannot_starve_existing_sessions(self):
        self.landing = self.home
        session = {"sessionState": self.start()["sessionState"]}
        self.landing = MFA_PATH
        for _ in range(2):
            self.assertTrue(self.start()["mfaRequired"])
        self.assertEqual(self.start(), {"detail": "UPSTREAM_UNAVAILABLE"})
        self.assertEqual(self.client.post("/positions", json=session).status_code, 200)
        self.assertEqual(self.posts, [main.LOGIN] * 3)

    def test_rejected_credentials_stop_after_one_submission(self):
        self.landing = main.LOGIN
        self.login_form += '<p id="ident-error-message">Identifiant ou mot de passe incorrect</p>'
        self.assertEqual(self.start(), {"detail": "INVALID_CREDENTIALS"})
        self.assertEqual(self.posts, [main.LOGIN])

    def test_interactive_challenge_stops_login_without_retrying(self):
        self.landing = main.LOGIN
        self.login_form += '<iframe src="/recaptcha/enterprise/bframe" srcdoc="Challenge"></iframe>'
        self.assertEqual(self.start(), {"detail": "CAPTCHA_BLOCKED"})
        self.assertEqual(self.posts, [main.LOGIN])

    def test_a_submit_override_cannot_put_the_code_in_a_url(self):
        self.otp_form = MFA.replace('type="submit"', 'type="submit" formmethod="get"')
        data = {"processId": self.start()["processId"], "code": "001234"}
        self.assertEqual(self.client.post("/complete", json=data).json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})
        self.assertEqual(self.posts, [main.LOGIN])

    def test_cancel_releases_only_the_named_browser_even_after_an_invalid_code(self):
        first = self.start()["processId"]
        second = self.start()["processId"]
        self.assertEqual(self.client.post("/complete", json={"processId": first, "code": "0000"}).status_code, 401)
        self.assertEqual(self.client.post("/cancel", json={"processId": first}).status_code, 204)
        self.assertEqual(self.client.post("/cancel", json={"processId": first}).status_code, 204)
        self.assertEqual(self.client.post("/complete", json={"processId": first, "code": "001234"}).status_code, 410)
        third = self.start()["processId"]
        self.assertNotEqual(first, third)
        self.assertEqual(self.client.post("/complete", json={"processId": second, "code": "001234"}).status_code, 200)
        self.assertEqual(self.client.post("/cancel", json={"processId": third}).status_code, 204)

    def test_initiation_reclaims_both_abandoned_sms_slots(self):
        abandoned = [self.start()["processId"] for _ in range(2)]
        self.assertTrue(main.login_slots.locked())
        with patch.object(main.pending, "ttl_seconds", -1):
            replacement = self.start()["processId"]
        self.assertFalse(main.login_slots.locked())
        for process in abandoned:
            data = {"processId": process, "code": "001234"}
            self.assertEqual(self.client.post("/complete", json=data).status_code, 410)
        self.assertEqual(self.client.post("/cancel", json={"processId": replacement}).status_code, 204)
        self.assertEqual(self.posts, [main.LOGIN] * 3)

    def test_expired_challenge_releases_the_browser(self):
        data = {"processId": self.start()["processId"], "code": "1234"}
        with patch.object(main.pending, "ttl_seconds", -1):
            self.assertEqual(self.client.post("/complete", json=data).status_code, 410)
        self.assertEqual(self.posts, [main.LOGIN])

    def test_changed_login_action_never_receives_credentials(self):
        self.login_form = LOGIN.replace("<form ", '<form action="https://elsewhere.invalid/" ')
        self.assertEqual(self.start(), {"detail": "UPSTREAM_FORMAT_CHANGED"})
        self.assertEqual(self.posts, [])

    def test_invalid_input_never_echoes_a_secret_or_launches_a_browser(self):
        with patch.object(main, "open_page") as launch:
            for path, data, error in [
                ("/initiate", {"login": "", "password": "example"}, "INVALID_DATA"),
                ("/complete", {"processId": "p", "code": "abc"}, "INVALID_OTP"),
                ("/positions", {"sessionState": "[]"}, "INVALID_SESSION_STATE"),
                ("/positions", {"sessionState": "secret", "password": "example"}, "INVALID_DATA"),
            ]:
                self.assertEqual(self.client.post(path, json=data).json(), {"detail": error})
            launch.assert_not_called()
