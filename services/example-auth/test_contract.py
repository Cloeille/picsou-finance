"""The example connector keeps the external connector contract, and the sidecar key's."""

import unittest

from picsou_sidecar import contract

import main


class ContractTest(contract.ExternalConnectorContract):
    app = main.app
    # What opens the invented provider. Neither value appears in provider.json.
    login = {"email": "ada.contract@example.org", "password": main.PASSWORD}
    code = main.CODE


if __name__ == "__main__":
    unittest.main()
