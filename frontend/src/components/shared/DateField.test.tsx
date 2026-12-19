import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, render } from '@testing-library/react'
import { DateField } from './DateField'

const state = vi.hoisted(() => ({ language: 'fr', props: null as Record<string, unknown> | null }))

vi.mock('react-i18next', () => ({ useTranslation: () => ({ i18n: { language: state.language } }) }))
// What the field hands Astryx is the point here, not how Astryx draws its calendar.
vi.mock('@astryxdesign/core/DateInput', () => ({
  DateInput: (props: Record<string, unknown>) => {
    state.props = props
    return null
  },
}))

afterEach(cleanup)

describe('DateField', () => {
  it.each([
    ['fr', 1],
    ['de', 1],
    ['es', 1],
    ['en', 0],
  ])('starts the calendar week as %s readers expect', (language, weekStartsOn) => {
    state.language = language
    render(<DateField label="Date" value={undefined} onChange={() => {}} />)
    expect(state.props).toMatchObject({ label: 'Date', weekStartsOn })
  })

  it('leaves the last word to a form that sets the first day itself', () => {
    state.language = 'fr'
    render(<DateField label="Date" value={undefined} onChange={() => {}} weekStartsOn="sun" />)
    expect(state.props?.weekStartsOn).toBe('sun')
  })
})
