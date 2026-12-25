# Contributing to Picsou

Thanks for your interest in improving Picsou! This guide covers the practical
side of getting a change merged.

## Prerequisites

GNU Make, Docker, Rust stable with `rustfmt` and `clippy`, [Bun](https://bun.sh), and Python 3
(for `make new-migration`, `make changelog`, `make desktop`, `make integration-backend SHARD=i/n`,
`make test-repo` (with PyYAML) and the maintainers' release flow).

## Commands

Every command runs from the repository root. CI calls the same targets, so a
green `make test-…` locally is the CI job. `make help` lists them.

`make help` prints every target with its options (the `Makefile` is the source of truth). Notes
the help does not carry:

- `make new-connector NAME=example-savings` creates an isolated draft with
  [shared connector components and synthetic tests](docs/features/bank-sync.md#starting-an-employee-savings-connector).
  It does not register a bank or enable background imports.
- `make dev` keeps its PostgreSQL container `picsou-db` between runs and generates the `JWT_SECRET` and
  `CRYPTO_ENCRYPTION_KEY` once, stored in it, so every checkout decrypts the same data. A
  `picsou-db` created by hand holds none: export the ones you ran it with. Exported values win.
- `make test-backend` needs PostgreSQL 16 at `127.0.0.1:55432`, user `picsou`, trust
  authentication; for example `docker run -d --name picsou-test-db -p 127.0.0.1:55432:5432 -e POSTGRES_USER=picsou -e POSTGRES_HOST_AUTH_METHOD=trust postgres:16-alpine`.
- `make test-e2e` starts its own Vite: stop `make dev` (port 5173) and any `vite preview` (port 4173) first.
- After a `bun.lock` change run `make deps`: it is not in `make help`, and the other frontend targets
  (`make test-frontend`, `make test-e2e`) only install when `frontend/node_modules` is missing.
- `make desktop`: see [desktop-app.md](docs/features/desktop-app.md).
- `make changelog`, `make prepare-release` and `make release` are for maintainers (see [Releases](#releases)).

To run a bank connector's sidecar against `make dev`, see `backend-rs/src/sidecars.tsv` for its port and
start it from `services/<name>/` with `APP_SIDECAR_API_KEY=<same key as the backend> uvicorn main:app --port <port>`
(PYTHONPATH must include `services/base`; Revolut and AMEX also need the Xvfb display their
`entrypoint.sh` starts; the main image has no entrypoint script).

### HTTPS in development

Some bank integrations require HTTPS, so Vite serves `https://localhost:5173` (`frontend/vite.config.ts`).
For a certificate the browser trusts, install `mkcert` and run from `frontend/`:

```bash
mkdir -p .local/certs
mkcert -cert-file .local/certs/picsou-local-cert.pem -key-file .local/certs/picsou-local-key.pem localhost 127.0.0.1 ::1
```

Without these files, `@vitejs/plugin-basic-ssl` serves a self-signed certificate:
accept the browser warning once.

## Conventions

- **Branches**: `feature/xxx`, `fix/xxx`, `refactor/xxx`, cut from `main`
  (see [Releases](#releases)).
- **Commits**: [Conventional Commits](https://www.conventionalcommits.org/) —
  `feat(scope):`, `fix(scope):`, `refactor(scope):`, `docs:`, `test:`, `chore:`.
- **Code style**: read [`docs/conventions/`](docs/conventions/) and
  [`backend-rs/README.md`](backend-rs/README.md) before coding. The mechanical
  rules are tests (`frontend/src/*-guardrails.test.ts`,
  `.github/tests/test_repo_conventions.py`, `backend-rs/tests/integration/foundation/`).
- **Database**: schema changes go through migrations
  (`backend-rs/migrations/`); add a new versioned file (numbering: see
  [Before you open a pull request](#before-you-open-a-pull-request)).
- **i18n**: user-visible strings go through `useTranslation()`; add every new
  key to all four locale files (`fr`, `en`, `de`, `es`).
- **UI, design & copy**: read [`DESIGN.md`](DESIGN.md) before touching any screen: it holds the
  design system and the judgment rules. The mechanical ones (fonts, palette, z-index, French
  copy, What's New, amounts through `CurrencyDisplay`/`useMoney()`) are enforced by
  `frontend/src/design-guardrails.test.ts`, `layout-guardrails.test.ts` and
  `lib/money-guard.test.ts` in `make test-frontend`. A violation blocks the merge.

## Documentation

Documentation lives in `docs/` and is written in **English**:

- Behavior change → update the matching note in
  [`docs/features/`](docs/features/) (template:
  [`docs/templates/FEATURE.md`](docs/templates/FEATURE.md)).
- Architectural choice → add an ADR in
  [`docs/decisions/`](docs/decisions/) (template:
  [`docs/templates/DECISION.md`](docs/templates/DECISION.md)).
- Commit docs updates together with the related code.

## Releases

`main` is the development branch. Every pull request branches from `main` and targets `main`.

- **Branch and sync from `main`**: `git fetch origin`, then `git switch -c fix/xxx origin/main`
  (from a fork, use the remote pointing to this repository, usually `upstream`). To sync,
  `git fetch origin` and merge `origin/main` into your branch (a merge, not a rebase). Compare
  your diff against `origin/main`.
- **Keep `main` releasable.** Only complete slices merge, with no feature-flag framework. A change
  that needs several pull requests keeps its later parts in draft until they are ready to ship.
- **One release every week or two**, unless a security or data-loss fix cannot wait.
- **Version numbers.** Every release bumps the patch number (`1.3.2`, `1.3.3`, …). A minor bump
  happens only for a very large update, decided by the maintainer.
- **Migrations** take the next free `V<n>` on up-to-date `main` (`make new-migration NAME=x`
  computes both PostgreSQL and SQLite versions). If another pull request merges first, renumber
  your unmerged file.
- **Changelog**: [`changelog.d/`](changelog.d/README.md) fragments, not lines in `CHANGELOG.md`.
- **Dependencies.** Dependabot's minor and patch groups for `bun`, `cargo` and Docker merge by themselves
  once their CI run is green. A maintainer handles the rest: major and security updates, workflow
  actions, and `pip`, which holds the browsers that sign in to the banks.
- **Release flow (maintainers).** A release is a tag on `main`:
  1. Merge what is ready on `main`.
  2. Run [Prepare release](https://github.com/Cloeille/picsou-finance/actions/workflows/prepare-release.yml)
     (or `make prepare-release` locally; the version defaults to the next patch). It moves the
     `changelog.d/` fragments into a `## [x.y.z]` section, writes the version everywhere, refreshes
     `docs/INDEX.md`, archives the current What's New entry and pushes `chore/release-x.y.z`. Its
     summary links the next two actions: write the What's New texts in the four locales (CI refuses the `TODO` left in
     `frontend/src/lib/whats-new-latest.ts`), then open the pull request. Merge it.
  3. Pull `main` and run `make release VERSION=x.y.z` (`HEAD` must be on `origin/main`). Pushing
     the tag runs CI to publish the Docker images and the Helm chart.
  4. Publish the GitHub Release for that tag using the `CHANGELOG.md` section as the release
     notes. Publishing the GitHub Release starts the desktop installers workflow.
- **Channels.** A release is the stable channel (`latest` and `stable`), about one every week or two. Between
  releases, publish a nightly when `main` has something worth trying: Actions > **Publish nightly** >
  **Run workflow** points `nightly` at the newest green commit of `main`, then builds the desktop app from it
  (about 30 minutes) into the `nightly` prerelease. Stable installs are never offered it
  ([why](docs/decisions/2026-12-23-stable-and-nightly-channels.md)).
- **Maintenance branches (`release/x.y`).** Cut from a release tag only for a security or
  data-loss fix to an already published version. A maintenance branch never contains a migration
  (a fix that needs one ships forward from `main`), and its GitHub Release is not marked latest
  (the desktop updater reads `releases/latest`). `make release` only tags `main`: tag the
  maintenance branch with `git tag x.y.z` and `git push origin refs/tags/x.y.z`, then publish its
  GitHub Release with "Set as the latest release" unchecked.

## Before you open a pull request

The pull requests that merge fastest here are small, focused, synced with `main` and green when review starts. Measured on the 101 pull requests opened between 2026-10-20 and 2026-11-06, those
of at most 600 changed lines averaged 4.6 commits and 2.6 CodeRabbit reviews; the larger ones
averaged 17.8 commits and 7.9 reviews, and 52% of those above 2,000 lines are merged so far against 98%
of those at or below 600. [The pull request template](.github/PULL_REQUEST_TEMPLATE.md) repeats
the checklist below.

1. **One concern per pull request.** A refactor, a feature and a dependency bump are three pull
   requests. Do not mix a mechanical change (rename, move, reformat) with behaviour changes.
2. **Stay under about 600 changed lines**, not counting lockfiles, the changelog, snapshots and
   fixtures. It is a soft budget: a workflow comments when a ready, human-authored pull request
   against `main` or `release/**` is above it (never on a draft or a bot's) and never blocks it.
   When GitHub requests a CI run, `PR size` uses the default branch's script to read the changed
   files through the API. It can update the same comment on a fork's pull request without
   running any code from the fork. For larger changes, land a small refactor first, then
   the feature in complete slices that each build and
   pass on their own (keep later pull requests in draft until they are ready to ship, with no
   feature-flag framework). If it cannot be split, say why in the description.
3. **Discuss first** what is not a bug fix: open an issue for a feature, a new bank connector or a
   schema change, and agree on the approach before writing it. Check
   [`docs/decisions/`](docs/decisions/) for a choice that was already evaluated. Proposals from
   contributors get the `awaiting-go` label automatically, and a maintainer removes it when the
   approach is agreed, which is the go. A ready `feat` pull request that links no agreed issue goes
   back to draft, with a comment that says how to continue.
4. **Sync with `main` and get CI green before asking for review.** Merge `origin/main` (or
   `upstream/main` from a fork) into your branch (a merge, not a rebase, so commits others fetched
   stay valid) right before you open the pull request and again before you ask for another round;
   run the `make test-…` targets your change touches. Open a draft while it is red. A draft runs
   a light CI selection (no image builds, browsers, macOS or Windows runners); marking it ready for
   review starts the full run, and a pull request merges only on that full run.
5. **Test every behaviour change**, including the failure case (a fix starts with a test that
   fails without it). Tests must not depend on the date or the time of day: `clippy.toml` and
   `layer-guardrails.test.ts` refuse the real clock, see [testing](docs/conventions/testing.md).
6. **Migrations.** Take the next free `V<n>` on up-to-date `main` (`make new-migration NAME=<slug>`
   computes it for PostgreSQL and SQLite). Another open pull request may take the same number:
   whichever merges second renumbers its own **unmerged** files (and anything that names them)
   after syncing with `main`, keeping their order and numbering them after the latest version on
   `main`. CI refuses an edit, rename or deletion of a migration already on `main`
   ([why](docs/conventions/database.md#writing-a-new-migration)). Name the version in the pull
   request description. A local `picsou-db` that already applied the old number refuses the
   renumbered file (checksum mismatch): `docker rm -f picsou-db` then `make db` starts it over,
   and **deletes its data and its generated `CRYPTO_ENCRYPTION_KEY`**. Dump what you need first
   (`pg_dump`) and keep the key (`docker exec picsou-db printenv PICSOU_DEV_CRYPTO_ENCRYPTION_KEY`),
   because encrypted credentials in a dump cannot be read without it.
7. **Changelog**: a user-visible change needs a [`changelog.d/`](changelog.d/README.md)
   fragment, whatever its type (a `perf` or `refactor` that users notice included). CI checks
   only a `feat` or `fix` that changes `frontend/src` or `backend-rs/src` outside tests, so for
   the other types the reviewer checks it. Do not edit the tables of
   [`docs/INDEX.md`](docs/INDEX.md): each release rewrites them from the header of each note.
8. **No stacked pull requests** (one branch built on another open pull request) unless the
   maintainer agreed. A squash merge rewrites the lower pull request, and the upper one then
   conflicts in every file they share. If you do stack: base the upper pull request on `main` and
   say which one must merge first. After the lower one is squash-merged, move yours onto `main`
   with `git rebase --onto origin/main <last commit of the lower branch> <your branch>` and
   `git push --force-with-lease`.
9. **Bank connectors** (`services/*-auth`, adapters, importers): use synthetic fixtures only.
   Never commit or paste a real account number, IBAN, balance, name, session, cookie, token,
   screenshot, HAR or log from a real account, in the code, the tests, the description or the
   comments. Then check it on a real account:
   - **You, or any customer of the bank who agrees, run the branch** and fill in the "Live check"
     block of the pull request template. No maintainer needs an account at the bank. The block
     takes "yes", "no" or "not tried", never an amount, a date, a name, a log or a screenshot.
   - **A fix to how Picsou reads data that the bank already sends** needs no live check: a
     synthetic fixture of the same shape, failing without the fix, is enough.
   - **When nobody can run it**, a maintainer may merge on the tests, and the pull request says so.
     A new connector then ships marked as unverified: pass `unverified` to its panel and say it at
     the top of its feature note. The first successful live check removes both. A change to an
     existing sign-in must not retry a refused password or code by itself, since that can lock
     the customer out, and its issue stays open until a customer confirms it.
10. **Docs and i18n travel with the code** (see [Documentation](#documentation) and
    [Conventions](#conventions)): feature note, ADR, all four locale files.

### Contributing with a coding agent

Most pull requests here are written with a coding agent. Read [`AI_POLICY.md`](AI_POLICY.md)
before opening an AI-assisted pull request (disclosure, prior issue agreement for first-time
feature pull requests, and bank-data rules). The loop below is what makes its output reviewable. You stay
responsible for every line you push.

- **Settle the design before the code.** Have the agent interview you about the plan (inputs,
  edge cases, what is out of scope) until no decision is left implicit, then write the decisions
  into the pull request description.
- **Impact analysis first.** Before editing, list callers and consumers (backend, frontend,
  sidecars), tests, docs, migrations and i18n keys the change touches.
- **Fix the whole bug class**, not the reported line: search for the same pattern elsewhere in
  the diff and the codebase, and cover each fixed instance with a test.
- **Self-review loop, before opening and after every push.** Run a reviewer agent on the full
  diff against `main` (for example Claude Code's `/code-review`, or any other reviewer you
  trust), fix what it reports, and run it again until it reports no blocking issue. Treat
  CodeRabbit the same way: answer or fix every thread before requesting the maintainer. Put what
  the loop found in the pull request description.
- **Do not weaken a rule to pass.** If a lint, test or convention gets in the way, say so in the
  description instead of editing the rule in the same diff: a rule change is a pull request of
  its own.

Optional, open-source tools that fit this loop. They are recommendations, not requirements:

- [pstack](https://github.com/cursor/plugins/tree/main/pstack) (rigorous engineering playbooks
  by poteto; [Claude Code port](https://github.com/michael-denyer/pstack-claude), then use its
  `poteto-mode` skill: `/plugin marketplace add michael-denyer/pstack-claude` and
  `/plugin install pstack@pstack-claude`).
- The [`grilling` skill](https://github.com/mattpocock/skills/tree/main/skills/productivity/grilling)
  from `mattpocock/skills`, to settle design decisions before coding.

If you used them, list them in the pull request description.

### Opening the pull request

- Fork, branch from `main` (see [Releases](#releases) and [Conventions](#conventions) for names),
  and open the pull request against `main`.
- Fill in the [template](.github/PULL_REQUEST_TEMPLATE.md): *what* and *why*, the issue it
  closes, what you tested, and what a self-review found.

### After you open it

Every hour, `pr_triage.py` puts one label on each pull request from outside the maintainers, so that
everybody sees whose turn it is:

| Label | Who acts | When |
|---|---|---|
| `waiting: author` | you | CI or `rules` is red, the branch conflicts with `main`, or a maintainer spoke last |
| `waiting: live check` | you, or any customer of the bank | the "Live check" block has empty answers (rule 9) |
| `waiting: maintainer` | a maintainer | nothing is missing |
| `waiting: queue` | nobody yet | you already have three older pull requests waiting for a maintainer |
| `ready to merge` | a maintainer | the current commit is approved and CI is green |

A push or a comment from you gives the turn back to the maintainers. Maintainers work from
[the oldest `waiting: maintainer`](https://github.com/Cloeille/picsou-finance/pulls?q=is%3Apr+is%3Aopen+label%3A%22waiting%3A+maintainer%22+sort%3Acreated-asc)
and [`ready to merge`](https://github.com/Cloeille/picsou-finance/pulls?q=is%3Apr+is%3Aopen+label%3A%22ready+to+merge%22).

## Security issues

**Do not open a public issue.** Follow [SECURITY.md](SECURITY.md) and report
privately via a GitHub Security Advisory.
