# Feature: BienPrêter connector (`bienpreter-auth`)

> Last updated: 2026-12-22

## Context

BienPrêter is a French crowdfunding platform. Members hold many small loans, repaid on their own schedules, plus a cash wallet. The platform has no member API key: the sidecar signs in with the e-mail and password, completes the e-mail second factor, and reads the API v2 endpoints. The backend connector exposes the loans as one `CROWDFUNDING` account and the wallet as a `CHECKING` account (issue: to be linked).

## How it works

### Sidecar (`services/bienpreter-auth`)

- `POST /initiate` submits the login form to `https://www.bienpreter.com/connexion` and answers `mfaRequired` when the e-mail second factor is required; the pending login lives in `PendingStore` for 10 minutes.
- `POST /complete` submits the two-factor code, follows the authenticated redirect, then exchanges the web session for the API cookie through `GET /api-token-from-session` (204 No Content with `Set-Cookie: api-v2-token=…`). Only the cookie names/domains/paths are logged, never their values.
- `POST /portfolio` restores the encrypted cookie session (re-minting `api-v2-token` when the stored session only has `PHPSESSID`), then reads `/api/v2/user/me`, `/api/v2/contracts/me`, `/api/v2/contract-dues/me` and `/api/v2/operations` page by page.
- The session is stored encrypted by the backend (`sidecar_session`, migration V174 / SQLite V21). No password is stored.
- Wallet operations are imported only when their sum adds up to `walletAmount` within five cents. BienPrêter's operation export can start after the account did; the sidecar reports the signed gap bucket and operation kinds without amounts, and the backend still imports the loans account.

### Backend connector (`backend-rs/src/connectors/bienpreter`)

| Account | External id | Type | Balance |
|---|---|---|---|
| Loans | `bienpreter_loans` | `CROWDFUNDING` | sum of the loans' remaining values |
| Wallet | `bienpreter_wallet` | `CHECKING` | `walletAmount` |

- Each loan is a line with provider `BienPrêter` (in `NEVER_MARKET_PRICED`) and ticker `BIP-<kind>-<hash>`; the `BIP-` prefix keeps it out of market pricing and security-profile sweeps.
- Loan details and schedules are stored in the shared crowdfunding loan tables. The booking date comes from the collection date and the paid instalments.
- When the wallet export cannot be reconciled because it misses the account's opening balance, the loans history is still rebuilt from the loans themselves (`history::loans_curve`) and checked against the account's current value before any point is written. The wallet's own history waits for a complete export; nothing is invented.
- The sync runs daily through the existing sidecar session and never stores the password.

### Frontend

- The connector appears in the sync catalogue and the Add-account dialog with its official three-ring logo (`BienpreterLogo`, monochrome in the catalogue; `providers/bienpreter.svg` in colour for accounts and `BIP-` lines).
- All user-facing strings are in the four locale files (`fr`, `en`, `de`, `es`).

## Tests

- `services/bienpreter-auth/test_main.py`, `test_sidecar_auth.py` — login, e-mail 2FA, cookie refresh, pagination, loan mapping, reconciliation buckets (synthetic fixtures only).
- `backend-rs/tests/integration/connectors/bienpreter.rs` — sidecar connector integration.
- `frontend/src/features/sync/providers.test.tsx`, `connector-catalog.test.ts`, `SyncPage.test.tsx`, `SyncAllModal.test.tsx` and `provider-logos.test.ts`.

## Links

- Issue: [#1486](https://github.com/Cloeille/picsou-finance/issues/1486).
- Related features: [La Première Brique](./la-premiere-brique.md), [Crowdfunding loans](../decisions/2026-12-14-crowdfunding-loans.md).
