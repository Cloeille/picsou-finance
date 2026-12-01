# ADR: Changelog fragments instead of edits to CHANGELOG.md

> Date: 2026-11-30
> Status: ✅ Active

## Context

Every user-visible pull request added a line under `## [Unreleased]` in `CHANGELOG.md`, in the
same few lines. Each merge put the other open pull requests in conflict there. Each conflict
forced a sync with `main`, and each sync started a full CI run. With twenty pull requests open,
merging them one by one queued hundreds of CI jobs for a one-line text conflict.

## Decision

A user-visible change adds one file, `changelog.d/<number or slug>.<section>.md`, holding its
list items. `.github/scripts/changelog.py check` validates the fragments in the CI `changes` job.
At release time `make changelog VERSION=x.y.z` moves the fragments, and any entry still written
under `[Unreleased]`, into a new `## [x.y.z] — <date>` section, then deletes the fragments.

## Alternatives considered

### Union merge on CHANGELOG.md (`merge=union` in .gitattributes)

- **Pros**: no new files, no release step.
- **Cons**: GitHub ignores merge drivers, so a pull request still shows a conflict and must sync.
  Locally it can also interleave two entries' wrapped lines.

### towncrier or another changelog tool

- **Pros**: mature, many formats.
- **Cons**: one more dependency and configuration file for about 100 lines of Python. It does not
  read the hand-written `[Unreleased]` entries already on `main`.

## Reasoning

A new file never conflicts. The script keeps the existing Keep a Changelog layout and section names.
It also accepts the entries already under `[Unreleased]`, so the pull requests opened before the
change still work.

## Trade-offs accepted

- Reading the pending changes means listing `changelog.d/`, not reading `CHANGELOG.md`.
- Fragments are ordered by file name within a section, not by merge date.

## Consequences

- `CONTRIBUTING.md`, `CLAUDE.md`/`AGENTS.md` and the pull request template ask for a fragment.
- `make changelog` is a step of the release flow, before `make release`.
- `pr_size.py` does not count `changelog.d/` lines.
