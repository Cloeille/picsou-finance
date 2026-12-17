import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { useState } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { ConnectorKeypad } from './ConnectorKeypad'
import { SHOWN } from '@/test/visible-text'

const LABELS = { cancel: 'Cancel', clear: 'Clear', validate: 'Validate' }

function Keypad({ onCancel = vi.fn(), canValidate = false, enteredCount = 0 }: {
  onCancel?: () => void
  canValidate?: boolean
  enteredCount?: number
}) {
  return (
    <ConnectorKeypad
      testIdPrefix="bank"
      title="Click your password"
      description="Click the keys showing your digits."
      columns={5}
      keys={['3', '8', '1', '0', '5', '9', '2', '7', '4', '6']}
      keyLabel={(index) => `Key ${index + 1}`}
      enteredCount={enteredCount}
      enteredLabel={`${enteredCount} entered`}
      countdownLabel="Time left:"
      secondsLeft={150}
      canValidate={canValidate}
      onPress={vi.fn()}
      onClear={vi.fn()}
      onCancel={onCancel}
      onValidate={vi.fn()}
      labels={LABELS}
    />
  )
}

/** The panel around a keypad: its form comes back once the keypad is cancelled. */
function Panel() {
  const [keypad, setKeypad] = useState(true)
  return (
    <div>
      {keypad ? <Keypad onCancel={() => setKeypad(false)} /> : <input aria-label="Customer number" />}
    </div>
  )
}

describe('ConnectorKeypad', () => {
  it('takes the focus on its title when it appears', () => {
    render(<Keypad />)

    expect(screen.getByRole('heading', { name: 'Click your password' })).toHaveFocus()
    expect(screen.getByRole('region', { name: 'Click your password' })).toBeInTheDocument()
  })

  it('names each key by its rank, never by the digit it shows', () => {
    render(<Keypad />)

    const keys = within(screen.getByTestId('bank-keypad-grid')).getAllByRole('button')
    expect(keys).toHaveLength(10)
    keys.forEach((key, index) => expect(key).toHaveAccessibleName(`Key ${index + 1}`))
    expect(screen.getByTestId('bank-keypad-countdown')).toHaveTextContent('2:30')
  })

  it('cancels on Escape without the key reaching the dialog around it', () => {
    const onCancel = vi.fn()
    const dialogKeyDown = vi.fn()
    render(
      <div onKeyDown={dialogKeyDown}>
        <Keypad onCancel={onCancel} />
      </div>,
    )

    fireEvent.keyDown(screen.getByRole('button', { name: 'Key 4' }), { key: 'Escape' })

    expect(onCancel).toHaveBeenCalledTimes(1)
    expect(dialogKeyDown).not.toHaveBeenCalled()
  })

  it('gives the focus to the form that comes back once it is cancelled', async () => {
    render(<Panel />)

    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))

    await waitFor(() => expect(screen.getByLabelText('Customer number')).toHaveFocus())
  })

  it('says digits are missing when Validate is pressed early, and offers Clear only once a key is pressed', () => {
    const { rerender } = render(<Keypad />)
    // Validate is never greyed out; Clear is, while there is nothing to clear.
    expect(screen.getByRole('button', { name: 'Validate' })).not.toHaveAttribute('aria-disabled')
    expect(screen.getByRole('button', { name: 'Clear' })).toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(screen.getByRole('button', { name: 'Validate' }))
    expect(screen.getAllByText('sync.keypad.incomplete').length).toBeGreaterThan(0)

    rerender(<Keypad canValidate enteredCount={6} />)

    expect(screen.queryByText('sync.keypad.incomplete', SHOWN)).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Clear' })).not.toHaveAttribute('aria-disabled', 'true')
    expect(screen.getByRole('img', { name: '6 entered' }).querySelectorAll('[data-dot]')).toHaveLength(6)
  })
})
