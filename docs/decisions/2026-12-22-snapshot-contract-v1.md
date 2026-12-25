# ADR: The snapshot contract, version 1

> Date: 2026-12-22
> Status: 🟡 Proposed

## Context

Issue #1264 proposes a contract for connectors that live outside the repository, and a push hook
as its first step. Both carry the same document: what a source read of a member's accounts. The
built-in connectors may move to it one at a time later, La Première Brique first, so the format
has to hold what they write today without a case per connector.

The format drafted in the issue was checked against four connectors of `main`: La Première Brique
(loans), Fortuneo (PEA, cash, operations), American Express (remote-browser login) and IBKR Flex
(in the backend, no sidecar). What could not be added later without breaking a sender is fixed
here; the rest is listed and left out.

## Decision

1. **The snapshot is an object of its own, apart from its envelope.** The hook receives
   `{source, provider, snapshot}`; a connector's `/sync` will answer `{sessionState, snapshot}`.
   The `snapshot` object is the same in both, and goes through one `validate` and one `write`
   (`connectors/snapshot/`), which a connector written in the backend calls on the same type. A
   session is stored whatever becomes of the snapshot, as La Première Brique does today, and no
   way of signing in ever shows in the snapshot.
2. **The currency belongs to the account** (`currency`, required), not to the snapshot. An
   account's amounts are in its own currency. Another currency than the euro is read where
   Picsou already converts one: on an account that is a balance alone, stored in its currency
   as a bank account in dollars is, its day's point drawn in euros when a rate is known and
   left out otherwise. Positions, operations and past days are stored in euros, so each is
   refused by name on an account in another currency.
3. **Absent is not empty.** `holdings: []` says the account holds nothing; `holdings` absent says
   the snapshot does not carry them. Version 1 writes an account without positions from its
   balance alone, and refuses the absent form when positions are stored: nothing is ever left
   stale beside a new balance.
4. **Unknown fields are refused**, with a 422 that names the field and where it is, and an
   object is never read from an array. A snapshot is a write, and a field ignored or read into
   another is data lost or misread. This departs from the other request bodies, which ignore
   unknown fields.
5. **Versioning.** `contractVersion` is required in every snapshot. A change that would break a
   sender raises it. A field or a value added within a version raises `revision`, which the hook
   answers on every success and a connector's calls will carry in a header. A sender that has
   seen revision N may use every field the documentation lists up to N; one that sends a newer
   field to an older Picsou gets the 422 naming it, and nothing is written.
6. **Identifiers are bounded.** A source is `[a-z][a-z0-9-]{1,23}`; an account or position id is
   1 to 64 of `[A-Za-z0-9._-]`, unique in its scope; an instrument appears once per account.
   The stored key is `<prefix><account id>`, and the prefix is the caller's (`ext_<source>_` for
   the hook), not part of the format: a built-in connector keeps its own.
7. **All or nothing.** The document is checked whole, then written in one transaction with the
   member row locked. `snapshotComplete: false`, or positions and cash that do not make the
   balance (a cent a position, 1.00 at most over the account), refuse it with
   `PORTFOLIO_INCOMPLETE`.
8. **A source cannot pass for another.** The write only reads and writes the member's accounts
   under its prefix, and leaves alone a manual account carrying the same key. A sender outside Picsou
   gets its prefix and name from one type (`ExternalSource`), which refuses a `provider` that
   is a built-in connector's name, whatever its case: the hook today, an external connector
   tomorrow.
9. **A cost is stated per position, once, and not for the account.** A position gives its
   `pnl` or its `averageBuyIn`, never both: nothing would settle which is right when they
   disagree. The issue's `invested` for a whole account is left out: the valuation and the daily
   snapshot job recompute the cost from the stored positions, so a stated total would hold for
   the day of the snapshot and be replaced the next. It can come back, as an optional field,
   when the valuation reads a cost declared for an account.
10. **Sections named but not written yet are refused.** `loans` answers a 422 until the pull
    request that writes it: its shape is decided there, not here.
11. **What a source knows is optional, and absent never erases.** Every field added after
    revision 1 is optional. Left out, it blocks nothing and changes nothing Picsou holds; given,
    it is the source's word, except where the member typed something themselves, which wins.
    The answer counts what was written and what was left, so nothing is dropped in silence.
