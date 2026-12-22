# Changelog fragments

A user-visible change adds one file here instead of editing `CHANGELOG.md`, so two pull
requests never conflict on it.

- Name: `<pull request number or short slug>.<section>.md`, where `<section>` is `added`,
  `changed`, `deprecated`, `removed`, `fixed` or `security`. Example: `961.fixed.md`.
- Content: one or more Markdown list items in the `CHANGELOG.md` style, each starting with
  `- `, no heading.

```markdown
- **Dates follow the local calendar day (#961).** Forms and charts no longer show tomorrow's
  date between midnight and the UTC offset.
```

CI runs `python3 .github/scripts/changelog.py check` on every pull request. At release time a
maintainer runs `make changelog VERSION=x.y.z`: it moves the fragments and any entry still
under `[Unreleased]` into a new `## [x.y.z]` section and deletes the fragments.
