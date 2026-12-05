/// <reference types="node" />
import { describe, it, expect } from 'vitest'

// Layout and form rules that CONTRIBUTING.md and docs/conventions/frontend.md used to state in prose only.
const raw = import.meta.glob<string>('./**/*.tsx', { query: '?raw', import: 'default', eager: true })
const sources = Object.entries(raw)
  .filter(([file]) => !file.includes('.test.') && !file.startsWith('./components/ui/'))
  .map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)

function hits(rx: RegExp, keep: (line: string) => boolean = () => true): string[] {
  const out: string[] = []
  for (const [file, content] of sources) {
    for (const [idx, line] of content.split('\n').entries()) {
      if (rx.test(line) && keep(line)) out.push(`${file}:${idx + 1}: ${line.trim().slice(0, 100)}`)
    }
  }
  return out
}

describe('layout and form guardrails', () => {
  it('wraps every fr track of an arbitrary grid in minmax(0, …)', () => {
    const rx = /grid-cols-\[[^\]]*(?<![\w(,.])\d*\.?\d+fr/
    expect(hits(rx), 'A bare fr track grows with its content: write minmax(0,1fr) so long strings truncate.').toEqual([])
  })

  it('never shows an example amount as a placeholder: it reads as a prefilled value', () => {
    // A zero or a code shape (000000, 123456) is a format hint, not a value.
    const rx = /placeholder="(?!0"|0+"|123456")[0-9][0-9 ,.]*"/
    expect(hits(rx), 'Put the unit in the label (Montant (€)) instead of a number in the field.').toEqual([])
  })

  it('keeps focus styling on the central :focus-visible ring, except for skip links', () => {
    const rx = /(?:^|[\s"'`])(?:group-)?focus(?:-visible|-within)?:/
    expect(
      hits(rx, (line) => !line.includes('focus:not-sr-only')),
      'index.css draws the keyboard focus ring; one-off focus classes drift from it.',
    ).toEqual([])
  })
})
