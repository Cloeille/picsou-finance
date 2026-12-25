# ADR: Preserve CIC and Crédit Mutuel history by site

> Date: 2026-12-19
> Status: 🟡 Proposed

## Context

A member can switch sites. Both adapters return `cic_<digits>`. Matching only the member
and that value can overwrite the previous bank's account or apply its deletion to the new bank.

## Decision

Use the authenticated site's stable code in the persisted external key. Resolve the member's
live and deleted keys under a lock in the existing sync transaction. For legacy keys only,
read the site from the recorded provider. Upgrade a listed row in place, keeping its primary
key and every dependent row. A missing category still prevents closure.

## Alternatives considered

The provider alone was once editable. Keeping it as the sole discriminator makes an old
label change permanent. A bulk rewrite at startup cannot establish the owner of every old
key. Recreating accounts would detach their history.

## Reasoning

Only the connector knows the site of a validated listing. Resolving both key formats here
keeps HTTP overrides compatible and applies the same identity rules to creation, closure
and deletion. The database already holds external keys up to 255 characters.

## Trade-offs accepted

A conflicting pair of live histories or an unrecognised legacy provider on a bank-managed
account requires manual investigation. If a member turned a legacy account into a peer
loan or an SCPI and replaced the bank label, exclude the number from both banks until
its origin can be established. Previously overwritten histories cannot be reconstructed
from an account number alone. An old binary cannot sync upgraded keys safely.

## Consequences

No schema migration is required. Back up before upgrading. Keep the existing single
connection per member and the `cic_` prefix used to manage its lifecycle.
