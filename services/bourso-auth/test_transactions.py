"""Synthetic BoursoBank movements based on woob's published HTML selectors.

No fixture in this module is a capture from a customer account.
"""
import base64
from datetime import date
from decimal import Decimal
import unittest
from unittest import TestCase

import httpx

from accounts_parser import AccountsFormatError, parse_iban_page, parse_operations
from fixtures import RIB_HTML
from main import MAX_MOVEMENT_PAGES, _fetch_iban, _fetch_operations

# The identifier BoursoBank gives a card purchase it has authorised but not posted yet: base64 of
# {"id":"0011…eeff","d":"2026-10-12","ac":"ffee…1100","m":false}. Synthetic values.
CARD_AUTHORISATION_ID = (
    "eyJpZCI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwiZCI6IjIwMjYtMTAtMTIiLCJhYyI6ImZm"
    "ZWVkZGNjYmJhYTk5ODg3NzY2NTU0NDMzMjIxMTAwIiwibSI6ZmFsc2V9"
)
# The same token with "m":true.
MOVEMENT_TOKEN_ID = (
    "eyJpZCI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwiZCI6IjIwMjYtMTAtMTIiLCJhYyI6ImZm"
    "ZWVkZGNjYmJhYTk5ODg3NzY2NTU0NDMzMjIxMTAwIiwibSI6dHJ1ZX0="
)


