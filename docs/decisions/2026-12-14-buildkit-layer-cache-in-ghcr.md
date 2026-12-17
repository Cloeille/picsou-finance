# ADR: BuildKit layer caches in GHCR tags, not in the Actions cache

> Date: 2026-12-14
> Status: ✅ Active

## Context

A repository's Actions cache holds 10 GB. Past that, GitHub deletes the entries used least
recently until it fits again. On 2026-12-13 the repository held 10.7 GB in 190 entries, all saved
by `main`, and the `docker / base` logs showed `ERROR: blob sha256:... not found` on cache import.

Six BuildKit scopes (`app`, `demo`, `release-smoke`, `sidecar-python`, `sidecar-chromium`,
`sidecar-camoufox`) lived there with `type=gha`. A scope is one index entry plus one entry per layer
blob. The eviction knows nothing of that link: it deleted blobs that an index still listed, and an
import of that index then lost those layers. On 2026-12-14, 5 of the 16 layers of the published
amd64 Camoufox base (about 880 MB) were no longer in the cache, while every arm64 layer was.

What one healthy `main` run keeps, measured from the cache list and the published images:

| entries | size | used by |
|---|---|---|
| BuildKit blobs | about 5.5 GB | every image build; 1.9 GB are layers of the published images, the rest build stages (`mode=max`) and older layers |
| `rust-cache`, desktop Linux, Windows, macOS | 2.07, 1.26 and 0.90 GB | the three desktop jobs |
| `rust-cache`, `backend-rs` and `backend-rs-lint` | 0.41 and 0.21 GB | the seven backend legs |
| bun, Cargo registry, Playwright, binfmt | 0.70 GB | frontend, e2e, desktop, QEMU set-up |

About 11 GB: the entries a run needs did not fit, so every eviction removed some of them. The
desktop Linux cache (2.07 GB) was evicted between the last run of 2026-12-13 and the first of
2026-12-14.

What a hit saves, from the logs of the ten `main` runs of 2026-12-13:

| job | with the cache | without |
|---|---|---|
| release-deployment (`http` leg) | 0.9 to 2.5 min | 5.6 to 11.1 min (dependencies compiled again) |
| docker / build (app) | 2.6 to 6.9 min | 10.4 to 11.4 min |
| docker / base | 0.7 to 1.1 min | 4.2 to 5.6 min |
| backend-rs, one leg's build | 1.8 to 3.3 min | 4.5 to 7.5 min (83 crates again) |
| desktop-macos, build | 3.8 to 10 min | 13.8 to 14.7 min (cold) |

## Decision

- **Every BuildKit layer cache is a tag of the app's package on GHCR**,
  `ghcr.io/<owner>/<repo>:buildcache-<scope>`, one per former scope, still `mode=max` and
  `ignore-error=true`. `changes` (ci.yml) and `base` (docker.yml) compute the lowercase name once
  each; tests check both give the same.
- **Only a push to `main` writes them**: the three bases and app and demo in docker.yml, and the
  `http` leg of `release-deployment` in ci.yml, which logs in with `GITHUB_TOKEN` (the job has
  `packages: write`; the login step runs only for that export). Tags, release branches and pull
  requests read them. The package is public, so a pull request from a fork reads without a token.
- **A pull request exports no layers**, including one that changes the image's dependencies.
- The Actions cache keeps `rust-cache` and `actions/cache` entries only, about 5.5 GB, each
  restored by every `main` push.

## Alternatives considered

### `mode=min` on some scopes, still in the Actions cache

- **Pros**: no token or package involved.
- **Cons**: only `sidecar-chromium` has a large build stage of no use once built (its
  `chromium-download` stage, 0.71 GB, the same browsers as its last layer). `app` and
  `release-smoke` need `mode=max`: the compiled dependencies are a build-stage layer. The rest
  stays near 10 GB, and an eviction still breaks an index.

### Smaller Rust caches (none on Windows and macOS, or no fallback to the previous lockfile's)

- **Pros**: frees up to 2.2 GB. `rust-cache` restores the previous lockfile's entry and keeps its
  artifacts for a week, so the desktop caches grew with each `Cargo.lock` change on 2026-12-13
  (Linux 1.24, then 1.78, then 2.07 GB).
- **Cons**: macOS builds in 14 minutes instead of 4 to 10, on the longest jobs of a desktop pull
  request. The BuildKit entries would still be evicted whenever a dependency update writes a new
  set of caches.

### A dedicated `<repo>/buildcache` package

- **Pros**: the image packages list image tags only.
- **Cons**: a package created by the first push may be private until a maintainer changes it.
  Until then every pull request would miss, and the read-only jobs would need a login.

### Keeping the pull request export, in the Actions cache

- **Pros**: the second run of a pull request that changes `Cargo.lock` or `bun.lock` reuses its
  first run's layers.
- **Cons**: that export (about 1.3 GB: the compiled dependencies and the Rust image's layers) is
  more recent than `main`'s entries, so a few such pull requests evict what every run needs, the
  reason the [Rust cache ADR](./2026-11-24-rust-ci-cache-and-shards.md) saves nothing from pull
  requests. In the registry, a pull request's export would overwrite `main`'s tag, which has no
  branch scope, and a fork's or Dependabot's token cannot write it.

## Reasoning

The registry keeps every blob a tag references, with no quota to evict from, which removes the
cause rather than the volume. With the layers gone, the Actions cache holds about half its quota,
and every entry in it is self-contained: when GitHub evicts one, the next run rebuilds it, with no
index left pointing at it. Tags on a package that is already public need no visibility change and
no token to read.

A throwaway workflow on a fork checked the mechanics on 2026-12-14, with the Chromium base for
`linux/amd64` and `linux/arm64`. The cold build exported a `mode=max` cache in 4 min 11 s; its
import of the tag that did not exist yet logged `not found` and the build went on. Two jobs with
a fresh builder then took every step from the cache: one logged in, building both platforms (28
`CACHED`, 23 s), and one with no token, building `linux/amd64` (16 `CACHED`, 47 s with the load).
An export without a token was refused (`403 Forbidden`) and `ignore-error=true` kept the job green.
The app's package on the upstream repository is public (an anonymous manifest read answers `200`).

## Trade-offs accepted

- Six `buildcache-*` tags in the app's package. Each export leaves the previous cache manifest as an
  untagged version; GHCR keeps it (storage of a public package is free).
- `release-deployment` declares `packages: write`. A pull request from a fork or Dependabot still
  gets a read-only token; one from a branch of this repository gets a token that could write, but
  its author can already push here. Only the `http` leg on `main` logs in.
- A pull request that changes the image's dependencies compiles them on each run.
- The first `main` run after this change builds every scope cold once.
- The desktop Rust caches still grow until a week-old artifact is dropped.

## Consequences

- `.github/tests/test_sidecar_workflows.py` (`LayerCacheTest`) fails if a BuildKit step uses
  `type=gha`, if anything but a push to `main` writes a layer cache, if a step reads a tag nobody
  writes, or if the two workflows name the caches differently.
- The `buildkit-*` entries left in the Actions cache are never read again; GitHub evicts them first.

## Supersedes

The release smoke export rule of [Parallel CI legs](./2026-11-06-parallel-ci-legs.md) (it exported
on pull requests that change the image's dependencies too).
