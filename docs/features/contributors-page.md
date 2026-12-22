# Feature: Contributors page

> Last updated: 2026-12-17

## Context

Settings → System → About links to `/settings/contributors`, a page that credits everyone who
contributed to Picsou: a top-three podium, then the full ranking (#696). It must load instantly,
work offline and self-hosted, and make no request to GitHub at runtime.

## How it works

The page reads a snapshot bundled with the SPA. `.github/scripts/contributors.py` writes it from
the GitHub REST API: `stats/contributors` gives commits, lines added and lines removed per author,
closed pull requests give the merged count, `users/<login>` gives the display name, and each avatar
is downloaded at 96 px into `frontend/public/contributors/`. Bots (`type != "User"`, `[bot]`
logins) and agent accounts that commit on someone's behalf (`AGENT_LOGINS`, e.g. `claude`,
`copilot`, `cursoragent`, `sisyphus-dev-ai`) are left out.
The ranking is commits, then merged pull requests, then login.

Every release refreshes it before building the SPA: the `app` and `demo` image legs of
`docker.yml` on a tag, and every leg of `desktop-release.yml`. A release therefore lists the
contributors of its own commit, including newcomers since the last committed snapshot.

### Key files

- `.github/scripts/contributors.py` — fetches and writes the snapshot and the avatars
- `frontend/src/pages/settings/contributors.json` — the snapshot, one contributor per line
- `frontend/public/contributors/` — the avatars, served from the app's own origin
- `frontend/src/pages/settings/ContributorsPage.tsx` — podium and ranking. The podium stands in
  three columns from 40rem of page width, read with a container query on the page root: from
  768px the sidebar takes 300px, and the viewport `sm:` grid left the third column 116px. Below
  40rem the three cards are rows. Cards are Astryx `ClickableCard`s to the contributor's profile,
  with an Astryx `Avatar` and a rank `Badge`. Added lines are green (growth); removed lines stay
  grey, since red is kept for an overrun, a delay or a failure.

### Flow

```
release tag ─▶ contributors.py ─▶ contributors.json + public/contributors/<login>.<png|jpg|gif|webp> ─▶ bun run build
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Snapshot refreshed in the release jobs, not committed by a bot | No write token, no extra commit on `main`; `make release` needs `HEAD` on `main` | A workflow that commits the JSON before tagging |
| Avatars bundled | The page works offline and on the desktop app, whose CSP allows images from `self` only | Hot-linking `avatars.githubusercontent.com` |
| GitHub statistics, not `git log` | One login per person; `git log` splits an author across names and emails | Counting `git shortlog` |

## Gotchas / Pitfalls

- A failed refresh only warns: the committed snapshot ships. A release is never held for credits.
- GitHub answers `202` while it computes the statistics; the script retries for about 30 s.
- The script writes nothing until every call succeeded, then swaps the avatar folder and the JSON in by rename, so
  a failed fetch or write leaves the previous snapshot. An empty contributor list is an error, not a snapshot.
- `stats/contributors` lists the top 100 authors only, and drops commits whose GitHub account was deleted.
- The token is sent to `api.github.com` only, never to the avatar host.
- Refresh the committed snapshot by hand with `GH_TOKEN=$(gh auth token) python3 .github/scripts/contributors.py`.

## Tests

- `.github/tests/test_contributors.py` — bot filtering, ranking, 202 retry, pagination, token scope, empty list, atomic write, image checks, committed avatars match the snapshot
- `frontend/src/pages/settings/ContributorsPage.test.tsx` — podium order, ranking rows, profile links, empty snapshot, bundled snapshot, plurals in all four locales

## Links

- Issue: #696
