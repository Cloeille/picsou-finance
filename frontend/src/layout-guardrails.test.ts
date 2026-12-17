/// <reference types="node" />
import { describe, it, expect } from 'vitest'
import indexCss from './index.css?raw'

// Layout and form rules that CONTRIBUTING.md and docs/conventions/frontend.md used to state in prose only.
const raw = import.meta.glob<string>('./**/*.tsx', { query: '?raw', import: 'default', eager: true })
const sources = Object.entries(raw)
  .filter(([file]) => !file.includes('.test.') && !file.startsWith('./components/ui/'))
  .map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)

// Scrollbars are hidden once, in index.css; any other file that styles one, reserves room for one
// (scrollbar-gutter) or mounts the shadcn ScrollArea (which draws its own) brings a bar back.
const styleSources = Object.entries({
  ...import.meta.glob<string>('./**/*.ts', { query: '?raw', import: 'default', eager: true }),
  ...import.meta.glob<string>('./**/*.css', { query: '?raw', import: 'default', eager: true }),
})
  .filter(([file]) => !file.includes('.test.') && file !== './index.css')
  .map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)
const SCROLLBAR_STYLING = /scrollbar-?(?:[Gg]utter|[Ww]idth|[Cc]olor)|::-webkit-scrollbar|\[scrollbar|\bscrollbar-(?:thin|thumb|track|hide|none|default)\b|components\/ui\/scroll-area/

interface Hit {
  content: string
  index: number
  match: string
}

// `_` is the Tailwind track separator, so a track after it is bare unless it is the max of the minmax(…,) it sits in.
// A comma alone is no proof: repeat(2,1fr) is bare, minmax(0,_1fr) is not (the `_` is a space inside the wrapper).
const BARE_FR_TRACK = /grid-cols-\[[^\]]*(?<![A-Za-z0-9.])(?<!minmax\([^()]*,_*)\d*\.?\d+fr/
// A zero or a code shape (000000, 123456) is a format hint, not a value. Negative amounts and {'…'} count; a +33 phone prefix is not an amount.
const EXAMPLE_AMOUNT_PLACEHOLDER = /placeholder\s*=\s*(?:\{\s*)?(["'`])(?!0\1|0+\1|123456\1)[-\u2212]?[0-9][0-9 ,.]*\1/
// Any variant prefix counts (sm:focus:, dark:focus-visible:, group-focus:).
const ONE_OFF_FOCUS_CLASS = /(?:^|[\s"'`:])(?:group-)?focus(?:-visible|-within)?:/

/** The JSX opening tag around `index`, so a class list split over several lines is read whole. */
function enclosingTag({ content, index }: Hit): string {
  const open = content.lastIndexOf('<', index)
  const end = content.indexOf('>', index)
  return content.slice(Math.max(open, 0), end === -1 ? undefined : end)
}

const isSkipLink = (hit: Hit) => enclosingTag(hit).includes('focus:not-sr-only')

/** Matches over the whole source text, so a construct split over several lines is still seen. */
function scan(files: ReadonlyArray<readonly [string, string]>, rx: RegExp, keep: (hit: Hit) => boolean = () => true): string[] {
  const out: string[] = []
  for (const [file, content] of files) {
    for (const found of content.matchAll(new RegExp(rx.source, 'g'))) {
      if (!keep({ content, index: found.index, match: found[0] })) continue
      const line = content.slice(0, found.index).split('\n').length
      out.push(`${file}:${line}: ${found[0].replace(/\s+/g, ' ').trim().slice(0, 100)}`)
    }
  }
  return out
}

describe('layout and form guardrails', () => {
  it('wraps every fr track of an arbitrary grid in minmax(0, …)', () => {
    expect(
      scan(sources, BARE_FR_TRACK),
      'A bare fr track grows with its content: write minmax(0,1fr) so long strings truncate.',
    ).toEqual([])
  })

  it('never shows an example amount as a placeholder: it reads as a prefilled value', () => {
    expect(
      scan(sources, EXAMPLE_AMOUNT_PLACEHOLDER),
      'Put the unit in the label (Montant (€)) instead of a number in the field.',
    ).toEqual([])
  })

  it('keeps focus styling on the central :focus-visible ring, except for skip links', () => {
    expect(
      scan(sources, ONE_OFF_FOCUS_CLASS, (hit) => !isSkipLink(hit)),
      'index.css draws the keyboard focus ring; one-off focus classes drift from it.',
    ).toEqual([])
  })

  it('hides every scrollbar in index.css, for the standard property and for older WebKit', () => {
    // `*` reaches every element, the root included (its bar is the window's): scrollbar-width is not inherited.
    expect(indexCss).toMatch(/(?:^|\n)\*\s*\{[^}]*scrollbar-width:\s*none/)
    expect(indexCss).toMatch(/(?:^|\n)::-webkit-scrollbar\s*\{[^}]*display:\s*none/)
    expect(
      scan([['index.css', indexCss]], /scrollbar-(?:gutter|color)|scrollbar-width:(?!\s*none\b)|::-webkit-scrollbar-/),
      'A styled or reserved scrollbar is drawn again, or shifts the layout between pages that scroll and pages that do not.',
    ).toEqual([])
  })

  it('never brings a scrollbar back outside index.css', () => {
    expect(
      scan([...sources, ...styleSources], SCROLLBAR_STYLING),
      'Scrollbars stay hidden everywhere: scroll with overflow-*-auto and no scrollbar styling, gutter or ScrollArea.',
    ).toEqual([])
  })
})

describe('guardrail detectors', () => {
  const flagged = (code: string, rx: RegExp, keep?: (hit: Hit) => boolean) => scan([['x.tsx', code]], rx, keep).length

  it('flags a bare fr track wherever it sits in the grid', () => {
    expect(flagged('<div className="grid-cols-[1fr_auto]" />', BARE_FR_TRACK)).toBe(1)
    expect(flagged('<div className="grid-cols-[auto_1fr]" />', BARE_FR_TRACK)).toBe(1)
    expect(flagged('<div className="grid-cols-[minmax(0,1fr)_1fr]" />', BARE_FR_TRACK)).toBe(1)
    expect(flagged('<div className="grid-cols-[minmax(0,1fr)_auto]" />', BARE_FR_TRACK)).toBe(0)
    expect(flagged('<div className="sm:grid-cols-[minmax(0,2.5fr)_minmax(0,1fr)]" />', BARE_FR_TRACK)).toBe(0)
  })

  it('reads minmax and repeat wrappers instead of trusting a comma', () => {
    expect(flagged('<div className="grid-cols-[minmax(0,_1fr)_auto]" />', BARE_FR_TRACK)).toBe(0)
    expect(flagged('<div className="grid-cols-[minmax(0,_1fr)_1fr]" />', BARE_FR_TRACK)).toBe(1)
    expect(flagged('<div className="grid-cols-[repeat(2,minmax(0,1fr))]" />', BARE_FR_TRACK)).toBe(0)
    expect(flagged('<div className="grid-cols-[repeat(2,1fr)]" />', BARE_FR_TRACK)).toBe(1)
    expect(flagged('<div className="grid-cols-[minmax(0,1fr)_repeat(2,1fr)]" />', BARE_FR_TRACK)).toBe(1)
    expect(flagged('<div className="grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))]" />', BARE_FR_TRACK)).toBe(0)
  })

  it('flags example amounts, signed or in a JSX string expression', () => {
    for (const attr of ['placeholder="1000"', 'placeholder="-13.49"', 'placeholder="\u22125"', "placeholder={'1000'}", 'placeholder={ "12,5" }', 'placeholder={`1 000`}', 'placeholder = "1000"', 'placeholder =\n  {"12,5"}']) {
      expect(flagged(`<Input ${attr} />`, EXAMPLE_AMOUNT_PLACEHOLDER), attr).toBe(1)
    }
    for (const attr of ['placeholder="0"', 'placeholder="000000"', 'placeholder="123456"', "placeholder={'0'}", 'placeholder="Jean"', 'placeholder="+33..."', 'placeholder = "0"', 'placeholder = "123456"']) {
      expect(flagged(`<Input ${attr} />`, EXAMPLE_AMOUNT_PLACEHOLDER), attr).toBe(0)
    }
  })

  it('flags prefixed focus variants but not has-focus-visible', () => {
    for (const cls of ['focus:outline-none', 'sm:focus:outline-none', 'dark:focus-visible:ring-2', 'group-focus:underline', 'md:group-focus-within:flex']) {
      expect(flagged(`<button className="${cls}" />`, ONE_OFF_FOCUS_CLASS), cls).toBe(1)
    }
    expect(flagged('<label className="has-focus-visible:outline-2" />', ONE_OFF_FOCUS_CLASS)).toBe(0)
  })

  it('flags scrollbar styling in classes, styles and imports, but not overflow scrolling', () => {
    for (const code of ['<div className="[scrollbar-width:thin]" />', '<div className="scrollbar-thin" />', '.x::-webkit-scrollbar { width: 6px }',
      'html { scrollbar-gutter: stable }', 'el.style.scrollbarColor = x', "import { ScrollArea } from '@/components/ui/scroll-area'"]) {
      expect(flagged(code, SCROLLBAR_STYLING), code).toBe(1)
    }
    expect(flagged('<div className="overflow-x-auto overscroll-contain" />', SCROLLBAR_STYLING)).toBe(0)
  })

  it('exempts a skip link as a whole element, even with its classes split over lines', () => {
    const skipLink = `<a href="#main"
      className="sr-only focus:not-sr-only
        focus:fixed focus:left-4
        focus:outline-none">Skip</a>`
    expect(flagged(skipLink, ONE_OFF_FOCUS_CLASS, (hit) => !isSkipLink(hit))).toBe(0)
    const notSkipLink = `<a href="#main"
      className="sr-only
        focus:fixed">Skip</a>
      <button className="focus:not-sr-only" />`
    expect(flagged(notSkipLink, ONE_OFF_FOCUS_CLASS, (hit) => !isSkipLink(hit))).toBe(1)
  })
})
