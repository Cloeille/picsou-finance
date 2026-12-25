"""Routes and sign-in lifecycle with a fake browser: nothing reaches the bank."""

import asyncio
import os
import unittest
from unittest.mock import patch

from fastapi import HTTPException
from fastapi.testclient import TestClient
from picsou_sidecar import KEY_ENV, KEY_HEADER

import accounts_parser as ap
import bank
import main
import snapshot
from client import LoginRefused


class Context:
    async def cookies(self):
        return [{"name": "a", "value": "b", "domain": ".particuliers.sg.fr"},
                {"name": "t", "value": "u", "domain": ".tracker.example"}]


class Session:
    def __init__(self, refusal=None, answers=(True,)):
        self.refusal, self.answers = refusal, list(answers)

    async def sign_in(self, identifier, code):
        if self.refusal:
            raise LoginRefused(self.refusal)
        return True

    async def validated(self):
        return self.answers.pop(0) if self.answers else False

    async def open_space(self):
        pass


def make(session, result=None, closed=None):
    closed = [] if closed is None else closed

    async def launch(cookies=None):
        return {"context": Context(), "session": session, "created_at": 9e9}

    async def dispose(state):
        closed.append(state)

    async def read(_):
        if isinstance(result, Exception):
            raise result
        return result or {"accounts": [], "unsupported": []}

    return bank.Bank(launch, dispose, read), closed


class Lifecycle(unittest.TestCase):
    def test_sign_in_approval_and_first_read(self):
        async def run():
            client, closed = make(Session(answers=[False, True]), {"accounts": [1], "unsupported": []})
            with patch.object(bank, "POLL_SECONDS", 0):
                started = await client.initiate("12345678", "123456")
                state = await client.complete(started["processId"])
            self.assertNotIn("tracker", state)
            self.assertEqual((await client.accounts(state))["accounts"], [1])
            self.assertEqual(len(closed), 1)
            with self.assertRaises(HTTPException) as again:
                await client.complete(started["processId"])
            self.assertEqual(again.exception.detail, "AUTH_ATTEMPT_EXPIRED")
        asyncio.run(run())

    def test_refusal_closes_the_browser_and_timeout_is_declared(self):
        async def run():
            client, closed = make(Session(refusal="echec_authent"))
            with self.assertRaises(HTTPException) as refused:
                await client.initiate("12345678", "123456")
            self.assertEqual((refused.exception.detail, len(closed)), ("INVALID_CREDENTIALS", 1))
            client, closed = make(Session(answers=[]))
            with patch.object(bank, "APPROVAL_SECONDS", 0):
                started = await client.initiate("12345678", "123456")
                with self.assertRaises(HTTPException) as late:
                    await client.complete(started["processId"])
            self.assertEqual((late.exception.detail, len(closed)), ("APP_VALIDATION_TIMEOUT", 1))
        asyncio.run(run())

    def test_a_failed_read_is_reported_by_the_sync(self):
        async def run():
            client, _ = make(Session(), ap.FormatChanged("x"))
            state = await client.complete((await client.initiate("12345678", "123456"))["processId"])
            with self.assertRaises(HTTPException) as read:
                await client.accounts(state)
            self.assertEqual(read.exception.detail, "PORTFOLIO_INCOMPLETE")
        asyncio.run(run())


class Routes(unittest.TestCase):
    def test_bad_input_is_never_echoed(self):
        with patch.dict(os.environ, {KEY_ENV: "k"}), TestClient(main.app) as client:
            for path, body, detail in (("/initiate", {"identifier": "1", "code": "999999"}, "INVALID_REQUEST"),
                                       ("/accounts", {"sessionState": "{}"}, "INVALID_SESSION_STATE")):
                answer = client.post(path, json=body, headers={KEY_HEADER: "k"})
                self.assertEqual((answer.status_code, answer.json()), (400, {"detail": detail}))


class Snapshot(unittest.TestCase):
    def test_kinds_representation_and_unsupported(self):
        def item(number, product, life=False, role="TITULAIRE", balance=100, iban=None):
            entry = {
                "numeroCompteFormate": number,
                "id": number,
                "idTechnique": number,
                "labelToDisplay": product,
                "produit": product,
                "assuranceVie": life,
                "groupeRoleDTO": role,
                "ferme": False,
                "soldes": {"soldeActuel": balance, "devise": "EUR"},
            }
            if iban is not None:
                entry["iban"] = iban
            return entry

        class Fake:
            async def accounts(self):
                return {"commun": {"statut": "ok"}, "donnees": {"syntheseParGroupeProduit": [{"prestations": [
                    item("00050123456", "COMPTE_COURANT", iban="FR76 3000 3012 3400 0501 2345 699"),
                    item("1", "LIVRETA", role="REPRESENTATION"),
                    item("2", "LDD"),
                    item("3", "LEP"),
                    item("4", "AV", life=True),
                    item("5", "COMPTE_TITRE_GENERAL", balance=0),
                ]}]}}

        got = asyncio.run(snapshot.read(Fake()))
        self.assertEqual([a["externalId"] for a in got["accounts"]], ["sg_00050123456", "sg_1", "sg_2"])
        self.assertEqual(got["accounts"][0]["iban"], "FR7630003012340005012345699")
        self.assertTrue(got["accounts"][1]["name"].endswith("(représentation)"))
        self.assertEqual(
            got["unsupported"],
            [
                {"externalId": "sg_3", "familyCode": "LEP"},
                {"externalId": "sg_4", "familyCode": "AV"},
                {"externalId": "sg_5", "familyCode": "COMPTE_TITRE_GENERAL"},
            ],
        )


if __name__ == "__main__":
    unittest.main()
