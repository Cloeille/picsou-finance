"""The E*TRADE sidecar keeps the shared sidecar-key contract."""

import os
import unittest
from unittest.mock import patch

from fastapi.testclient import TestClient

from picsou_sidecar import KEY_HEADER, contract

import main


class SidecarAuthTest(contract.SidecarAuthContract):
    app = main.app


class InvalidBodyTest(unittest.TestCase):
    def test_authorised_invalid_body_uses_the_fixed_validation_envelope(self):
        with (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": "test-key"}),
            TestClient(main.app) as client,
        ):
            response = client.post(
                "/accounts",
                json={"sessionState": {}},
                headers={KEY_HEADER: "test-key"},
            )
        self.assertEqual(response.status_code, 400)
        self.assertEqual(response.json(), {"detail": "INVALID_DATA"})


if __name__ == "__main__":
    unittest.main()
