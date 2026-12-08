/// <reference types="node" />
import { readdirSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import frontendPackageJson from '../package.json?raw'
import fr from './i18n/locales/fr.json'

/**
 * Architecture and copy rules that used to live only as prose in docs/conventions/frontend.md.
 * Each test is the rule: when one fails, fix the code, or change the rule here on purpose in a
 * pull request of its own (never in the same diff as the code that breaks it).
 */

const sources = Object.entries(
  import.meta.glob<string>(['./**/*.ts', './**/*.tsx'], { query: '?raw', import: 'default', eager: true }),
)
  .filter(([file]) => !file.includes('.test.') && !file.includes('/test/'))
  .map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)

function offending(test: (file: string, content: string) => boolean): string[] {
  return sources.filter(([file, content]) => test(file, content)).map(([file]) => file)
}

describe('frontend conventions', () => {
  it('reaches the API client only from features/*/api.ts (and the lib, demo and provider wiring)', () => {
    // Components and pages call feature API objects, so a request has one place to change and to mock.
    const allowed = (file: string) =>
      /^features\/[^/]+\/api\.ts$/.test(file) || file.startsWith('lib/') || file.startsWith('demo/') || file === 'app/providers.tsx'
    expect(offending((file, content) => !allowed(file) && /from '@\/lib\/api-client'/.test(content))).toEqual([])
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

  it('names the animated properties instead of transition-all (shadcn primitives in components/ui excepted)', () => {
    expect(offending((file, content) => !file.startsWith('components/ui/') && /\btransition-all\b/.test(content))).toEqual([])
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
    const pkg = JSON.parse(frontendPackageJson) as { dependencies?: object; devDependencies?: object }
    const names = Object.keys({ ...pkg.dependencies, ...pkg.devDependencies })
    const forbidden = /^(lucide-react|react-icons|@heroicons\/.*|@tabler\/icons.*|@radix-ui\/react-icons|@fortawesome\/.*|@mui\/.*|styled-components|@emotion\/.*|redux|@reduxjs\/.*|react-redux|mobx.*|recoil|jotai|swr)$/
    expect(names.filter((name) => forbidden.test(name))).toEqual([])
  })

  it('colors with semantic tokens, never the raw gray palette', () => {
    // Raw grays bypass the theme tokens and do not follow dark mode.
    const rawGray = /\b(text|bg|border|ring|fill|stroke|divide|outline)-(gray|slate|zinc|neutral|stone)-\d/
    expect(offending((_, content) => rawGray.test(content))).toEqual([])
  })

  it('leaves the shape of text controls to the theme radius', () => {
    // A pill button beside rounded-lg cards reads as a foreign design system; rounded-full is for
    // avatars, switches, badges and status dots.
    const repilled = /<(Button|TabsTrigger|TabsList|DropdownMenuItem|SelectTrigger|ToggleGroupItem|Input)\b[^>]*\brounded-(full|xl|2xl)\b/
    const cardSized = new Set([
      'components/shared/AddAccountModal.tsx', // the source picker's tiles are card-sized surfaces, not text buttons
    ])
    expect(
      offending((file, content) => file.endsWith('.tsx') && !file.startsWith('components/ui/') && !cardSized.has(file) && repilled.test(content)),
    ).toEqual([])
  })

  it('has no CSS module files', () => {
    const modules: string[] = []
    const walk = (dir: string) => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const path = `${dir}/${entry.name}`
        if (entry.isDirectory()) walk(path)
        else if (entry.name.endsWith('.module.css')) modules.push(path)
      }
    }
    walk(`${process.cwd()}/src`) // Vitest runs from frontend/
    expect(modules).toEqual([])
  })
})
