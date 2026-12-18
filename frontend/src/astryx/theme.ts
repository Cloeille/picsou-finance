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
    // DESIGN.md allows no blue and no amber chrome: the palette's info and warning blues and
    // yellows would put both on banners, badges and status dots. They take the neutral greys
    // instead, as the app's notices always had: a faint wash, ink for the words, a grey icon and
    // border. The icon (Info, Warning) and the words carry the difference; red stays for errors.
    '--color-info': ['#666666', '#9D9D9D'],
    '--color-warning': ['#666666', '#9D9D9D'],
    '--color-on-info': ['#FFFFFF', '#111111'],
    '--color-on-warning': ['#FFFFFF', '#111111'],
    '--color-info-muted': ['#0000000F', '#FFFFFF1A'],
    '--color-warning-muted': ['#0000000F', '#FFFFFF1A'],
    '--color-on-info-muted': ['#000000', '#FFFFFF'],
    '--color-on-warning-muted': ['#000000', '#FFFFFF'],
    '--color-text-info': ['#474747', '#C6C6C6'],
    '--color-text-warning': ['#474747', '#C6C6C6'],
    '--color-icon-info': ['#474747', '#C6C6C6'],
    '--color-icon-warning': ['#474747', '#C6C6C6'],
    '--color-border-info': ['#D4D4D4', '#515151'],
    '--color-border-warning': ['#D4D4D4', '#515151'],
    // Success keeps its colour, but in the one green DESIGN.md allows: the palette's grass
    // green (#198100) sat beside the emerald of gains and buttons as a second, unrelated green.
    // Text and icons take the gains' emerald-700 / emerald-400 (POSITIVE_AMOUNT_CLASS), dots and
    // fills the accent.
    '--color-success': ['#0B6B4F', '#49C89B'],
    '--color-on-success': ['#FFFFFF', '#062A1F'],
    '--color-success-muted': ['#0B6B4F1F', '#49C89B29'],
    '--color-on-success-muted': ['#064E3B', '#A7F3D0'],
    '--color-text-success': ['#047857', '#34D399'],
  },
  icons: picsouIcons,
})
