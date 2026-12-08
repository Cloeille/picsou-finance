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

  it('calls fetch() only in the lib or for the actuator probes that must bypass /api', () => {
    const allowed = new Set([
      'components/shared/ConnectionGuard.tsx', // /actuator/health: must answer while the API client is offline
      'features/desktop/hooks.ts', // /actuator/info: outside /api, no auth, no interceptors
    ])
    expect(
      offending((file, content) => !file.startsWith('lib/') && !allowed.has(file) && /(^|[^.\w])fetch\(/m.test(content)),
    ).toEqual([])
  })

  it('gives every eslint-disable directive its reason, inline after -- or in the comment just above', () => {
    const undocumented: string[] = []
    for (const [file, content] of sources) {
      const lines = content.split('\n')
      lines.forEach((line, i) => {
        if (!/eslint-disable/.test(line) || / -- \S/.test(line)) return
        const above = (lines[i - 1] ?? '').trim()
        if (!/^(\/\/|\*|\/\*)/.test(above)) undocumented.push(`${file}:${i + 1}`)
      })
    }
    expect(undocumented).toEqual([])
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
