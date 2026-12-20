/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { describe, it, expect } from 'vitest'
import indexCss from './index.css?raw'
import viteConfig from '../vite.config.ts?raw'
import frontendIndexHtml from '../index.html?raw'
import frontendPackageJson from '../package.json?raw'
import desktopSplashHtml from '../../desktop/ui/index.html?raw'
import fr from './i18n/locales/fr.json'

// Read from disk: Vitest does not process CSS, so a `?raw` CSS import outside the app resolves empty.
// Vitest runs from frontend/.
const desktopSplashCss = readFileSync(`${process.cwd()}/../desktop/ui/style.css`, 'utf8')
import { WHATS_NEW_RELEASES } from './lib/whats-new'

const allTsxRaw = import.meta.glob<string>('./**/*.tsx', {
  query: '?raw',
  import: 'default',
  eager: true,
})

const allTsRaw = import.meta.glob<string>('./**/*.ts', {
  query: '?raw',
  import: 'default',
  eager: true,
})

const tsxEntries = Object.entries(allTsxRaw)
  .filter(([file]) => !file.includes('.test.'))
  .map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)

const sourceEntries = [...Object.entries(allTsxRaw), ...Object.entries(allTsRaw)]
  .filter(([file]) => !file.includes('.test.') && !file.startsWith('./demo/'))
  .map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)

function sourceOf(relPath: string): string {
  const found = allTsxRaw[`./${relPath}`]
  if (typeof found !== 'string') {
    throw new Error(`Expected source file ./${relPath} to exist`)
  }
  return found
}

const NEUTRAL_PALETTE_RX =
  /\b(?:text|bg|border|ring|divide|fill|stroke|from|via|to|outline|placeholder|decoration|accent|caret)(?:-(?:[trblxyse]|offset|inset))?-(?:gray|slate|zinc|neutral|stone)-\d/

