import '@testing-library/jest-dom/vitest'
import { describe, it, expect } from 'vitest'
import { render, screen } from '@testing-library/react'
import { MerchantAvatar } from './MerchantAvatar'

describe('MerchantAvatar', () => {
  it('derives two initials from a multi-word label', () => {
    render(<MerchantAvatar label="Boulangerie du Coin" />)
    expect(screen.getByText('BD')).toBeInTheDocument()
  })

  it('uses the first two characters of a single-word label', () => {
    render(<MerchantAvatar label="Spotify" />)
    expect(screen.getByText('SP')).toBeInTheDocument()
  })

  it('prefers an explicit monogram over the derived one', () => {
    render(<MerchantAvatar label="Carrefour" monogram="C" />)
    expect(screen.getByText('C')).toBeInTheDocument()
    expect(screen.queryByText('CA')).not.toBeInTheDocument()
  })

  it('truncates an explicit monogram by character, not UTF-16 unit', () => {
    render(<MerchantAvatar label="Pizzeria" monogram="🍕🍔🍟" />)
    expect(screen.getByText('🍕🍔')).toBeInTheDocument()
  })

  it('falls back to a neutral glyph when the label is empty', () => {
    render(<MerchantAvatar label={null} />)
    expect(screen.getByText('•')).toBeInTheDocument()
  })

  it('stays neutral without a brand colour, whatever the label', () => {
    render(<><MerchantAvatar label="Carrefour" /><MerchantAvatar label="Spotify" /></>)
    // jsdom resolves no custom property, so the inline declaration is what can be read.
    for (const text of ['CA', 'SP']) {
      const tile = screen.getByText(text)
      expect(tile.style.getPropertyValue('background-color')).toBe('var(--color-background-gray)')
      expect(tile.style.getPropertyValue('color')).toBe('var(--color-text-secondary)')
    }
  })

  it('uses the brand colour as background when provided', () => {
    render(<MerchantAvatar label="Carrefour" color="#0055ff" />)
    expect(screen.getByText('CA')).toHaveStyle({ backgroundColor: '#0055ff' })
  })

  it('picks dark text on a light brand colour for contrast', () => {
    render(<MerchantAvatar label="Snow" color="#ffffff" />)
    expect(screen.getByText('SN')).toHaveStyle({ color: '#1a1a1a' })
  })
})
