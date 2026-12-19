import { describe, expect, it } from 'vitest'
import de from './locales/de.json'
import en from './locales/en.json'
import es from './locales/es.json'
import fr from './locales/fr.json'

// An envelope's status line is the figure the budget tab is read for, so it must not fall back
// to English wording in another language. The same goes for the lines that place it in the month.
describe('envelope status copy', () => {
  it.each(Object.entries({ fr, de, es }))('%s translates the status, amounts and month lines', (_lang, locale) => {
    const lines = {
      left: ['{{amount}}'],
      over: ['{{amount}}'],
      spentOfLimit: ['{{spent}}', '{{limit}}'],
      summary: ['{{spent}}', '{{limit}}'],
      daysLeft_other: ['{{count}}', '{{date}}'],
    } as const
    for (const [key, placeholders] of Object.entries(lines) as [keyof typeof lines, readonly string[]][]) {
      const text = locale.budget.envelope[key]
      expect(text).not.toBe(en.budget.envelope[key])
      for (const placeholder of placeholders) expect(text).toContain(placeholder)
    }
  })
})
