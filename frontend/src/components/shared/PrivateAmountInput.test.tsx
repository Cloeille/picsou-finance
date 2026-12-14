import '@testing-library/jest-dom/vitest'
import { act, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { useForm } from 'react-hook-form'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AMOUNT_MASK } from '@/lib/money'
import { parseAmount } from '@/lib/utils'
import { useAppStore } from '@/stores/app-store'
import { PrivateAmountField, PrivateAmountInput } from './PrivateAmountInput'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

/** An edit form prefilled with a stored amount and saved as a number, as the real forms are. */
function EditForm({ stored, onSave, disabled }: { stored: string; onSave: (amount: number) => void; disabled?: boolean }) {
  const [text, setText] = useState(stored)
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        onSave(parseAmount(text))
      }}
    >
      <label htmlFor="amount">Amount</label>
      <PrivateAmountInput id="amount" value={text} disabled={disabled} onChange={(e) => setText(e.target.value)} />
      <button type="submit">Save</button>
    </form>
  )
}

const amountField = () => screen.getByLabelText('Amount')

afterEach(() => {
  useAppStore.setState({ hideAmounts: false })
})

describe('PrivateAmountInput', () => {
  it('shows the stored amount, with no eye button, when privacy mode is off', () => {
    render(<EditForm stored="1234.5" onSave={vi.fn()} />)

    expect(amountField()).toHaveValue('1234.5')
    expect(screen.queryByRole('button', { name: 'common.showAmount' })).not.toBeInTheDocument()
  })

  it('masks a prefilled amount in privacy mode, and an unchanged save submits the stored amount', () => {
    useAppStore.setState({ hideAmounts: true })
    const onSave = vi.fn()
    render(<EditForm stored="1234.5" onSave={onSave} />)

    expect(amountField()).toHaveValue(AMOUNT_MASK)
    expect(screen.queryByDisplayValue(/1234/)).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Save' }))

    expect(onSave).toHaveBeenCalledWith(1234.5)
  })

  it('stays masked when the form focuses the field on its own, as a dialog does on open', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<EditForm stored="1234.5" onSave={vi.fn()} />)

    act(() => amountField().focus())

    expect(amountField()).toHaveValue(AMOUNT_MASK)
  })

  it.each([
    ['clicked or tapped', (field: HTMLElement) => fireEvent.pointerDown(field)],
    ['tabbed into', (field: HTMLElement) => fireEvent.keyUp(field, { key: 'Tab' })],
    ['typed into', (field: HTMLElement) => fireEvent.keyDown(field, { key: '5' })],
  ])('reveals the amount when %s, and masks it again on blur', (_, gesture) => {
    useAppStore.setState({ hideAmounts: true })
    render(<EditForm stored="1234.5" onSave={vi.fn()} />)

    gesture(amountField())
    expect(amountField()).toHaveValue('1234.5')

    fireEvent.blur(amountField())
    expect(amountField()).toHaveValue(AMOUNT_MASK)
  })

  it('stays masked on a key that closes or submits the form', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<EditForm stored="1234.5" onSave={vi.fn()} />)

    fireEvent.keyDown(amountField(), { key: 'Escape' })
    fireEvent.keyDown(amountField(), { key: 'Enter' })

    expect(amountField()).toHaveValue(AMOUNT_MASK)
  })

  it('saves what is typed once the field is revealed', () => {
    useAppStore.setState({ hideAmounts: true })
    const onSave = vi.fn()
    render(<EditForm stored="1234.5" onSave={onSave} />)

    fireEvent.pointerDown(amountField())
    fireEvent.change(amountField(), { target: { value: '2 000,50' } })
    fireEvent.blur(amountField())
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))

    expect(onSave).toHaveBeenCalledWith(2000.5)
  })

  it('keeps a change that reaches the masked field (a drop, an autofill) out of the saved amount', () => {
    useAppStore.setState({ hideAmounts: true })
    const onSave = vi.fn()
    render(<EditForm stored="1234.5" onSave={onSave} />)

    fireEvent.change(amountField(), { target: { value: '9' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))

    expect(onSave).toHaveBeenCalledWith(1234.5)
  })

  it('keeps the amount revealed with the eye button, the only way to read a disabled field', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<EditForm stored="1234.5" onSave={vi.fn()} disabled />)
    expect(amountField()).toHaveValue(AMOUNT_MASK)

    fireEvent.click(screen.getByRole('button', { name: 'common.showAmount' }))

    expect(amountField()).toHaveValue('1234.5')
    const hide = screen.getByRole('button', { name: 'common.hideAmount' })
    expect(hide).toHaveAttribute('aria-pressed', 'true')

    fireEvent.click(hide)
    expect(amountField()).toHaveValue(AMOUNT_MASK)
  })

  it('masks a form that is already open when privacy mode is switched on', () => {
    render(<EditForm stored="1234.5" onSave={vi.fn()} />)
    expect(amountField()).toHaveValue('1234.5')

    act(() => useAppStore.setState({ hideAmounts: true }))

    expect(amountField()).toHaveValue(AMOUNT_MASK)
  })

  it('leaves an empty field empty, with nothing to reveal', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<EditForm stored="" onSave={vi.fn()} />)

    expect(amountField()).toHaveValue('')
    expect(screen.queryByRole('button', { name: 'common.showAmount' })).not.toBeInTheDocument()
  })
})

/** A react-hook-form edit form whose field holds an optional number, like the account form. */
function RhfEditForm({ stored, onSave }: { stored: number | undefined; onSave: (amount: number | undefined) => void }) {
  const { control, handleSubmit, setValue } = useForm<{ amount: number | undefined }>({
    defaultValues: { amount: stored },
  })
  return (
    <form onSubmit={handleSubmit((data) => onSave(data.amount))}>
      <label htmlFor="amount">Amount</label>
      <PrivateAmountField control={control} name="amount" id="amount" />
      <button type="button" onClick={() => setValue('amount', 99)}>
        Reset
      </button>
      <button type="submit">Save</button>
    </form>
  )
}

describe('PrivateAmountField', () => {
  it('submits the stored number when the masked field is left untouched', async () => {
    useAppStore.setState({ hideAmounts: true })
    const onSave = vi.fn()
    render(<RhfEditForm stored={1234.5} onSave={onSave} />)
    expect(amountField()).toHaveValue(AMOUNT_MASK)

    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Save' })))

    expect(onSave).toHaveBeenCalledWith(1234.5)
  })

  it('keeps the text being typed while the form holds the parsed number', async () => {
    const onSave = vi.fn()
    render(<RhfEditForm stored={undefined} onSave={onSave} />)

    fireEvent.change(amountField(), { target: { value: '12,' } })
    expect(amountField()).toHaveValue('12,')
    fireEvent.change(amountField(), { target: { value: '12,5' } })
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Save' })))

    expect(amountField()).toHaveValue('12,5')
    expect(onSave).toHaveBeenCalledWith(12.5)
  })

  it('shows a value the form sets without the field', () => {
    render(<RhfEditForm stored={1234.5} onSave={vi.fn()} />)

    fireEvent.click(screen.getByRole('button', { name: 'Reset' }))

    expect(amountField()).toHaveValue('99')
  })
})
