# Feature: Linxea sync (assurance vie and PER)

> Last updated: 2026-12-05

## Context

Linxea distributes life insurance and PER contracts from several insurers (Generali, Spirica,
Suravenir...) behind one client space. The connector imports every contract a member holds as
one provider-valued account, with its supports, its past valuations and its operations.

## How it works

The upstream client is the native in-process sidecar `linxea-auth`
(`backend-rs/src/native_sidecars/linxea/`, see the ADR); there is no Python sidecar, no Compose
service and no row in `sidecars.tsv`. `config.rs` registers it as native-only
(`NATIVE_ONLY_SIDECAR_SERVICES`), so `SidecarClient` reaches it at `native://linxea-auth`;
`LINXEA_AUTH_URL` overrides that, which is how the connector tests point it at a wiremock sidecar.

### Key files

- `backend-rs/src/connectors/linxea/mod.rs` — routes (`/api/linxea/auth/initiate`,
  `/auth/complete`, `/sync`, `/status`, `DELETE /session`), the login with the remembered device,
  the stored credentials and the unattended re-login, the sync strategy
- `backend-rs/src/connectors/linxea/write.rs` — checks the sidecar's answer again and writes
  accounts, holdings, past snapshots and operations
- `backend-rs/migrations/V167__linxea_sidecar_session.sql`,
  `backend-rs/src/db/sqlite/migrations/V14__linxea_sidecar_session.sql` — `LINXEA` in the
  `sidecar_session` CHECKs (bank, codes, stored credentials)
- `frontend/src/components/sync/LinxeaPanel.tsx` — `SidecarSessionPanel` with the e-mail code
  and the opt-in "remember my credentials" box

### Flow

```
initiate {login, password, remember}
  └─ sidecar /initiate with the stored session state (its remembered-device cookie)
       ├─ device remembered → session stored (credentials too if remember) → first sync queued
       └─ e-mail code → parked attempt → complete {processId, code} → session stored → sync
sync: /portfolio → refreshed session state stored → prepare (checks) → commit
  └─ SESSION_EXPIRED + stored credentials → one re-login with the device cookie and
       `allowMfa: false` (throttled by LINXEA_RELOGIN); a device Linxea forgot ends as
       SESSION_EXPIRED without any e-mail sent; INVALID_CREDENTIALS clears the stored ones
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| One account per contract (`linxea_<id>`), `ASSURANCE_VIE` or `PER` | Same model as CORUM Life | One account per insurer |
| `provider_invested_eur` = balance − Linxea's gain (else paid in − withdrawn) | The live valuation must agree with the snapshots; the euro fund has no purchase price | Summing the supports' purchase prices (gain of the euro fund lost) |
| Past invested amount counted back from today: today's invested minus the payments listed after each day | Linxea lists only about the last 12 months of operations | Counting forward from zero (older payments missing) |
| Operations as budget-neutral transactions keyed `linxea:<contract>:<operation>` | Stable upstream ids; never counted in the budget | Not importing them |

## Gotchas / Pitfalls

- A history point whose counted-back invested amount would be negative does not reconcile and
  is skipped, and so is every point before an operation of a category not known to move nothing
  in or out (only `PAYMENTS`, `SCHEDULED_PAYMENTS` and `INCOMING_TRANSFER` count as payments;
  `ARBITRATIONS`, `DIVIDENDS` and `FEES` stay in the contract; a withdrawal category has not been
  seen yet). Without an operations list (it is optional) no history is written.
- History points are inserted only where no snapshot exists (`insert_if_absent`), never today's.
- A PER transferred in carries the gain it earned before the transfer: the member's total gain
  steps up on the transfer day. That is Linxea's own figure.
- Linxea lists about the last 12 months of operations: a stored one it no longer lists is
  deleted only from the oldest listed date on, and an empty list deletes nothing.
- The panel accepts 4 to 10 digits and so does the backend: a wrong length reaches the sidecar,
  which answers `INVALID_OTP` and keeps the attempt. Any other failure of `/auth/complete` drops
  the parked attempt (and its credentials) at once.
- The frontend labels budget-neutral rows as CORUM Life operations only on a CORUM account, or
  with a type CORUM uses: Linxea's rows keep their own description.
- The supports must add up to the contract (`lines_close`) or the whole sync is
  `PORTFOLIO_INCOMPLETE` and nothing is written.

## Tests

- `connectors::linxea` unit tests — credentials round trip, contract checks, history
- `tests/integration/connectors/linxea.rs` — login, remembered device, stored credentials and
  re-login, disconnect (parked login cancelled, credentials forgotten), operations window,
  failure atomicity, member isolation
- `native_sidecars::linxea` unit tests and `tests/integration/native_sidecars_b/linxea.rs` —
  the sidecar against a fake Linxea

## Links

- Related ADR: `docs/decisions/2026-12-05-linxea-native-connector.md`
