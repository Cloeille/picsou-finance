# Feature: American Express France sidecar

> Last updated: 2026-11-21

## Context

Picsou imports French American Express credit-card balances and transactions through an isolated read-only sidecar. It also surfaces the remaining statement amount, debit date, and miles earned during the current AMEX statement period when responses provide them; this is not the Flying Blue balance.

## How it works

Authenticated requests with invalid JSON body fields return HTTP 400 with
`{"detail": "INVALID_DATA"}`. Pending SafeKey attempts pin at most 16 browsers.
If `/initiate` cannot park an attempt because that pool is full, it returns
HTTP 503 `UPSTREAM_UNAVAILABLE` and closes its context, browser and Camoufox
manager. A wrong OTP returns HTTP 401 `INVALID_OTP` and keeps the attempt for
retry when capacity allows; if other logins have filled the pool during
completion, re-parking returns HTTP 503 `UPSTREAM_UNAVAILABLE`, releases those
same resources, and removes the attempt.

The login form is not in the server HTML: a module from `aexp-static.com`
(`one-identity-login`) renders it on the client, measured at 1.6 s to 16 s, and
that request sometimes fails (#482). `/initiate` waits up to 20 s for the user,
password and submit fields. If the module request fails, or the wait runs out,
it reloads the page once, also when the module loaded but the form was not
drawn in time (seen live). A form still missing after that returns HTTP 503
`UPSTREAM_UNAVAILABLE` (retryable, "Impossible de joindre American Express")
when the module did not load, and HTTP 502 `UPSTREAM_FORMAT_CHANGED` only when
the module loaded both times and the fields are still absent. The
warning `AMEX login form missing attempts=… module_loaded=… module_failed=…`
says which. Only the module's own files (`one-identity-login.*` under that
path) count, and a request aborted by the reload itself is ignored. Trade-off:
if AMEX renames or moves the module, `module_loaded` stays false and the error
reads as an outage (503) rather than a format change; the warning line, with
`module_loaded=False module_failed=False`, is the tell. The backend waits up to
90 s for `/initiate` to cover two form waits and the login outcome.

