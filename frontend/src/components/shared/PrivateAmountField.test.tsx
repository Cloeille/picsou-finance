import '@testing-library/jest-dom/vitest'
import { useState } from 'react'
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AMOUNT_MASK } from '@/lib/money'
import { useAppStore } from '@/stores/app-store'
import { PrivateAmountField } from './PrivateAmountField'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'fr', resolvedLanguage: 'fr' } }),
}))

afterEach(() => {
  useAppStore.setState({ hideAmounts: false })
})

/** A form holding one amount; `fill` stands for a figure the app writes in for the member. */
function Form({ initial = '', fill, isReadOnly, onValue }: {
  initial?: string
  fill?: string
  isReadOnly?: boolean
  onValue?: (value: string) => void
}) {
  const [value, setValue] = useState(initial)
  return (
    <>
      <PrivateAmountField
        label="amount"
        value={value}
        isReadOnly={isReadOnly}
        onChange={(next) => { setValue(next); onValue?.(next) }}
      />
      {fill != null && <button type="button" onClick={() => setValue(fill)}>fill</button>}
    </>
  )
}

const field = () => screen.getByLabelText('amount')
const showButton = () => screen.queryByRole('button', { name: 'common.showAmount' })
const hideButton = () => screen.queryByRole('button', { name: 'common.hideAmount' })

describe('PrivateAmountField', () => {
  it('masks a figure it opens with, read-only, until its eye reveals it', () => {
    useAppStore.setState({ hideAmounts: true })
    const { container } = render(<Form initial="4 321,5" />)
    expect(field()).toHaveValue(AMOUNT_MASK)
    expect(field()).toHaveAttribute('readonly')
    expect(container.innerHTML).not.toContain('4 321')

    fireEvent.click(showButton()!)
    expect(field()).toHaveValue('4 321,5')
    expect(field()).not.toHaveAttribute('readonly')
    expect(useAppStore.getState().hideAmounts).toBe(true)

    fireEvent.click(hideButton()!)
    expect(field()).toHaveValue(AMOUNT_MASK)
  })

  it('shows a figure in clear, with no eye, while amounts are shown', () => {
    render(<Form initial="4 321,5" />)
    expect(field()).toHaveValue('4 321,5')
    expect(showButton()).not.toBeInTheDocument()
  })

  it('never masks what the member types while amounts are hidden', () => {
    useAppStore.setState({ hideAmounts: true })
    const onValue = vi.fn()
    render(<Form onValue={onValue} />)
    fireEvent.change(field(), { target: { value: '12,5' } })
    expect(field()).toHaveValue('12,5')
    expect(showButton()).not.toBeInTheDocument()
    expect(onValue).toHaveBeenLastCalledWith('12,5')
  })

  it('masks a figure typed with amounts shown once they are hidden', () => {
    render(<Form />)
    fireEvent.change(field(), { target: { value: '12,5' } })
    act(() => useAppStore.setState({ hideAmounts: true }))
    expect(field()).toHaveValue(AMOUNT_MASK)
  })

  it('masks a figure the app fills in after the form opened', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<Form fill="980" />)
    fireEvent.click(screen.getByRole('button', { name: 'fill' }))
    expect(field()).toHaveValue(AMOUNT_MASK)
    expect(field()).toHaveAttribute('readonly')
  })

  it('keeps its eye while a revealed figure is emptied and typed again', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<Form initial="50" />)
    fireEvent.click(showButton()!)
    fireEvent.change(field(), { target: { value: '' } })
    expect(hideButton()).toBeInTheDocument()
    fireEvent.change(field(), { target: { value: '60' } })
    expect(field()).toHaveValue('60')
    fireEvent.click(hideButton()!)
    expect(field()).toHaveValue(AMOUNT_MASK)
  })

  it('keeps a read-only field read-only once revealed', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<Form initial="3" isReadOnly />)
    fireEvent.click(showButton()!)
    expect(field()).toHaveValue('3')
    expect(field()).toHaveAttribute('readonly')
  })
})
