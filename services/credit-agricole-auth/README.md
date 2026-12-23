# credit-agricole-auth - Crédit Agricole sidecar

> Status: **not wired into the app yet (#794).** It logs in, reads the synthesis balances and the current
> accounts' booked operations; the backend and frontend wiring come in the next pull request. See
> [`docs/features/credit-agricole.md`](../../docs/features/credit-agricole.md) for what was seen live and what
> comes from the bank's public JavaScript only.

Built on `services/base` (`sidecar-python`): CA-Connect's login is plain JSON over HTTPS, no browser. The member
clicks the keypad in Picsou; only the positions reach the sidecar, which sends them as the bank's page does.
The identifier and positions are held in memory for one login and never stored; the SMS code is sent once and
dropped. Nothing runs unless the backend calls it: no keep-alive, no unattended login.

## Contract (backend-facing)

| Endpoint | Body | Answer |
|---|---|---|
| `GET /banks` | - | `[{identifier, structureId, name}]` (regional banks of the public CA-Connect `app-config.json`, cached) |
| `POST /initiate` | `{customerId (6-16 digits), structureId}` | `{processId, keypad: {keys[10], columns: 4}, expiresInSeconds}` |
| `POST /keypad` | `{processId, positions[6]}` (each 0..9) | `{processId, status: "AUTHENTICATED"\|"APPROVAL_PENDING"\|"CODE_REQUIRED"}` |
| `POST /complete` | `{processId, code?}` (code only for `CODE_REQUIRED`) | `{sessionState}`, or `{processId, status}` when the bank asks for another factor |
| `POST /accounts` | `{sessionState}` | `{accounts, unsupported, actionRequired, listingComplete, completeFamilies, sessionState}` |

- `keypad.keys`: the ten digits in the bank's `keys_layout` order, a grid of 4 columns (live: 4 x 3, the bank's
  backspace filling the last two cells). A position is the index of the clicked digit in `keys`.
- `/initiate` takes one of 8 login slots before contacting the bank (`UPSTREAM_UNAVAILABLE` when none is free).
  A slot is held until the login ends, in flight or parked, so a login the bank accepted is never dropped for
  room. It then sends the identifier once and stops with `CAPTCHA_BLOCKED` if the username step asks for a
  captcha (never retried).
- `AUTHENTICATED`: no second factor; the customer-space login is finished inside `/keypad` (the code in
  `redirect_url` is short-lived) and `/complete` only returns the session.