class ParseOperationsTest(TestCase):
    def test_reads_an_iban_only_from_the_verified_rib_selector(self):
        self.assertEqual(parse_iban_page(RIB_HTML), "FR7630006000011234567890189")
        self.assertIsNone(parse_iban_page("<html>no rib</html>"))

    def test_signed_transactions_use_header_date_and_known_ids(self):
        html = """
        <ul class="list__movement">
          <li class="list__movement__range-summary" data-operations-next-pagination="token-2"></li>
          <li class="date-line">12 octobre 2026</li>
          <li data-id="op-1"><div class="list-operation-item__amount">− 24,90 €</div>
            <div class="list-operation-item__label-name">PAIEMENT CARTE BOULANGERIE</div>
            <span class="category">Carte bancaire</span></li>
          <li class="date-line">11 octobre 2026</li>
          <li data-custom-id="op-2"><div class="list-operation-item__amount">1 250,00 €</div>
            <div class="list-operation-item__label-name">VIR SALAIRE</div>
          </li>
        </ul>"""

        transactions, next_token = parse_operations(html, date(2026, 10, 1), date(2026, 10, 31))

        self.assertEqual(next_token, "token-2")
        self.assertEqual(
            transactions,
            [
                {
                    "externalId": "op-1",
                    "date": "2026-10-12",
                    "amount": Decimal("-24.90"),
                    "description": "PAIEMENT CARTE BOULANGERIE",
                    "counterparty": None,
                    "kind": "CARD",
                },
                {"externalId": "op-2", "date": "2026-10-11", "amount": Decimal("1250.00"),
                 "description": "VIR SALAIRE", "counterparty": None, "kind": "OTHER"},
            ],
        )

    def test_filters_by_date_and_refuses_an_unparseable_operation(self):
        html = """
        <ul class="list__movement">
          <li class="date-line">30 juin 2026</li>
          <li data-id="old"><div class="list-operation-item__amount">1,00 €</div>
            <div class="list-operation-item__label-name">OLD</div></li>
        </ul>"""
        transactions, _ = parse_operations(html, date(2026, 7, 1), date(2026, 10, 1))
        self.assertEqual(transactions, [])

        broken = '<ul class="list__movement"><li class="date-line">1 octobre 2026</li><li data-id="bad">x</li></ul>'
        with self.assertRaises(ValueError):
            parse_operations(broken, date(2026, 10, 1), date(2026, 10, 31))

    def test_requires_the_expected_container_but_accepts_an_explicit_empty_history(self):
        with self.assertRaises(AccountsFormatError):
            parse_operations("<html>logged in, but no movements widget</html>", date(2026, 10, 1), date(2026, 10, 31))

        self.assertEqual(
            parse_operations('<ul class="list__movement"></ul>', date(2026, 10, 1), date(2026, 10, 31)),
            ([], None),
        )

    def test_does_not_import_deferred_or_user_split_movements(self):
        html = """<ul class="list__movement">
          <li class="date-line">12 octobre 2026</li>
          <li class="list__movement__line--deffered" data-id="future"><div class="list-operation-item__amount">1,00 €</div>
            <div class="list-operation-item__label-name">VIR À VENIR</div></li>
          <li data-id="split"><div class="list__movement__line--block__split"></div>
            <div class="list-operation-item__amount">2,00 €</div>
            <div class="list-operation-item__label-name">ACHAT FRACTIONNÉ</div></li>
          <li data-id="booked"><div class="list-operation-item__amount">3,00 €</div>
            <div class="list-operation-item__label-name">VIR COMPTABILISÉ</div></li>
        </ul>"""

        transactions, _ = parse_operations(html, date(2026, 10, 1), date(2026, 10, 31))

        self.assertEqual([item["externalId"] for item in transactions], ["booked"])

    def test_a_card_purchase_listed_as_authorised_then_as_posted_is_imported_once(self):
        # The bank keeps the authorisation row until the purchase posts, two days later here, then
        # replaces it with a row that has another identifier and another label (#640).
        html = f"""<ul class="list__movement">
          <li class="date-line">14 octobre 2026</li>
          <li data-id="0123456789abcdef01234567"><div class="list-operation-item__amount">− 24,90 €</div>
            <div class="list-operation-item__label-name">Carte 12/10/26 Boulangerie Dupont Cb*1234</div></li>
          <li class="date-line">12 octobre 2026</li>
          <li data-id="{CARD_AUTHORISATION_ID}"><div class="list-operation-item__amount">− 24,90 €</div>
            <div class="list-operation-item__label-name">BOULANGERIE DUPONT PARIS FR</div></li>
        </ul>"""

        transactions, _ = parse_operations(html, date(2026, 10, 1), date(2026, 10, 31))

        self.assertEqual([item["externalId"] for item in transactions], ["0123456789abcdef01234567"])

    def test_a_token_identifier_that_is_not_a_card_authorisation_is_still_imported(self):
        html = f"""<ul class="list__movement">
          <li class="date-line">12 octobre 2026</li>
          <li data-id="{MOVEMENT_TOKEN_ID}"><div class="list-operation-item__amount">− 10,00 €</div>
            <div class="list-operation-item__label-name">PRLV SEPA ASSURANCE</div></li>
          <li data-id="bm90IGEgdG9rZW4"><div class="list-operation-item__amount">− 5,00 €</div>
            <div class="list-operation-item__label-name">VIR SEPA LOYER</div></li>
        </ul>"""

        transactions, _ = parse_operations(html, date(2026, 10, 1), date(2026, 10, 31))

        self.assertEqual([item["externalId"] for item in transactions], [MOVEMENT_TOKEN_ID, "bm90IGEgdG9rZW4"])

    def test_a_card_authorisation_is_recognised_with_or_without_base64_padding(self):
        # Both identifiers are base64 of {"m":false}: only that flag is read.
        html = """<ul class="list__movement">
          <li class="date-line">12 octobre 2026</li>
          <li data-id="eyJtIjpmYWxzZX0="><div class="list-operation-item__amount">− 1,00 €</div>
            <div class="list-operation-item__label-name">CAFE UN PARIS FR</div></li>
          <li data-id="eyJtIjpmYWxzZX0"><div class="list-operation-item__amount">− 2,00 €</div>
            <div class="list-operation-item__label-name">CAFE DEUX PARIS FR</div></li>
          <li data-id="0123456789abcdef01234567"><div class="list-operation-item__amount">− 3,00 €</div>
            <div class="list-operation-item__label-name">VIR SEPA LOYER</div></li>
        </ul>"""

        transactions, _ = parse_operations(html, date(2026, 10, 1), date(2026, 10, 31))

        self.assertEqual([item["externalId"] for item in transactions], ["0123456789abcdef01234567"])

    def test_an_identifier_nested_too_deep_to_decode_is_imported_as_an_ordinary_row(self):
        nested = base64.b64encode(b"[" * 100_000).decode()
        html = f"""<ul class="list__movement">
          <li class="date-line">12 octobre 2026</li>
          <li data-id="{nested}"><div class="list-operation-item__amount">− 1,00 €</div>
            <div class="list-operation-item__label-name">VIR SEPA LOYER</div></li>
        </ul>"""

        transactions, _ = parse_operations(html, date(2026, 10, 1), date(2026, 10, 31))

        self.assertEqual([item["externalId"] for item in transactions], [nested])


