import { describe, expect, it } from 'vitest'
import { ADD_ACCOUNT_SOURCES } from '@/features/sync/connector-catalog'
import de from './locales/de.json'
import en from './locales/en.json'
import es from './locales/es.json'
import fr from './locales/fr.json'

// Every source the add-account modal lists shows a one-line description; a key missing from a
// locale renders as the raw key (`addAccount.desc.corum`), which is how CORUM and Sofidy shipped.
const descKeys = ADD_ACCOUNT_SOURCES.map((source) => {
  const match = /^addAccount\.desc\.([\w-]+)$/.exec(source.descKey)
  return match ? match[1] : source.descKey
})

describe('add-account descriptions', () => {
  it('finds the descriptions the modal lists', () => {
    expect(descKeys).toContain('corum')
  })

  it.each(Object.entries({ fr, en, de, es }))('%s describes every listed source', (_lang, locale) => {
    const descriptions = locale.addAccount.desc as Record<string, string | undefined>
    const missing = descKeys.filter((key) => !descriptions[key]?.trim())
    expect(missing).toEqual([])
  })
})
