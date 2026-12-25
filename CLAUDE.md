# Picsou

Self-hosted personal-finance dashboard: Rust backend (`backend-rs/`), React frontend (`frontend/`),
Python bank sidecars (`services/`), Tauri desktop shell (`desktop/`), Helm chart (`charts/picsou`).

`make help` lists one target per task, run from the repository root. Lints, the type checker and
the guard tests (`frontend/src/conventions.test.ts`, `frontend/src/design-guardrails.test.ts`,
`.github/tests/test_repo_conventions.py` through `make test-repo`,
`backend-rs/tests/integration/foundation/`) enforce the mechanical rules. This file holds only what they cannot check.

## Before you code

- Read the feature note in `docs/features/` for the area you touch, and check `docs/decisions/`
  before proposing an alternative that an ADR already rejected. `docs/INDEX.md` lists both
  (`make docs-index` adds the notes merged since the last release).
- Backend, frontend, API, errors, database, tests: `docs/conventions/`. UI: `DESIGN.md` first;
  product questions: `PRODUCT.md`.

## Judgment the checks cannot make

- Every behaviour change has a test that fails without it. Backend tests go through the API with
  `TestApp` and run on both engines; time comes from the injected clock.
- Scope every query by the member `Auth` gives. A second member must never read the first one's data.
- Bank connectors: synthetic fixtures only. Never commit real account data, sessions, tokens,
  screenshots or logs.
- No real personal or financial data anywhere: commits and their messages, pull request titles,
  descriptions and review comments, issues, fixtures, test names, docs. That covers amounts, dates
  tied to a person, names, addresses, IBANs, account numbers, tokens and infrastructure (IPs,
  hostnames, machine paths). Use obviously fake or round placeholders, and grep your diff for
  numbers and dates taken from real accounts before pushing. If any was pushed or posted, stop and
  tell the maintainer, who runs the cleanup; a fix-up commit is not enough. A leaked token or
  credential is revoked or rotated first, since no cleanup invalidates it. If the data reached a
  commit, the history is rewritten and GitHub Support purges the cached commits. Pull request and
  issue titles, descriptions and comments (bots included) that contain or once contained the data
  are edited or deleted, and their edit history is deleted.
- Never weaken a lint, a test or a guard to make a change pass. Changing a rule is a pull request
  of its own, never part of the diff it would excuse.
- Fix the whole bug class, not only the reported line: find the other callers first.

## After you code

- Update the feature note the change touches, in English, in the same pull request; an
  architectural choice gets an ADR (`docs/templates/`, or the `/decision` and `/document` commands).
- Pull requests follow [`CONTRIBUTING.md`](CONTRIBUTING.md#before-you-open-a-pull-request): one
  concern, about 600 changed lines, a `changelog.d/` fragment for a user-visible change, a schema
  change as a new migration numbered with `make new-migration`, and your whole diff reviewed by a
  reviewer agent before each push, its findings in the description.
- Releases are for maintainers: [`CONTRIBUTING.md`](CONTRIBUTING.md#releases).
