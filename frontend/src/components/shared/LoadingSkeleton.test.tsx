import '@testing-library/jest-dom/vitest'
import { render } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { LoadingSkeleton } from './LoadingSkeleton'

describe('LoadingSkeleton header geometry', () => {
  it('reserves the same header height and gap tokens as PageHeader', () => {
    const { container } = render(<LoadingSkeleton />)

    const headerSkeleton = container.firstElementChild?.firstElementChild
    expect(headerSkeleton).toHaveClass('mb-[var(--page-header-gap)]')
    expect(headerSkeleton).toHaveClass('md:min-h-[var(--page-header-height)]')
  })
})
