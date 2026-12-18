"""A refused account list means the bank dropped the session, not a changed format."""

import asyncio
import json
import unittest

import client


class FakePage:
    def __init__(self, body, status=200):
        self.body = body
        self.status = status

    async def evaluate(self, _script, _arg):
        return [self.status, self.body]


class SessionExpiredTest(unittest.TestCase):
    def accounts(self, document):
        return asyncio.run(client.SgSession(FakePage(json.dumps(document))).accounts())

    def test_refusal_is_session_expired(self):
        with self.assertRaises(client.SessionExpired):
            self.accounts({"commun": {"statut": "ko", "raison": "session_expiree"}})

    def test_503_is_transient_bank_error_not_session_expired(self):
        with self.assertRaises(client.BankError) as ctx:
            asyncio.run(client.SgSession(FakePage("unavailable", status=503)).accounts())
        self.assertNotIsInstance(ctx.exception, client.SessionExpired)

    def test_answer_is_returned(self):
        document = {"commun": {"statut": "ok"}, "donnees": {}}
        self.assertEqual(self.accounts(document), document)


if __name__ == "__main__":
    unittest.main()
