# ADR: Share the scheduled import path for bank connectors

> Date: 2026-12-14
> Status: Active

## Context

Sofidy had a working import button and no daily job. Connector modules each
passed a source name, a web status reader and a queue callback to the scheduler.
The session table, the job summary and MCP disagreed about which errors require
a new login. For example, an unreadable BNP session became inactive but the
summary suggested a generic failure.

The scheduler records a run even when a connector fails. A brief outage at
wake-up could therefore leave a portfolio stale until the next slot.

## Decision

`SidecarBank` owns the source id and the rules for session invalidation and
reauthentication. `CANONICAL_ORDER` determines which banks participate in a
member sync. The dispatcher matches typed banks exhaustively, and MCP reads
the same list for their statuses. Each new bank needs a scheduling decision.

`SyncTemplate` reads the stored session for the member and queues the usual
import when active. Each strategy still owns the provider calls and any
previously authorised renewal. A failure to start a queued worker goes through
the same failure handler as a failed import.

In a member sync, a strategy can wrap one repeatable read of the stored
session in `SyncJob::read_snapshot`. After a transport failure marked transient,
the worker waits five seconds and checks the bank, member, session id, active
flag and running state before trying once more. The second result is final
for this read. The usual commit and failure checks still apply.

The client can retry a dropped connection to a sidecar or an empty HTTP
502, 503 or 504. For a structured failure with one of those statuses, it
requires both `UPSTREAM_UNAVAILABLE` and `X-Picsou-Upstream-Transient: 1`.
The shared Python helper and native adapters flag a bank connection failure
or a 502, 503 or 504 where they can see the absence of `Retry-After`. The
adapter sends neither bank headers nor error text to the worker. Old
adapters omit the signal and their structured errors get no extra attempt.

A `Retry-After` header at either hop vetoes the retry. A local timeout can
leave the sidecar busy, so the worker does not repeat that call.

When a read can rotate a token or cookies, the template makes a single
request. The template saves a replacement from a successful JSON response
in its own short transaction before decoding balances. It takes the same
locks as the account commit and checks that the original session is still
active and running. An authorised re-login uses the same write.

American Express, BNP Paribas, Hello bank!, La Banque Postale and La Première Brique extend the [Natixis renewal
response](./2026-12-14-natixis-renewal.md) to cookies. Capture them
after verifying the signed-in session and before the next request can fail.
Accept changes to values and expiry dates only within the stored cookie scope.
A challenge, logout or failed session check cannot issue a renewal. This
leaves new cookie names out of a failed read. La Banque Postale saves changes
from parsed bank pages to its own table. Yomoni has its own table
and uses its existing revision check to protect the equivalent write.

Employee savings connectors that read a non-rotating list of EUR plans
can share `SavingsImport`. The bank declares its plan rules, provider,
timeout and whether the read is repeatable. Amundi opts in to repeatable
reads. The contributor starter keeps them disabled. Bank-specific login,
token rotation and transaction history remain separate.

### Short-lived sessions

A scheduled read needs an active session. It does not require the ability to
start a new login. Include Caisse d'Épargne, Banque Populaire and DEGIRO in
scheduled and full imports. Reuse their existing account and portfolio calls
without a keep-alive or a second login. A temporary outage leaves the next
slot available. A confirmed expiry requires an interactive login.

For Caisse d’Épargne and Banque Populaire, refresh the short-lived bearer
at import time when it may expire during the read. A completed token grant
can confirm changes to existing cookie values. Use the same guarded save
and collection error response as other cookie adapters. The bearer deadline
cannot predict the end of the bank session. DEGIRO supplies no comparable
grant in the stored session.

This supersedes only the scheduling exclusions in the
[Caisse d'Épargne](2026-10-07-caisse-epargne-httpx-sidecar.md) and
[DEGIRO](2026-08-05-degiro-session-only-no-stored-totp.md) decisions.
Credential storage and approval rules remain unchanged.

## Alternatives considered

### Save the session alongside the accounts

The bank can retire a token as soon as it issues a replacement. A failed
portfolio validation or database rollback would leave Picsou with the old
token. The extra transaction lets the next job use the replacement while
the financial data and the success status still commit together.

### Retry the whole job on `UPSTREAM_UNAVAILABLE`

The same public code can mean an unreadable response or a refusal. For
example, a bank's 429 and 503 can both become a 502 at Sofidy. A whole
job can also submit credentials or rotate a token. Retaining the cause inside
the client lets a strategy opt in only where a second read is safe.

### Schedule every registered route

A route alone says nothing about whether it can trigger a challenge.
Review each connector before adding it to the shared list.

### Ask each connector for its web status before scheduling

This keeps custom response shapes available, but a job needs neither the web
login capabilities nor the member's masked identifier. Reading those values
also adds work and more places for a new connector to diverge.

## Reasoning

The existing queue already serialises requests and checks the session again
under lock. Reusing it keeps manual and scheduled imports consistent. An email
challenge in progress at Sofidy is an inactive reservation and must stay idle.

## Trade-offs accepted

A queue acknowledgement precedes the result. A scheduler run cannot guarantee
fresh positions. A database outage can also prevent recording a failure.
Startup recovery still handles interrupted jobs.

The delay occupies a worker for this bank without holding a database
connection. It covers brief outages. A longer outage still requires the next
slot or a manual sync. A concurrent click joins the running import.

## Consequences

Sofidy joins the daily run and full sync. Its first expired session requires
the member to sign in again. There is no new credential storage. La Banque
Postale keeps its own queue and table, with the same error policy. Revolut and
DEGIRO keep their own session contracts.

The daily job, optional startup sync and MCP member sync share this rule.
The retry consumes no additional scheduler slot and never starts another
member sync. Initial imports, direct sync buttons and history imports retain
their existing behaviour.
