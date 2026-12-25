# ADR: Redesign the interface on Astryx, with Hubot Sans and Libre Franklin

> Date: 2026-12-16
> Status: ✅ Active

## Context

Picsou's interface grew screen by screen on shadcn/ui primitives copied into
`frontend/src/components/ui/`. A review of every screen in December 2026 found the same problems
across the app: seven navigation entries with a second line each, a seven-icon phone bar without
labels, budget split into seven tabs, 86 raw `<button>` elements and many local overrides of the
shared primitives (sizes, radii, focus rings), and touch targets under 44 px on phones. The
primitives are vendored copies, so every fix lands in one copy at a time and drifts.

The owner asked for a full redesign of the interface and of the flows, keeping Picsou's emerald,
with three fixed choices: the Astryx component library (`@astryxdesign/core`), Libre Franklin for
headings and Hubot Sans for text, and Phosphor icons (already in use).

## Decision

1. **Astryx replaces shadcn/ui and Radix, area by area.** Its components are imported from the
   package and never copied. Picsou's look is a theme (`defineTheme`, extending the neutral theme)
   with the emerald accent pinned in both modes to DESIGN.md's values and every Astryx icon slot
   mapped to Phosphor. The theme is compiled ahead of time with `astryx theme build`, not built at
   run time.
2. **Typography.** Libre Franklin for the logo and headings; Hubot Sans for text, through the
   **Picsou Text** face: Hubot Sans letters with Libre Franklin's figures, `%`, `+`, `−` and `€`.
   Hubot Sans slashes every zero, in all of its features and stylistic sets, and a slashed zero in
   an amount reads as a struck figure. Still two families, both bundled (DESIGN.md §3).
3. **Migration by lots**, each in pull requests of about 600 lines with their tests, docs and
   changelog fragments, merged before the next lot starts: typography; the Astryx foundation (exact
   versions, compiled theme, CSS layer order, providers, a bundle-size budget in CI); the app
   frame (side menu, phone bar, release card); the home page; then accounts, budget, goals,
   analysis, settings and family. The two libraries coexist until the last shadcn import is gone;
   the guard tests that name shadcn primitives are rewritten in the pull request that retires them.
4. **Charts stay on Recharts**, recoloured with the theme's tokens: Astryx has no chart component.

## Alternatives considered

### Keep shadcn/ui and restyle it

- **Pros**: no new dependency, no migration, no bundle growth.
- **Cons**: the drift comes from owning copies of the primitives; restyling the copies keeps that
  model. The owner's choice of library is explicit.

### Rewrite the whole frontend in one pull request

- **Pros**: no period with two libraries, no intermediate looks.
- **Cons**: tens of thousands of changed lines cannot be reviewed, and CONTRIBUTING.md caps a pull
  request at about 600. A regression could not be traced to its change.

### Hubot Sans figures with a stylistic set, or a third face for figures

- **Pros**: one face for all text.
- **Cons**: no feature or stylistic set of Hubot Sans draws an open zero (checked on every `ss0x`
  and `zero` setting). A third face breaks the two-family rule; Libre Franklin is already bundled.

## Reasoning

Astryx ships the behaviours the review found missing (44 px hit areas on coarse pointers for its
segmented controls and info tips, focus rings drawn by the components, a mobile navigation drawer,
French labels for its own controls) behind one theme, so a fix lands once for the whole app.
Doing it in lots keeps every step reviewable and every release usable.

## Trade-offs accepted

- **Bundle weight.** The foundation alone adds 70 kB of JS and 58 kB of CSS (gzip) to the first
  load: Astryx's stylesheet holds every component, and its root `Theme` ships the run-time theme
  compiler even for a compiled theme. The redesigned frame, release card and pages add 208 kB of
  JS more: the first load ends at 622 kB of JS and 81 kB of CSS, against 344 kB and 24 kB before
  the redesign. While both libraries coexist the app carries both. Mitigated by per-route loading
  and a first-load budget in CI (`frontend/scripts/bundle-budget.mjs`, 640 kB of JS, lowered to
  577 when the first load became one chunk); removing
  Radix and the shadcn copies at the end recovers part of it, and so would drawing the icons the
  first load needs in one weight (Phosphor ships all six with each icon).
- **A pre-1.0 dependency** (0.7.x). Its interface may change: versions are pinned exactly and
  every upgrade is its own pull request.
- **Mixed looks during the migration.** A page not yet migrated keeps its shadcn controls next to
  the new frame; the shared tokens (fonts, emerald, radii) keep the gap small.
- **Two CSS systems in one cascade** until the end: Tailwind and Astryx layers are ordered once,
  before any import.

## Consequences

- `frontend/package.json` adds `@astryxdesign/core`, its neutral theme and the CLI, at exact
  versions; `@fontsource-variable/hubot-sans` replaces `@fontsource-variable/dm-sans`.
- `design-guardrails.test.ts` follows each lot: the font rule now checks Picsou Text; the rules
  naming shadcn files move to Astryx as their area migrates.
- DESIGN.md, CONTRIBUTING.md and `docs/conventions/frontend.md` change with each lot. The
  2026-07-12 ADR on control radii keeps applying to the shadcn controls that remain; Astryx's theme
  owns the shape of the controls that replace them.
