import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: { phrase?: string }) => (options?.phrase ? `${key} ${options.phrase}` : key),
  }),
}))

const { ConfirmDialog } = await import('./ConfirmDialog')

function renderDialog(props: Partial<Parameters<typeof ConfirmDialog>[0]> = {}) {
  const onConfirm = vi.fn()
  const onOpenChange = vi.fn()
  const view = render(
    <ConfirmDialog
      open
      onOpenChange={onOpenChange}
      title="Delete Savings?"
      description="Its history goes for good."
      onConfirm={onConfirm}
      {...props}
    />,
  )
  return { ...view, onConfirm, onOpenChange }
}

describe('ConfirmDialog', () => {
  it('is an alert dialog named by its title and described by its sentence', () => {
    renderDialog()
    const dialog = screen.getByRole('alertdialog', { name: 'Delete Savings?' })
    expect(dialog).toHaveAccessibleDescription('Its history goes for good.')
  })

  it('gives the focus to Cancel first, the harmless choice', async () => {
    renderDialog()
    await waitFor(() => expect(screen.getByRole('button', { name: 'common.cancel' })).toHaveFocus())
  })

  it('answers Cancel without acting, and the action once pressed', () => {
    const { onConfirm, onOpenChange } = renderDialog()
    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
    expect(onOpenChange).toHaveBeenCalledWith(false)
    expect(onConfirm).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'common.delete' }))
    expect(onConfirm).toHaveBeenCalledOnce()
  })

  it('holds the action until the phrase is typed exactly, the field taking the focus', async () => {
    const { onConfirm } = renderDialog({ confirmPhrase: 'Savings' })
    const field = screen.getByRole('textbox', { name: 'common.confirmTypePrompt Savings' })
    const action = screen.getByRole('button', { name: 'common.delete' })
    await waitFor(() => expect(field).toHaveFocus())

    // Never greyed out: pressed early, it says what is missing under the field.
    expect(action).not.toHaveAttribute('aria-disabled')
    fireEvent.click(action)
    expect(onConfirm).not.toHaveBeenCalled()
    expect(screen.getAllByText(/^common\.confirmPhraseMismatch/).length).toBeGreaterThan(0)

    fireEvent.change(field, { target: { value: 'savings' } })
    fireEvent.click(action)
    expect(onConfirm).not.toHaveBeenCalled()
    fireEvent.change(field, { target: { value: 'Savings' } })
    // Astryx keeps a status it announced in its live region, so the field itself is asked.
    expect(field).not.toHaveAttribute('aria-invalid', 'true')
    fireEvent.click(action)
    expect(onConfirm).toHaveBeenCalledOnce()
  })

  it('leaves the phrase field for a tap on a touch screen, so the dialog is read first', async () => {
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: query === '(pointer: coarse)', media: query,
      addEventListener: () => {}, removeEventListener: () => {}, addListener: () => {}, removeListener: () => {},
    }))
    try {
      renderDialog({ confirmPhrase: 'Savings' })
      const field = screen.getByRole('textbox', { name: 'common.confirmTypePrompt Savings' })
      // Give a focus move the time to happen, then check it did not land on the field.
      await new Promise((resolve) => setTimeout(resolve, 50))
      expect(field).not.toHaveFocus()
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('draws the details after the phrase field, outside the description', () => {
    renderDialog({ confirmPhrase: 'Savings', details: <p>Rows kept aside stay as they are.</p> })
    const dialog = screen.getByRole('alertdialog')
    const field = screen.getByRole('textbox', { name: 'common.confirmTypePrompt Savings' })
    const details = within(dialog).getByText('Rows kept aside stay as they are.')
    expect(field.compareDocumentPosition(details) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(dialog).toHaveAccessibleDescription('Its history goes for good.')
  })

  it('starts the phrase over each time it opens', () => {
    const { rerender, onConfirm, onOpenChange } = renderDialog({ confirmPhrase: 'Savings' })
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Savings' } })
    const again = (open: boolean) => (
      <ConfirmDialog
        open={open}
        onOpenChange={onOpenChange}
        title="Delete Savings?"
        description="Its history goes for good."
        onConfirm={onConfirm}
        confirmPhrase="Savings"
      />
    )
    rerender(again(false))
    rerender(again(true))
    expect(screen.getByRole('textbox')).toHaveValue('')
  })

  it('says a failed attempt in place, as an alert, so it can be retried', () => {
    renderDialog({ error: 'The server did not answer.' })
    const dialog = screen.getByRole('alertdialog')
    expect(within(dialog).getByRole('alert')).toHaveTextContent('The server did not answer.')
    expect(within(dialog).getByRole('button', { name: 'common.delete' })).not.toHaveAttribute('aria-disabled')
  })

  it('marks the action busy and holds Cancel while it runs', () => {
    const { onConfirm } = renderDialog({ loading: true })
    const action = screen.getByRole('button', { name: 'common.delete' })
    expect(action).toHaveAttribute('aria-busy', 'true')
    fireEvent.click(action)
    expect(onConfirm).not.toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'common.cancel' })).toHaveAttribute('aria-disabled', 'true')
  })

  it('draws nothing while closed', () => {
    renderDialog({ open: false })
    expect(screen.queryByText('Delete Savings?')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'common.delete' })).not.toBeInTheDocument()
  })
})
