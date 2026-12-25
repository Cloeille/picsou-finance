# Feature: Snapshot hook for a source Picsou has no connector for

> Last updated: 2026-12-24

> **Experimental.** The contract this hook reads, and the hook's own envelope and answer, may
> still change from one release of Picsou to the next with no transition period:
> [what that means](./snapshot-contract.md#experimental).

## Context

Some providers can only be read by a tool their member runs alone, and will never have a
connector in this repository (#1264). The hook lets that member's own script push what it read:
the accounts appear as synced accounts, with their positions and the day's balance point. It is
the first sender of the [snapshot contract](./snapshot-contract.md), which an external connector
will answer with the same document.

## How it works

`POST /mcp/hooks/snapshots` with `Authorization: Bearer psk_…` and a JSON body. Any `/mcp`
credential with the `accounts:write` scope works; the accounts belong to its owner.

```json
{
  "source": "my-club",
  "provider": "My Club",
  "snapshot": {
    "contractVersion": 1,
    "snapshotComplete": true,
    "accounts": [
      {
        "id": "portfolio",
        "name": "My Club portfolio",
        "type": "BROKERAGE",
        "currency": "EUR",
        "balance": "18450.00",
        "holdings": [
          { "id": "deal-2041", "name": "Acme Robotics (Series B)", "quantity": "120",
            "value": "12500.00", "pnl": "2500.00", "priceDate": "2026-09-30" },
          { "id": "deal-2188", "name": "Northwind Energy", "isin": "FR0019990001",
            "quantity": "50", "averageBuyIn": "100", "value": "5950.00" }
        ]
      },
      { "id": "wallet", "name": "My Club wallet", "type": "CHECKING", "currency": "EUR",
        "balance": "320.50" }
    ]
  }
}
```

The envelope names the sender: `source` (2 to 24 lowercase letters, digits or dashes) is part of
the stored key of each account, `ext_<source>_<account id>`, and `provider` is the name shown on
them. `snapshot` is the contract itself, the same whoever sends it: its fields and its rules
are in [the contract's note](./snapshot-contract.md).

### Existing Bitvavo senders

The built-in connector reserves `Bitvavo` even when no native wallet is connected.
If you previously sent this label, change only `provider` to a distinct name such
as `Wallet export` before your next import. Keep `source`, every account `id`
and the owning member unchanged. The next accepted snapshot then updates the
original rows and preserves their history. A rejected request writes nothing.

The [native Bitvavo connector](./crypto-tracking.md#bitvavo-adapter) has its own
account key. It cannot adopt an external account. Check for duplicate balances
before including both accounts in net worth.

### What is written

Everything is checked first (the contract's checks, then those that need the stored accounts),
then written in one transaction: any refusal leaves the member's accounts as they were.

- Each account is upserted by its key for the key's owner, through `sidecar::portfolio::write`
  like the built-in connectors: name, type, balance and cash refreshed, positions replaced, the
  day's balance point upserted. An account the member deleted is skipped and stays deleted; one
  the member made manual (converting it to an SCPI or a peer loan keeps its key) is skipped and
  left as it is. An account missing from a later snapshot is left as it was.
- The day's point records the balance and the cost the contract works out of the positions.
- A position with an ISIN is priced by the market when a quote exists; one with no quote, or
  no identifier, keeps the `value` it was given.

The answer lists each account of the snapshot, in its order:

```json
{
  "contractVersion": 1,
  "revision": 5,
  "experimental": true,
  "accounts": [
    { "id": "portfolio", "accountId": 41, "status": "CREATED" },
    { "id": "wallet", "status": "SKIPPED_DELETED" }
  ]
}
```

`experimental` is `true` as long as version 1 is
[experimental](./snapshot-contract.md#experimental), and left out afterwards: a script may log it,
so that whoever runs it knows to read the changelog before upgrading Picsou.

`status` is `CREATED`, `UPDATED`, `SKIPPED_DELETED` (the member deleted the account; no
`accountId`) or `SKIPPED_MANUAL` (the member made it a manual account). An account that brought
operations also says what became of them:
`"transactions": {"created": 2, "updated": 1, "unchanged": 40, "skippedLinked": 0}`. One that
brought past days says it the same way:
`"history": {"created": 30, "updated": 1, "unchanged": 0, "skippedManual": 1}`. One whose lines
said a sector or a country says how many were stored, and how many are listed and were not:
`"classified": {"stored": 2, "skippedListed": 1}`. One whose lines brought logos:
`"logos": {"stored": 1, "unchanged": 4, "skippedListed": 0}`.

A snapshot carries at most 5,000 operations an account: a longer history is sent in several
snapshots, which is safe since a snapshot never removes an operation. A snapshot with operations also needs the `transactions:write` scope. Once it is written, the
passes that follow any import run: dividends, then the pairing of internal transfers. Pairing
looks back 90 days, or as far as the oldest operation this snapshot booked: an operation only
corrected, and older than that, is paired again at the next recategorization.

| Status | When |
|--------|------|
| 200 | Written; sending the same snapshot again answers `UPDATED` and changes nothing |
| 400 | The body is not JSON |
| 415 | The content type is not JSON |
| 401 | No key, an unknown, revoked or expired key, or a browser session |
| 403 | The key lacks `accounts:write`, or `transactions:write` for a snapshot with operations |
| 404 | `MCP_ENABLED=false` |
| 413 | A body over 2 MiB |
| 422 | A field outside the contract (`errors` names it by its path, such as `snapshot.accounts[0].holdings[2].value`; a missing field by the object it is missing from), or code `PORTFOLIO_INCOMPLETE` |
| 429 | The key's rate limit (120 requests a minute, shared with its MCP calls) |

### Key files

- `backend-rs/src/connectors/snapshot/write.rs`: the write and its checks against the stored
  accounts.
- `backend-rs/src/mcp/snapshot_hook.rs`: the envelope and the handler.
- `backend-rs/src/http/json.rs`: `strict_body!`, `parse_strict` and the `StrictJson` extractor,
  the reading that refuses an unknown field or an array in an object's place, and names it.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| The member row is locked for the write | Two sends at once would both create the same account; the second now finds it | Catching the unique-index violation and retrying |
| Existing `accounts:write` scope | The scope already creates accounts through the MCP tools | A scope of its own (the maintainers accepted this one on #1264, 2026-12-24) |

## Gotchas / Pitfalls

- Positions are replaced wholesale, as every sidecar sync does: their row ids change at each
  send even when nothing else does.
- The body is checked in three steps, and answers the errors of the first that fails: its
  shape (an unknown, missing or mistyped field: the first one met), then who sends it (`source`
  and `provider`), then the snapshot's rules (every broken field at once).
- A manual account that carries the key `ext_<source>_<id>` is never taken over: it is skipped
  (`SKIPPED_MANUAL`) and the other accounts are written.
- The day's point is dated by the server's day.
- The last snapshot accepted wins: nothing in a snapshot says it is older than another. A script
  that did not get its answer reads its source again and sends what it finds, never an old document
  after a newer one.

## Tests

`backend-rs/tests/integration/mcp/snapshot_hook.rs`:
- `a_snapshot_creates_synced_accounts_with_their_positions_and_the_days_point`.
- `a_snapshot_never_touches_a_manual_account_another_connector_or_another_member`: another
  member pushed the same source first.
- `an_account_its_member_made_manual_is_left_alone_and_the_others_are_written`.
- `a_snapshot_never_takes_the_name_of_a_built_in_connector`: the connector there first, then the source there first.
- `an_incomplete_snapshot_writes_nothing`: said incomplete, or not adding up.
- `sending_the_same_snapshot_twice_changes_nothing`.
- `simultaneous_sends_of_one_snapshot_create_each_account_once`.
- `a_position_no_market_quotes_keeps_the_value_it_was_given`: without identifier, and with an
  ISIN no market quotes; its code survives a rename.
- `a_gain_too_large_for_a_percentage_is_read_without_one`.
- `the_cost_written_with_a_snapshot_is_the_one_the_next_days_point_keeps`: with and without a
  cost per position, after the daily snapshot job.
- `an_account_the_member_deleted_is_skipped_and_stays_deleted`.
- `stored_positions_are_replaced_or_emptied_never_left_beside_a_new_balance`.
- `the_hook_needs_an_accounts_write_key_and_follows_mcp_enabled`.
- `a_field_the_contract_does_not_know_is_refused_by_name`, `a_snapshot_outside_the_contract_names_every_broken_field`, `a_body_over_the_limit_or_not_json_is_refused_before_anything_is_read`.

The contract's own rules are unit-tested where they live (see its note).

## Links

- [The snapshot contract](./snapshot-contract.md) and its ADR,
  [The snapshot contract, version 1](../decisions/2026-12-22-snapshot-contract-v1.md);
  [The transaction hook lives under /mcp](../decisions/2026-12-03-transaction-hook-under-mcp.md)
- Issue: #1264
