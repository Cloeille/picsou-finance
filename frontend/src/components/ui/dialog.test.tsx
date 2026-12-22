import '@testing-library/jest-dom/vitest'
import { describe, it, expect } from 'vitest'
import { render, screen } from '@testing-library/react'
import { Dialog, DialogContent, DialogHeader, DialogTitle } from './dialog'

describe('DialogContent layout safeguards', () => {
  it('constrains grid column width and prevents horizontal blowout while allowing vertical scroll', () => {
    render(
      <Dialog open>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Long content dialog</DialogTitle>
          </DialogHeader>
          <div>
            <span>{'A'.repeat(120)}</span>
          </div>
        </DialogContent>
      </Dialog>
    )

    const content = screen.getByRole('dialog')
    // grid-cols-1 + *:min-w-0 stops implicit CSS grid auto tracks from expanding past max-w-*
    expect(content.className).toContain('grid-cols-1')
    expect(content.className).toContain('*:min-w-0')
    // Keeps modals inside the viewport vertically without introducing a horizontal scrollbar
    expect(content.className).toContain('overflow-x-hidden')
    expect(content.className).toContain('overflow-y-auto')
    expect(content.className).toContain('max-h-[calc(100dvh-2rem)]')
    expect(content.className).toContain('sm:max-w-lg')
  })

  it('applies typed size tiers without sm:max-w-lg overriding smaller widths', () => {
    const { rerender } = render(
      <Dialog open>
        <DialogContent size="sm">
          <DialogHeader>
            <DialogTitle>Compact dialog</DialogTitle>
          </DialogHeader>
        </DialogContent>
      </Dialog>
    )

    const small = screen.getByRole('dialog')
    expect(small.className).toContain('sm:max-w-md')
    expect(small.className).not.toContain('sm:max-w-lg')

    rerender(
      <Dialog open>
        <DialogContent size="lg">
          <DialogHeader>
            <DialogTitle>Wide form dialog</DialogTitle>
          </DialogHeader>
        </DialogContent>
      </Dialog>
    )

    const large = screen.getByRole('dialog')
    expect(large.className).toContain('sm:max-w-2xl')
    expect(large.className).not.toContain('sm:max-w-lg')

    rerender(
      <Dialog open>
        <DialogContent size="lg" className="flex flex-col gap-0 overflow-hidden p-0 text-sm">
          <DialogHeader>
            <DialogTitle>Custom layout dialog</DialogTitle>
          </DialogHeader>
        </DialogContent>
      </Dialog>
    )

    const custom = screen.getByRole('dialog')
    expect(custom.className).toContain('sm:max-w-2xl')
    expect(custom.className).toContain('flex')
    expect(custom.className).toContain('overflow-hidden')
    expect(custom.className).toContain('p-0')
    expect(custom.className).not.toContain('overflow-y-auto')
    expect(custom.className).not.toContain('p-6')
  })
})
