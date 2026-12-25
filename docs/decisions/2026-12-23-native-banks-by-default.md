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

## The removal (2026-12-25)

The five Python sidecars are gone, in the release after 1.3.17 (that release shipped without the removal):
`services/{bourso,cic,cmes,degiro,natixis}-auth`, `services/base/euro_information`, their Compose services,
profiles and images, `APP_NATIVE_SIDECARS`, `nativeSidecars` and their chart entries. Points 1 and 2 of the
decision no longer apply. `sidecars.tsv` is now the only list of the banks served in-process: their default
URL is `native://<service>`, as Sofidy's already was, and tests hold Compose and the chart to it.

No report since 1.3.16 said that a bank needed `APP_NATIVE_SIDECARS=false`. The real-account checks of #1329 to
#1333 were still not answered there.

An install that kept its old settings must start, and must say what it ignores:

- **`APP_NATIVE_SIDECARS`** is no longer parsed: any value but `true` or blank logs a warning. A typo in it used
  to stop the startup. A `docker-compose.yml` from before 1.3.16 passes `false` by itself, so an install that
  updates only its images moves to the Rust version here, with the warning.
- **`<BANK>_AUTH_URL=http://<bank>-auth:8001`**, the way back that this ADR gave for one bank, now names a
  container that does not exist. The app ignores a URL whose host is exactly the removed service and logs a
  warning. Any other host is a sidecar the operator runs, and still wins.
- **A removed profile in `COMPOSE_PROFILES`**: Compose ignores it without a word, so the app names it in a
  warning. It reads the variable because both Compose files pass it the whole `docker/.env`.
- **An old Compose file with a removed profile** still asks for the bank's image. `latest` and older versions
  stay on the registry, but a `PICSOU_TAG` pinned to a new version has no such image and the pull fails: the
  Compose file must be updated first. The changelog says so.
- **Helm**: `nativeSidecars: false` renders nothing and is reported by the chart's NOTES; a `sidecars.<bank>-auth`
  entry renders nothing.

Rejected for these leftovers:

- **Refusing to start.** The banks work without any of these settings; stopping the whole app over them would
  punish an install for a line that does nothing.
- **Ignoring every `<BANK>_AUTH_URL`.** It would break an operator who runs a patched sidecar of their own, and
  the tests that point a bank at a fake one.
- **Keeping stub services in Compose** so that `up` replaces the old containers. `--remove-orphans` does it, and
  the stubs would need a removal of their own.