12. **The types that are a balance and its operations, or a balance and its positions, are
    read as such.** The regulated savings books (`LIVRET_A`, `LDDS`, `LEP`, `LIVRET_JEUNE`,
    `PEL`, `CEL`) read like `SAVINGS`; `EMPLOYEE_SAVINGS` may hold positions, without being
    required to. Nothing else has to be written for them. The day an account was opened
    (`openedAt`) is kept only when the account has none.
13. **Version 1 is experimental for a few releases.** The maintainers accepted the choices
    above on that condition (#1264, 2026-12-24): the contract has had one sender so far, and what
    real connectors need of it may still change it. While the documentation carries the mention,
    the contract may change from one release of Picsou to the next with no transition period: a
    field, a value, a check, an answer or a call can be renamed, removed or made stricter, and
    `contractVersion` stays 1. Each change is in the changelog of its release. The rules of
    point 5 hold in full from the release whose changelog lifts the mention; the hook's answer
    says `"experimental": true` until then.
14. **An operation has a closed, required type, and its sign is its amount's.** `TRANSFER`,
    `INVESTMENT`, `INTEREST`, `DIVIDEND`, `TAX`, `FEE`, `OTHER`: the type settles how the
    operation counts, with no rule per connector. `INVESTMENT` is cash going to or coming back
    from a position of the same source, which no account can pair. `OTHER` leaves the member's
    rules to decide, by choice. The list covers what La Première Brique's wallet sends today:
    `TOP_UP` and `WITHDRAWAL` are `TRANSFER`; `SUBSCRIPTION` and `SUBSCRIPTION_CANCELLED` are
    `INVESTMENT`; `CSG_CRDS` and `INCOME_TAX` are `TAX`; `WALLET_INTEREST` is `INTEREST`;
    `GIFT_CODE` is `OTHER`; a `REPAYMENT` is two operations, its capital (`INVESTMENT`) and its
    interest (`INTEREST`), which the sender splits since a receiver cannot.
15. **An operation is its id.** `externalId` is required. Sent again with other figures, the
    stored operation is corrected in place and the answer counts it; it is never booked twice
    and never ignored in silence. What the member set by hand stays, and an operation a peer
    loan is built on keeps its figures (counted apart). Nothing is removed.
16. **A trade is an operation of the account that holds the position** (revision 2). `BUY` and
    `SELL` carry the position's id, a quantity and a unit price, fees when the source knows
    them. They are filed under the line the position is stored as, and change no position: the
    lines stay the snapshot's `holdings`, so a partial list of trades cannot make them wrong.
    The same account lists what its positions paid or cost (`DIVIDEND`, `INTEREST`, `TAX`,
    `FEE`, each naming its position when the source knows it) and the cash paid in or taken out
    (`TRANSFER`). They count as a built-in broker connector counts its own: income in the
    budget, a tax or a fee of a securities account out of it, since it is paid from what is
    invested. `INVESTMENT` and `OTHER` stay refused there: nothing says how they should count.
17. **A source may state its past, and never over the member** (revision 3). `history` gives
    past days of an account. A day without a point gets one; a point Picsou worked out is
    corrected, since nothing stored tells a value read live from one carried forward and the
    source is the authority on its own account; a statement the member typed is never touched.
    Today is not in `history`: it is the snapshot's `balance`.
18. **A source writes nothing another member would see** (revisions 4 and 5). A position may come
    with its sector, its country (one key or a breakdown) and, since revision 5, its logo. They are written for a
    position no market quotes, whose stored code is its account's own. On a listed position
    they are accepted, not written, and counted: the sector, country and logo of a listed
    instrument are one row for every member who holds it, and stay Picsou's own sources'. The
    member's own classification wins over both.

## Alternatives considered

### Unknown fields ignored (the issue's first draft)

- **Pros**: a newer sender keeps working against an older Picsou.
- **Cons**: it works by dropping what the older Picsou does not know. An operation marked
  pending would be booked as posted; a section not written yet would look stored.

### One currency for the whole snapshot

- **Pros**: one field.
- **Cons**: a wallet in euros and a pocket in pounds come in one reading; the day another
  currency is read, the field is in the wrong place.

### `holdings` defaulting to an empty list

- **Pros**: simpler types.
- **Cons**: a source that could not read the positions of one account would empty it. Telling
  the two apart later would change what existing senders mean.

### A list of sources never priced by the market

- **Pros**: what the built-in connectors do (`NEVER_MARKET_PRICED`).
- **Cons**: a source is configuration, the code does not know it. One rule on the stored ticker
  (`UNLISTED-`) covers them all, and lets one account mix listed and unlisted positions.

## Reasoning

Each fixed point is one where loosening later is an addition and tightening later is a break:
refusing unknown fields, requiring the currency per account, telling absent from empty, bounding
the identifiers. The format starts strict.

## Trade-offs accepted

- A script written for a newer Picsou is refused by an older one until it stops sending the new
  field. The answer says which.
- `BUILT_IN_NAMES` is a hand-kept list, because some built-in code still finds accounts by
  their `provider` label alone: the Trade Republic CSV import, import window and reconnection,
  and the valuation lists. An account of
  another source under one of those names would be written to, restored or valued as theirs.
  Finding accounts by their id prefix everywhere, as `COMPLETE_LEDGER_PREFIXES` and the CIC and
  BNP syncs already do, would remove the need for the list.
- The list does not hold the bank names Enable Banking gives its accounts. Sharing one only
  groups the accounts in the views that pair accounts of one provider (internal transfers,
  dividend receipts), as a manual account under that name does today.
- A member can still rename the provider of a synced account by hand; the next snapshot puts
  the source's name back. A connector added later under a name a source already uses is refused
  from that source's next snapshot on.
- Positions are replaced wholesale, so their row ids change at each write, as for every sidecar.
- The hook does not resolve an ISIN to a ticker: a position with an ISIN and no ticker is stored
  under its ISIN, and priced by it.

## Left for later, without breaking version 1

Each is an optional field, an accepted value or a new envelope:

- **Other ways to connect** (a remote browser, a stored token, OAuth): the manifest and the
  session storage, never the snapshot.
- **Other currencies on an account that holds positions or brings operations**: what a
  position cost in another currency needs the rate of the day it was bought, and the budget
  counts operations in euros, so each would need its rate.
- **Operations**: a "complete since" date that allows removing what the source no longer
  lists, a pending state, the way an operation was paid (card, direct debit, cheque), a
  corporate action on an account that holds positions (a split, an exchange of securities).
- **Loans**: the section of #1264, with the id of the position a loan is shown as, a closed
  state for an instalment and a provider that is not a Rust enum. A loan the member took out
  (amount, rate, instalment, lender, dates, insurance) is another section.
- **An account's IBAN.** It is a matching key today: three built-in connectors adopt any
  account of the member that carries the IBAN they read, whoever wrote it. An account of an
  external source that stated its IBAN would be taken over by the next sync of one of them.
  It can be read once those lookups stay within their own connector's accounts.
- **Cards**: the amount due and its date, the kind of debit, the account a card is attached to.
- **SCPI**: the shares, their subscription and withdrawal prices, the distributions.
- **Dividends to come**: an ex-date, an amount and a payment date per position.
- **A cost stated for the whole account** (`invested`), once the valuation can keep it.
- **The sector, country and logo of a listed position**, where no source of Picsou's answers:
  it needs a rule for whose word a shared row keeps.
- **More account types** (credit card, loan, SCPI, real estate, precious metals) and their own
  fields, the rate and ceiling of a savings book, completeness per account, the date a snapshot
  was read at, sub-accounts.
- **A source declared as a connector**: once connectors are declared by configuration, the hook
  will refuse a `source` one of them owns.

## Consequences

- `backend-rs/src/connectors/snapshot/`: the document, its checks and who may send it
  ([feature note](../features/snapshot-contract.md)), and the one write of a checked snapshot.
- `POST /mcp/hooks/snapshots` receives a snapshot a member's script pushes
  ([feature note](../features/snapshot-hook.md)).
- `providers::is_fund_code` and `has_security_profile` know one more prefix, `UNLISTED-`.
- Accepted by the maintainers on 2026-12-24, from section 10 of #1264: the existing
  `accounts:write` scope (4), the `ext_` prefix and the route name (5), the list of account
  types (7), and version 1 marked experimental for a few releases (8, point 13 above).
- A sender is tested against the Picsou it runs beside, and its author reads the changelog
  before upgrading, as long as the mention stands. A snapshot a newer Picsou refuses writes
  nothing: the accounts stay as the last accepted one left them.
