/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'

// A wrong cascade-layer order fails silently on every page: Tailwind's preflight or an unlayered
// rule then overrides Astryx's components (borders, padding) with no error anywhere.
const read = (path: string) => readFileSync(`${process.cwd()}/src/astryx/${path}`, 'utf8')
const withoutComments = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, '').trim()
const LAYERS = '@layer reset, theme, base, astryx-base, astryx-theme, components, utilities;'

describe('Astryx setup', () => {
  it('names the cascade layers first in index.css, before any import', () => {
    expect(withoutComments(read('../index.css')).split('\n')[0]).toBe(LAYERS)
  })

  it('imports Astryx and the compiled Picsou theme after Tailwind, each once', () => {
    const imports = [...read('../index.css').matchAll(/^@import "([^"]+)"/gm)].map((m) => m[1])
    const at = (name: string) => imports.indexOf(name)
    for (const name of ['@astryxdesign/core/reset.css', '@astryxdesign/core/astryx.css', './astryx/picsou.css']) {
      expect(imports.filter((i) => i === name), name).toHaveLength(1)
      expect(at(name), name).toBeGreaterThan(at('tailwindcss'))
    }
    // The theme's own stylesheet must load after the components it overrides.
    expect(at('./astryx/picsou.css')).toBeGreaterThan(at('@astryxdesign/core/astryx.css'))
  })

  it('loads index.css before any other module, so its layer line comes first on the page', () => {
    const firstImport = read('../main.tsx').match(/^import\s.*$/m)?.[0]
    expect(firstImport).toBe("import './index.css'")
  })
})
