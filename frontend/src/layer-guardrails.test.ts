/// <reference types="node" />
import { describe, it, expect } from 'vitest'

// Rules that docs/conventions/frontend.md and docs/CODING_RULES.md used to state in prose only.
const raw = import.meta.glob<string>('./**/*.{ts,tsx}', { query: '?raw', import: 'default', eager: true })
const files = Object.entries(raw).map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)
const sources = files.filter(([file]) => !file.includes('.test.'))
const tests = files.filter(([file]) => file.includes('.test.'))

function hits(entries: readonly (readonly [string, string])[], rx: RegExp): string[] {
  const out: string[] = []
  for (const [file, content] of entries) {
    for (const [idx, line] of content.split('\n').entries()) {
      if (rx.test(line.replace(/(?<!:)\/\/.*$/, ''))) out.push(`${file}:${idx + 1}: ${line.trim().slice(0, 100)}`)
    }
  }
  return out
}

describe('frontend layer guardrails', () => {
  it('keeps API calls and TanStack query hooks in features/, out of pages and components', () => {
    const appUi = sources.filter(([file]) => /^(pages|components)\//.test(file) && !file.startsWith('components/ui/'))
    const rx = /from '@\/lib\/api-client'|import \{[^}]*\b(?:useQuery|useQueries|useInfiniteQuery|useSuspenseQuery|useMutation)\b[^}]*\} from '@tanstack\/react-query'/
    expect(
      hits(appUi, rx),
      'Put the call in features/<domain>/api.ts and the hook in features/<domain>/hooks.ts; pages and components consume the hook.',
    ).toEqual([])
  })

  it('names the animated properties instead of transition-all', () => {
    const app = sources.filter(([file]) => !file.startsWith('components/ui/'))
    expect(
      hits(app, /\btransition-all\b/),
      'Use a bounded transition such as transition-[width], transition-colors or transition-transform.',
    ).toEqual([])
  })

  it('keeps tests off the real calendar: fix the date with vi.setSystemTime', () => {
    // The demo data is generated relative to the real today, and its tests check exactly that.
    const checked = tests.filter(([file]) => !file.startsWith('demo/') && file !== 'layer-guardrails.test.ts')
    expect(
      hits(checked, /\bnew Date\(\)|\bDate\.now\(\)/),
      'A test that reads today passes this month and fails the next. Use vi.useFakeTimers({ toFake: ["Date"] }) + vi.setSystemTime(...) and derive dates from that fixed day.',
    ).toEqual([])
  })
})