- `APPROVAL_PENDING`: SécuriPass, preferred when offered; `/complete` polls it for up to 150 s (first poll after
  `CA_SECURIPASS_FIRST_POLL_SECONDS`, default 10, then every `CA_SECURIPASS_POLL_SECONDS`, default 5, within
  `CA_APPROVAL_SECONDS`, default 150: the bank page's own timings, overridable for tests).
- `CODE_REQUIRED`: SMS. A wrong code the bank lets retype answers `INVALID_OTP` and keeps the attempt.
- Another factor after the first one (an SMS after the SécuriPass approval, say): `/complete` answers
  `{processId, status: "CODE_REQUIRED"}` like `/keypad`, and the next `/complete` carries the code. A SécuriPass
  asked after the SMS code is awaited within the same `/complete`. A second method choice in one login (a push
  refused or expired) answers `APP_VALIDATION_CANCELLED`: no push or SMS is ever re-requested unattended. Another
  method choice (a device validation after SécuriPass) goes on.
- Worst-case durations, for the backend's timeouts: `/initiate` 70 s (10 s for a cold `/banks` cache), `/keypad`
  75 s, `/complete` 175 s, `/accounts` 165 s (the balances, then the detail-dav hops with what is left). Each is
  a hard limit: every bank request, its body included, is cut at what is left of the route's budget. A SécuriPass
  poll ends with the approval time. `COMPTES` and `EPARGNE` are read first, then `PLACEMENTS`, tolerantly, with at
  most 20 s (a hung answer leaves the next reads their time unless the reads before it were slow too); then the
  reads `/accounts` can do without (the interstitials, the families only listed), each with at most 10 s of what
  is left. A failed tolerant or optional read is skipped; a cookie it sets that cannot be sent back is dropped.
- `sessionState`: as compact JSON, the customer space's own cookies and, by name, CA-Connect's session cookie
  (`MAUI_J_SESSION_ID`), without which the detail-dav hop's silent `authorize` fails. That cookie can open any of
  the bank's journeys without the keypad while the session lives, so `sessionState` must be stored encrypted. No
  other CA-Connect or parent-domain cookie is kept, nor any a journey sets (each hop logs in again). It lasts
  about one hour; the bank's keep-alive does not extend it.
- `accounts[]`: `{externalId, kind, family, name, balance, currency, cashBalance?, transactions?,
  transactionWarning?}`, `family` the
  synthesis family it was read in (`COMPTES`, `EPARGNE` or `PLACEMENTS`), `balance` a decimal string, from the
  synthesis (no positions); the last two on current accounts only, below. Products are keyed by family and
  code, kinds named as the BNP sidecar names them (parts sociales as the BPCE sidecars do):

  | family | code | product | `kind` | seen |
  |---|---|---|---|---|
  | `COMPTES` | `00001` | current account | `CURRENT_ACCOUNT` | live |
  | `EPARGNE` | `00371` | Livret A | `LIVRET_A` | live |
  | `EPARGNE` or `PLACEMENTS` | `00913` | parts sociales | `COOPERATIVE_SHARES` | code posted in #794; family inferred, below |
  | `EPARGNE` | `00009` | CEL | `CEL` | live |
  | `PLACEMENTS` | `00011` | PEL | `PEL` | live |
  | `PLACEMENTS` | `00026` | securities account (balance only) | `COMPTE_TITRES` | live |
  | `PLACEMENTS` | `00934` | PEA-PME (balance only) | `PEA` | live |
  | `PLACEMENTS` | `00052` | the PEA's cash account | added to the PEA | live |

  The PEA-PME's `solde` leaves out its cash account. With one `00934`, one `00052` and no unknown `PLACEMENTS`
  product (which could be another PEA), the PEA's `balance` is their sum and `cashBalance` the cash. Otherwise
  (several of either, an unknown placement, a cash account unreadable, in another currency or negative) the PEA
  is not imported at its securities value alone: it is listed unsupported with its cash account, keeps its last
  balance (a PEA never imported yet is simply not imported), and `PLACEMENTS` is incomplete. A PEA without a cash
  account is imported as it is, unless an unknown placement is listed beside it (it could be its cash account under
  another code); a cash account with no PEA is only listed unsupported.

  Parts sociales: the code was posted in #794 without its family. A live run on #1415 listed them unsupported in
  `PLACEMENTS` (code not reported), so the (`PLACEMENTS`, `00913`) pair is inferred, never seen; `EPARGNE`, where
  the first fixture put them, is kept until a live run settles it.

  Every other product is listed as `unsupported: [{family, codeProduit}]`, without label or amount. A mapped
  product that cannot be read (no balance, no currency, no or a repeated account number) is listed the same way
  rather than failing the others.
  `externalId` is `n` followed by the first 32 hex characters of the SHA-256 of `credit-agricole:` +
  `numero_compte`, stable across logins by construction (`id_element_contrat` was never shown to be). It is an
  unsalted digest: the number is not stored in clear, but it is short enough to be found again from its digest.
- `completeFamilies`: the imported families (`COMPTES`, `EPARGNE`, `PLACEMENTS`) that listed every account; the
  backend may close a missing account only when the family it was last read in is in it. Each must answer a list
  (`[]` included): an empty body or `null` says nothing. Live, a family with no product answers an empty body,
  so `PLACEMENTS` is never complete for a member without placements; when a member's last placement ends, it
  stays at its last balance until the member removes it. A family is incomplete when it could not be read (for
  `PLACEMENTS`, any status but 200, a transport error, a time-out or another shape, none of which fails the
  call), when one of its mapped products was listed unsupported, or when one of its items has an unreadable
  product code. `listingComplete` is true when all three are complete. A caller closes accounts per family, from
  `completeFamilies`, never from `listingComplete`: a member without placements never has a complete listing.
  `CREDITS` and `ASSURANCES` are read only to list their products: an unreadable answer there is logged and
  changes neither the balances nor completeness.
- `accounts[].transactions` (current accounts only): the booked operations, read through the detail-dav journey as
  the site opens it (single sign-on, then the journey's own silent login), one hop per account: `{externalId,
  date (YYYY-MM-DD from the French date in words), description, amount (signed decimal string), kind}`,
  `description` and `kind` null when the bank gives none. `externalId` is a digest of the booked content plus
  the rank among identical operations: the bank's operation uuid changes every session. Pending operations are
  counted in the log and not imported: their item shape was never seen, and they would come back booked under
  another id. When the hop fails (a pending interstitial answers 403, the journey is missing from the sitemap, a
  format change, a pending `actionRequired`, which skips the hop), the account keeps its balance and has **no**
  `transactions` key (not fetched, unlike `[]`).
- `accounts[].transactionWarning` (current accounts only, codes as the BoursoBank sidecar's):
  `TRANSACTIONS_UNAVAILABLE` when they were not read; `TRANSACTIONS_INCOMPLETE`, with the list kept, when it is
  known to be partial (more pages past the bound, a later page that could not be read, the cap, a skipped
  item, the bank's `hasError`, fewer operations read than announced); `null` when the list is whole. `description` is `libelleEnrichi` or
  `libelleOperation`, then ` – libelleComplementaire` when new. A cookie the hop sets that cannot be sent back
  is dropped at once; if the hop still leaves a session that cannot be returned, the one before it is.
- `actionRequired`: `FIRST_VISIT_PENDING` or `ACTION_REQUIRED` when a post-login interstitial is pending, `null`
  when none is or the sequence could not be read. The balances are still returned; the sidecar never
  acknowledges an interstitial.

Errors are `{detail: "<CODE>"}` with the codes of `SidecarErrorCode`. A `/keypad` or `/complete` that finds the
attempt at another stage (a `/keypad` repeated after it answered, a `/complete` before `/keypad`) answers 409
`INVALID_DATA` and leaves the attempt as it was. A repeat while the first call is still running, or a `/complete`
after a successful one, finds no attempt and answers 410 `AUTH_ATTEMPT_EXPIRED`. A locked access answers
`INVALID_CREDENTIALS`. Logs hold step names, error keys, statuses and counts only: never the identifier,
positions, codes, cookies, account numbers, labels or amounts.

## Tests

`make test-sidecar SIDECAR=credit-agricole-auth`. The fake bank in `fixtures.py` marks where each body or
field comes from (its docstring lists the markers).
