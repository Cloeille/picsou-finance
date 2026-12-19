import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { describe, expect, it } from 'vitest'

import { parseAmount } from '@/lib/utils'
import { NumericField, NumericInput } from './NumericInput'

/** A controlled-string form, as the amount fields use it: the text is parsed at submit. */
function Controlled() {
  const [value, setValue] = useState('')
  return (
    <>
      <NumericInput value={value} onChange={(e) => setValue(e.target.value)} />
      <output data-testid="parsed">{String(parseAmount(value))}</output>
    </>
  )
}

/** Type a string one character at a time, as a person does. */
function typeInto(input: HTMLElement, value: string) {
  for (let i = 1; i <= value.length; i++) {
    fireEvent.change(input, { target: { value: value.slice(0, i) } })
  }
}

describe('NumericInput', () => {
  it.each([
    ['12.500,50', '12500.5'],
    ['12,500.50', '12500.5'],
    ['1.000.000', '1000000'],
    ['12,50', '12.5'],
  ])('keeps %s as typed and reads it as %s', (typed, parsed) => {
    render(<Controlled />)
    const input = screen.getByRole('textbox')

    typeInto(input, typed)

    expect(input).toHaveValue(typed)
    expect(screen.getByTestId('parsed').textContent).toBe(parsed)
  })

  it('drops the spaces and letters of a pasted amount', () => {
    render(<Controlled />)
    const input = screen.getByRole('textbox')

    fireEvent.change(input, { target: { value: '-1 234,56 EUR' } })

    expect(input).toHaveValue('-1234,56')
    expect(screen.getByTestId('parsed').textContent).toBe('-1234.56')
  })

  it('defaults to decimal inputMode and lets signed fields override it to text', () => {
    const { rerender } = render(<NumericInput aria-label="amount" />)
    expect(screen.getByLabelText('amount')).toHaveAttribute('inputmode', 'decimal')
    expect(screen.getByLabelText('amount')).toHaveAttribute('type', 'text')

    rerender(<NumericInput aria-label="amount" inputMode="text" type="number" />)
    expect(screen.getByLabelText('amount')).toHaveAttribute('inputmode', 'text')
    expect(screen.getByLabelText('amount')).toHaveAttribute('type', 'text')
  })
})

function ControlledField() {
  const [value, setValue] = useState('')
  return <NumericField label="Montant" value={value} onChange={setValue} />
}

describe('NumericField', () => {
  it('drops letters as they are typed and keeps both separators', () => {
    render(<ControlledField />)
    const input = screen.getByRole('textbox', { name: 'Montant' })

    typeInto(input, '1 2a3,5')

    expect(input).toHaveValue('123,5')
    // The phone shows its number pad.
    expect(input).toHaveAttribute('inputmode', 'decimal')
  })
})