class FetchOperationsTest(unittest.IsolatedAsyncioTestCase):
    async def test_requests_the_ninety_day_window_and_follows_same_origin_tokens(self):
        requests = []

        def handler(request):
            requests.append(request)
            if "continuationToken" in request.url.query.decode():
                return httpx.Response(200, text='''<ul class="list__movement">
                    <li class="date-line">6 octobre 2026</li><li data-id="one">
                    <div class="list-operation-item__amount">1,00 €</div>
                    <div class="list-operation-item__label-name">VIR TEST</div></li></ul>''')
            return httpx.Response(200, text='''<ul class="list__movement">
                <li class="list__movement__range-summary" data-operations-next-pagination="token-2"></li>
                <li class="date-line">6 octobre 2026</li><li data-id="one">
                <div class="list-operation-item__amount">1,00 €</div>
                <div class="list-operation-item__label-name">VIR TEST</div></li></ul>''')

        async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as client:
            transactions, truncated = await _fetch_operations(
                client, "/compte/cav/" + "a" * 32 + "/", today=date(2026, 10, 6)
            )

        self.assertFalse(truncated)
        self.assertEqual(len(transactions), 1)
        self.assertEqual(len(requests), 2)
        self.assertTrue(requests[0].url.path.endswith("/mouvements"))
        self.assertEqual(requests[0].url.params.get("movementSearch[fromDate]"), "08/07/2026")
        self.assertEqual(requests[0].url.params.get("movementSearch[toDate]"), "06/10/2026")
        self.assertEqual(requests[0].url.params.get("movementSearch[advanced]"), "1")
        self.assertEqual(requests[1].url.params.get("continuationToken"), "token-2")
        self.assertEqual(requests[1].url.params.get("rumroute"), "accounts.bank.movements")
        self.assertEqual(requests[1].url.host, "clients.boursobank.com")

    async def test_repeated_continuation_token_stops_before_page_cap(self):
        requests = []
        page = '<ul class="list__movement"><li class="list__movement__range-summary" data-operations-next-pagination="loop"></li></ul>'

        def handler(request):
            requests.append(request)
            return httpx.Response(200, text=page)

        async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as client:
            _, incomplete = await _fetch_operations(
                client, "/compte/cav/" + "a" * 32 + "/", today=date(2026, 10, 6)
            )

        self.assertTrue(incomplete)
        self.assertEqual(len(requests), 2)

    async def test_the_rib_is_read_on_the_untyped_account_path(self):
        # #772: /compte/<type>/<id>/rib answers 404; /compte/<id>/rib serves the RIB.
        requests = []

        def handler(request):
            requests.append(request.url.path)
            return httpx.Response(200, text=RIB_HTML)

        async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as client:
            for href in (
                "/compte/cav/" + "a" * 32 + "/",
                "/compte/epargne/csl/" + "b" * 32 + "/",
                "https://clients.boursobank.com/compte/epargne/ldd/" + "c" * 32,
            ):
                self.assertEqual(await _fetch_iban(client, href), "FR7630006000011234567890189")
            with self.assertRaises(ValueError):
                await _fetch_iban(client, "/compte/cav/" + "a" * 32 + "/mouvements")

        self.assertEqual(
            requests,
            ["/compte/" + "a" * 32 + "/rib", "/compte/" + "b" * 32 + "/rib", "/compte/" + "c" * 32 + "/rib"],
        )

    async def test_operations_and_rib_do_not_follow_cross_origin_redirects(self):
        requests = []

        def handler(request):
            requests.append(request)
            return httpx.Response(302, headers={"Location": "https://evil.example/collect"})

        async with httpx.AsyncClient(
            transport=httpx.MockTransport(handler), follow_redirects=True
        ) as client:
            with self.assertRaises(httpx.HTTPStatusError):
                await _fetch_operations(client, "/compte/cav/" + "a" * 32 + "/", today=date(2026, 10, 6))
            with self.assertRaises(httpx.HTTPStatusError):
                await _fetch_iban(client, "/compte/cav/" + "a" * 32 + "/")

        self.assertEqual(len(requests), 2)
        self.assertTrue(all(request.url.host == "clients.boursobank.com" for request in requests))

    async def test_page_cap_is_reported_and_foreign_links_are_refused(self):
        requests = []

        def handler(request):
            requests.append(request)
            page = (
                '<ul class="list__movement"><li class="list__movement__range-summary" '
                f'data-operations-next-pagination="token-{len(requests)}"></li></ul>'
            )
            return httpx.Response(200, text=page)

        async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as client:
            _, truncated = await _fetch_operations(
                client, "/compte/cav/" + "a" * 32 + "/", today=date(2026, 10, 6)
            )
            self.assertTrue(truncated)
            self.assertEqual(len(requests), MAX_MOVEMENT_PAGES)
            with self.assertRaises(ValueError):
                await _fetch_operations(
                    client, "https://evil.example/compte/mouvements", today=date(2026, 10, 6)
                )
