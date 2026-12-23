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

5. **The same button builds the desktop nightly**, from the same commit, once the images have moved. The signed
   installers replace those of one GitHub prerelease named `nightly`. Its version is a prerelease of the next
   patch, dated by the commit: `1.3.17-nightly.202612231016` comes after `1.3.16` and before `1.3.17`.
6. **A switch in the desktop app picks the channel** (Settings > System). An app on nightly reads both feeds,
   the `latest.json` of the newest release and the one of the `nightly` prerelease, and offers the newer version.

A stable install is never offered a nightly: its updater and the update notice of the app read GitHub's
`releases/latest`, which skips prereleases.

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

### One GitHub prerelease for each desktop nightly

- **Pros**: every nightly stays downloadable.
- **Cons**: they would bury the releases on the project page, and the updater needs one fixed address. An older
  nightly is no way back either: it cannot open data that a newer one migrated.

### A separate "Picsou Nightly" app beside the stable one

- **Pros**: the two run side by side, and the stable data never meets a nightly.
- **Cons**: a nightly on an empty database tests little, since the bugs worth finding are in real accounts.
  Every bank would need a second sign-in, and the project a second icon, identifier and installer.

### List the nightly feed after the release feed in the updater's own configuration

- **Pros**: no code.
- **Cons**: the updater plugin takes the first address that answers. A failed check of the releases would
  offer a nightly to everyone, and a nightly install would never compare the two.

## Reasoning

Moving a tag keeps the CI gate without a second build: an image exists under `sha-<short>` only after
`ci-ok` is green. A failed run converges when it is run again.

## Trade-offs accepted

- Someone who followed `nightly` to get each merge now waits for the next nightly. The Helm main channel
  still follows `main`.
- `nightly` can be older than the checkout of `main` whose Compose file or chart it runs with.
- Going back from `nightly` to `stable` waits for the next release when `nightly` added a migration. The desktop
  app always waits: turning the switch off never installs an older version.
- A desktop nightly takes about 30 minutes on three systems, after CI built the same commit unsigned.

## Consequences

- `.github/tests/test_desktop_release.py` (`NightlyReleaseTest`) runs the publishing job against a fake `gh`:
  the installers go up before the feed that names them, and the previous ones leave last.
- `.github/tests/test_sidecar_workflows.py` (`NightlyChannelTest`) runs the publishing step against a
  fake registry: every published image moves, or none does.
- Re-running an old `main` run no longer moves `nightly`, a trade-off that
  [One CI run of `main` at a time](./2026-12-23-one-main-ci-run-at-a-time.md) had accepted.
