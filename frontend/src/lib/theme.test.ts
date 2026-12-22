/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { applyTheme } from './theme'

// Read from disk: Vite rewrites new URL(…, import.meta.url) to a public/ file into a served path.
const themeInit = readFileSync(`${process.cwd()}/public/theme-init.js`, 'utf8')

function prefersDark(dark: boolean) {
  vi.stubGlobal('matchMedia', (query: string) => ({ matches: dark && query.includes('dark'), media: query }))
}

// What precedes theme-init.js in the real page: all it can find when it runs.
const headBeforeInit = readFileSync(`${process.cwd()}/index.html`, 'utf8').split('<head>')[1].split('<script src="/theme-init.js">')[0]
const themeColors = [...new DOMParser().parseFromString(headBeforeInit, 'text/html').querySelectorAll('meta[name="theme-color"]')]
  .map((meta) => meta.outerHTML)
  .join('')

beforeEach(() => {
  document.head.innerHTML = themeColors
})

afterEach(() => {
  const html = document.documentElement
  document.head.innerHTML = ''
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
    // The bars of the browser window follow the theme in use, not the OS.
    const bars = [...document.querySelectorAll('meta[name="theme-color"]')]
      .filter((meta) => meta.getAttribute('media') === 'all')
      .map((meta) => meta.getAttribute('data-scheme'))
    expect(bars).toEqual([mode])
  })
})
