import '@testing-library/jest-dom/vitest'
import { describe, it, expect } from 'vitest'
import { render, screen } from '@testing-library/react'
import { Sheet, SheetContent, SheetHeader, SheetTitle } from './sheet'

describe('SheetContent layout safeguards and sizing', () => {
  it('enforces scroll containment and supports typed size tiers on side drawers', () => {
    const { rerender } = render(
      <Sheet open>
        <SheetContent side="right">
          <SheetHeader>
            <SheetTitle>Compact drawer</SheetTitle>
          </SheetHeader>
        </SheetContent>
      </Sheet>
    )

    const small = screen.getByRole('dialog')
    expect(small.className).toContain('overflow-x-hidden')
    expect(small.className).toContain('overflow-y-auto')
    expect(small.className).toContain('overscroll-contain')
    expect(small.className).toContain('data-[side=right]:sm:max-w-md')

    rerender(
      <Sheet open>
        <SheetContent side="right" size="lg">
          <SheetHeader>
            <SheetTitle>Inspector drawer</SheetTitle>
          </SheetHeader>
        </SheetContent>
      </Sheet>
    )

    const large = screen.getByRole('dialog')
    expect(large.className).toContain('data-[side=right]:sm:max-w-2xl')
    expect(large.className).not.toContain('data-[side=right]:sm:max-w-md')

    rerender(
      <Sheet open>
        <SheetContent side="left">
          <SheetHeader>
            <SheetTitle>Left sidebar drawer</SheetTitle>
          </SheetHeader>
        </SheetContent>
      </Sheet>
    )

    expect(screen.getByRole('dialog').className).toContain('data-[side=left]:sm:max-w-sm')

    rerender(
      <Sheet open>
        <SheetContent side="right" size="wide">
          <SheetHeader>
            <SheetTitle>Log inspector drawer</SheetTitle>
          </SheetHeader>
        </SheetContent>
      </Sheet>
    )

    expect(screen.getByRole('dialog').className).toContain('data-[side=right]:sm:max-w-3xl')
  })
})
