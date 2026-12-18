/// <reference types="node" />
import { describe, it, expect } from 'vitest'

// docs/conventions/frontend.md: Tailwind only, no CSS modules, styled-components or static inline styles.
const raw = import.meta.glob<string>('./**/*.{ts,tsx}', { query: '?raw', import: 'default', eager: true })
const sources = Object.entries(raw)
  .filter(([file]) => !file.includes('.test.'))
  .map(([file, content]) => [file.replace(/^\.\//, ''), content] as const)

// Matches `from 'x'`, a side-effect `import 'x'` and a dynamic `import('x')`, in either quote style.
const FORBIDDEN_IMPORT =
  /\b(?:from|import)\s*\(?\s*(['"])(?:[^'"]+\.module\.css|styled-components(?:\/[^'"]*)?|@emotion\/[^'"]+)\1/

/** Splits an object body on its top-level commas, so `'rgb(0, 0, 0)'` stays one value. */
function splitProps(body: string): string[] {
  const props: string[] = []
  let depth = 0
  let quote = ''
  let start = 0
  for (let i = 0; i < body.length; i++) {
    const ch = body[i]
    if (quote) {
      if (ch === '\\') i++
      else if (ch === quote) quote = ''
    } else if (ch === '\'' || ch === '"' || ch === '`') quote = ch
    else if (ch === '(' || ch === '[') depth++
    else if (ch === ')' || ch === ']') depth--
    else if (ch === ',' && depth === 0) {
      props.push(body.slice(start, i))
      start = i + 1
    }
  }
  props.push(body.slice(start))
  return props.filter((p) => p.trim())
}

// A value computed at render (a member colour, a width in %) needs style; a literal does not.
const LITERAL_PROP = /^\s*(?:\w+|'[^']*'|"[^"]*")\s*:\s*(?:'[^']*'|"[^"]*"|-?\d+(?:\.\d+)?)\s*$/
/** The bodies of every `style={{ ... }}`, with or without a trailing `as T` / `satisfies T`. */
const STYLE_OBJECT = /style=\{\{([^{}]*)\}\s*(?:\}|(?:as|satisfies)\s+[^{}]*\})/g
const styleBodies = (code: string) => Array.from(code.matchAll(STYLE_OBJECT), (m) => m[1])
const isAllLiteral = (body: string) => {
  const props = splitProps(body)
  return props.length > 0 && props.every((p) => LITERAL_PROP.test(p))
}

describe('styling guardrails', () => {
  it('flags a style object whose values are all literals, commas inside values included', () => {
    for (const body of [
      ` color: 'red' `,
      ` color: 'rgb(0, 0, 0)' `,
      ` color: "rgb(0, 0, 0)", opacity: 0.5, `,
      ` maskImage:\n 'linear-gradient(to right, transparent, #000 var(--fade-start, 0px), transparent)',\n`,
      ` fontFamily: 'a, b', width: 10 `,
      ` 'color': 'red' `,
      ` "color": "red", 'opacity': 0.5 `,
      ` '--x': 'red' `,
    ]) {
      expect(isAllLiteral(body), body).toBe(true)
    }
  })

  it('allows a style object that holds a computed value', () => {
    for (const body of [
      ` color: member.color `,
      ` color: 'rgb(0, 0, 0)', width: \`${'$'}{pct}%\` `,
      ` background: shade(0, 1), opacity: 0.5 `,
      ` width: pct, color: 'rgb(0, 0, 0)' `,
      ` ...base, color: 'red' `,
      ` 'color': member.color `,
      ` '--x': \`${'$'}{pct}%\`, 'color': 'red' `,
    ]) {
      expect(isAllLiteral(body), body).toBe(false)
    }
  })

  it('reads the style object through a type assertion', () => {
    for (const [code, literal] of [
      [`<div style={{ opacity: 0.5 } as React.CSSProperties} />`, true],
      [`<div style={{ opacity: 0.5 } as CSSProperties} />`, true],
      [`<div style={{ opacity: 0.5 } satisfies React.CSSProperties} />`, true],
      [`<div style={{ '--x': 'red' } as React.CSSProperties} />`, true],
      [`<div style={{ opacity: 0.5 }} />`, true],
      [`<div style={{ opacity: pct } as React.CSSProperties} />`, false],
      [`<div style={{ '--x': member.color } as React.CSSProperties} />`, false],
    ] as const) {
      const bodies = styleBodies(code)
      expect(bodies, code).toHaveLength(1)
      expect(isAllLiteral(bodies[0]), code).toBe(literal)
    }
  })

  it('flags CSS-module and CSS-in-JS imports in every import form', () => {
    for (const code of [
      `import styles from './Card.module.css'`,
      `import styles from "./Card.module.css"`,
      `import './Card.module.css'`,
      `import "./Card.module.css"`,
      `import styled from 'styled-components'`,
      `import { css } from "@emotion/react"`,
      `import {\n  css,\n} from '@emotion/react'`,
      `export { default } from './Card.module.css'`,
      `const m = await import('./Card.module.css')`,
    ]) {
      expect(FORBIDDEN_IMPORT.test(code), code).toBe(true)
    }
  })

  it('allows ordinary imports', () => {
    for (const code of [
      `import { cn } from '@/lib/utils'`,
      `import "./index.css"`,
      `import card from './Card.css'`,
      `import { styled } from 'my-styled-components-helper'`,
      `import { x } from "./module.css.ts"`,
    ]) {
      expect(FORBIDDEN_IMPORT.test(code), code).toBe(false)
    }
  })

  it('imports no CSS module and no CSS-in-JS library', () => {
    const hits = sources.filter(([, content]) => FORBIDDEN_IMPORT.test(content)).map(([file]) => file)
    expect(hits, 'Style with Tailwind classes.').toEqual([])
  })

  it('writes constant styles as classes: a style object holds at least one computed value', () => {
    const hits: string[] = []
    for (const [file, content] of sources) {
      for (const match of content.matchAll(STYLE_OBJECT)) {
        if (isAllLiteral(match[1])) {
          hits.push(`${file}:${content.slice(0, match.index).split('\n').length}: ${match[0].slice(0, 80)}`)
        }
      }
    }
    expect(hits, 'Use a Tailwind class (font-medium, -rotate-90, bg-[var(--color-x)]).').toEqual([])
  })
})