const RAW_ERROR_RX =
  /\b(?:err|error|e)\??\.message\b(?![\w(])|\(\s*(?:err|error|e)\s+as\s+[^()]*(?:\([^()]*\)[^()]*)*\)!?\??\.message\b(?![\w(])|\bresponse\??\.data\??\.detail\b/

const RE_PILLED_RX = /\brounded-(?:full|xl|2xl|3xl)\b/

/**
 * The className values of every `<Tag ...>` opening element, scanned instead of matched with a
 * regex: a `>` inside an attribute expression (`onClick={() => go()}`) does not end the element,
 * and an element nested in an attribute (`icon={<X className="..." />}`) is not the tag's own.
 */
function jsxClassNames(source: string, tags: readonly string[]): Array<{ index: number; value: string }> {
  const found: Array<{ index: number; value: string }> = []
  // Comments render nothing: blank them (same length, newlines kept) so a commented-out element is never scanned.
  const content = source.replace(/\/\*[\s\S]*?\*\/|(?<=^|\s)\/\/[^\n]*/g, (comment) => comment.replace(/[^\n]/g, ' '))
  const opening = new RegExp(`<(?:${tags.join('|')})\\b`, 'g')
  const skipQuoted = (from: number): number => {
    const quote = content[from]
    let i = from + 1
    while (i < content.length && content[i] !== quote) i += content[i] === '\\' ? 2 : 1
    return i
  }
  const skipBraces = (from: number): number => {
    let depth = 0
    for (let i = from; i < content.length; i++) {
      const ch = content[i]
      if (ch === '"' || ch === "'" || ch === '`') i = skipQuoted(i)
      else if (ch === '{') depth++
      else if (ch === '}' && --depth === 0) return i
    }
    return content.length
  }
  for (const start of content.matchAll(opening)) {
    for (let i = start.index + start[0].length; i < content.length; i++) {
      const ch = content[i]
      if (ch === '>') break
      if (ch !== '"' && ch !== "'" && ch !== '{') continue
      const end = ch === '{' ? skipBraces(i) : skipQuoted(i)
      if (/(?<![-:.])\b\w*[cC]lassName\s*=\s*$/.test(content.slice(start.index, i))) found.push({ index: start.index, value: content.slice(i, end + 1) })
      i = end
    }
  }
  return found
}

/**
 * Blocking UI & copy guardrails enforced in CI (`make test-frontend`).
 * Every rule below mirrors CONTRIBUTING.md ("UI, Design & Copy Standards") and DESIGN.md
 * so pull requests cannot silently regress typography, native OS widgets, modal layouts,
 * z-index stacking, color restraint, or French copy standards.
 */
describe('UI & design system guardrails (see CONTRIBUTING.md & DESIGN.md)', () => {
  it('bundles exactly Libre Franklin for headings and figures and Hubot Sans for text with no remote fonts', () => {
    const fontsourceImports = [...indexCss.matchAll(/@import\s+["'](@fontsource[^"']+)["']/g)]
      .map((m) => m[1])
      .sort()
    expect(
      fontsourceImports,
      'Picsou bundles exactly two font families: Hubot Sans and Libre Franklin (see DESIGN.md §3)',
    ).toEqual(['@fontsource-variable/hubot-sans', '@fontsource-variable/libre-franklin'])

    const pkg = JSON.parse(frontendPackageJson) as {
      dependencies?: Record<string, string>
      devDependencies?: Record<string, string>
    }
    const fontsourceDeps = Object.keys({ ...pkg.dependencies, ...pkg.devDependencies })
      .filter((name) => name.startsWith('@fontsource'))
      .sort()
    expect(
      fontsourceDeps,
      'frontend/package.json must list only @fontsource-variable/hubot-sans and @fontsource-variable/libre-franklin',
    ).toEqual(['@fontsource-variable/hubot-sans', '@fontsource-variable/libre-franklin'])

    expect(indexCss, '--font-sans must stay the Picsou Text composite, then Hubot Sans Variable').toMatch(
      /--font-sans:\s*'Picsou Text',\s*'Hubot Sans Variable',\s*sans-serif;/,
    )
    expect(indexCss, '--font-heading must stay set to Libre Franklin Variable').toMatch(
      /--font-heading:\s*'Libre Franklin Variable',\s*sans-serif;/,
    )
    expect(indexCss, '--font-mono must alias --font-sans (never a third family)').toMatch(
      /--font-mono:\s*var\(--font-sans\);/,
    )

    expect(indexCss, 'h1..h6 must use var(--font-heading)').toMatch(
      /h1,\s*h2,\s*h3\s*\{[^}]*font-family:\s*var\(--font-heading\)/,
    )
    expect(indexCss, 'cn-card-title must use var(--font-heading)').toMatch(
      /@utility cn-card-title\s*\{[^}]*font-family:\s*var\(--font-heading\)/,
    )
    expect(indexCss, 'cn-font-heading must use var(--font-heading)').toMatch(
      /@utility cn-font-heading\s*\{[^}]*font-family:\s*var\(--font-heading\)/,
    )
    expect(sourceOf('components/ui/card.tsx'), 'CardTitle must carry cn-card-title and cn-font-heading').toContain(
      'cn-card-title cn-font-heading',
    )
    expect(sourceOf('components/ui/dialog.tsx'), 'DialogTitle must carry font-heading').toContain('font-heading')
    expect(sourceOf('components/ui/sheet.tsx'), 'SheetTitle must carry font-heading').toContain('font-heading')

    // The only @font-face rules are the two halves of "Picsou Text", each pointing at a file the
    // @fontsource packages above already bundle: Hubot Sans letters, Libre Franklin figures.
    const fontFaces = [...indexCss.matchAll(/@font-face\s*\{([^}]*)\}/g)].map((m) => m[1])
    expect(fontFaces, 'index.css declares exactly the two Picsou Text @font-face rules').toHaveLength(2)
    for (const face of fontFaces) {
      expect(face, 'an @font-face in index.css may only build Picsou Text').toMatch(/font-family:\s*'Picsou Text';/)
      expect(face, 'Picsou Text only reuses the bundled @fontsource files').toMatch(
        /src:\s*url\('\.\.\/node_modules\/@fontsource-variable\/(?:hubot-sans|libre-franklin)\/files\/[\w-]+\.woff2'\)/,
      )
    }
    expect(fontFaces[0], 'Picsou Text letters come from Hubot Sans').toContain('hubot-sans-latin-wght-normal.woff2')
    expect(fontFaces[1], 'Picsou Text figures come from Libre Franklin, declared last so they win').toContain(
      'libre-franklin-latin-wght-normal.woff2',
    )
    expect(fontFaces[1], 'Picsou Text takes only figures, %, +, minus and € from Libre Franklin').toMatch(
      /unicode-range:\s*U\+0030-0039, U\+0025, U\+002B, U\+2212, U\+20AC;/,
    )
    const cssOutsideFontFaces = indexCss.replace(/@font-face\s*\{[^}]*\}/g, '')
    const rawFontFamilies = [...cssOutsideFontFaces.matchAll(/font-family:\s*([^;]+);/g)].map((m) => m[1].trim())
    for (const family of rawFontFamilies) {
      expect(
        ['var(--font-sans)', 'var(--font-heading)'].includes(family),
        `Unexpected font-family "${family}" in index.css (only var(--font-sans) and var(--font-heading) are allowed)`,
      ).toBe(true)
    }

    const remoteFontRx =
      /fonts\.googleapis\.com|fonts\.gstatic\.com|use\.typekit\.net|rsms\.me|@import\s+(?:url\()?["']?https?:\/\//i
    expect(indexCss, 'Never load remote fonts in index.css').not.toMatch(remoteFontRx)
    expect(frontendIndexHtml, 'Never load remote fonts in frontend/index.html').not.toMatch(remoteFontRx)
    expect(desktopSplashHtml, 'Never load remote fonts in desktop/ui/index.html').not.toMatch(remoteFontRx)
    expect(desktopSplashCss, 'Never load remote fonts in desktop/ui/style.css').not.toMatch(remoteFontRx)
    const forbiddenFontClassRx = /\bfont-(?:\[|serif\b)/
    expect(forbiddenFontClassRx.test("font-['Inter']")).toBe(true)
    expect(forbiddenFontClassRx.test('font-serif')).toBe(true)
    expect(forbiddenFontClassRx.test('font-heading')).toBe(false)
    expect(forbiddenFontClassRx.test('font-sans')).toBe(false)

    for (const [file, content] of sourceEntries) {
      expect(content, `Never load remote fonts in ${file}`).not.toMatch(remoteFontRx)
      expect(content, `Do not hardcode inline fontFamily in ${file}`).not.toMatch(/\bfontFamily\s*:/)
    }
    for (const [file, content] of tsxEntries) {
      expect(
        content,
        `Do not use arbitrary font-[...] or font-serif classes in ${file} (use font-sans or font-heading)`,
      ).not.toMatch(forbiddenFontClassRx)
    }

    expect(desktopSplashCss, 'desktop/ui/style.css body must use Hubot Sans Variable').toContain('"Hubot Sans Variable"')
    expect(desktopSplashCss, 'desktop/ui/style.css h1 must use Libre Franklin Variable').toContain(
      '"Libre Franklin Variable"',
    )
  })

  it('lets buttons and fields inherit the word spacing of the page', () => {
    // Browsers reset word-spacing on form controls; keep them aligned with the surrounding page.
    expect(
      indexCss.replace(/\s+/g, ' '),
      'button labels and fields must inherit word spacing from the page',
    ).toContain('button, input, select, textarea { word-spacing: inherit; }')
  })

  it('never inlines a font as a data: URI, which the Content-Security-Policy refuses', () => {
    expect(viteConfig, 'vite.config.ts must keep fonts out of assetsInlineLimit').toMatch(
      /assetsInlineLimit:.*woff2/,
    )
  })

  it('forbids raw OS-native <select> tags (use Radix Select or NativeSelect)', () => {
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      if (file.endsWith('/NativeSelect.tsx')) continue
      if (/<select\b/.test(content)) violations.push(file)
    }
    expect(
      violations,
      'Raw <select> renders OS-native popups. Use @/components/ui/select or @/components/shared/NativeSelect instead (see CONTRIBUTING.md).',
    ).toEqual([])
  })

  it('forbids raw HTML <details>/<summary> elements and raw Unicode triangle icons', () => {
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      if (/<details\b|<summary\b/.test(content)) {
        violations.push(`${file} (<details>/<summary>)`)
      }
      if (/[▶▼▸▾►◄]/.test(content)) {
        violations.push(`${file} (raw Unicode triangle)`)
      }
    }
    expect(
      violations,
      'Do not use native <details>/<summary> or raw Unicode triangles. Build collapsible sections with a button and Phosphor CaretDown (see CONTRIBUTING.md).',
    ).toEqual([])
  })

  it('forbids yellow/amber/orange/violet/purple Tailwind chrome classes outside the narrow semantic status dots', () => {
    const allowlist = new Set([
      'components/shared/PriceFreshnessDot.tsx',
      'pages/setup/SetupStepAdmin.tsx',
    ])
    const rx = /\b(?:bg|text|border|ring)-(?:amber|yellow|orange|violet|purple)-\d/
    const violations: string[] = []
    for (const [file, content] of sourceEntries) {
      if (allowlist.has(file)) continue
      if (rx.test(content)) violations.push(file)
    }
    expect(
      violations,
      'Yellow/amber/orange/violet/purple UI chrome is forbidden in Picsou. Use neutral muted surfaces, Emerald primary, or destructive red (see DESIGN.md & CONTRIBUTING.md).',
    ).toEqual([])
  })

  it('forbids low-contrast raw status palette classes, emerald progress overrides, and missing dark variants', () => {
    const lowContrastRx = /\b(?:bg-green-\d|text-(?:green|emerald|red|rose)-(?:500|600))\b|progress-indicator\]\]:bg-emerald-/
    const violations: string[] = []
    for (const [file, content] of sourceEntries) {
      for (const [idx, line] of content.split('\n').entries()) {
        if (lowContrastRx.test(line)) {
          violations.push(`${file}:${idx + 1}: ${line.trim().slice(0, 100)}`)
        }
        if (/\btext-emerald-700\b/.test(line) && !/\bdark:text-emerald-/.test(line)) {
          violations.push(`${file}:${idx + 1}: text-emerald-700 missing dark: variant`)
        }
      }
    }
    expect(
      violations,
      'Use AA-compliant text-emerald-700 dark:text-emerald-400 (or text-primary / text-destructive) and default bg-primary Progress fills (see DESIGN.md §2).',
    ).toEqual([])
  })

  it('forbids malformed leading-dot class typos such as ".5 animate-spin"', () => {
    const brokenClassRx = /\bclassName=(?:["'`]|[^>]*?["'`])[^"'`]*?(?<=["'`\s])\.5\b/
    expect(brokenClassRx.test('<CircleNotch size={14} className=".5 animate-spin" />')).toBe(true)
    expect(brokenClassRx.test('<UploadSimple className=".5 size-4" />')).toBe(true)
    expect(brokenClassRx.test('<CircleNotch className="size-3.5 animate-spin" />')).toBe(false)
    const violations: string[] = []
    for (const [file, content] of sourceEntries) {
      for (const [idx, line] of content.split('\n').entries()) {
        if (brokenClassRx.test(line)) {
          violations.push(`${file}:${idx + 1}: ${line.trim().slice(0, 100)}`)
        }
      }
    }
    expect(violations, 'Remove broken leading-dot Tailwind class fragments (e.g. ".5 animate-spin").').toEqual([])
  })

  it('keeps CardTitle at its 1rem Small-Bold size without oversized or undersized overrides', () => {
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      for (const match of content.matchAll(/<CardTitle\b[^>]*className="([^"]*)"/g)) {
        const cls = match[1]
        if (/\btext-(?:xs|sm|lg|xl|2xl|3xl|4xl)\b/.test(cls)) {
          violations.push(`${file}: ${cls}`)
        }
      }
    }
    expect(
      violations,
      'CardTitle stays at 1rem (cn-card-title) per DESIGN.md "The Small-Bold Rule"; use <h1> for standalone page headings.',
    ).toEqual([])
  })

  it('forbids passing text-muted-foreground directly to CurrencyDisplay', () => {
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      for (const match of content.matchAll(/<CurrencyDisplay\b([\s\S]*?)\/>/g)) {
        if (/\btext-muted-foreground\b/.test(match[1])) {
          violations.push(`${file}: <CurrencyDisplay> rendered in Quiet Slate`)
        }
      }
    }
    expect(
      violations,
      'Critical financial figures must render in Ledger Ink (text-foreground), never Quiet Slate (see DESIGN.md "The Critical Ink Rule").',
    ).toEqual([])
  })

  it('forbids resting shadows on non-floating cards and controls', () => {
    // Floating surfaces (tooltips, fixed skip-link, raised switch thumb, unused vendor sidebar) are exempt.
    const allowlist = new Set([
      'components/ui/switch.tsx',
      'components/ui/sidebar.tsx',
      'components/layout/AppLayout.tsx',
      'components/shared/CashflowSankey.tsx',
      'pages/analysis/BreakdownChart.tsx',
    ])
    const shadowRx = /(?<!drop-)\b(?:hover:)?shadow-(?:xs|sm|md)\b/
    const violations: string[] = []
    for (const [file, content] of sourceEntries) {
      if (allowlist.has(file)) continue
      if (shadowRx.test(content)) violations.push(file)
    }
    expect(
      violations,
      'Surfaces and controls are flat at rest (no shadow-xs/sm/hover:shadow-md) per DESIGN.md "The Flat-By-Default Rule".',
    ).toEqual([])
  })

  it('forbids blue/indigo/sky/cyan chrome classes and keeps brand tokens emerald in index.css and desktop splash', () => {
    const chromeBlueRx =
      /\b(?:bg|text|border(?:-[trblxyse])?|ring(?:-offset)?|stroke|fill|from|to|via|outline|decoration|accent|caret|divide|shadow)-(?:blue|indigo|sky|cyan)-\d/

    // Self-check that extended utility prefixes, directional border/ring-offset variants, and cyan are caught without matching emerald.
    expect(chromeBlueRx.test('outline-blue-500')).toBe(true)
    expect(chromeBlueRx.test('decoration-indigo-600')).toBe(true)
    expect(chromeBlueRx.test('accent-sky-500')).toBe(true)
    expect(chromeBlueRx.test('caret-cyan-600')).toBe(true)
    expect(chromeBlueRx.test('divide-blue-200')).toBe(true)
    expect(chromeBlueRx.test('shadow-cyan-500/20')).toBe(true)
    expect(chromeBlueRx.test('border-t-blue-500')).toBe(true)
    expect(chromeBlueRx.test('border-x-indigo-400')).toBe(true)
    expect(chromeBlueRx.test('border-s-sky-500')).toBe(true)
    expect(chromeBlueRx.test('ring-offset-cyan-500')).toBe(true)
    expect(chromeBlueRx.test('text-emerald-700')).toBe(false)

    const violations: string[] = []
    for (const [file, content] of sourceEntries) {
      if (chromeBlueRx.test(content)) violations.push(file)
    }
    expect(
      violations,
      'Blue/indigo/sky/cyan UI chrome is forbidden in Picsou. Use Emerald (primary) or neutral surfaces (see DESIGN.md & CONTRIBUTING.md).',
    ).toEqual([])

    const nonSliceCss = indexCss
      .split('\n')
      .filter((line) => !/^\s*--slice-\d+:/.test(line))
      .join('\n')
    const legacyBlueHueRx = /oklch\([\d.]+ [\d.]+ (?:254|259|262|264|265|267)\b/
    expect(nonSliceCss, 'Do not re-introduce blue/indigo/sky/cyan utilities in index.css outside --slice-N').not.toMatch(
      /\b(?:blue|indigo|sky|cyan)-\d/,
    )
    expect(nonSliceCss, 'Do not re-introduce legacy Coffre Blue hues in index.css').not.toMatch(
      legacyBlueHueRx,
    )

    for (const token of ['primary', 'ring', 'sidebar-primary', 'sidebar-ring']) {
      const matches = [...nonSliceCss.matchAll(new RegExp(`--${token}:\\s*oklch\\(([\\d.]+) ([\\d.]+) ([\\d.]+)\\)`, 'g'))]
      expect(matches.length, `Expected :root and .dark definitions for --${token}`).toBe(2)
      for (const match of matches) {
        const hue = Number(match[3])
        expect(hue, `--${token} hue must stay in the emerald range (155..175)`).toBeGreaterThanOrEqual(155)
        expect(hue, `--${token} hue must stay in the emerald range (155..175)`).toBeLessThanOrEqual(175)
      }
    }

    expect(desktopSplashHtml, 'Do not keep legacy Coffre Blue hues in desktop/ui/index.html').not.toMatch(
      legacyBlueHueRx,
    )
    expect(desktopSplashHtml, 'Do not refer to Coffre Blue in desktop/ui/index.html').not.toMatch(
      /Coffre Blue/i,
    )
    expect(desktopSplashCss, 'Do not keep legacy Coffre Blue hues in desktop/ui/style.css').not.toMatch(
      legacyBlueHueRx,
    )
    expect(desktopSplashCss, 'Do not refer to Coffre Blue in desktop/ui/style.css').not.toMatch(
      /Coffre Blue/i,
    )
    const desktopPrimaryMatches = [
      ...desktopSplashCss.matchAll(/--primary:\s*oklch\(([\d.]+) ([\d.]+) ([\d.]+)\)/g),
    ]
    expect(desktopPrimaryMatches.length, 'Expected light and dark --primary definitions in desktop/ui/style.css').toBe(2)
    for (const match of desktopPrimaryMatches) {
      const hue = Number(match[3])
      expect(hue, 'desktop/ui/style.css --primary hue must stay in the emerald range (155..175)').toBeGreaterThanOrEqual(155)
      expect(hue, 'desktop/ui/style.css --primary hue must stay in the emerald range (155..175)').toBeLessThanOrEqual(175)
    }
  })

  it('forbids bare variant="link" buttons', () => {
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      if (file.endsWith('/button.tsx')) continue
      if (/variant=["']link["']/.test(content)) violations.push(file)
    }
    expect(
      violations,
      'Do not use bare variant="link" buttons. Use variant="outline" or variant="ghost" buttons instead (see CONTRIBUTING.md).',
    ).toEqual([])
  })

  it('preserves vertical scroll and horizontal grid containment on DialogContent', () => {
    const dialog = sourceOf('components/ui/dialog.tsx')
    expect(dialog, 'DialogContent must constrain CSS grid to 1 column (grid-cols-1)').toContain('grid-cols-1')
    expect(dialog, 'DialogContent must shrink children (*:min-w-0)').toContain('*:min-w-0')
    expect(dialog, 'DialogContent must block horizontal scrollbars (overflow-x-hidden)').toContain('overflow-x-hidden')
    expect(dialog, 'DialogContent must scroll tall forms internally (overflow-y-auto)').toContain('overflow-y-auto')
    expect(dialog, 'DialogContent must stay within the viewport height').toContain('max-h-[calc(100dvh-2rem)]')
  })

  it('preserves the strict z-index hierarchy across navigation, modals, popovers, and tooltips', () => {
    const mobileNav = sourceOf('components/layout/MobileBottomNav.tsx')
    const dialog = sourceOf('components/ui/dialog.tsx')
    const sheet = sourceOf('components/ui/sheet.tsx')
    const dropdown = sourceOf('components/ui/dropdown-menu.tsx')
    const select = sourceOf('components/ui/select.tsx')
    const tooltip = sourceOf('components/ui/tooltip.tsx')

    expect(mobileNav, 'MobileBottomNav must stay on z-40').toContain('z-40')
    expect(dialog, 'Dialog must stay on z-50').toContain('z-50')
    expect(sheet, 'Sheet must stay on z-50').toContain('z-50')
    expect(dropdown, 'DropdownMenu must float above dialogs on z-[60]').toContain('z-[60]')
    expect(select, 'Select popover must float above dialogs on z-[60]').toContain('z-[60]')
    expect(tooltip, 'Tooltip must sit on top at z-[70]').toContain('z-[70]')
  })

  it('forbids floating viewport-tall min-h EmptyState blocks', () => {
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      if (/min-h-\[calc\(100vh-14rem\)\]/.test(content)) violations.push(file)
    }
    expect(
      violations,
      'Do not render floating min-h-[calc(100vh-14rem)] empty states. Wrap EmptyState in <Card><CardContent><EmptyState className="py-8" ... /></CardContent></Card> (see CONTRIBUTING.md).',
    ).toEqual([])
  })

  it('forbids double vertical padding on CardContent (Card already provides symmetric py-4 / py-3)', () => {
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      // LoginPage explicitly sets py-0 on its outer Card.
      if (file.endsWith('pages/login/LoginPage.tsx')) continue
      for (const match of content.matchAll(/<CardContent\b[^>]*className="([^"]*)"/g)) {
        const cls = match[1]
        if (/\b(?:py|p)-(?:[1-9]\d*(?:\.\d)?)\b/.test(cls) || /\bpt-6\b/.test(cls)) {
          violations.push(`${file}: ${cls}`)
        }
      }
    }
    expect(
      violations,
      'Card already sets py-4 (or py-3 with size="sm"); adding py-* or p-* on CardContent doubles vertical padding.',
    ).toEqual([])
  })

  it('ensures every static t("...") key used in TSX exists in fr.json', () => {
    function hasKey(key: string): boolean {
      let cur: unknown = fr
      for (const part of key.split('.')) {
        if (cur && typeof cur === 'object' && part in (cur as Record<string, unknown>)) {
          cur = (cur as Record<string, unknown>)[part]
        } else {
          return false
        }
      }
      return typeof cur === 'string' || Array.isArray(cur)
    }

    const missing: string[] = []
    const rx = /(?<![A-Za-z0-9_])t\(\s*['"]([a-zA-Z0-9_.-]+)['"]/g
    for (const [file, content] of tsxEntries) {
      for (const match of content.matchAll(rx)) {
        const key = match[1]
        if (!key.includes('.')) continue
        if (!hasKey(key) && !hasKey(`${key}_one`) && !hasKey(`${key}_other`)) {
          missing.push(`${file}: ${key}`)
        }
      }
    }
    expect(missing, 'Missing translation keys found in TSX — add them to all four locale files.').toEqual([])
  })

  it('enforces French copy rules in fr.json (no em dashes, no arrows, no "IA" abbreviation)', () => {
    const emDashViolations: string[] = []
    const arrowViolations: string[] = []
    const iaViolations: string[] = []

    function walk(node: unknown, prefix: string) {
      if (typeof node === 'string') {
        if (node.includes('—')) emDashViolations.push(`${prefix}: ${node}`)
        if (node.includes('→')) arrowViolations.push(`${prefix}: ${node}`)
        if (/(?<![A-Za-zÀ-ÿ])IA(?![A-Za-zÀ-ÿ])/.test(node)) iaViolations.push(`${prefix}: ${node}`)
      } else if (node && typeof node === 'object') {
        for (const [k, v] of Object.entries(node)) {
          walk(v, prefix ? `${prefix}.${k}` : k)
        }
      }
    }
    walk(fr, '')

    expect(emDashViolations, 'Do not use em dashes (—) in French UI copy (use ":" or natural phrasing).').toEqual([])
    expect(arrowViolations, 'Do not use arrows (→) in French UI prose.').toEqual([])
    expect(iaViolations, 'Do not abbreviate to "IA" in French UI copy; write "intelligence artificielle".').toEqual([])
  })

  it('keeps What’s New releases complete in all four locales and compliant with French copy rules', () => {
    expect(WHATS_NEW_RELEASES.length).toBeGreaterThan(0)
    for (const release of WHATS_NEW_RELEASES) {
      for (const lang of ['fr', 'en', 'de', 'es'] as const) {
        expect(release.summary[lang].trim().length, `${release.version} summary (${lang})`).toBeGreaterThan(0)
        expect(release.highlights[lang].length, `${release.version} highlights (${lang})`).toBeGreaterThan(0)
      }
      for (const text of [release.summary.fr, ...release.highlights.fr]) {
        expect(text, `No em dash in French What's New (${release.version})`).not.toContain('—')
        expect(text, `No arrow in French What's New (${release.version})`).not.toContain('→')
        expect(
          /(?<![A-Za-zÀ-ÿ])IA(?![A-Za-zÀ-ÿ])/.test(text),
          `Write "intelligence artificielle" instead of "IA" in ${release.version}: ${text}`,
        ).toBe(false)
      }
    }
  })

  it('keeps standard progress bars unified at h-2 rounded-full', () => {
    const progressPrimitive = sourceOf('components/ui/progress.tsx')
    expect(progressPrimitive).toContain('h-2')
    expect(progressPrimitive).toContain('rounded-full')

    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      // Top-edge viewport loading bar in SetupLayout intentionally uses h-1 rounded-none.
      if (file.endsWith('pages/setup/SetupLayout.tsx')) continue
      for (const match of content.matchAll(/<Progress\b[^>]*className="([^"]*)"/g)) {
        const cls = match[1]
        if (/\bh-(?:1|1\.5|2\.5|3)\b/.test(cls)) {
          violations.push(`${file}: ${cls}`)
        }
      }
    }
    expect(
      violations,
      'Progress bars should use the shared h-2 rounded-full default instead of per-page height overrides.',
    ).toEqual([])
  })

  it('uses Phosphor Icons exclusively and forbids decorative icons inside CardTitle, DialogTitle, and TabsTrigger', () => {
    const lucideViolations: string[] = []
    const violations: string[] = []
    const phosphorImportRx = /import\s*\{([^}]+)\}\s*from\s*['"]@phosphor-icons\/react['"]/
    for (const [file, content] of tsxEntries) {
      if (content.includes("from 'lucide-react'") || content.includes('from "lucide-react"')) {
        lucideViolations.push(file)
      }
      const m = phosphorImportRx.exec(content)
      if (!m) continue
      const icons = m[1]
        .split(',')
        .map((s) => s.trim().split(/\s+as\s+/).pop()?.trim())
        .filter((s): s is string => !!s && !s.startsWith('type '))
      if (icons.length === 0) continue
      const iconRx = new RegExp(`<(${icons.join('|')})\\b`)
      for (const tag of ['CardTitle', 'DialogTitle', 'TabsTrigger']) {
        const blockRx = new RegExp(`<${tag}\\b[^>]*>([\\s\\S]{0,300}?)</${tag}>`, 'g')
        for (const match of content.matchAll(blockRx)) {
          if (iconRx.test(match[1])) {
            violations.push(`${file} <${tag}>: ${match[1].replace(/\s+/g, ' ').trim().slice(0, 80)}`)
          }
        }
      }
      // Also guard custom role="tab" section tablists (excluding SyncPage bank/provider brand logos).
      if (!file.endsWith('pages/sync/SyncPage.tsx')) {
        for (const match of content.matchAll(/<button\b[^>]*role="tab"[^>]*>([\s\S]{0,220}?)<\/button>/g)) {
          if (/<Icon\b/.test(match[1]) || iconRx.test(match[1])) {
            violations.push(`${file} role="tab": ${match[1].replace(/\s+/g, ' ').trim().slice(0, 80)}`)
          }
        }
      }
    }
    expect(
      lucideViolations,
      'Picsou uses @phosphor-icons/react exclusively (see DESIGN.md "Icons").',
    ).toEqual([])
    expect(
      violations,
      'Keep CardTitle, DialogTitle, and TabsTrigger text-only (see DESIGN.md "Icons").',
    ).toEqual([])
  })

  it('keeps all Recharts Area and Line curves dot-free at rest (dot={false})', () => {
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      if (!/from\s+['"]recharts['"]/.test(content)) continue
      for (const match of content.matchAll(/<(Area|Line)\b([\s\S]*?)\/>/g)) {
        const [, tag, props] = match
        if (!/\bdot=\{false\}/.test(props)) {
          violations.push(`${file} <${tag}>: missing dot={false}`)
        }
      }
    }
    expect(
      violations,
      'Every Recharts <Area> and <Line> series must set dot={false} so curves stay smooth without static dots (see DESIGN.md "Charts").',
    ).toEqual([])
  })

  it('never forces Recharts isAnimationActive={true} so built-in prefers-reduced-motion ("auto") stays active', () => {
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      if (!/from\s+['"]recharts['"]/.test(content)) continue
      if (/\bisAnimationActive=\{\s*true\s*\}/.test(content)) {
        violations.push(file)
      }
    }
    expect(
      violations,
      'Leave Recharts isAnimationActive at its default ("auto") or false so prefers-reduced-motion is honoured.',
    ).toEqual([])
  })

  it('routes red/green amount colouring through signedAmountClass or CurrencyDisplay colorBySign', () => {
    const violations: string[] = []
    const rawColorRx = /\btext-(?:emerald|green|red|rose)-\d+\b/
    const ternarySignRx = /(?:>=?|<=?)\s*0\s*\?[^;<]{0,160}?\btext-(?:emerald|green|red|rose)-\d+\b/

    // Self-check that the guardrail catches <= 0 and multiline class ternaries without matching JSX branches.
    expect(ternarySignRx.test("val <= 0 ? 'text-red-500' : 'text-emerald-500'")).toBe(true)
    expect(ternarySignRx.test("val >= 0\n  ? 'text-emerald-600'\n  : 'text-destructive'")).toBe(true)
    expect(ternarySignRx.test('{applied > 0 ? (<p className="text-emerald-600">ok</p>) : null}')).toBe(false)

    for (const [file, content] of tsxEntries) {
      if (file === 'components/shared/CurrencyDisplay.tsx') continue
      for (const match of content.matchAll(/<CurrencyDisplay\b([\s\S]*?)\/>/g)) {
        if (rawColorRx.test(match[1])) {
          violations.push(`${file} <CurrencyDisplay>: hardcoded red/green class`)
        }
      }
      if (ternarySignRx.test(content)) {
        violations.push(`${file}: ad-hoc sign ternary with hardcoded red/green class`)
      }
    }
    expect(
      violations,
      'Use signedAmountClass() from @/lib/money or <CurrencyDisplay colorBySign /> instead of hardcoded red/green Tailwind classes on amounts (see DESIGN.md "The Green Is For Growth Rule").',
    ).toEqual([])
  })

  it('requires an accessible name (aria-label, aria-labelledby, or sr-only) on every icon-only Button', () => {
    function findUnlabeledIconButtons(content: string): string[] {
      const hits: string[] = []
      for (const m of content.matchAll(/<Button\b/g)) {
        let i = m.index + m[0].length, depth = 0, quote: string | null = null
        while (i < content.length) {
          const [ch, next] = [content[i], content[i + 1]]
          if (quote) {
            if (ch === '\\') { i += 2; continue }
            if (ch === quote) quote = null
          } else if (ch === '/' && next === '/') { i = (content.indexOf('\n', i + 2) + 1) || content.length; continue }
          else if (ch === '/' && next === '*') { const end = content.indexOf('*/', i + 2); i = end === -1 ? content.length : end + 2; continue }
          else if (ch === '"' || ch === "'" || ch === '`') quote = ch
          else if (ch === '{') depth++
          else if (ch === '}') depth = Math.max(0, depth - 1)
          else if (ch === '>' && depth === 0) {
            const props = content.slice(m.index + m[0].length, i)
            if (/\bsize=["']icon(?:-[^"']*)?["']/.test(props)) {
              const closeIdx = props.trimEnd().endsWith('/') ? i : content.indexOf('</Button>', i + 1)
              const body = closeIdx > i ? content.slice(i + 1, closeIdx) : ''
              if (!/\baria-label(?:ledby)?=/.test(props) && !/\bsr-only\b/.test(body)) {
                hits.push(`L${content.slice(0, m.index).split('\n').length}`)
              }
            }
            break
          }
          i++
        }
      }
      return hits
    }

    expect(findUnlabeledIconButtons('<Button size="icon" title="Edit"><Pencil /></Button>')).toEqual(['L1'])
    expect(findUnlabeledIconButtons('<Button size="icon-sm" aria-label={t("common.edit")}><Pencil /></Button>')).toEqual([])
    expect(findUnlabeledIconButtons('<Button size="icon-xs"><X /><span className="sr-only">Close</span></Button>')).toEqual([])

    const violations = tsxEntries.flatMap(([file, content]) =>
      findUnlabeledIconButtons(content).map((loc) => `${file}:${loc}`),
    )
    expect(
      violations,
      'Every icon-only <Button size="icon*"> must carry aria-label, aria-labelledby, or sr-only text (Phosphor icons default to aria-hidden="true"; title alone is not reliable for touch screen readers).',
    ).toEqual([])
  })

  it('leaves the focus of an Astryx text field to the field itself', () => {
    // The halo of the global :focus-visible rule outlives Astryx's own `outline: none` and draws a
    // second box inside every Astryx TextInput and Selector search row.
    expect(
      indexCss.replace(/\s+/g, ' '),
      'index.css must drop the global focus halo on text fields inside Astryx components',
    ).toMatch(
      /:where\(\[class\*="astryx-"\]\) :where\(input:not\(\[type="checkbox"\], \[type="radio"\]\), textarea\):focus-visible \{ box-shadow: none; \}/,
    )
  })

  it('leaves the focus of an Astryx focus owner to the wrapper that rings it', () => {
    // A Selector's button, a ListItem's invisible button and a clickable card carry the attribute;
    // the global halo drew a second box inside the ring Astryx already draws around them.
    expect(
      indexCss.replace(/\s+/g, ' '),
      'index.css must drop the global focus halo on the controls Astryx wrappers ring',
    ).toMatch(/\[data-astryx-focus-owner=""\]:focus-visible \{ box-shadow: none; \}/)
  })

  it('keeps the centralized :focus-visible outline intact on interactive primitives and custom controls', () => {
    expect(indexCss, 'index.css must keep the centralized :focus-visible outline').toMatch(
      /:where\([^)]+(?:\([^)]*\))*[^)]*\):focus-visible\s*\{[^}]*outline:\s*2px solid var\(--ring\);[^}]*outline-offset:\s*2px;/,
    )

    // Core interactive primitives must inherit the global :focus-visible style from index.css
    // without suppressing outline or adding per-component focus rings.
    const corePrimitives = [
      'components/ui/button.tsx',
      'components/ui/input.tsx',
      'components/ui/switch.tsx',
      'components/ui/checkbox.tsx',
    ]
    const primitiveViolations: string[] = []
    for (const file of corePrimitives) {
      const content = sourceOf(file)
      if (/\boutline-(?:none|hidden)\b/.test(content)) {
        primitiveViolations.push(`${file}: outline-none/outline-hidden overrides index.css :focus-visible`)
      }
      if (/\b(?:focus|focus-visible):ring-/.test(content)) {
        primitiveViolations.push(`${file}: per-component focus ring doubles or weakens index.css`)
      }
    }

    // SelectTrigger is an interactive combobox button; SelectItem (role="option") intentionally
    // uses focus:bg-accent inside the popup listbox, so scope the strict check to SelectTrigger.
    const selectSource = sourceOf('components/ui/select.tsx')
    const selectTriggerMatch = selectSource.match(/function SelectTrigger[\s\S]*?^}/m)
    expect(selectTriggerMatch, 'Expected SelectTrigger definition in components/ui/select.tsx').not.toBeNull()
    if (selectTriggerMatch) {
      if (/\boutline-(?:none|hidden)\b/.test(selectTriggerMatch[0])) {
        primitiveViolations.push('components/ui/select.tsx (SelectTrigger): outline-none overrides index.css :focus-visible')
      }
      if (/\b(?:focus|focus-visible):ring-/.test(selectTriggerMatch[0])) {
        primitiveViolations.push('components/ui/select.tsx (SelectTrigger): per-component focus ring doubles or weakens index.css')
      }
    }
    expect(
      primitiveViolations,
      'Core interactive UI primitives must rely on the centralized :focus-visible rule in index.css (no outline-none or per-component focus-visible:ring-*).',
    ).toEqual([])

    // Across all source files, forbid bare `outline-none` on interactive controls (only non-control
    // containers, OTP active-slot indicators, and listbox options are exempt) as well as one-off
    // focus/focus-visible ring or outline-none overrides that either double or replace index.css.
    const bareOutlineNoneRx = /(?<![:-])\boutline-none\b/
    const hasScopedIndicatorRx = /\b(?:data-\[active=true\]:ring-2|focus:bg-accent)\b/
    const oneOffFocusRingRx = /\b(?:focus|focus-visible):(?:outline-none|ring-)/
    expect(bareOutlineNoneRx.test('rounded-lg outline-none')).toBe(true)
    expect(bareOutlineNoneRx.test('focus-visible:outline-none')).toBe(false)
    expect(oneOffFocusRingRx.test('focus-visible:ring-2 focus-visible:ring-ring')).toBe(true)

    const containerAllowlist = new Set([
      'components/ui/dialog.tsx',
      'components/ui/tabs.tsx',
      'components/ui/scroll-area.tsx',
      'components/layout/AppLayout.tsx',
    ])

    const controlViolations: string[] = []
    for (const [file, content] of sourceEntries) {
      if (containerAllowlist.has(file)) continue
      const lines = content.split('\n')
      for (let i = 0; i < lines.length; i++) {
        const line = lines[i]
        if (bareOutlineNoneRx.test(line) && !hasScopedIndicatorRx.test(line)) {
          controlViolations.push(`${file}:${i + 1}: bare outline-none suppresses global :focus-visible outline`)
        }
        if (oneOffFocusRingRx.test(line)) {
          controlViolations.push(`${file}:${i + 1}: one-off focus ring/outline-none overrides or doubles index.css`)
        }
      }
    }
    expect(
      controlViolations,
      'Rely on the centralized :focus-visible rule in index.css instead of outline-none or per-component focus/focus-visible ring classes.',
    ).toEqual([])
  })

  it('prevents near-fullscreen DialogContent overrides and preserves SheetContent scroll + size contract', () => {
    const forbiddenWidthRx =
      /(?:^|[\s"'`])(?:(?:sm|md|lg|xl|2xl):)?(?:w-\[(?:[89]\d|100)d?vw\]|w-screen|max-w-(?:[3-7]xl|none|screen(?:-[a-z0-9]+)?|\[[^\]]+\]))(?=[\s"'`]|$)/
    expect(forbiddenWidthRx.test('w-[95vw]')).toBe(true)
    expect(forbiddenWidthRx.test('w-[90vw]')).toBe(true)
    expect(forbiddenWidthRx.test('sm:max-w-[90vw]')).toBe(true)
    expect(forbiddenWidthRx.test('sm:max-w-3xl')).toBe(true)
    expect(forbiddenWidthRx.test('max-w-5xl')).toBe(true)
    expect(forbiddenWidthRx.test('w-screen')).toBe(true)
    expect(forbiddenWidthRx.test('sm:max-w-2xl')).toBe(false)
    expect(forbiddenWidthRx.test('max-w-lg')).toBe(false)

    // Balanced-brace scanner so arrow functions (`=>`) inside JSX props before className don't terminate early.
    function findDialogContentTags(src: string): Array<{ index: number; tag: string }> {
      const results: Array<{ index: number; tag: string }> = []
      const opener = /<DialogContent\b/g
      let match: RegExpExecArray | null
      while ((match = opener.exec(src)) !== null) {
        let i = match.index + match[0].length
        let braceDepth = 0
        let quote: '"' | "'" | '`' | null = null
        while (i < src.length) {
          const ch = src[i]
          if (quote) {
            if (ch === '\\') {
              i += 2
              continue
            }
            if (ch === quote) quote = null
          } else if (ch === '"' || ch === "'" || ch === '`') {
            quote = ch
          } else if (ch === '{') {
            braceDepth++
          } else if (ch === '}') {
            braceDepth = Math.max(0, braceDepth - 1)
          } else if (ch === '>' && braceDepth === 0) {
            results.push({ index: match.index, tag: src.slice(match.index, i + 1) })
            break
          }
          i++
        }
      }
      return results
    }

    expect(
      findDialogContentTags('<DialogContent onOpenAutoFocus={(e) => e.preventDefault()} className="w-[95vw]">')[0]?.tag,
    ).toContain('w-[95vw]')

    const violations: string[] = []
    for (const [file, content] of sourceEntries) {
      if (!file.endsWith('.tsx')) continue
      for (const { index, tag } of findDialogContentTags(content)) {
        if (forbiddenWidthRx.test(tag)) {
          const line = content.slice(0, index).split('\n').length
          violations.push(`${file}:${line}: ${tag.replace(/\s+/g, ' ').slice(0, 120)}`)
        }
      }
    }
    expect(
      violations,
      'DialogContent must stay compact (use size="sm" | "md" | "lg"); wide inspectors and detail views belong in Sheet or a dedicated route.',
    ).toEqual([])

    const sheet = tsxEntries.find(([f]) => f === 'components/ui/sheet.tsx')?.[1] ?? ''
    expect(sheet).toContain('overflow-y-auto')
    expect(sheet).toContain('overscroll-contain')
    const sizeMapMatch = sheet.match(/const SHEET_SIZE_CLASSES = \{([\s\S]*?)\} as const/)
    expect(sizeMapMatch).not.toBeNull()
    const sizeMapBody = sizeMapMatch?.[1] ?? ''
    for (const sizeKey of ['sm:', 'md:', 'lg:', 'wide:']) {
      expect(sizeMapBody).toContain(sizeKey)
    }
  })

  it('enforces sentence-case headings by forbidding Tailwind uppercase utility classes in UI components', () => {
    const uppercaseClassRx = /\buppercase\b/
    const violations: string[] = []
    for (const [file, content] of sourceEntries) {
      if (!file.endsWith('.tsx')) continue
      const lines = content.split('\n')
      for (let i = 0; i < lines.length; i++) {
        const stripped = lines[i].replace(/(?<!:)\/\/.*$/, '')
        if (uppercaseClassRx.test(stripped)) {
          violations.push(`${file}:${i + 1}: ${stripped.trim()}`)
        }
      }
    }
    expect(
      violations,
      'UI headings and labels must use sentence case (no Tailwind `uppercase` utility class).',
    ).toEqual([])
    expect(indexCss).not.toMatch(/text-transform\s*:\s*uppercase/i)
  })

  it('forbids mix-blend-* utilities in UI components so scrolling lists never trigger GPU backdrop readbacks', () => {
    const mixBlendRx = /\bmix-blend-/
    const violations: string[] = []
    for (const [file, content] of sourceEntries) {
      if (!file.endsWith('.tsx')) continue
      const lines = content.split('\n')
      for (let i = 0; i < lines.length; i++) {
        const stripped = lines[i].replace(/(?<!:)\/\/.*$/, '')
        if (mixBlendRx.test(stripped)) {
          violations.push(`${file}:${i + 1}: ${stripped.trim()}`)
        }
      }
    }
    expect(
      violations,
      'Avoid mix-blend-* utilities on repeating UI elements such as Avatar: they force GPU backdrop readbacks during scroll.',
    ).toEqual([])
  })

  it('forbids raw neutral palette classes (gray, slate, zinc, neutral, stone): they bypass the theme tokens and dark mode', () => {
    const violations: string[] = []
    for (const [file, content] of sourceEntries) {
      for (const [idx, line] of content.split('\n').entries()) {
        if (NEUTRAL_PALETTE_RX.test(line)) violations.push(`${file}:${idx + 1}: ${line.trim().slice(0, 100)}`)
      }
    }
    expect(violations, 'Use semantic tokens (text-foreground, text-muted-foreground, bg-muted, border-border).').toEqual([])
  })

  it('never re-pills a text control: no rounded-full/xl/2xl/3xl className on the shadcn control primitives', () => {
    // Tiles that are Buttons by role but cards by shape.
    const allowlist = new Set(['components/shared/AddAccountModal.tsx'])
    const tags = ['Button', 'TabsTrigger', 'TabsList', 'DropdownMenuItem', 'DropdownMenuContent', 'SelectTrigger', 'SelectContent', 'Input', 'Toggle', 'ToggleGroupItem']
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      if (file.startsWith('components/ui/') || allowlist.has(file)) continue
      for (const { index, value } of jsxClassNames(content, tags)) {
        if (RE_PILLED_RX.test(value)) violations.push(`${file}:${content.slice(0, index).split('\n').length}`)
      }
    }
    expect(
      violations,
      'tailwind-merge keeps the last radius class, so a className overrides the primitive. Shape comes from --radius (docs/features/ui-control-shape-system.md).',
    ).toEqual([])
  })

  it('never shows err.message or response.data.detail in pages and components: use formatApiError(err, t)', () => {
    const violations: string[] = []
    for (const [file, content] of tsxEntries) {
      if (!/^(pages|components)\//.test(file) || file.startsWith('components/ui/')) continue
      for (const [idx, line] of content.split('\n').entries()) {
        if (RAW_ERROR_RX.test(line) && !/\be\.rowNumber\b/.test(line)) violations.push(`${file}:${idx + 1}: ${line.trim().slice(0, 100)}`)
      }
    }
    expect(
      violations,
      'Axios err.message is "Request failed with status code N" and detail can leak backend internals (docs/conventions/error-handling.md).',
    ).toEqual([])
  })

  it('matches what the guardrails are meant to catch, and accepts what they allow', () => {
    for (const bad of ['border-t-gray-200', 'ring-offset-gray-200', 'border-x-slate-300', 'hover:ring-offset-zinc-100', 'text-gray-500', 'divide-neutral-200']) {
      expect(NEUTRAL_PALETTE_RX.test(`className="${bad}"`), bad).toBe(true)
    }
    for (const ok of ['border-t-border', 'ring-offset-background', 'border-border', 'text-muted-foreground', 'bg-muted']) {
      expect(NEUTRAL_PALETTE_RX.test(`className="${ok}"`), ok).toBe(false)
    }

    const pilled = (source: string) => jsxClassNames(source, ['Button', 'Input']).some(({ value }) => RE_PILLED_RX.test(value))
    expect(pilled('<Button className="rounded-full">x</Button>')).toBe(true)
    expect(pilled('<Button onClick={() => go()} className="rounded-full">x</Button>')).toBe(true)
    expect(pilled('<Button onClick={() => { if (a > b) go() }} className={cn("p-2", on && "rounded-2xl")}>x</Button>')).toBe(true)
    expect(pilled('<Input\n  onChange={(e) => set(e.target.value)}\n  className="rounded-xl"\n/>')).toBe(true)
    expect(pilled('<Button onClick={() => go()} className="rounded-md">x</Button>')).toBe(false)
    expect(pilled('<Button onClick={() => go()}>x</Button><div className="rounded-full" />')).toBe(false)
    expect(pilled('<Button icon={<Dot className="rounded-full" />} className="p-2">x</Button>')).toBe(false)
    expect(pilled('<Button title="a > b" className="rounded-3xl">x</Button>')).toBe(true)
    expect(pilled('<Button className = "rounded-full">x</Button>')).toBe(true)
    expect(pilled('<Button className =\n  {cn("p-2", "rounded-xl")}>x</Button>')).toBe(true)
    expect(pilled('<Button data-className = "rounded-full" className="rounded-md" />')).toBe(false)
    expect(pilled('<Button data-className="rounded-md" className="rounded-full" />')).toBe(true)
    expect(pilled('<Button aria-className="rounded-full" className="rounded-md" />')).toBe(false)
    expect(pilled('{/* <Button className = "rounded-full" /> */}')).toBe(false)
    expect(pilled('{/*\n  <Button className="rounded-full" />\n*/}<Button className="rounded-md" />')).toBe(false)
    expect(pilled('// <Button className="rounded-full" />\nconst a = 1')).toBe(false)
    expect(pilled('{/* note */}<Button className="rounded-full" />')).toBe(true)
    expect(pilled('<a href="https://x.test/p"></a><Button className="rounded-full" />')).toBe(true)

    for (const bad of [
      'toast.error(err.message)',
      'toast.error((err as Error).message)',
      'toast.error((error as { message: string }).message)',
      'toast.error((e as unknown as Error)?.message)',
      'toast.error((err as Error)!.message)',
      'setError(error.response?.data?.detail)',
    ]) {
      expect(RAW_ERROR_RX.test(bad), bad).toBe(true)
    }
    for (const ok of ['toast.error(formatApiError(err, t))', 'log((err as Error).messageId)', 'toast.error(t(\'x\', { message }))']) {
      expect(RAW_ERROR_RX.test(ok), ok).toBe(false)
    }
  })
})
