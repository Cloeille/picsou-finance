/// <reference types="node" />
import { describe, expect, it } from 'vitest'
import frontendPackageJson from '../package.json?raw'
import fr from './i18n/locales/fr.json'

/**
 * Frontend rules that no other guard test checks. The neighbouring guards own the rest:
 * layer-guardrails.test.ts (API client and query hooks out of pages/ and components/,
 * transition-all, real dates in tests), style-guardrails.test.ts (CSS modules, CSS-in-JS,
 * constant style objects) and design-guardrails.test.ts (raw gray palette, re-pilled controls,
 * Phosphor icons). When a test here fails, fix the code, or change the rule on purpose in a pull
 * request of its own, never in the same diff as the code that breaks it.
 */

const sources = Object.entries(
  import.meta.glob<string>(['./**/*.ts', './**/*.tsx'], { query: '?raw', import: 'default', eager: true }),
)
  .filter(([file]) => !file.includes('.test.') && !file.includes('/test/'))
  .map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)

function offending(test: (file: string, content: string) => boolean): string[] {
  return sources.filter(([file, content]) => test(file, content)).map(([file]) => file)
}

// A static or dynamic import of the app's Axios client, in either quote style: Prettier writes
// double quotes here (frontend/.prettierrc), so a single-quote-only pattern let them through.
const API_CLIENT_IMPORT = /(?:\bfrom\s*|\bimport\s*\(\s*)(['"])@\/lib\/api-client\1/

// Comments go first, so a comment that quotes fetch(url) is not a call. A line comment starts the
// line or follows whitespace, which keeps the // of a URL string in code.
function withoutComments(source: string): string {
  return source.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|\s)\/\/.*$/gm, '$1')
}

// The global fetch, bare or through window, globalThis or self, with or without a space before the
// parenthesis. A method of another object (api.fetch, queryClient.fetchQuery) is not it.
const FETCH_CALL = /(?:^|[^.\w$]|\b(?:window|globalThis|self)\.)fetch\s*\(/m
const callsFetch = (source: string) => FETCH_CALL.test(withoutComments(source))

// An eslint-disable directive, line or block form. Its reason goes after " -- " on the same line,
// ESLint's own description syntax: a comment above could be about anything, so it never counts.
const ESLINT_DISABLE = /(?:\/\/|\/\*)\s*eslint-disable(?:-next-line|-line)?(?=\s|\*\/|$)/
const DESCRIBED = /eslint-disable[^\n]*?\s--\s+(?!\*\/)\S/
const undescribedDisable = (line: string) => ESLINT_DISABLE.test(line) && !DESCRIBED.test(line)

describe('frontend conventions', () => {
  it('recognises an API client import in either quote style, static or dynamic', () => {
    expect(API_CLIENT_IMPORT.test(`import { api } from '@/lib/api-client'`)).toBe(true)
    expect(API_CLIENT_IMPORT.test(`import { api } from "@/lib/api-client"`)).toBe(true)
    expect(API_CLIENT_IMPORT.test(`const { api } = await import("@/lib/api-client")`)).toBe(true)
    expect(API_CLIENT_IMPORT.test(`import { api } from '@/lib/api-client-utils'`)).toBe(false)
    expect(API_CLIENT_IMPORT.test(`import { api } from '@/lib/api-client"`)).toBe(false)
  })

  it('reaches the API client only from features/*/api.ts (and the lib, demo and provider wiring)', () => {
    // A hook, a store or app wiring calls a feature API object, so a request has one place to
    // change and to mock. pages/ and components/ are checked by layer-guardrails.test.ts.
    const allowed = (file: string) =>
      /^features\/[^/]+\/api\.ts$/.test(file) ||
      file.startsWith('lib/') ||
      file.startsWith('demo/') ||
      file === 'app/providers.tsx' ||
      /^(pages|components)\//.test(file)
    expect(offending((file, content) => !allowed(file) && API_CLIENT_IMPORT.test(content))).toEqual([])
  })

  it('recognises a global fetch call and ignores one quoted in a comment', () => {
    expect(callsFetch('const r = await fetch(url)')).toBe(true)
    expect(callsFetch('const r = await fetch (url)')).toBe(true)
    expect(callsFetch('window.fetch(url)')).toBe(true)
    expect(callsFetch('globalThis.fetch(url)')).toBe(true)
    expect(callsFetch("fetch('https://example.test/a') // then parse")).toBe(true)
    expect(callsFetch('// fetch(url) would skip the interceptors')).toBe(false)
    expect(callsFetch('/* fetch(url) */ const a = 1')).toBe(false)
    expect(callsFetch('/**\n * Never fetch(url) here.\n */')).toBe(false)
    expect(callsFetch("const u = 'https://example.test' // not fetch(url)")).toBe(false)
    expect(callsFetch('queryClient.fetchQuery(key)')).toBe(false)
    expect(callsFetch('api.fetch(url)')).toBe(false)
    expect(callsFetch('prefetch(url)')).toBe(false)
  })

  it('calls fetch() only in the lib or for the actuator probes that must bypass /api', () => {
    const allowed = new Set([
      'components/shared/ConnectionGuard.tsx', // /actuator/health: must answer while the API client is offline
      'features/desktop/hooks.ts', // /actuator/info: outside /api, no auth, no interceptors
    ])
    expect(
      offending((file, content) => !file.startsWith('lib/') && !allowed.has(file) && callsFetch(content)),
    ).toEqual([])
  })

  it('recognises an eslint-disable directive without its inline reason', () => {
    expect(undescribedDisable('// eslint-disable-next-line react-hooks/exhaustive-deps')).toBe(true)
    expect(undescribedDisable('// eslint-disable-next-line react-hooks/exhaustive-deps --')).toBe(true)
    expect(undescribedDisable('/* eslint-disable no-console -- */')).toBe(true)
    expect(undescribedDisable('{/* eslint-disable-next-line jsx-a11y/no-autofocus */}')).toBe(true)
    expect(undescribedDisable('// eslint-disable-next-line rule -- the ref makes it run once')).toBe(false)
    expect(undescribedDisable('/* eslint-disable no-console -- a CLI script prints */')).toBe(false)
    expect(undescribedDisable('// a note that mentions eslint-disable-next-line in prose')).toBe(false)
  })

  it('gives every eslint-disable directive its reason after --, on the same line', () => {
    const undescribed = sources.flatMap(([file, content]) =>
      content.split('\n').flatMap((line, i) => (undescribedDisable(line) ? [`${file}:${i + 1}`] : [])),
    )
    expect(undescribed).toEqual([])
  })

  it('prints a label and its value through common.labelColon, never {t(...)}:', () => {
    // French puts a space before the colon; the shared key carries it.
    expect(offending((file, content) => file.endsWith('.tsx') && /\{t\([^}]*\)\}:/.test(content))).toEqual([])
  })

  it('addresses the French reader as vous, never tu', () => {
    const flatten = (node: unknown, path: string): [string, string][] =>
      typeof node === 'string'
        ? [[path, node]]
        : Object.entries(node as Record<string, unknown>).flatMap(([k, v]) => flatten(v, path ? `${path}.${k}` : k))
    const tutoiement = /(^|[\s'’(])(tu|toi|ton|ta|tes|t['’]as)(?=[\s,.!?:;)]|$)/i
    expect(flatten(fr, '').filter(([, text]) => tutoiement.test(text)).map(([key]) => key)).toEqual([])
  })

  it('depends on no second icon, styling or global-state library', () => {
    // Phosphor icons, Tailwind classes, TanStack Query for server state and Zustand for the rest.
    // The other guards refuse such imports in the code; this one refuses the dependency itself.
    const pkg = JSON.parse(frontendPackageJson) as { dependencies?: object; devDependencies?: object }
    const names = Object.keys({ ...pkg.dependencies, ...pkg.devDependencies })
    const forbidden = /^(lucide-react|react-icons|@heroicons\/.*|@tabler\/icons.*|@radix-ui\/react-icons|@fortawesome\/.*|@mui\/.*|styled-components|@emotion\/.*|redux|@reduxjs\/.*|react-redux|mobx.*|recoil|jotai|swr)$/
    expect(names.filter((name) => forbidden.test(name))).toEqual([])
  })
})
