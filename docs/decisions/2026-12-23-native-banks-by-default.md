# ADR: Five banks run in the app by default, with one release to go back

> Date: 2026-12-23
> Status: ✅ Active

## Context

BoursoBank, CIC and Crédit Mutuel, CIC Épargne Salariale, DEGIRO and Natixis Interépargne exist twice: as
Python sidecars (`services/{bourso,cic,cmes,degiro,natixis}-auth`) and as Rust code inside the app
(`backend-rs/src/native_sidecars/`). Every fix is written twice, and every install of these banks on Docker
or Helm runs one more container.

The Rust version is not new. The desktop app and the SQLite Compose stack have used it since they exist, and
the PostgreSQL stack could opt in. Only the default of `docker/docker-compose.yml`, the Helm chart and the
bare binary still pointed at Python.

Issues #1329 to #1333 plan one removal per bank, each after a check with a real account. Nobody ran these
checks, because the volunteers had to find the option first.

## Decision

1. **`APP_NATIVE_SIDECARS` defaults to `true` everywhere**: the binary (`config.rs`), both Compose files and
   the chart (`nativeSidecars`).
2. **`false` brings the Python sidecars back**, for one release. `<BANK>_AUTH_URL=http://<bank>-auth:8001`
   does the same for one bank.
3. **The Python sidecars go in the following release**, bank by bank, unless a report on #1329 to #1333
   says otherwise.

A stored connection survives the change in both directions: the two versions write the same session state
(the cookie list, or the Natixis token envelope).

## Rejected alternatives

- **Wait for a real-account check of each bank first.** The checks have been waiting since the issues were
  opened, and desktop and SQLite installs already are real accounts. A default with a way back gets the
  answer from the people who use these banks.
- **Switch and delete Python in one pull request** (the CIC draft, #1435). A bank that breaks would leave its
  users with nothing until the next release.
- **Take the five banks out of the `all-connectors` profile now.** Compose never stops a container whose
  profile left the list, so an install that opted out would silently lose its sidecar.

## Consequences

- An install that updates its Compose file or chart uses the Rust version at the next start. An older Compose
  file still passes `false` and changes nothing.
- The five containers no longer serve anything: users may remove their profiles. Helm stops deploying them.
- The removal must treat a leftover `APP_NATIVE_SIDECARS=false` as `true`, with a warning at startup.
- These five banks no longer need `APP_SIDECAR_API_KEY`.
