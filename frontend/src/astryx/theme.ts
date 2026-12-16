import { defineTheme } from '@astryxdesign/core/theme'
import { themePalette } from '@astryxdesign/core/palette'
import { neutralTheme } from '@astryxdesign/theme-neutral/built'
import { picsouIcons } from './icons'

/**
 * Picsou's Astryx theme: the neutral theme with Picsou's emerald as its only accent, Picsou Text
 * (index.css) for text, Libre Franklin for headings, and Phosphor for every icon slot.
 *
 * This is the source. The app loads the compiled `picsou.js` and `picsou.css` beside it: run
 * `bun run theme` after changing it, and commit the outputs; `make lint-frontend` fails while
 * they are stale (`bun run theme:check`).
 *
 * The accent is pinned in both modes rather than left to the palette's contrast pick: DESIGN.md
 * fixes both values (#0B6B4F light, #49C89B dark with a Forest label), the same as `--primary`
 * in index.css, whose contrast `theme-contrast.test.ts` measures. Change them together.
 */
export const picsouTheme = defineTheme({
  name: 'picsou',
  extends: neutralTheme,
  palette: themePalette({
    accent: '#0B6B4F',
    neutral: '#737373',
    danger: '#D92D20',
    recipe: 'astryx-oklch-v2',
  }),
  typography: {
    heading: { family: 'Libre Franklin Variable', fallbacks: 'system-ui, sans-serif' },
    body: { family: 'Picsou Text', fallbacks: "'Hubot Sans Variable', system-ui, sans-serif" },
  },
  tokens: {
    '--color-accent': ['#0B6B4F', '#49C89B'],
    '--color-on-accent': ['#FFFFFF', '#062A1F'],
    // The palette derives a paler mint for accent text, icons and the focus ring in dark mode
    // (#9DD5BD, #73BD9F). DESIGN.md keeps one emerald per mode on every interactive mark, and
    // #49C89B still reads at 7.2:1 on Astryx's dark surface.
    '--color-text-accent': ['#0B6B4F', '#49C89B'],
    '--color-icon-accent': ['#0B6B4F', '#49C89B'],
    '--focus-outline-color': ['#0B6B4F', '#49C89B'],
  },
  icons: picsouIcons,
})
