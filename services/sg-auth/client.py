"""One member's read-only session on particuliers.sg.fr, driven through a real browser page.

The site's own script encrypts the secret code: this module only clicks the digits. The code is
submitted exactly once per session, because the bank blocks the access after a few refusals.
"""

import json
import re
from decimal import Decimal

import virtual_pad as vp

BASE = "https://particuliers.sg.fr"
LOGIN = BASE + "/icd/cbo/index-react-authsec.html"
ACCOUNTS = "/icd/cbo/data/liste-prestation-v2-authsec.json?an200_typePrestations=PRESTATIONS_AVEC_MONTANT"
REASON = re.compile(r"[A-Za-z_]{1,40}")


class LoginRefused(Exception):
    """The bank refused the sign-in. Never retried."""


class ValidationFailed(Exception):
    """The app validation did not complete."""


class BankError(Exception):
    """The bank could not be read."""


class SessionExpired(BankError):
    """The bank rejected the stored session."""


def _reason(document) -> str:
    value = str(((document or {}).get("commun") or {}).get("raison") or "")
    return value if REASON.fullmatch(value) else "unknown"


def _ok(document) -> bool:
    return str(((document or {}).get("commun") or {}).get("statut", "")).lower() == "ok"


def load(text: str):
    try:
        return json.loads(text, parse_float=Decimal)
    except ValueError:
        raise BankError("the bank did not answer with JSON") from None


class SgSession:
    def __init__(self, page):
        self.page = page
        self.transaction = None
        self._submitted = False

    async def sign_in(self, identifier: str, code: str) -> bool:
        """Submits the code once. True when an app validation is now waiting on the phone."""
        if self._submitted:
            raise LoginRefused("already_submitted")
        if not re.fullmatch(r"\d{8}", identifier) or not re.fullmatch(r"\d{6}", code):
            raise LoginRefused("format")
        page = self.page
        await page.goto(LOGIN, wait_until="domcontentloaded")
        await page.wait_for_selector("#user_id", timeout=45000)
        await page.wait_for_timeout(3000)
        if await page.locator("#popin_tc_privacy_button_2").is_visible():
            await page.click("#popin_tc_privacy_button_2")
        await page.fill("#user_id", identifier)
        await page.click("#btn-validate")
        await page.wait_for_selector(vp.KEYPAD_SELECTOR, timeout=45000)
        await page.wait_for_timeout(1500)
        layout = vp.read_layout(await page.evaluate(
            vp.SIGNATURES_JS, [vp.KEYPAD_SELECTOR, vp.GRID, vp.SIGNATURE_SIDE]))
        box = await page.locator(vp.KEYPAD_SELECTOR).bounding_box()
        for digit in code:
            row, col = divmod(layout[digit], vp.GRID)
            await page.mouse.click(box["x"] + (col + 0.5) * box["width"] / vp.GRID,
                                   box["y"] + (row + 0.5) * box["height"] / vp.GRID)
            await page.wait_for_timeout(250)
        typed = await page.get_attribute("#codeSecret", "aria-label") or ""
        if "6 chiffres renseignés" not in typed:
            raise BankError("the keypad did not take the code, nothing was sent")
        self._submitted = True
        async with page.expect_response("**/sec/vk/authent.json", timeout=60000) as pending:
            await page.click("#btn-authent")
        document = load(await (await pending.value).text())
        if not _ok(document):
            raise LoginRefused(_reason(document))
        await page.wait_for_timeout(3000)
        methods = (document.get("chgtnivauth") or {}).get("list_proc") or []
        if not methods:
            return False
        if not any(m.get("type_proc") == "auth_oob" and not m.get("unavailability_reason")
                   for m in methods):
            raise ValidationFailed("app_validation_unavailable")
        sent = await self._post("/sec/oob_sendooba.json", {})
        self.transaction = str(sent["donnees"]["id-transaction"])
        return True

    async def validated(self) -> bool:
        """One poll of the app validation: False while the phone has not answered."""
        polled = await self._post("/sec/oob_pollingooba.json", {"n10_id_transaction": self.transaction})
        state = str(polled["donnees"]["transaction_status"])
        if state == "in_progress":
            return False
        if state != "available":
            raise ValidationFailed(state if REASON.fullmatch(state) else "unknown")
        await self._post("/sec/oob_auth.json", {"n10_id_transaction": self.transaction, "oob_op": "auth"})
        self.transaction = None
        return True

    async def open_space(self):
        await self.page.goto(LOGIN, wait_until="domcontentloaded")
        await self.page.wait_for_timeout(8000)

    async def accounts(self):
        document = await self._get(ACCOUNTS)
        if not _ok(document):
            # A refusal here means the bank no longer recognises the session.
            raise SessionExpired(f"accounts refused ({_reason(document)})")
        return document

    async def _get_text(self, path: str) -> str:
        status, text = await self.page.evaluate(
            "async u => { const r = await fetch(u, {credentials:'include'});"
            " return [r.status, await r.text()] }", path)
        if status in (401, 403):
            raise SessionExpired(f"HTTP {status}")
        if status != 200:
            raise BankError(f"HTTP {status}")
        return text

    async def _get(self, path: str):
        return load(await self._get_text(path))

    async def _post(self, path: str, fields: dict):
        status, text = await self.page.evaluate(
            "async ([u, f]) => { const r = await fetch(u, {method:'POST', credentials:'include',"
            " headers:{'Content-Type':'application/x-www-form-urlencoded'},"
            " body:new URLSearchParams(f).toString()}); return [r.status, await r.text()] }",
            [path, fields])
        if status != 200:
            raise BankError(f"HTTP {status}")
        document = load(text)
        if not _ok(document):
            raise ValidationFailed(_reason(document))
        return document
