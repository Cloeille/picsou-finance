import '@testing-library/jest-dom/vitest'
import { describe, it, expect } from 'vitest'
import { render, screen } from '@testing-library/react'
import indexCss from '@/index.css?raw'
import { SELECT_CONTROL_CLASS } from '@/lib/constants'
import { Button } from './button'
import { Input } from './input'
import { Switch } from './switch'
import { Checkbox } from './checkbox'
import { NativeSelect } from '@/components/shared/NativeSelect'

/** Extract the inner selector list from the global `:where(...):focus-visible` rule in index.css. */
function globalFocusSelector(): string {
  const match = indexCss.match(/:where\(([^)]+(?:\([^)]*\))*[^)]*)\):focus-visible\s*\{/)
  if (!match) {
    throw new Error('Could not find global :where(...):focus-visible rule in index.css')
  }
  return match[1]
}

function assertUsesGlobalFocusRing(el: HTMLElement, selector: string) {
  expect(el.matches(selector), `${el.tagName} must match the global :focus-visible selector`).toBe(true)
  const classes = el.className.split(/\s+/).filter(Boolean)
  expect(classes, 'must not suppress the global :focus-visible outline').not.toContain('outline-none')
  expect(classes, 'must not hide the global :focus-visible outline').not.toContain('outline-hidden')
  expect(classes, 'must not clobber the global :focus-visible box-shadow halo').not.toContain('shadow-xs')
  expect(classes, 'must not clobber the global :focus-visible box-shadow halo').not.toContain('shadow-sm')
  for (const cls of classes) {
    expect(cls, `must not add a per-component focus ring (${cls}) that doubles or weakens index.css`).not.toMatch(
      /^(?:focus|focus-visible):(?:outline-none|ring-)/,
    )
  }
}

describe('Keyboard focus ring on core UI primitives', () => {
  const selector = globalFocusSelector()

  it('keeps the global :focus-visible rule active on Button variants and asChild links', () => {
    render(
      <div>
        <Button>Primary</Button>
        <Button variant="outline">Outline</Button>
        <Button variant="destructive">Delete</Button>
        <Button variant="ghost">Ghost</Button>
        <Button asChild>
          <a href="#action">Link CTA</a>
        </Button>
      </div>,
    )

    for (const label of ['Primary', 'Outline', 'Delete', 'Ghost']) {
      assertUsesGlobalFocusRing(screen.getByRole('button', { name: label }), selector)
    }
    assertUsesGlobalFocusRing(screen.getByRole('link', { name: 'Link CTA' }), selector)
  })

  it('keeps the global :focus-visible rule active on Input, Switch, Checkbox, and NativeSelect', () => {
    render(
      <div>
        <Input aria-label="Amount" />
        <Switch aria-label="Auto sync" />
        <Checkbox aria-label="Accept" />
        <NativeSelect aria-label="Currency" value="EUR" onChange={() => {}}>
          <option value="EUR">EUR</option>
        </NativeSelect>
      </div>,
    )

    assertUsesGlobalFocusRing(screen.getByRole('textbox', { name: 'Amount' }), selector)
    assertUsesGlobalFocusRing(screen.getByRole('switch', { name: 'Auto sync' }), selector)
    assertUsesGlobalFocusRing(screen.getByRole('checkbox', { name: 'Accept' }), selector)
    assertUsesGlobalFocusRing(screen.getByRole('combobox', { name: 'Currency' }), selector)
  })

  it('keeps SELECT_CONTROL_CLASS free of outline-none and resting shadow overrides', () => {
    const classes = SELECT_CONTROL_CLASS.split(/\s+/).filter(Boolean)
    expect(classes).not.toContain('outline-none')
    expect(classes).not.toContain('shadow-xs')
    expect(classes).not.toContain('shadow-sm')
  })
})
