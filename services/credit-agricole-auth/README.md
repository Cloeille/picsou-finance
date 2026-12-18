# credit-agricole-auth - Crédit Agricole sidecar

> Status: **first step of #794, not wired into the app yet.** It logs in and reads the synthesis balances;
> transactions (`detail-dav`) and the backend and frontend wiring come in the next pull requests. See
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
  75 s, `/complete` 175 s, `/accounts` 90 s. Each is a hard limit: every bank request, its body included, is cut
  at what is left of the route's budget. A SécuriPass poll ends with the approval time. A read `/accounts` can do
  without (the interstitials, the families only listed) gets at most 10 s; its failure is logged and skipped,
  and a failed read, or one that set a cookie that cannot be sent again, leaves the session's cookies as they were.
- `sessionState`: the customer space's cookies as compact JSON. CA-Connect's session cookie is left out: it could
  open other journeys without the keypad. It lasts about one hour; the bank's keep-alive does not extend it.
- `accounts[]`: `{externalId, kind, name, balance, currency}`, `balance` a decimal string. Two products, keyed
  by family and code (seen live):

  | family | code | product | `kind` |
  |---|---|---|---|
  | `COMPTES` | `00001` | current account | `CURRENT_ACCOUNT` |
  | `EPARGNE` | `00371` | Livret A | `LIVRET_A` |

  Every other product, parts sociales (`00913`) included, is listed as `unsupported: [{family, codeProduit}]`,
  without label or amount, until a later pull request maps it. A current account or Livret A that cannot be read (no balance, no currency,
  no or a repeated account number) is listed the same way rather than failing the others.
  `externalId` is `n` followed by the first 32 hex characters of the SHA-256 of `credit-agricole:` +
  `numero_compte`, stable across logins by construction (`id_element_contrat` was never shown to be). It is an
  unsalted digest: the number is not stored in clear, but it is short enough to be found again from its digest.
- `completeFamilies`: the imported families (`COMPTES`, `EPARGNE`) that listed every account; the backend may
  close a missing account only when its family is in it. A family must answer a list (`[]` included): an empty
  body or `null` says nothing. A family with a current account or Livret A listed unsupported, or with an item
  whose product code is unreadable, is incomplete. `listingComplete` is true when both are complete. `CREDITS`,
  `PLACEMENTS` and `ASSURANCES` are read only to list their products: an unreadable answer there is logged and
  changes neither the balances nor completeness.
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
