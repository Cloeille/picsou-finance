# ADR: Société Générale through a Chromium sidecar

- Date: 2026-12-04
- Status: Proposed

## Context

PSD2 aggregation (Enable Banking) reaches Société Générale payment accounts only, not regulated
savings (`Livret A`, `LDDS`) or other retail products. SG has no public retail API; its login page
uses a shuffled keypad and a script-built request, and its terms of use restrict automated access.

## Decision

A `sg-auth` sidecar drives the real login page in Chromium and clicks the keypad, then reads the
site's JSON account list. Before connecting, the UI displays an explicit terms-of-use warning that
the member must confirm. No credential is stored in this slice: only encrypted `sg.fr` session
cookies are persisted in `sidecar_session`. Existing Enable Banking SG payment accounts are adopted
in place by IBAN or 11-character French account number so users do not get duplicate checking
accounts.

## Alternatives

- **Plain HTTP sign-in**, as woob does: needs the keypad obfuscation reimplemented; fragile.
- **Keypad relayed to the member** (as for BNP): keeps the code out of the backend, but adds a
  step and a protocol; the keypad here reads reliably without it.

## Consequences

The code transits the backend and the sidecar in memory and is never persisted. Reconnecting needs
the code again once the bank ends the session. Future slices may add life insurance, opt-in
credential storage (under its own ADR update), and holder-verified securities/LEP support.
