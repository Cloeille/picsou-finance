# Feature: Crédit Agricole connector (`credit-agricole-auth`)

> Last updated: 2026-12-21

## Context

Enable Banking returns only current accounts for Crédit Agricole (issue #794). The agreed design follows
the Caisse d'Epargne model: a browserless Python sidecar logs in through CA-Connect, the member clicks the
keypad in Picsou, and sync runs on demand only. So far it is the sidecar alone: login, the synthesis
balances of the current account, the Livret A, parts sociales, CEL, PEL, securities account and PEA-PME, and the
current accounts' booked operations. Nothing in the app calls it yet.

## How it works

The sidecar (`services/credit-agricole-auth`, on the `sidecar-python` base) speaks plain JSON to CA-Connect for
the login and to the customer space for the data. `/initiate` reaches the keypad, `/keypad` sends the positions
once, `/complete` handles SécuriPass or SMS, `/accounts` reads `COMPTES`, `EPARGNE`, `PLACEMENTS`
(tolerantly), the interstitials, then the families only listed (`CREDITS`, `ASSURANCES`). Then, with what is
left of its 165 s, one detail-dav hop per current account, as the site opens the account: the customer space's
single sign-on (`context/sso/v1`), the journey page and its public config, the journey's own silent CA-Connect
login, then the account's booked operations.
The contract, error codes and time limits are in the sidecar's [README](../../services/credit-agricole-auth/README.md).

### What was seen live and what was not

| Source | What |
|---|---|
| A real account (shape-only probe, #794) | Login steps up to `AUTHENTICATED` with no second factor; `keys_layout` (10 digit strings, shown 4 x 3); `code` and `state` in the JSON `redirect_url`; `security/user`; cookie names; the one-hour session; the interstitial sequence; synthesis item keys, family-keyed answers, empty-body families; product codes `00001` and `00371`, then `00009`, `00011`, `00026`, `00934` and `00052` (owner's account, 2026-12-17, with a numeric `solde` each) |
| The owner's account (2026-12-17 to 2026-12-21) | The detail-dav single sign-on, the journey's silent login, the booked operations and their keys (one page; a pending operation was never seen); the bank gives every operation a new uuid in each session |
| Posted from other members' live accounts | Parts sociales: code `00913` (#794, family not posted); listed unsupported in `PLACEMENTS` (#1415, code not reported) |
| A live browser login (REA, #794: URLs and order, no bodies) | `af/securipass/request`, `af/securipass/validate`, then `af/device/validate` |
| The bank's public JavaScript only | `af/*` bodies; error keys; `STRUCTURE_CHOICE`, `STRONG_AUTHENTICATION_INITIATED`, `NEW_DEVICE_STRONG_AUTHENTICATION_FINALIZED` |
| Guessed | The other second-factor step names (matched by pattern only), the wrong-code error body and status |

The website shows a Friendly Captcha widget on its login page. Live, the username step answered without a `captcha` key on every login of 2026-12-16 and 2026-12-17, then with a truthy `captcha` flag on 2026-12-18, after several logins from the same datacenter IP in two days: the sidecar stopped with `CAPTCHA_BLOCKED` before the keypad, no code sent. What triggers it is not known (IP reputation and login frequency are the likely causes); a self-hosted instance at home is less exposed than one at a hosting provider. The connector never solves the captcha: the member logs in once on the bank's website.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| `externalId` = `n` + the first 32 hex characters of SHA-256(`credit-agricole:` + `numero_compte`) | An account number is stable between logins | `id_element_contrat`, whose stability was never shown |
| Per-family completeness (`completeFamilies`) | A missing account is closed only when its family listed every account | One flag for the whole synthesis |
| Customer-space login finished inside `/keypad` | The `code` in `redirect_url` is short-lived | Waiting for `/complete` |
| `sessionState` with one CA-Connect cookie, `MAUI_J_SESSION_ID`, kept by name | The detail-dav hop's silent `authorize` needs it on every sync. It widens what a stolen `sessionState` could open (any journey, without the keypad) but not for how long (about one hour) | The customer space's cookies only, which lose the operations; every parent-domain cookie, where the journeys' own would leak in |
| `transactionWarning` per account | One of several current accounts can be partial | One flag for the whole answer |
| Operation keys from the booked content plus the rank among identical ones | Live, the bank's operation uuid changes every session | The uuid, which re-imported every operation on each sync |
| Pending operations counted, not imported | Their item shape was never seen, and they come back booked under another key | Importing them as they are |
| Interstitials reported as `actionRequired`, never acknowledged | Finishing a bank step for the member is not the connector's call | POSTing `*/done` |
| Parts sociales as `COOPERATIVE_SHARES`, keyed in `PLACEMENTS` and `EPARGNE` | The BPCE sidecars' kind for the same product, which the BPCE controller maps to `SAVINGS` (the Crédit Agricole controller will do the same); the family was seen live only once, without the code | A new account type for one product; one family only |
| PEA-PME and its cash account as one `PEA` (`balance` the sum, `cashBalance` the cash) | Live, the PEA-PME's `solde` leaves the cash out; two accounts would split one envelope | Pairing several PEAs and cash accounts by guess |
| A PEA whose cash cannot be added is unsupported, not imported alone; the same with no cash account but an unknown placement beside it (it could be its cash under another code) | Its securities value alone would show a false dip; unsupported, it keeps its last balance | Importing it without the cash |
| `PLACEMENTS` read tolerantly, capped at 20 s | Its balances are not worth failing the whole sync for; an unreadable or hung answer only makes it incomplete and, unless the reads before it were slow, leaves the interstitials their time | A required read like `COMPTES` |

## Gotchas / Pitfalls

- A pending interstitial (first visit, KYC) still lets the synthesis answer: balances come back with
  `actionRequired` set.
- An empty family can answer 200 with an empty body: it lists nothing, so it never makes its family complete,
  `PLACEMENTS` included. When a member's last placement ends, it stays at its last balance until removed by hand.
- Closing is per family: a controller must keep each account's `family` and close a missing account only when
  that family is in `completeFamilies`. After a sidecar downgrade, a family can look complete while it lists, as
  unsupported, a product an earlier version imported (a CEL read by #1415's sidecar): a family with unsupported
  items should close nothing.
- The securities account and the PEA-PME come with their synthesis balance only; `cashBalance` comes without
  positions, so a controller must not check positions plus cash against the balance.
- A failed detail-dav hop costs the account its operations, never its balance: it comes back with **no**
  `transactions` key (unlike `[]`, nothing was read) and a `transactionWarning`. A controller must not
  read a missing key as "no operations".
- The bank can relabel an old operation, which gives it a new key: seen once live, a June operation imported on
  2026-12-17 came back on 2026-12-21 with a longer label and was imported twice. The 323 other
  operations read that day had kept theirs. The wiring has to deal with it (same account, date and amount, and a key the bank no longer lists).
- The bank's keep-alive does not extend the session; there is no unattended login.

## Tests

- `services/credit-agricole-auth/test_login.py`: every login path against the fake bank, one login attempt,
  captcha fail-closed, slots and time limits under concurrent routes, nothing secret in the logs.
- `services/credit-agricole-auth/test_accounts.py`: `/accounts`, every mapped product, the PEA pairing,
  completeness with `PLACEMENTS`, the synthesis parsers, mangled answers.
- `services/credit-agricole-auth/test_operations.py`: the detail-dav hop, the operation parser and its keys, and
  every hop failure that must keep the balances.

## Next steps

The next pull request of #794: the backend connector and the sync screen.

Out of scope until then: the securities account's and PEA-PME's holdings (the `titr` journey, after a
shape-only run), life insurance and loans, all listed as unsupported.

## Links

- Issue: #794
