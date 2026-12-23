"""The routes the backend calls besides /remote: /sync, /progress and DELETE /session."""

import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from fastapi.testclient import TestClient

from picsou_sidecar import KEY_HEADER

import main
import remote

KEY = "test-key"
SNAPSHOT = {"accounts": [{"externalId": "pocket-1", "name": "Revolut EUR", "balance": 12.5}]}


class SyncRoutesTest(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        for target in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY, "REVOLUT_PROFILES_DIR": self.root.name}),
            patch.object(remote, "attempts", remote.Attempts()),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.headers = {KEY_HEADER: KEY}

    def client(self):
        return TestClient(main.app)

    def test_sync_returns_the_snapshot_once_then_session_expired(self):
        remote.attempts.store_snapshot("member-42", SNAPSHOT)
        with self.client() as client:
            first = client.post("/sync", headers=self.headers, json={"memberId": "42"})
            self.assertEqual((first.status_code, first.json()), (200, SNAPSHOT))
            second = client.post("/sync", headers=self.headers, json={"memberId": "42"})
            self.assertEqual((second.status_code, second.json()), (401, {"error": "SESSION_EXPIRED"}))

    def test_sync_without_a_snapshot_or_for_another_member_is_session_expired(self):
        remote.attempts.store_snapshot("member-42", SNAPSHOT)
        with self.client() as client:
            other = client.post("/sync", headers=self.headers, json={"memberId": "43"})
            self.assertEqual((other.status_code, other.json()), (401, {"error": "SESSION_EXPIRED"}))
            self.assertIsNotNone(remote.attempts.take_snapshot("member-42"))

    def test_sync_ignores_the_former_login_fields(self):
        remote.attempts.store_snapshot("member-42", SNAPSHOT)
        body = {"memberId": "42", "phoneNumber": "+336****0000", "passcode": "000000", "allowLogin": False}
        with self.client() as client:
            self.assertEqual(client.post("/sync", headers=self.headers, json=body).json(), SNAPSHOT)

    def test_sync_rejects_a_body_without_member_id_with_400(self):
        with self.client() as client:
            self.assertEqual(client.post("/sync", headers=self.headers, json={}).status_code, 400)

    def test_sync_after_the_ttl_is_session_expired(self):
        remote.attempts.store_snapshot("member-42", SNAPSHOT)
        later = remote._clock() + remote.SNAPSHOT_TTL_SECONDS + 1
        with self.client() as client, patch.object(remote, "_clock", return_value=later):
            self.assertEqual(client.post("/sync", headers=self.headers, json={"memberId": "42"}).status_code, 401)

    def test_progress_has_the_former_shape(self):
        with self.client() as client:
            self.assertEqual(client.get("/progress/42", headers=self.headers).json(), {"phase": None})
            remote.attempts.set_progress("member-42", "HARVESTING", accountsFound=3)
            body = client.get("/progress/42", headers=self.headers).json()
            self.assertEqual((body["phase"], body["accountsFound"]), ("HARVESTING", 3))
            self.assertIsInstance(body["updatedAt"], float)

    def test_delete_session_forgets_the_profile_the_snapshot_and_the_progress(self):
        profile = os.path.join(self.root.name, "member-42")
        os.makedirs(profile)
        remote.attempts.store_snapshot("member-42", SNAPSHOT)
        remote.attempts.set_progress("member-42", "HARVESTING")
        with self.client() as client:
            response = client.delete("/session/42", headers=self.headers)
            self.assertEqual((response.status_code, response.json()), (200, {"cleared": True}))
            self.assertFalse(os.path.exists(profile))
            self.assertIsNone(remote.attempts.take_snapshot("member-42"))
            self.assertEqual(client.get("/progress/42", headers=self.headers).json(), {"phase": None})
            self.assertEqual(client.delete("/session/42", headers=self.headers).json(), {"cleared": False})

    def test_delete_session_refuses_an_id_that_is_not_a_member_id(self):
        with self.client() as client:
            for member_id in ("0", "042", "4x", "-1"):
                with self.subTest(member_id=member_id):
                    self.assertEqual(client.delete(f"/session/{member_id}", headers=self.headers).status_code, 400)

    def test_every_route_is_behind_the_sidecar_key(self):
        with self.client() as client:
            for method, path in (("POST", "/sync"), ("GET", "/progress/42"), ("DELETE", "/session/42")):
                with self.subTest(path=path):
                    self.assertEqual(client.request(method, path).status_code, 401)


class WiringTest(unittest.TestCase):
    def test_the_app_module_applies_the_shared_hardening_before_serving(self):
        source = (Path(main.__file__).parent / "main.py").read_text(encoding="utf-8")
        self.assertIn("from picsou_sidecar.remote_browser import hardening", source)
        self.assertLess(source.index("hardening.make_undumpable()"), source.index("app = create_app("))

    def test_the_dockerfile_ships_the_revolut_modules_and_no_copy_of_the_shared_ones(self):
        here = Path(main.__file__).parent
        copy = next(line for line in (here / "Dockerfile").read_text(encoding="utf-8").splitlines() if line.startswith("COPY --chown=revoauth:revoauth main.py"))
        files = copy.split()
        self.assertEqual(sorted(files[2:-1]), ["harvest.py", "main.py", "remote.py", "session.py"])
        for moved in ("hardening.py", "display.py", "firefox_profile.py", "captcha.py"):
            self.assertFalse((here / moved).exists(), f"{moved} is not a Revolut module any more")


if __name__ == "__main__":
    unittest.main()
