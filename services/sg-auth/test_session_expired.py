"""A refused account list means the bank dropped the session, not a changed format."""

import asyncio
import json
import unittest

import client


class FakePage:
    def __init__(self, body):
        self.body = body

    async def evaluate(self, _script, _arg):
        return [200, self.body]


class SessionExpiredTest(unittest.TestCase):
    def accounts(self, document):
        return asyncio.run(client.SgSession(FakePage(json.dumps(document))).accounts())

    def test_refusal_is_a_bank_error(self):
        with self.assertRaises(client.BankError):
            self.accounts({"commun": {"statut": "ko", "raison": "session_expiree"}})

    def test_answer_is_returned(self):
        document = {"commun": {"statut": "ok"}, "donnees": {}}
        self.assertEqual(self.accounts(document), document)


if __name__ == "__main__":
    unittest.main()
