import { describe, expect, it } from 'vitest'
import de from './locales/de.json'
import en from './locales/en.json'
import es from './locales/es.json'
import fr from './locales/fr.json'

// A scheduled import can use a saved session, but cannot approve the next login.
describe('scheduled session guidance', () => {
  it.each([
    ['fr', fr, /horaires prévus/i, /reconnectez-vous/i],
    ['en', en, /schedul/i, /sign in again/i],
    ['de', de, /geplanten Zeiten/i, /erneut an/i],
    ['es', es, /horas programadas/i, /vuelve a iniciar sesión/i],
  ] as const)('%s explains the schedule and how to resume after expiry', (_, locale, schedule, reconnect) => {
    for (const { scope } of [
      locale.sync.lbp,
      locale.sync.sofidy,
      locale.sync.caisseEpargne,
      locale.sync.banquePopulaire,
      locale.sync.degiro,
      locale.sync.groupamaEs,
    ]) {
      expect(scope).toMatch(schedule)
      expect(scope).toMatch(reconnect)
    }
  })
})
