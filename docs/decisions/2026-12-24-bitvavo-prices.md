# ADR: Keep fallback prices on the Bitvavo holding

> Date: 2026-12-24
> Status: ✅ Active

## Context

Some assets on Bitvavo have no entry in Picsou's crypto price registry. The public
market list can supply a EUR price, but a temporary outage used to remove that
asset from the next balance even when the member still held it. A cash balance
alone was enough for that partial total to enter the history.

## Decision

Prefer the crypto price service. For missing prices, request the complete public
market list once. Store a unique positive EUR quote and its date on the holding.
When both sources miss, look up the same account and asset under the session lock.
Use the [existing fallback window](2026-08-01-last-known-price-fallback.md) and
the current quantity. Reuse never changes the date of the quote or the member's
edited cost. A previously priced asset still held without an eligible price
stops the whole import. A new unpriced asset remains visible as a quantity.

## Alternatives considered

Sharing a ticker-wide price would let another asset with the same symbol inherit
it. Reusing the previous total would ignore trades. Discarding an unpriced
position would turn missing data into a loss. Each choice can distort history.

## Reasoning

The holding is already scoped to a member and account. Its unit price, source date
and separate cost basis let a sync reflect a quantity change without inventing a
fresh price. The seven-day window matches the other last-known price lookups.

## Trade-offs accepted

A single expired price can hold back the entire balance refresh. The member sees
a sync error and keeps the last trustworthy balance. A first import can still show
an incomplete total for assets that have no price history at all.

## Consequences

Signed balances and public prices are fetched before opening the transaction.
Only a sync with missing prices reads the previous holdings for this check.
The form and MCP take the account lock before editing a holding. A concurrent sync
finishes writing its holdings before the edit or reads the new cost. Neither edit
replaces a price, its date or the imported quantity. Both delete routes reject
removing a synced Bitvavo holding. A new login replaces the encrypted credentials.
An earlier request rechecks them under the session lock before writing its result
or changing the connection status. When two requests read the same connection,
the first commit advances the session's internal write timestamp. A later
response for that older version is discarded even when both used the same
key. The timestamp advances at least one microsecond per write. The displayed
sync time and daily snapshot date still use the clock.
When a quote expires, the last successful import remains visible until pricing
recovers or the asset leaves the wallet. A daily refresh cannot bypass that
check and record a partial balance. Allocation, holdings, product positions and
the account export use the same saved prices as the preserved total. A registry
price saved without a date stays marked as stale. It cannot seed a new quote.
The intraday chart can still show the last synced
value of a line when its hourly series is empty. A line with no value contributes
no cost at that hour. No schema or account key changes.

The [downgrade instructions](../features/crypto-tracking.md#bitvavo-adapter)
cover both the refresh route and the daily snapshot writer.
