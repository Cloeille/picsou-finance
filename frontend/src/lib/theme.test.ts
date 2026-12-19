/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { applyTheme } from './theme'

// Read from disk: Vite rewrites new URL(…, import.meta.url) to a public/ file into a served path.
const themeInit = readFileSync(`${process.cwd()}/public/theme-init.js`, 'utf8')

function prefersDark(dark: boolean) {
  vi.stubGlobal('matchMedia', (query: string) => ({ matches: dark && query.includes('dark'), media: query }))
}

afterEach(() => {
  const html = document.documentElement
  html.classList.remove('dark')
  html.removeAttribute('data-theme')
  localStorage.clear()
  vi.unstubAllGlobals()
})

// Astryx's reset gives a root without data-theme `color-scheme: light dark`: under a dark OS the
// native controls of a light page would turn dark. Both writers must set it.
describe.each([
  ['applyTheme', (theme: string) => applyTheme(theme as 'light' | 'dark' | 'system')],
  ['public/theme-init.js', (theme: string) => {
    localStorage.setItem('theme', theme)
    new Function(themeInit)()
  }],
])('%s', (_name, apply) => {
  it.each([
    ['light', false, 'light'],
    ['dark', false, 'dark'],
    ['system', false, 'light'],
    ['system', true, 'dark'],
    ['light', true, 'light'],
  ])('%s with a dark OS %s sets data-theme to %s, matching the dark class', (theme, osDark, mode) => {
    prefersDark(osDark)
    apply(theme)
    const html = document.documentElement
    expect(html.dataset.theme).toBe(mode)
    expect(html.classList.contains('dark')).toBe(mode === 'dark')
  })
})
