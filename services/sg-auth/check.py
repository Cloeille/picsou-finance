"""Local live check: you sign in from your own terminal and compare with the bank's pages.

Amounts and names are printed on your screen only. /out/diag.json holds no value of yours.
"""

import asyncio
import getpass
import json
import sys

from playwright.async_api import async_playwright

import accounts_parser as ap
from client import SgSession


async def read(session, diag):
    accounts = ap.parse_accounts(await session.accounts())
    print(f"\n{len(accounts)} comptes lus :\n")
    for a in accounts:
        owner = "  [en représentation]" if a.represented else ""
        print(f"- {a.label} | {a.kind or 'type non pris en charge'} | …{a.number[-4:]} | "
              f"{a.balance:.2f} {a.currency}{owner}")
        diag.append({
            "product": a.product,
            "kind": a.kind,
            "represented": a.represented,
            "has_iban": a.iban is not None,
        })


def describe(error) -> str:
    """Only our own messages are shown: a browser error can quote what was typed."""
    own = type(error).__module__ in ("client", "accounts_parser", "virtual_pad")
    return f"{type(error).__name__}: {error}" if own else type(error).__name__


async def main():
    identifier = getpass.getpass("Identifiant client SG (8 chiffres, saisie masquée) : ").strip()
    code = getpass.getpass("Code secret (6 chiffres, saisie masquée) : ").strip()
    diag = []
    async with async_playwright() as p:
        browser = await p.chromium.launch(headless=True)
        context = await browser.new_context(locale="fr-FR", viewport={"width": 1280, "height": 900})
        session = SgSession(await context.new_page())
        try:
            print("Connexion…")
            if await session.sign_in(identifier, code):
                print("Validez la connexion dans votre application SG (5 minutes maximum)…")
                for _ in range(100):
                    if await session.validated():
                        break
                    await asyncio.sleep(3)
                else:
                    raise SystemExit("Pas de validation reçue.")
            await session.open_space()
            await read(session, diag)
        except SystemExit:
            raise
        except Exception as error:
            text = describe(error)
            diag.append({"stopped": text})
            print(f"Arrêt : {text}. Si la banque a refusé le code, ne relancez pas.")
        finally:
            with open("/out/diag.json", "w") as f:
                json.dump(diag, f, indent=1)
            await browser.close()


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
