"""Synthetic answers only: no value here comes from a real account."""

import unittest
from decimal import Decimal

import accounts_parser as ap


def ok(data):
    return {"commun": {"statut": "OK"}, "donnees": data}


def item(
    number="000 1",
    product="COMPTE_COURANT",
    life=False,
    role="TITULAIRE",
    closed=False,
    iban=None,
):
    entry = {
        "numeroCompteFormate": number,
        "labelToDisplay": "Compte test",
        "produit": product,
        "assuranceVie": life,
        "groupeRoleDTO": role,
        "ferme": closed,
        "idTechnique": "t-" + number,
        "id": "p-" + number,
        "soldes": {"soldeActuel": Decimal("10.50"), "devise": "EUR"},
    }
    if iban is not None:
        entry["iban"] = iban
    return entry


def listing(*items):
    return ok({"syntheseParGroupeProduit": [{"prestations": list(items)}]})


class Accounts(unittest.TestCase):
    def test_kinds_roles_unsupported_and_closed_accounts(self):
        got = ap.parse_accounts(listing(
            item("000 1", iban="FR76 3000 3012 3400 0501 2345 699"),
            item("2", "LIVRETA"),
            item("3", "LDD", role="REPRESENTATION"),
            item("4", "LEP"),
            item("5", "ASSURANCE_VIE_X", life=True),
            item("6", "COMPTE_TITRE_GENERAL"),
            item("7", "NEW_THING"),
            item("8", closed=True),
        ))
        self.assertEqual([a.number for a in got], ["0001", "2", "3", "4", "5", "6", "7"])
        self.assertEqual(
            [a.kind for a in got],
            ["CHECKING", "LIVRET_A", "LDDS", None, None, None, None],
        )
        self.assertEqual(
            [a.represented for a in got],
            [False, False, True, False, False, False, False],
        )
        self.assertEqual(got[0].iban, "FR7630003012340005012345699")
        self.assertIsNone(got[1].iban)

    def test_refusals(self):
        null_number = dict(item("1"), numeroCompteFormate=None)
        str_ferme = dict(item("1"), ferme="false")
        str_life = dict(item("1"), assuranceVie="false")
        malformed_group = ok({
            "syntheseParGroupeProduit": [
                {"prestations": [item("1")]},
                {"prestations": {}},
            ]
        })
        for document in (
            {"commun": {"statut": "NOK"}},
            listing(),
            listing({"ferme": False}),
            listing(null_number),
            listing(str_ferme),
            listing(str_life),
            malformed_group,
            None,
        ):
            with self.assertRaises(ap.FormatChanged):
                ap.parse_accounts(document)


if __name__ == "__main__":
    unittest.main()
