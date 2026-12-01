import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ACCOUNT_COLORS } from '@/lib/constants'
import { ColorPicker } from './ColorPicker'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string, opts?: { index?: number }) => `${key}:${opts?.index}` }),
}))

describe('ColorPicker', () => {
  it('names every swatch and exposes the selected one as pressed', () => {
    const onChange = vi.fn()
    render(<ColorPicker value={ACCOUNT_COLORS[1]} onChange={onChange} />)
    const swatches = screen.getAllByRole('button')
    expect(swatches).toHaveLength(ACCOUNT_COLORS.length)
    expect(swatches[0]).toHaveAccessibleName('accounts.colorSwatch:1')
    expect(swatches[0]).toHaveAttribute('aria-pressed', 'false')
    expect(swatches[1]).toHaveAttribute('aria-pressed', 'true')
    fireEvent.click(swatches[2])
    expect(onChange).toHaveBeenCalledWith(ACCOUNT_COLORS[2])
  })
})
