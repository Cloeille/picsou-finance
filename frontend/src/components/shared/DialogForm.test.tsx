import '@testing-library/jest-dom/vitest'
import { render, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { Dialog } from '@astryxdesign/core/Dialog'
import { DialogLayout } from '@/components/shared/DialogForm'
import { NativeSelect } from '@/components/shared/NativeSelect'
import { Dialog as RadixDialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { openSelect } from '@/test/radix-select'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

describe('DialogLayout', () => {
  // An Astryx dialog sits in the browser's top layer and leaves the page around it inert: a list
  // drawn in <body> would open behind it, where nothing can be clicked.
  it('draws a Radix list opened in the dialog inside the dialog element', () => {
    render(
      <Dialog isOpen onOpenChange={vi.fn()}>
        <DialogLayout title="Country" onClose={vi.fn()}>
          <NativeSelect aria-label="Country" value="FR" onChange={vi.fn()}>
            <option value="FR">France</option>
            <option value="DE">Germany</option>
          </NativeSelect>
        </DialogLayout>
      </Dialog>,
    )

    openSelect(screen.getByRole('combobox', { name: 'Country' }))

    const dialog = screen.getByRole('dialog')
    expect(within(dialog).getByRole('listbox')).toBeInTheDocument()
    expect(within(dialog).getByRole('option', { name: 'Germany' })).toBeInTheDocument()
  })

  // A bank's keypad is a Radix dialog opened from a connector panel inside the add-account dialog.
  it('draws a Radix dialog opened in the dialog inside the dialog element', () => {
    render(
      <Dialog isOpen onOpenChange={vi.fn()}>
        <DialogLayout title="Bank" onClose={vi.fn()}>
          <RadixDialog open>
            <DialogContent aria-describedby={undefined}>
              <DialogTitle>Keypad</DialogTitle>
            </DialogContent>
          </RadixDialog>
        </DialogLayout>
      </Dialog>,
    )

    const keypad = screen.getByRole('dialog', { name: 'Keypad' })
    expect(keypad.closest('dialog')).not.toBeNull()
    // Its close button speaks the member's language, not a fixed English word.
    expect(within(keypad).getByRole('button', { name: 'common.close' })).toBeInTheDocument()
  })
})
