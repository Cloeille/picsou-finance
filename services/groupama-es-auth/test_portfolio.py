"""Offline DOM checks using synthetic Euro-Information tables."""

import unittest

from fastapi import HTTPException
from playwright.async_api import async_playwright

from portfolio import read_plans


def plan(rows, amount="1 200,50 €", name="Plan d'épargne entreprise"):
    return f"""<table>
        <tr><th><div>{name}</div></th>
            <td><span>Montant total estimé</span><br><span>{amount}</span></td></tr>
        <tr><td><table>
            <thead><tr><th>Nom du support</th><th>Montant</th><th>+/-</th></tr></thead>
            <tbody>{rows}</tbody>
        </table></td></tr>
    </table>"""


ROW = """<tr><td><a class="es_fund-clickable" href="?id=100">TotalEnergies Exemple</a></td>
    <td><span>Montant</span><span>1&nbsp;200,50 € <a href="#">1</a></span></td>
    <td><span id="gain:1:rootSpan">-2,5 %</span></td></tr>"""


class PortfolioTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        driver = await self.enterAsyncContext(async_playwright())
        browser = await driver.chromium.launch()
        self.addAsyncCleanup(browser.close)
        self.page = await browser.new_page(offline=True)

    async def read(self, html):
        await self.page.set_content(html)
        return await read_plans(self.page)

    async def test_only_pee_and_reconciled_funds_with_absolute_gain(self):
        rows = ROW + """<tr><td><a href="?id=200">TotalEnergies Exemple</a></td>
            <td>25,00 €</td><td><span id="gain:2:rootSpan">+5 %</span></td></tr>
            <tr><td>Versements pris en compte</td><td>100 €</td></tr>"""
        [pee] = await self.read(
            plan(ROW, name="PERCOL") + plan(rows, "1 225,50 €") +
            '<div id="dv::s::gain:1">Moins-value : -30,00 EUR</div>'
        )
        self.assertEqual((pee["planKind"], pee["balanceEur"], pee["snapshotComplete"]), ("PEE", "1225.50", True))
        first, second = pee["positions"]
        self.assertNotEqual(first["fundCode"], second["fundCode"])
        self.assertEqual((first["quantity"], first["unitValue"], first["valueEur"]), ("0", None, "1200.50"))
        self.assertEqual(first["pnlEur"], "-30.00")
        self.assertIsNone(second["pnlEur"])
        [again] = await self.read(plan(ROW.replace("gain:1", "gain:5")))
        self.assertEqual(pee["externalId"], again["externalId"])
        self.assertEqual(first["fundCode"], again["positions"][0]["fundCode"])

    async def test_typography_is_not_part_of_the_id_and_split_minus_signs_survive(self):
        [first] = await self.read(plan(ROW, name="PEE"))
        [again] = await self.read(
            plan(ROW, name="P.E.E.").replace("</div></th>", "</div><span>2026</span></th>")
            + '<div id="dv::s::gain:1">Moins-value : −<b>100 €</b></div>'
        )
        self.assertEqual(first["externalId"], again["externalId"])
        self.assertEqual(again["positions"][0]["pnlEur"], "-100")

    async def test_gain_cannot_discard_an_earlier_amount_in_the_same_fragment(self):
        for gain in ("Gain : 30 € Frais : 2 €", "Gain 30 EUR Frais : 2 €", "30EUR Frais : 2 EUR"):
            with self.subTest(gain=gain):
                with self.assertRaises(HTTPException) as error:
                    await self.read(plan(ROW) + f'<div id="dv::s::gain:1">{gain}</div>')
                self.assertEqual(error.exception.detail, "UPSTREAM_FORMAT_CHANGED")

        [pee] = await self.read(plan(ROW) + '<div id="dv::s::gain:1">Plus-value : 30EUR</div>')
        self.assertEqual(pee["positions"][0]["pnlEur"], "30")

    async def test_unmarked_funds_and_explicit_totals(self):
        rows = """<tr><td>Support test</td><td>20,00 €</td></tr>
                  <tr><td>Total du compte</td><td>20,00 €</td></tr>"""
        pee, closed = await self.read(plan(rows, "20 €", "PEE") + plan("", "0 €", "P.E.E. Exemple"))
        self.assertEqual([p["label"] for p in pee["positions"]], ["Support test"])
        self.assertEqual((closed["balanceEur"], closed["positions"]), ("0", []))

    async def test_incomplete_or_ambiguous_snapshot_is_never_imported(self):
        for html in (
            plan(ROW, "1 210 €"), plan(ROW) + plan(ROW), plan(ROW + ROW, "2401 €"),
            plan(ROW) + plan("", name="Autre PEE"), plan(ROW, name="PEG"),
            plan(ROW).split("Nom du support")[0], plan(ROW, "0,00 €"),
            plan("", "0 €").replace("Nom du support", "Autre"), plan("", "0,01 €"),
            plan(ROW.replace("1&nbsp;200,50 €", "<span>-</span>1 200,50 €")),
            plan(ROW.replace("1&nbsp;200,50 €", "1e3 €")),
            plan(ROW.replace("1&nbsp;200,50 €", "1200,50 %")),
            plan(ROW.replace("1&nbsp;200,50 €", "1200,50 €<span>50 €</span>")),
        ):
            with self.subTest(html=html), self.assertRaises(HTTPException) as error:
                await self.read(html)
            self.assertIn(error.exception.detail, ("PORTFOLIO_INCOMPLETE", "UPSTREAM_FORMAT_CHANGED"))
