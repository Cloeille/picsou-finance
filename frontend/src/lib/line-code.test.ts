import { describe, expect, it } from 'vitest'
import { isGroupamaFund, isInternalLineCode, lineCodeOrName, shownTicker } from './line-code'

describe('line-code', () => {
  it('hides only exact Groupama keys wherever a ticker is printed or read aloud', () => {
    const privateCode = ' ges-a1b2c3d4e5f6a1b2c3d4e5f6 '
    expect(isGroupamaFund(privateCode)).toBe(true)
    expect(shownTicker(privateCode)).toBeNull()
    expect(lineCodeOrName(privateCode, 'Example fund')).toBe('Example fund')
    expect(shownTicker('GES-ETF')).toBe('GES-ETF')
    expect(shownTicker('GES-A1B2C3D4E5F6A1B2C3D4E5FG')).toBe('GES-A1B2C3D4E5F6A1B2C3D4E5FG')
    expect(isGroupamaFund('UNLISTED-0A1B2C3D4E5F6071')).toBe(false)
  })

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