The consent banner can appear after the form, and its overlay then swallows the
submit click until the login times out (#568). `_open_login_form` registers a
Playwright locator handler that declines it before any action, whenever it shows.

After the submit, the sidecar watches AMEX's own login request
(`/myca/logon/emea/action/login`). Akamai Bot Manager refuses a login it scores
as a bot by answering that request 403; the page retries it and shows nothing.
Two 403s in a row end the login at once with HTTP 503 `UPSTREAM_UNAVAILABLE`
and the warning `AMEX login blocked by anti-bot login_post_403=… akamai_edge=…`
(`akamai_edge` is true when the 403 carries Akamai's `Server` header). The
password never reached the credential check, so this is never
`INVALID_CREDENTIALS`. Retrying from the same host feeds the bot score: wait
before the next login. A plain `outcome=timeout` warning carries
`login_post_responses=…`; 0 means the request never got an answer.

The user selects SMS (default) or e-mail for AMEX's one-time code. On AMEX's verify page the channels are radio inputs labelled with the masked phone number and masked e-mail address; the sidecar picks the e-mail channel when the label contains `@`, otherwise the phone (SMS) channel, then clicks **Continuer**. The older option-button markup is still handled. Logs never include labels, ids, phone numbers or e-mail addresses.

Some accounts get no channel to pick: AMEX pushes an approval request to the AMEX app ("oui, c'est moi") and the verify page offers no SMS or e-mail option (reported live on 2026-11-21, `UPSTREAM_FORMAT_CHANGED` before this change). `/initiate` polls the verify page for up to `VERIFY_OPTION_TIMEOUT_MS`, even late in the call, so a slow channel picker is never mistaken for an app approval: channel options mean the one-time-code flow above; otherwise it waits for the card member to accept the request in the app. Approval needs a positive sign: a path starting with `/dashboard` or `/overview` on `global.americanexpress.com` (read from the path, never the query; any segment starting with logon, logoff, logout, login, signin or signout excluded), or an API call carrying the account token (the browser starts empty on every login, so no earlier session can send one). An error, denial or logout page after a refused or expired request is not taken as approved, and the trusted-device interstitial is continued before the approval is checked. Once approved, `/initiate` finishes the session itself, as `/complete` would, and answers `mfaRequired: false`; no `/complete` call follows and the chosen `method` is ignored.

Everything fits in the Rust backend's 90 s `/initiate` budget (`AUTH_TIMEOUT` in `backend-rs/src/connectors/amex/sync.rs`), counted from the start of the call: the session finish ends by `INITIATE_BUDGET_SECONDS` (72 s), which leaves room for the three browser closes (`RESOURCE_CLOSE_TIMEOUT_SECONDS` each), and the approval wait ends `APP_APPROVAL_FINISH_RESERVE_SECONDS` (12 s) earlier, at 60 s. The card member therefore has from the moment the verify page appears until 60 s after the login started; an approval seen after that is not taken, since its session could not be returned in time. This window is the main limit of the design: a slow login page leaves less of it. An approval not accepted in time answers `408 AUTH_ATTEMPT_EXPIRED`. During the finish, the account token waits are cut to fit, and the reward points capture shares what is left (at most `LOYALTY_CAPTURE_TIMEOUT_MS` per wait); it is skipped below `LOYALTY_CAPTURE_MIN_SECONDS`, and `rewardPoints` then stays null for that login (the backend keeps the last known value). The trusted-device "Continuer" click is tried at most `TRUST_DEVICE_CLICK_ATTEMPTS` times, each bounded by `TRUST_DEVICE_CLICK_TIMEOUT_MS` and the caller's deadline (it used Playwright's 30 s default before), and never after the approval window has closed; after a one-time code, a page outside the verify flow is only taken as logged in once that interstitial is out of the way, as before. One loop (`_wait_for_second_factor`) watches the picker, the approval and the trusted-device interstitial that can follow an approval, so an approval given while the picker is still being looked for is taken at once. A verify page without any recognised channel picker is now taken as an app approval: a future markup change of the picker therefore shows as `408 AUTH_ATTEMPT_EXPIRED` after the wait instead of an immediate `502 UPSTREAM_FORMAT_CHANGED`; the verify page diagnostic in the log tells them apart. The UI shows its usual wait during `/initiate`, without a dedicated "approve in the app" message: the shared panel's `APP_PUSH` state would give one, but needs a `/complete` round-trip, a timeout increase in `backend-rs/src/connectors/amex/sync.rs` (`VALIDATION_TIMEOUT` is 40 s) and UI strings, left for a follow-up.

The verify page diagnostic (bounded to `VERIFY_DIAGNOSTIC_TIMEOUT_SECONDS`) logs the path (digits masked), and for the visible headings, buttons and inputs only which `VERIFY_PAGE_KEYWORDS` their text contains (for example `vérification+sécurité+appareil+confiance`), never the text itself, which can carry the card member's name; buttons and inputs add tag, type and `data-testid` (replaced by `<masked>` when it contains `@` or `*`, as AMEX channel ids do). Never an input value or an element id.

The current card balance is inferred from the servicing balances. When `remaining_statement_balance_amount` is present: balance = remaining + total debits - unapplied credits, where unapplied credits = `max(0, total_payments_credits_amount - (statement_balance_amount - remaining))`. Credits already absorbed into `remaining` are not subtracted twice (e.g. a direct debit not counted in `total_payments_credits_amount`). If the statement balance is absent, no credit is treated as absorbed. When `remaining_statement_balance_amount` is absent, the legacy fallback applies: statement balance + total debits - payments/credits. Known limits: a refund posted after the statement date while `remaining` is already 0 is treated as absorbed by the statement; and when `remaining` exceeds the statement balance (fees/interest added), the formula equals the legacy one. Posted and pending transaction lists are merged, with posted transactions taking precedence when an identifier overlaps.

`/accounts` has one account contract: `amountDue` (positive number or null), `dueDate` (ISO date or null), and `rewardPoints` (integer or null). `amountDue` comes from `remaining_statement_balance_amount`; `dueDate` comes from `GET /api/servicing/v1/financials/payments?status=scheduled` (`direct_debit_date`, falling back to `payment_due_date`), then captured date enrichment. `rewardPoints` is the `EARNED` total from `ReadLoyaltyTransactions.v3` for period index 0: miles earned during the current AMEX statement period. It is not the Flying Blue balance; that balance is unavailable from the current sidecar. AMEX returns this only in the logged-in browser; it is captured during SMS login and refreshed on each SMS login. The backend preserves the latest non-null value. Logs contain URL paths without queries, key/type shape, and numeric non-zero/zero flags only—never response values.

Backend sync persists these optional fields on `account`, exposes them through account responses (`paymentDueAmount`, `paymentDueDate`, `rewardPoints`), and produces a one-off negative budget occurrence when amount is positive and due date is in range. Missing values preserve the latest known enrichment.

### Shared browser image

AMEX and Revolut inherit the same `camoufox` target from `services/base`, passed
by immutable digest when published. It provides the common FastAPI/uvicorn pins,
Playwright 1.64.1, Camoufox 0.4.11, pinned Firefox 152.0.4-beta.30, addons
and Xvfb. The shared installer selects the x86_64 or arm64 release for the target
CPU. Browser assets are read from `/opt/camoufox-cache/camoufox` by the existing
non-root `amex` user, without a second download in the service layer.

`services/base/entrypoint.sh` retains port 8001, display :98 and screen
1366x768x24. It removes stale display locks and fails before starting the API if
Xvfb does not become ready. Login and OTP code are unchanged. See
[docker-deployment.md](./docker-deployment.md#shared-sidecar-bases--servicesbasedockerfile).

### History recovery

`POST /api/amex/history-recovery` (Sync page → AMEX tab, secondary action) reuses the current session — no new credential prompt — and asks the sidecar for up to 1,000 posted and pending transactions. The result is merged into existing transactions without deleting manual ones; transactions without an AMEX id get a deterministic `amex_tx_` (posted) or `amex_txp_` (pending) identity, so re-running recovery is idempotent. This is an upstream request bound, not a guarantee: AMEX only returns what its transaction API exposes, and the UI says older transactions may be unavailable.

**Connect imports full history automatically.** The first sync right after login/OTP (and after a reconnect) already runs the provider-maximum history request — the same one the recovery action triggers — so a fresh connection backfills months of older transactions without pressing anything. Routine syncs (manual Sync button, daily scheduler) then keep only the trailing 90-day window refreshed, and the recovery action remains available for an on-demand full refresh.

### Account detail UI

A `CREDIT_CARD` account renders one summary card: name + type badge, then a responsive row (1 → 2 → 4 columns) with current debt, amount to pay, direct debit date and miles earned this cycle (not the Flying Blue balance). Each optional metric is omitted when null. Amounts go through `CurrencyDisplay`/`useMoney` (privacy mode applies), dates through `formatLocalDate`, miles through `Intl.NumberFormat`. Transactions render once through `TransactionsList`, whose card header carries the page's add/import actions. Credit cards are grouped under **Debts** on the accounts list.

Demo mode ships a fictional AMEX card (account 12, with history and transactions) so the credit-card UI can be reviewed without a real login.

### Key files

- `services/amex-auth/main.py` — login, OTP, API capture and accounts contract
- `AmexSyncService.java` — account, transaction and history-recovery persistence
- `backend-rs/src/budget/recurring.rs` — budget calendar occurrence
- `backend-rs/migrations/V102__amex_payment_details.sql` — nullable account fields
- `frontend/src/pages/accounts/AccountDetailPage.tsx` and `frontend/src/pages/budget/RecurringTab.tsx` — display
- `frontend/src/components/sync/AmexPanel.tsx` — connection, sync and history recovery
- `frontend/src/demo/data/accounts.ts` — demo AMEX card

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Missing enrichment remains null and latest non-null persisted value wins | Upstream discovery is not guaranteed on every response | Clearing a known value on a sparse sync |
| Account due amount is stored as plaintext NUMERIC(20,8), date and points are ordinary account data | These values are not credentials | Encrypting non-secret amounts |
| Connect runs the provider-maximum history import once | A fresh connection is already the heavy operation (browser login + OTP); routine syncs stay cheap and the daily scheduler keeps the session warm | Fetching full history on **every** sync |
| Pinned Camoufox 152.0.4-beta.30 | 156.0.1-beta.33 breaks login (UnknownProperty); verified build works | Pin deliberately after real login test |
| Sidecar requires `X-Picsou-Sidecar-Key` (= `APP_SIDECAR_API_KEY`) on every path except `/health`, refuses to start without it | Only the backend may drive bank logins; a 401 `WWW-Authenticate: Picsou-Sidecar-Key` is mapped to a key-mismatch error by `SidecarWebClientFactory` | Relying on network isolation alone (other sidecars: #169) |

## Gotchas / Pitfalls

- A regular sync only gets the latest 100 posted transactions, a page cut on the posting date while rows carry the charge date, so a missing posted row proves nothing: a routine sync upserts posted rows by external id inside the 90-day window and never deletes one. Only rows stored as pending can become obsolete. The sidecar labels each transaction with the feed it came from (`status`: `posted` or `pending`) and sends `pendingComplete: false` when the pending call failed (429, 5xx, rejected payload). When it is true, a stored pending row the response no longer returns (settled under its posted identity, or a cancelled hold) is deleted; when it is false, stored pending rows are kept. An empty transaction list touches nothing.
- Pending is persisted in the external id prefix rather than a column: `amex_txp_` for a pending charge, `amex_tx_` for a posted one. A charge that settles changes identity anyway (the posted form is a new row), so the prefix carries the only state the reconciliation needs without widening the shared `transaction` table for one provider.
- Without an AMEX id, a transaction's external id is the prefix + the first 128 bits of SHA-256 over `date|label|amount|occurrence` (amount as `stripTrailingZeros().toPlainString()`), numbered per repeat in the sidecar's order so two identical purchases on the same day stay two rows. Routine sync and history recovery derive the same ids.
- A settling charge keeps the user's edits. Before an obsolete pending row that carries a category or a recurring series is deleted, it is paired with a posted row of the account, either new in this sync or stored by an earlier one (the pending outlives its posted row when the pending feed failed in between, or when a history import stored the posted row): first by identical hash suffix (same date, label, amount and occurrence), otherwise by exact amount within 7 days, closest date first, each row paired at most once, ties broken by date then external id, so the result does not depend on row order. In the fallback, a posted row that already has a category (or, for a pending with only a series, a series) is not a candidate: it is another pending's settlement or the user's own choice. The category (with its manual flag) and the recurring series move onto the posted row only where the posted row has none. Seven days covers AMEX's usual settlement delay plus a weekend and bank holidays; the exact-amount rule keeps it from pairing unrelated charges, so a settlement that changes the amount (a tip) is not paired. An unpaired pending row is deleted as before, including when AMEX drops the pending one sync before it publishes the posted row: no partner exists yet, so those edits are lost.
- A history import (connect, reconnect, recovery) also purges and pairs stored pending rows the same way when its pending feed answered; otherwise it leaves them for the next routine sync.
- Rows stored by the first pushed version of this PR (`amex_tx_` + a base-36 32-bit `Objects.hash`, no pending state) would never match a current id: posted rows would be duplicated and old pending rows never purged. Each sync with a non-empty transaction list re-keys them in code before reconciling (no Flyway migration, since the identity is computed in Java): any non-manual id starting with `amex_tx` that does not match `^amex_txp?_[0-9a-f]{32}$` gets the current identity from its stored date, description and amount, repeats numbered in date then row order. The old format cannot tell a pending row from a posted one, so a legacy row is re-keyed as posted unless the response reports it as pending, or it is dated within the last 7 days and the response does not report it as posted: then it is re-keyed as pending and follows the pending lifecycle above (purged by the next answered pending feed, its edits carried to the posted row it became). A real posted charge that recent is on the latest 100-posting page unless over 100 charges posted since. A legacy row whose new id is already held is merged into the holder, which keeps its own edits and gains the missing ones. Re-keying is idempotent and logs once per account.
- A credit card is a liability everywhere: `AccountType.isLiability()` (the accounts page's Debts group) keeps it out of the dashboard's assets, allocation donut and wealth pyramid, and adds its debt (the balance negated) to the dashboard's liabilities.
- Pending transaction retrieval is best effort; a failure (HTTP error, rejected payload, timeout or connection error) does not invalidate a posted snapshot, it only sets `pendingComplete: false` so the backend keeps the pending rows it already has.
- A manual `CREDIT_CARD` stores its debt negative like the synced card: the account form asks for the amount owed (positive, like a loan's remaining capital) and `AccountService` stores `-abs(amount)` on create, update and the monthly history modal (which also shows the amount owed), and records the initial snapshot of a non-zero debt.
- History, P&L and the positions page use the same liability notion as the dashboard (`AccountType.isLiability()`, `LIABILITY_ACCOUNT_TYPES` in `frontend/src/lib/constants.ts`): a card counts in net worth but never in invested or P&L. A loan's stored balance is positive and negated; a card's is already signed.
- AMEX re-describes a charge between two syncs (`ANTHROPIC PBC` then `ANTHROPIC* CLAUDE SUB   SAN FRANCISCO`, `TICKETNET` then `TICKETNET SITE INTERNET NANTERRE`). The sidecar sends no transaction id, and the derived id hashes the label, so the charge arrived under an id nothing stored held and was inserted beside the row it replaced, without its category (issue #245). `adoptRelabelledCharges` runs before reconciliation and re-keys the stored row instead: a stored posted row the response no longer reports, with the same date and exact amount as a reported posted charge nobody stores, takes that charge's id and label and keeps its category, manual flag and series. It cannot merge two genuine purchases: a row the response still reports is never a candidate (two identical purchases AMEX still lists stay two rows), a pair is made only when its date and amount hold exactly one stored posted row and exactly one reported posted charge, counted before any row is set aside as still reported (with two purchases in a group a derived id says nothing about which is which: two merchants relabelled on the same day, identical purchases numbered by their order in the response, or a purchase relabelled to the label another purchase is stored under would each pair the wrong row and swap categories and series), and a row within the 7-day settlement window of the page's oldest reported charge is skipped because the page is cut on the posting date and such a row may sit past the cut. Pending rows keep their own lifecycle above. If AMEX ever sends a provider id, it is used as is and never paired by date and amount. There is no cleanup migration: copies stored before this fix are left as they are, because without a provider transaction id a copy cannot be told apart from a genuine second purchase on the same day for the same amount (two syncs apart or not). Remove such a copy by hand. Residual risks, accepted: if AMEX drops a charge (a reversal) and a new purchase arrives with the same date and amount, the new purchase takes over the old row and its category; a relabel within the 7-day edge of the page's oldest reported charge still inserts a duplicate; and when two or more purchases share a date and amount, a relabelled one among them comes in as a new uncategorised row beside its stored copy.
- The card balance is written once per sync, verbatim from the sidecar (`AmexSyncService.upsertAccount`): the backend never adds the imported transactions to it, and a payment (`PRELEVEMENT AUTOMATIQUE ENREGISTRE-MERCI`, positive) only appears as a transaction. If the stored debt ever moves by twice the imported total again, the sidecar's `balanceEur` is the thing to check first (the `AMEX balance entry diagnostic` log line names the fields that are zero or not).
- The balance formula is inferred and must be re-checked after a payment/credit appears.
- Existing AMEX sessions may not contain captured enrichment; a new login is needed to observe dashboard responses.
- Debt is shown signed (negative) like every other liability in Picsou; the amount to pay is shown as a positive amount to settle.

## Tests

- `services/base/test_pin_camoufox.py` covers release pinning, both CPU architectures,
  architecture aliases, unsupported architectures and pinned addon downloads (with no
  IP-geolocation database download).
- `services/base/test_entrypoint.py` checks both Dockerfile configurations against fixed
  values, stale-lock restart and explicit display-start failures using synthetic subprocesses.
- `services/base/smoke_camoufox.py` launches headless and headful Firefox against
  offline HTML without an IP-geolocation database. CI runs it in both
  non-root service images on native ARM64 and on AMD64.

- `AmexSyncServiceTest`, `AmexAdapterTest`, `AmexControllerTest`
- `RecurringSeriesServiceTest`, `HistoryServiceTest`, `AccountServiceTest` (card sign)
- `TransactionsList.test.tsx` (header actions), `AccountForm.test.tsx` and `MonthEndBalanceModal.test.tsx` (card amount owed), `features/accounts/hooks.test.tsx` (debts out of the cash line), `money-axis.test.tsx` (chart axis masking)
- `test_parsers.py`, `test_sidecar_auth.py`, `test_login_form.py` (reload and 502/503 classification of a missing login form) and `test_login_blocked.py` (anti-bot 403 on the login request) inside the built container

## Links

- [Budget & Cashflow](./budget.md)
- [Encryption at rest](./encryption-at-rest.md)
