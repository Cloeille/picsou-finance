import { describe, expect, it } from 'vitest'
import { readableTimeZone } from './time-zone'

describe('readableTimeZone', () => {
  it('names the city and the zone a person knows, not the IANA id', () => {
    const paris = readableTimeZone('Europe/Paris', 'fr-FR')
    expect(paris.city).toBe('Paris')
    expect(paris.zone).not.toContain('/')
    expect(readableTimeZone('America/New_York', 'en-US').city).toBe('New York')
  })

  it('keeps the short name of a zone without a city', () => {
    expect(readableTimeZone('UTC', 'fr-FR')).toEqual({ city: null, zone: 'UTC' })
    expect(readableTimeZone('Etc/GMT+2', 'en-US').city).toBeNull()
  })

  it('shows an id the browser does not know as it came', () => {
    expect(readableTimeZone('Mars/Olympus_Mons', 'fr-FR')).toEqual({ city: 'Olympus Mons', zone: 'Mars/Olympus_Mons' })
  })
})
