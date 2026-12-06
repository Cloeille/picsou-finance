# Feature: Transaction hook for automations

> Last updated: 2026-12-03

## Context

Where open banking is closed to individuals (the UAE, for example), the bank sends an SMS after
every card payment. iOS Shortcuts can run on that SMS (Message trigger) or on an Apple Pay payment
(Wallet "Transaction" trigger), but it cannot speak MCP: the Streamable transport needs an
`initialize` round trip and an `Mcp-Session-Id` read from a response header. The hook is one plain
REST call that books the payment on a manual account (issue #721).

## How it works

`POST /mcp/hooks/transactions` with `Authorization: Bearer psk_…` and a JSON body. Any `/mcp`
credential with the `transactions:write` scope works: an access key, or an MCP OAuth token, which
can already write the same row through the `add_transaction` tool.



```json
{
  "accountId": 12,
  "amount": -92.00,
  "description": "CARTE CARREFOUR CITY DUBAI",
  "idempotencyKey": "2026-12-03T08:14:22 -92.00",
  "date": "2026-12-03",
  "currency": "AED"
}
```

`amount` is signed (a payment is negative), non-zero and below 10^12. `date` defaults to the
server's today and `currency` (three letters) to the account's. A foreign-currency rate is read
before the write opens, as in the UI. The handler runs the manual-entry
service (`ledger::manual_transactions::add_transaction`), so the row is a manual one, the
categorization rules and the merchant knowledge base run as in the UI, and the account's balance
is recomputed. The answer carries the row and the envelope that covers its category this cycle
(its own or its parent's), or `null`:

```json
{
  "transaction": { "id": 431, "categoryName": "Groceries", "amount": -92.00, "…": "…" },
  "envelope": { "categoryName": "Groceries", "monthlyLimit": 100.00, "spent": 92.00,
                "remaining": 8.00, "percent": 92.00, "overBudget": false, "…": "…" }
}
```

A shortcut can show `envelope.categoryName: envelope.percent% used` as a local notification.

| Status | When |
|--------|------|
| 201 | Booked |
| 200 | The same `idempotencyKey` was already booked on this account: the first row, nothing written |
| 400 | The account is synced, a loan, or a manual investment or valued asset (not a cash ledger); or the body is not JSON |
| 401 | No key, an unknown, revoked or expired key, or a browser session |
| 403 | The key lacks `transactions:write` |
| 404 | The account is not the key owner's, or `MCP_ENABLED=false` |
| 422 | A missing or invalid field (`errors` names it), or no EUR rate for the currency yet (the balance cannot be rebuilt; retry later) |
| 429 | The key's rate limit (120 requests a minute, shared with its MCP calls) |

### Key files

- `backend-rs/src/mcp/hook.rs`: the handler.
- `backend-rs/src/budget/envelopes.rs`: `covering`, the envelope of a category.
- `backend-rs/src/ledger/transactions.rs`: `find_by_account_and_external_id`, the replay lookup.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Route under `/mcp/**` | Access keys still authenticate only `/mcp/**` (Property A of the [access-key ADR](../decisions/2026-06-05-access-key-auth-and-embedded-mcp.md)); no change to the auth layer | `/api/hooks/…`, which would open `/api/**` to keys (see the [hook ADR](../decisions/2026-12-03-transaction-hook-under-mcp.md)) |
| Existing `transactions:write` scope | It already grants the same write through the `add_transaction` tool; a hook-only key is just a key with that one scope | A new `transactions:hook` scope (new vocabulary in the backend, the frontend list and four locales, for no extra restriction) |
| Required `idempotencyKey`, stored as `hook:<key>` in `transaction.external_id` | Shortcuts triggers can fire twice; the unique `(account_id, external_id)` index makes a replay, even a concurrent one, book once | A content hash (two real payments of the same amount at the same merchant would merge) |
| Manual cash accounts only | A synced account gets the same payment from the bank later; an investment or valued asset has no cash ledger to move; a loan tracks the principal owed, not a sum of payments (the CSV and Actual imports refuse it too) | Accepting any account |
| No "raw SMS" parsing | Bank SMS formats differ per bank and country; Shortcuts extracts the amount and merchant with a regex on the phone | A server-side parser per bank |

## Gotchas / Pitfalls

- The idempotency key is scoped to the account. Build it from what the trigger gives once per
  payment (the SMS text, or the Wallet amount and time), not from the time the shortcut ran.
- Picsou stays off the public internet: the phone reaches it over the LAN or a private network
  such as Tailscale. Nothing here is specific to that; the key is the only credential.
- A replay with the same key and a different body still answers the first row: the key, not the
  body, identifies the payment.
- A manual row booked by the hook can be edited and deleted in the UI like any other. Deleting it
  frees its key, so a later replay books it again.
- Send `date` from the phone: the default is the server's day, which differs from the phone's near
  midnight across time zones.
- The replay (200) answers the amount at the column scale (`-92.00000000`); the first answer
  (201) echoes it as entered, like the UI's manual entry.

## Tests

`backend-rs/tests/integration/mcp.rs`, module `hook`:
- `a_payment_is_categorized_and_answers_its_envelope`: rule-based category and envelope figures.
- `a_replayed_key_answers_the_first_row_without_booking_it_twice`: 200 with the first row.
- `concurrent_replays_book_one_row`: four parallel calls, one 201, one row.
- `the_hook_needs_a_transactions_write_key`: no key, a bad key, the wrong scope, a cookie session.
- `the_hook_writes_only_to_the_key_owners_manual_accounts`: another member's account, a synced one, a PEA.
- `the_hook_refuses_manual_loan_accounts`: 400, no row, the loan balance unchanged.
- `a_foreign_payment_reads_its_rate_before_the_writer_opens`: an AED row; the database stays writable while the rate is fetched.
- `the_hook_validates_its_body_and_follows_mcp_enabled`: 422 without `idempotencyKey`, with a zero or oversized amount or a bad currency; 404 when disabled.
