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

// Matches whole import declarations, so a specifier list split over several lines is still caught.
// Lines only locate the match for the diagnostic.
const FORBIDDEN_IMPORT = new RegExp(
  [
    String.raw`\bfrom\s*(['"])@\/lib\/api-client\1`,
    String.raw`\bimport\s+(?:type\s+)?(?:[\w$]+\s*,\s*)?\{[^}]*\b(?:useQuery|useQueries|useInfiniteQuery|useSuspenseQuery|useMutation)\b[^}]*\}\s*from\s*(['"])@tanstack\/react-query\2`,
  ].join('|'),
  'g',
)

function blankComments(content: string): string {
  return content
    .replace(/\/\*[\s\S]*?\*\//g, (block) => block.replace(/[^\n]/g, ' '))
    .replace(/(?<!:)\/\/.*$/gm, '')
}

function importHits(entries: readonly (readonly [string, string])[], rx: RegExp): string[] {
  const out: string[] = []
  for (const [file, content] of entries) {
    const code = blankComments(content)
    for (const match of code.matchAll(rx)) {
      const line = code.slice(0, match.index).split('\n').length
      out.push(`${file}:${line}: ${match[0].replace(/\s+/g, ' ').slice(0, 100)}`)
    }
  }
  return out
}

describe('frontend layer guardrails', () => {
  it('detects forbidden imports over complete declarations, single or multi-line', () => {
    const found = (code: string) => importHits([['x.tsx', code]], FORBIDDEN_IMPORT).length
    expect(found(`import { useQuery } from '@tanstack/react-query'`)).toBe(1)
    expect(found(`import {\n  useQuery,\n  useMutation,\n} from '@tanstack/react-query'`)).toBe(1)
    expect(found(`import {\n  type QueryKey,\n  useQueries,\n} from "@tanstack/react-query"`)).toBe(1)
    expect(found(`import {\n  api,\n} from '@/lib/api-client'`)).toBe(1)
    expect(found(`import { useQueryClient } from '@tanstack/react-query'`)).toBe(0)
    expect(found(`import {\n  useQueryClient,\n  type QueryKey,\n} from '@tanstack/react-query'`)).toBe(0)
    expect(found(`// import { useQuery } from '@tanstack/react-query'`)).toBe(0)
    expect(found(`/*\nimport {\n  useQuery,\n} from '@tanstack/react-query'\n*/`)).toBe(0)
    expect(importHits([['x.tsx', `const a = 1\nimport {\n  useQuery,\n} from '@tanstack/react-query'`]], FORBIDDEN_IMPORT)[0]).toMatch(/^x\.tsx:2: /)
  })

  it('keeps API calls and TanStack query hooks in features/, out of pages and components', () => {
    const appUi = sources.filter(([file]) => /^(pages|components)\//.test(file) && !file.startsWith('components/ui/'))
    expect(
      importHits(appUi, FORBIDDEN_IMPORT),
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
