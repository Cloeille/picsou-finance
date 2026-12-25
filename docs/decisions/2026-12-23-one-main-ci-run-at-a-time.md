# ADR: One CI run of `main` at a time, macOS once a night

> Date: 2026-12-23
> Status: ✅ Active

## Context

Every push to `main` had a concurrency group of its own, so each merge got a full run whatever
followed it (#1010). In a burst of merges on 2026-12-22 and 2026-12-23, 27 pushes in 11 hours:

- a run had 53 jobs and used about 170 runner minutes. 24 of the 27 were overtaken by a newer push
  before they ended, and the median successful run took 4 h 38;
- 13 runs ended red, 11 of them with `ci-ok` green. Nearly all of those 11 had only lost
  `desktop-macos`, which never got a runner: a GitHub account has five macOS runners at most;
- the runs ended out of order. An older one published last, and the `nightly` images went back to a
  commit without the newest fix (#1561).

Pull requests waited behind these runs, since they share the same runners.

## Decision

1. **Pushes to `main` share one concurrency group** in `ci.yml` and `codeql.yml`, without
   `cancel-in-progress`. The running run ends. Of the runs that wait, GitHub keeps the newest and
   cancels the others.
2. **`desktop-macos` leaves the push to `main`** and runs every night on `main` through the
   `schedule` trigger of `ci.yml`. It still runs on a pull request that changes the desktop app or
   its pins, and on `release/**` branches. The nightly run selects no other job, and it saves the
   macOS caches that pull requests restore.

Tags, `release/**` branches and the nightly run keep a group each: no newer run may replace them.

## Alternatives considered

### Cancel the running `main` run too

- **Pros**: the newest commit is tested at once.
- **Cons**: in a steady flow of merges no run ever ends, so nothing is published and no cache is
  saved.

### A merge queue

- **Pros**: each pull request is tested once, against the `main` it lands on.
- **Cons**: GitHub offers it only to repositories owned by an organization, and this one belongs to
  a personal account.

### Set `nightly` only when the commit is still the head of `main`

- **Pros**: a small change, limited to `docker.yml`.
- **Cons**: the superseded runs still use the runners, and `nightly` waits for the next push when
  the head's run fails.

## Trade-offs accepted

- A commit merged during a burst may have no run of its own: neither a result nor `sha-` images.
  When `main` turns red after a burst, look at every commit since the last green run.
- A macOS break is seen the next morning instead of after the merge. GitHub emails a failed
  scheduled run to the last person who changed its `cron` line. The release workflow still builds
  and signs the macOS app itself.
- Re-running an old `main` run by hand can still publish its older `nightly` images. (No longer:
  `nightly` [moves by hand](./2026-12-23-stable-and-nightly-channels.md) since the same day.)

## Consequences

- The images of `main` are published in the order of its commits.
- `ci-ok` and image publishing do not change: they never depended on `desktop-macos`.
- This replaces, for macOS only, the rule of
  [2026-11-06](./2026-11-06-parallel-ci-legs.md) that desktop jobs run on every push to `main`.
