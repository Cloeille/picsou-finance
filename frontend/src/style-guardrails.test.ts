/// <reference types="node" />
import { describe, it, expect } from 'vitest'

// docs/conventions/frontend.md: Tailwind only, no CSS modules, styled-components or static inline styles.
const raw = import.meta.glob<string>('./**/*.{ts,tsx}', { query: '?raw', import: 'default', eager: true })
const sources = Object.entries(raw)
  .filter(([file]) => !file.includes('.test.'))
  .map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)

describe('styling guardrails', () => {
  it('imports no CSS module and no CSS-in-JS library', () => {
    const rx = /from '[^']+\.module\.css'|from '(?:styled-components|@emotion\/[^']+)'/
    const hits = sources.filter(([, content]) => rx.test(content)).map(([file]) => file)
    expect(hits, 'Style with Tailwind classes.').toEqual([])
  })

  it('writes constant styles as classes: a style object holds at least one computed value', () => {
    // A value computed at render (a member colour, a width in %) needs style; a literal does not.
    const literal = /^\s*[\w]+\s*:\s*(?:'[^']*'|"[^"]*"|-?\d+(?:\.\d+)?)\s*$/
    const hits: string[] = []
    for (const [file, content] of sources) {
      for (const match of content.matchAll(/style=\{\{([^{}]*)\}\}/g)) {
        const props = match[1].split(',').filter((p) => p.trim())
        if (props.length > 0 && props.every((p) => literal.test(p))) {
          hits.push(`${file}:${content.slice(0, match.index).split('\n').length}: ${match[0].slice(0, 80)}`)
        }
      }
    }
    expect(hits, 'Use a Tailwind class (font-medium, -rotate-90, bg-[var(--color-x)]).').toEqual([])
  })
})
