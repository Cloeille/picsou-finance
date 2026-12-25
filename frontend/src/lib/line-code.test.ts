import { describe, expect, it } from 'vitest'
import { isInternalLineCode, lineCodeOrName, shownTicker } from './line-code'

describe('line-code', () => {
  it('tells the key of an unlisted line from a code a market or an issuer gave', () => {
    expect(isInternalLineCode('UNLISTED-0A1B2C3D4E5F6071')).toBe(true)
    expect(isInternalLineCode(' unlisted-0a1b2c3d4e5f6071')).toBe(true)
    expect(isInternalLineCode('FR0019990001')).toBe(false)
    expect(isInternalLineCode('UNLISTED')).toBe(false)
    expect(isInternalLineCode(null)).toBe(false)
  })

  it('prints a ticker or an ISIN, never the key of an unlisted line', () => {
    expect(shownTicker('NVDA')).toBe('NVDA')
    expect(shownTicker('FR0019990001')).toBe('FR0019990001')
    expect(shownTicker('UNLISTED-0A1B2C3D4E5F6071')).toBeNull()
    expect(shownTicker(null)).toBeNull()
    expect(shownTicker('')).toBeNull()
  })

  it('names an unlisted line where a ticker is the usual word, and keeps the key as the last resort', () => {
    expect(lineCodeOrName('NVDA', 'Nvidia')).toBe('NVDA')
    expect(lineCodeOrName('UNLISTED-0A1B2C3D4E5F6071', 'Acme Robotics')).toBe('Acme Robotics')
    expect(lineCodeOrName('UNLISTED-0A1B2C3D4E5F6071', '  ')).toBe('UNLISTED-0A1B2C3D4E5F6071')
  })
})
