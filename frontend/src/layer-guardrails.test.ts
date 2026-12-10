/// <reference types="node" />
import { describe, it, expect } from 'vitest'

// Rules that docs/conventions/frontend.md and docs/CODING_RULES.md used to state in prose only.
const raw = import.meta.glob<string>('./**/*.{ts,tsx}', { query: '?raw', import: 'default', eager: true })
const files = Object.entries(raw).map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)
const isTest = (file: string) => /\.(test|spec)\./.test(file)
const sources = files.filter(([file]) => !isTest(file))
const tests = files.filter(([file]) => isTest(file))

/**
 * `content` with every comment (`//` and block) blanked to spaces, newlines kept so line numbers
 * hold. Quoted strings and template literals are walked, so `'/reports/*'` opens no comment and
 * `'// x'` hides nothing. A `//` right after a colon is left alone (a URL in JSX text). Regex
 * literals are not parsed: a quote inside one ends at the line break at the latest.
 */
function blankComments(content: string): string {
  let out = ''
  let i = 0
  let depth = 0
  let inTemplate = false
  const substitutions: number[] = []
  while (i < content.length) {
    const ch = content.charAt(i)
    const next = content.charAt(i + 1)
    if (inTemplate) {
      if (ch === '\\') {
        out += content.slice(i, i + 2)
        i += 2
      } else if (ch === '$' && next === '{') {
        substitutions.push(depth)
        inTemplate = false
        out += '${'
        i += 2
      } else {
        if (ch === '`') inTemplate = false
        out += ch
        i++
      }
    } else if (ch === '/' && next === '/' && content.charAt(i - 1) !== ':') {
      const end = content.indexOf('\n', i)
      const stop = end === -1 ? content.length : end
      out += ' '.repeat(stop - i)
      i = stop
    } else if (ch === '/' && next === '*') {
      const close = content.indexOf('*/', i + 2)
      const stop = close === -1 ? content.length : close + 2
      out += content.slice(i, stop).replace(/[^\n]/g, ' ')
      i = stop
    } else if (ch === '"' || ch === "'") {
      let j = i + 1
      while (j < content.length && content.charAt(j) !== ch && content.charAt(j) !== '\n') j += content.charAt(j) === '\\' ? 2 : 1
      const stop = content.charAt(j) === ch ? j + 1 : j
      out += content.slice(i, stop)
      i = stop
    } else {
      if (ch === '`') inTemplate = true
      else if (ch === '{') depth++
      else if (ch === '}') {
        if (substitutions.length > 0 && substitutions[substitutions.length - 1] === depth) {
          substitutions.pop()
          inTemplate = true
        } else depth--
      }
      out += ch
      i++
    }
  }
  return out
}

function hits(entries: readonly (readonly [string, string])[], rx: RegExp): string[] {
  const out: string[] = []
  for (const [file, content] of entries) {
    const code = blankComments(content).split('\n')
    for (const [idx, line] of content.split('\n').entries()) {
      if (rx.test(code[idx] ?? '')) out.push(`${file}:${idx + 1}: ${line.trim().slice(0, 100)}`)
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
    // A namespace or default import reaches the same hooks as `rq.useQuery()` without naming them.
    String.raw`\bimport\s+(?:type\s+)?(?:\*\s*as\s+[\w$]+|[\w$]+(?:\s*,\s*\*\s*as\s+[\w$]+)?)\s*from\s*(['"])@tanstack\/react-query\3`,
  ].join('|'),
  'g',
)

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
    expect(found(`import * as rq from '@tanstack/react-query'\nrq.useQuery()`)).toBe(1)
    expect(found(`import type * as rq from "@tanstack/react-query"`)).toBe(1)
    expect(found(`import rq from '@tanstack/react-query'`)).toBe(1)
    expect(found(`import rq, * as all from '@tanstack/react-query'`)).toBe(1)
    expect(found(`import rq, { useQuery } from '@tanstack/react-query'`)).toBe(1)
    expect(found(`import * as other from 'other-lib'`)).toBe(0)
    expect(found(`import * as rq from '@tanstack/react-query-devtools'`)).toBe(0)
    expect(importHits([['x.tsx', `const a = 1\nimport {\n  useQuery,\n} from '@tanstack/react-query'`]], FORBIDDEN_IMPORT)[0]).toMatch(/^x\.tsx:2: /)
  })

  it('blanks comments without being fooled by strings, and keeps the code a comment lookalike hides', () => {
    const imp = `import { useQuery } from '@tanstack/react-query'`
    const found = (code: string) => importHits([['x.tsx', code]], FORBIDDEN_IMPORT).length
    expect(found(`const p = '/reports/*'\n${imp}`)).toBe(1)
    expect(found(`const p = "/reports/*"\n${imp}`)).toBe(1)
    expect(found('const p = `/reports/*`\n' + imp)).toBe(1)
    expect(found(`const p = 'it\\'s /*'\n${imp}`)).toBe(1)
    expect(found('const p = `a ${`/*`} b`\n' + imp)).toBe(1)
    expect(found(`const p = '//'\n${imp}`)).toBe(1)
    expect(found(`/* '\n*/\n${imp}`)).toBe(1)
    expect(found(`// it's\n${imp}`)).toBe(1)
    expect(found(`/* ${imp} */`)).toBe(0)
    expect(found(`// ${imp}`)).toBe(0)

    const count = (code: string, rx: RegExp) => hits([['x.tsx', code]], rx).length
    expect(count('/* transition-all */', /\btransition-all\b/)).toBe(0)
    expect(count('/*\n transition-all\n*/', /\btransition-all\b/)).toBe(0)
    expect(count('const a = 1 /* x */ + 2 // transition-all', /\btransition-all\b/)).toBe(0)
    expect(count('<p className="transition-all">', /\btransition-all\b/)).toBe(1)
    expect(count('const s = "//"; const c = "transition-all"', /\btransition-all\b/)).toBe(1)
    expect(count('const s = "/*"\nconst c = "transition-all"', /\btransition-all\b/)).toBe(1)
    expect(count('const d = Date.now() /* x */', /\bDate\.now\(\)/)).toBe(1)
    expect(hits([['x.tsx', 'a\n/* x */ transition-all']], /\btransition-all\b/)[0]).toMatch(/^x\.tsx:2: /)
  })

  it('treats .test. and .spec. files alike as tests', () => {
    expect(['a.test.ts', 'a.spec.ts', 'a.spec.tsx', 'dir/b.test.tsx'].map(isTest)).toEqual([true, true, true, true])
    expect(['a.ts', 'spec.ts', 'inspect.tsx', 'a.testing.ts'].map(isTest)).toEqual([false, false, false, false])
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
