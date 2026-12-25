# Convention: Testing

## Backend: structure

Unit tests sit in a `#[cfg(test)] mod tests` at the end of the file they test. Integration tests
are one binary in `backend-rs/tests/integration/` (one file or folder per module) on the `TestApp`
harness (`backend-rs/src/testing/`). Layout: [`backend-rs/README.md`](../../backend-rs/README.md).

## Backend: unit tests

For logic with no database and no HTTP: parsers, calculations, mappings, formatting.

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(Version::parse("10").unwrap() > Version::parse("9").unwrap());
    }
}
```

- **A name is a sentence** that states the behaviour:
  `a_stored_card_never_takes_a_positive_balance`, not `test_card_3`.
- **One behaviour per test.** Several assertions on the same result are fine; several scenarios
  are several tests, or one loop that names the failing case in the assertion message.
- **A parser of outside content gets a robustness test**: the synthetic page, mangled
  (truncated, a character removed, multi-byte and markup characters inserted), must never panic
  and never hang (`assert_never_panics` in `backend-rs/tests/integration/native_sidecars_a.rs`).

## Backend: integration tests

The default for anything a client can observe. `TestApp` starts the whole backend in-process on
a fresh database, with a fixed clock and cookie-carrying clients:

```rust
#[tokio::test]
async fn a_member_only_sees_their_own_accounts() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    // … create data through the API, then assert on responses or on rows
    let response = admin.get("/api/accounts").send().await;
    assert_eq!(response.status, StatusCode::OK);
}
```

- **Go through the API**, as a client does. Read a row directly only to prove what was stored.
- **Time comes from `app.clock`** (`app.clock.advance(..)`). No test may depend on today's date.
- **An outside service is a `wiremock` server**, passed through the environment:
  `TestApp::builder().env("X_URL", server.uri())`. No test reaches the internet or a real bank.
- **Fixtures are synthetic.** No real account data, session, token, screenshot or log.
- **Both engines.** The suite runs on PostgreSQL 16 (`127.0.0.1:55432`, user `picsou`, trust
  authentication: the harness migrates one template database per run and clones it per test),
  then again on embedded SQLite with `PICSOU_TEST_DB=sqlite`. `make test-backend` and CI run
  both.
- **A test must not depend on another test having run in its process**: CI shards the binary.

When checking captured logs for numeric secrets or amounts, use `.without_time()`
on the test subscriber. Timestamp digits can match a fixture by chance. Report the
fixture and the line number. Keep raw log output out of failures in case the
assertion catches a real leak.

### Tests that guard a rule

Some tests exist to fail a build that breaks a project rule (`backend-rs/tests/integration/foundation/`,
`frontend/src/conventions.test.ts`, `frontend/src/*-guardrails.test.ts`,
`.github/tests/test_repo_conventions.py`). Keep them, and add one when a rule can be checked
instead of writing the rule down.

### The HTTP contract harness

`backend-rs/contract/` replays scenarios against the built binary and diffs the responses with
goldens ([README](../../backend-rs/contract/README.md)). Run it after a change to a response
shape. A golden only changes when the contract is meant to change.

## Frontend tests

- **Tools:** Vitest with Testing Library (`frontend/vitest.config.ts`), and Playwright against demo mode (`frontend/playwright.config.ts`).
- **Production build:** `frontend/e2e-build/` opens the shipped bundle (`frontend/playwright.build.config.ts`),
  and `make test-e2e` runs it after the main suite. That suite uses the dev server, so it cannot see
  chunks that load in the wrong order. Demo mode is off, since it skips the session check and the sign-in
  page; the few answers the first page needs are stubbed in the test.
- **Page readiness:** `waitForURL` only confirms navigation. Lazy routes can still
  render nothing during the delayed `RouteFallback`, and data can still be loading.
  Use retrying assertions on the expected page content before reading the DOM.
  The goals demo always contains savings targets, so its E2E test requires the
  named goal cards and their progress bars. A CSS grid or an immediate `count()`
  does not establish that the goals have loaded.

## Sidecar tests

Every `services/<name>-auth` folder keeps its tests next to `main.py` as `test_*.py`
`unittest` modules (the layout is checked by `test_repo_conventions.py`). CI discovers them, so
adding a connector or a test file touches no workflow file. The only inputs are the folder and the `ARG SIDECAR_BASE=picsou-sidecar-…`
line of its Dockerfile (`.github/scripts/sidecars.py` lists them). The `sidecar` job
runs `make test-sidecar SIDECAR=<name>-auth`: it builds the base and the image, then
runs `python -m unittest discover` in the image, from the checkout mounted read-only,
with the test-only helpers the image does not ship mounted back in.

The checkout is mounted read-only, so a test must not write next to itself. A test that needs a
live account or a real login is a script with no `TestCase`. Discovery imports it, so module-level code runs there: keep
credential reads and every live-account call under `if __name__ == "__main__":`. Targets:
`test-sidecar` and `test-sidecar-base` in the `Makefile`.

## Running tests

`make help` lists the targets; options are in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#commands).

## What to test first

1. **Behaviour a client can observe**: an integration test through the API, on both engines.
2. **Member scoping**: a second member must not read or change the first member's data.
3. **Pure logic with many cases** (a parser, a schedule, a rate): a unit test next to the code.
4. **A migration that rewrites rows**: seed the rows it operates on, apply it, and assert both
   the rows that must change and the rows that must not.

## Don'ts

- **Never weaken or delete a test to make a change pass.** A test that guards a rule fails for
  a reason: fix the change, or change the rule in the open.
- **Never assert on a log line or a private function when an observable result exists.**
