# Feature: Christmas mode

> Last updated: 2026-12-24

## Context

From 1 December to 6 January, Picsou wears a few decorations: falling snow, a bank of snow on the
net worth card, two presents, a tree in the menu. The mode is on by default, one click stops what
moves, and one switch removes everything. It must never get in the way of a figure or a control.

## How it works

One preference, `christmasMode` in the app store, kept in the browser like the other appearance
choices:

| Value | Snow falling | Settled snow, presents, tree |
|---|---|---|
| `snowing` (default) | yes | yes |
| `still` | no | yes |
| `off` | no | no |

- The snowflake button in the home page's header switches between `snowing` and `still`.
- The switch in Settings > Appearance switches between `off` and `snowing`.
- Out of season (`isChristmasSeason`, local calendar) nothing shows, the button and the switch
  included. The stored choice is kept for the next year.

The snow falls on the home page only. The tree belongs to the menu, so it stands on every page: on
the release card, or on the account row once that card is closed. The presents leave the page of
an empty space, where the first-account card takes their room.

A click on a present opens its lid and lets confetti out; the next click shuts it. Nothing is
stored: the presents are closed again on the next visit.

### Key files

- `frontend/src/lib/christmas.ts` — the season and the three modes
- `frontend/src/components/christmas/` — `Snowfall`, `SnowfallToggle`, `SnowCap`,
  `ChristmasGifts`, `Confetti`, `ChristmasTree`
- `frontend/src/index.css` — the "Christmas mode" block: colours, layers and keyframes
- `frontend/src/pages/dashboard/DashboardPage.tsx`, `frontend/src/components/layout/AppSidebar.tsx`,
  `frontend/src/pages/settings/sections/AppearanceSection.tsx` — where each piece is placed

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| 14 small SVG layers of flakes (6 on a phone), moved by CSS `transform` and `translate` | The compositor moves them: no script and no layout per frame | A canvas redrawn on every frame, or one animated element per flake |
| The snow lies behind the cards, on the shell's lowest layer | A flake over an amount reads as a separator or a decimal point | Snow over the whole page |
| The date takes the decor down | An instance may run for months without an update | Removing the mode in a release |
| Greens and pale blues, no red, no gold | Red means a loss or a delay in Picsou, and `DESIGN.md` keeps amber out of the interface | The usual red and gold |

## Gotchas / Pitfalls

- The snow animates a `div` around each SVG, never the SVG itself: Chromium runs an animated
  `translate` on an SVG element on the main thread. DevTools, Performance, Animations names the
  reason when an animation is not composited.
- `Snowfall` is rendered beside the page's root, never in it. Inside, `space-y-*` gives it a margin
  that cuts the snow 24 px above the window's bottom, and browsers from before 2025 (Safari before
  18.4) make a `@container` the frame of its `fixed` children.
- The presents share the header's row on a wide page, and the header's labels change width with the
  language: check German around 1366 px, where the snowflake button comes closest to them.
- A page left open past midnight on 6 January keeps its decor until the member changes page: the
  date is read when a page opens.
- While the snow falls, the shell's panels lose their background, which repeats the shell's own
  colour, so that the flakes show through. A panel added to the shell with a background of its own
  hides the snow behind it.
- A scroller without an opaque background loses its own layer in Chromium on a 1x screen, and is
  painted again on every scrolled frame (about ten times the raster work). `will-change:
  scroll-position` on the shell's scroller, while it snows, gives the layer back.
- Astryx's header controls are translucent. Their wrappers on the home page carry the page's
  colour, otherwise the flakes pass through their labels.
- Under `prefers-reduced-motion`, no snow falls, its button is not shown, and a present opens
  without confetti.
- `--confetti-reach` narrows the burst on small layouts, where the presents stand near the page's
  side: wider, the page scrolls sideways while the pieces fly.
- The tree is hidden in a window lower than 44rem, which has no room for it and the destinations.

## Tests

- `christmas.test.ts` — the bounds of the season
- `DashboardPage.test.tsx` — the default, the button, the mode off, out of season, reduced motion,
  a present that opens
- `AppSidebar.test.tsx` — the tree, with and without the release card
- `AppearanceSection.test.tsx` — the switch, in and out of season

## Links

- [Home page](home-page.md)
