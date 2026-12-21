import { describe, expect, it } from 'vitest'
import { widthTier } from './use-width-tier'

describe('widthTier', () => {
  it('reads an unmeasured box as wide, the table it always was', () => {
    expect(widthTier(0)).toBe('wide')
  })

  it('puts a phone, a laptop beside the sidebar and a wide screen each in its tier', () => {
    expect(widthTier(303)).toBe('narrow')
    expect(widthTier(575)).toBe('narrow')
    expect(widthTier(576)).toBe('medium')
    expect(widthTier(660)).toBe('medium')
    expect(widthTier(831)).toBe('medium')
    expect(widthTier(832)).toBe('wide')
  })
})
