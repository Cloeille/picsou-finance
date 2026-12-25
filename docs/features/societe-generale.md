# Feature: Société Générale (SG) sync

> Last updated: 2026-12-18

## Context

Enable Banking reaches Société Générale payment accounts only. This connector also reads regulated
savings (`Livret A` and `LDDS`) in this initial slice; life insurance, opt-in credential renewal,
and verified securities/LEP support follow in separate slices (#1141).

## Terms of use warning

Before the member connects, the Société Générale panel displays a clear notice stating that the
bank's terms of use restrict automated access, that connecting is the member's own choice, and that
the bank may block online access. The member must tick a confirmation checkbox before any sign-in
request is sent.

## How it works

1. The member confirms the terms notice and types the client number (8 digits) and secret code
   (6 digits). The backend forwards them once to `sg-auth` and stores neither.
2. `sg-auth` opens the bank's own login page in Chromium, reads the shuffled keypad and clicks the
   digits: the page's script builds the sign-in request. The code is submitted exactly once.
3. The sidecar asks for approval in the SG mobile app and `/api/sg/auth/complete` waits for it
   (120 s). It then reads the account list in the same browser.
4. Only the `sg.fr` cookies are kept, encrypted, in `sidecar_session` (`SOCIETE_GENERALE`).

### Data source

| Data | Source |
|---|---|
| Accounts and balances | `/icd/cbo/data/liste-prestation-v2-authsec.json` |

### Mapping

- Products imported in this slice: `COMPTE_COURANT` (`CHECKING`), `LIVRETA` (`LIVRET_A`), and
  `LDD` (`LDDS`).
- All other products (including `LEP`, securities accounts, and life insurance) are listed in
  `unsupported` and left alone until their dedicated slices and live checks.
- Accounts held as a legal representative are imported with ` (représentation)` in their name.
- External ids: `sg_<number>`.
- A deleted account is never recreated; an account previously imported by SG that a complete
  snapshot no longer lists is closed at 0.

### Enable Banking deduplication

Payment (`CHECKING`) accounts already imported through Enable Banking in Société Générale's
provider family are adopted in place rather than duplicated:

- If SG provides an IBAN, it is stored after mod-97 checksum validation and matched directly.
- Otherwise, the 11-character account number is matched against positions 15..=25 of the member's
  27-character French IBANs (`FRkk BBBBB GGGGG CCCCCCCCCCC KK`) on non-manual payment accounts in
  SG's provider family.
- Adoption sets `external_account_id` (`sg_<number>`) and `provider` (`Société Générale`), keeps
  any existing `logo_url`, never resurrects a soft-deleted account, and picks the lowest `id` if
  two rows match.
- The lookup runs on every sync because Enable Banking rewrites `external_account_id` on its own
  sync.

### Safety

A keypad that does not read as exactly the ten digits stops before anything is sent. A refused
sign-in is never retried (the bank blocks access after a few errors). Any account-list refusal
after login is reported as `SESSION_EXPIRED`.

## Verification boundary

- **Live-verified on one real account** (by the contributor on Picsou `1.3.14`): sign-in with SG
  app approval, current accounts, Livret A, LDDS, session expiry detection (`niv_auth_insuff`).
- **Pending live verification by a holder:** `LEP` and securities lines (kept in `unsupported`
  until a holder reports field names and counts in #1141).

## Tests

- `services/sg-auth/test_*.py` (synthetic JSON answers and fake browser lifecycle).
- `backend-rs/tests/integration/connectors/sg.rs` (synthetic HTTP fixtures and synthetic IBANs).
- `frontend/src/components/sync/SgPanel.test.tsx` (mandatory terms confirmation).

## References

The open-source woob `societegenerale` module (LGPL) was read as documentation; no code was copied.
