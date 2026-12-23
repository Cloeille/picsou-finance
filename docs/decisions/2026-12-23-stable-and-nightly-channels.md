# ADR: Two release channels, `stable` and `nightly`

> Date: 2026-12-23
> Status: ✅ Active

## Context

Every push to `main` moved the `nightly` tag, and `main` took 164 commits from 2026-12-17 to 2026-12-23.
Nobody chose what a nightly contained. An install on `nightly` changed with each merge. Releases came whenever enough had merged, and the only name for "the version to run"
was `latest`, which says nothing about how tested it is.

The maintainers want a stable version every week or two, and a nightly when they decide to publish one.

## Decision

1. **`stable` is the newest release.** `docker.yml` sets it with `latest`, on the same condition: the
   tag is the highest `x.y.z`. The two are names of one channel. Releases aim at one every week or two.
2. **`nightly` moves by hand.** Actions > **Publish nightly** (`nightly.yml`) points the `nightly` tag of
   every image at the newest commit of `main` whose CI run is green. It builds nothing: that run already
   pushed the `sha-<short>` images. It checks that every image exists before it moves the first tag.
3. **A push to `main` publishes `sha-<short>` images only**, and the pre-release Helm chart that pins them.
4. **`PICSOU_TAG` picks the channel** of a Compose install, for the app and all its connectors at once.
   Its default stays `latest`.

The desktop app has the stable channel only. Its updater and the update notice of the app read
GitHub's `releases/latest`, and a nightly creates no GitHub Release, so it is never offered there.

## Alternatives considered

### Promote a release to `stable` some days after its publication

- **Pros**: `latest` users find the bugs first.
- **Cons**: a third channel to explain and to support, for a project with one supported version.
  `latest` is what every existing install runs, so it would become the test channel without asking.

### Build the nightly when the button is pressed

- **Pros**: pushes to `main` would publish nothing and use fewer runners.
- **Cons**: about 30 minutes for each nightly, and images that differ from those CI tested. The Helm
  main channel and the layer caches also need the images that each push builds.

### A nightly on a schedule

- **Pros**: no one has to press the button.
- **Cons**: the maintainers want to choose when. A `schedule` trigger on `nightly.yml` is enough if
  that changes.

### Choose the commit in the form

- **Pros**: an older commit could be published after a bad nightly.
- **Cons**: the older image refuses to start on a database that the newer one migrated
  ([why](../features/docker-deployment.md#starting-an-older-image-on-a-newer-database)). The way out of a
  bad nightly is a fix on `main` and another nightly.

## Reasoning

Moving a tag keeps the CI gate without a second build: an image exists under `sha-<short>` only after
`ci-ok` is green. A failed run converges when it is run again.

## Trade-offs accepted

- Someone who followed `nightly` to get each merge now waits for the next nightly. The Helm main channel
  still follows `main`.
- `nightly` can be older than the checkout of `main` whose Compose file or chart it runs with.
- Going back from `nightly` to `stable` waits for the next release when `nightly` added a migration.

## Consequences

- `.github/tests/test_sidecar_workflows.py` (`NightlyChannelTest`) runs the publishing step against a
  fake registry: every published image moves, or none does.
- Re-running an old `main` run no longer moves `nightly`, a trade-off that
  [One CI run of `main` at a time](./2026-12-23-one-main-ci-run-at-a-time.md) had accepted.
