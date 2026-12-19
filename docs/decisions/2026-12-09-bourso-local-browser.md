# BoursoBank proximity checks in a visible local browser

> Date: 2026-12-09
> Status: Proposed, pending a live account import.

## Context

BoursoBank can ask its mobile app user to scan a QR code displayed in the
browser where sign-in began. The [browserless connector](./2026-08-11-boursobank-httpx-sidecar.md)
can send an approval notification, but its user has no bank page to scan.
The dedicated connector also imports investment accounts outside the scope
of payment-account consent.

## Decision

An operator of a local Picsou instance can start a companion on their own
computer. It launches an isolated, visible browser. The account holder completes
every authentication step on the bank's site, then explicitly pairs the
companion with their signed-in Picsou account. The browser keeps the banking
session. The companion exposes a read-only account import through the existing
sidecar interface and an authenticated loopback listener.

## Trade-offs

The account holder must keep the browser and the companion running for later
syncs. Restarting either requires pairing again. The local process uses an
installed browser and an optional Playwright dependency. The standard sidecar
continues to support unattended deployments with the existing mobile approval
flow.
