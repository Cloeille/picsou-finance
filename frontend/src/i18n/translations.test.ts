import i18next from 'i18next'
import { describe, expect, it } from 'vitest'
import de from './locales/de.json'
import en from './locales/en.json'
import es from './locales/es.json'
import fr from './locales/fr.json'

const resources = { fr, en, de, es }

function flatten(tree: object, prefix = ''): Record<string, unknown> {
  return Object.entries(tree).reduce<Record<string, unknown>>((flat, [key, value]) => {
    if (value && typeof value === 'object') return { ...flat, ...flatten(value, `${prefix}${key}.`) }
    return { ...flat, [`${prefix}${key}`]: value }
  }, {})
}

async function translatorFor(lng: keyof typeof resources) {
  const instance = i18next.createInstance()
  await instance.init({ lng, resources: { [lng]: { translation: resources[lng] } } })
  return instance.t
}

describe('translations', () => {
  // French puts a space before ? ! : ; and inside « », and that space must not break: a lone
  // « ? » or « : » at the start of a line reads as a typo (the 375 px consent title showed one).
  it('fr never lets its punctuation start a line', () => {
    const offenders = Object.entries(flatten(fr)).filter(
      ([, value]) => typeof value === 'string' && /( [?!:;»]|« )/.test(value),
    )
    expect(offenders.map(([key]) => key)).toEqual([])
  })

  it.each([
    ['fr', '1 autre objectif', '2 autres objectifs'],
    ['en', '1 other goal', '2 other goals'],
    ['de', '1 weiteres Ziel', '2 weitere Ziele'],
    ['es', '1 objetivo más', '2 objetivos más'],
  ] as const)('%s pluralizes the remaining goals count', async (lng, one, other) => {
    const t = await translatorFor(lng)
    expect(t('dashboard.otherGoals', { count: 1 })).toBe(one)
    expect(t('dashboard.otherGoals', { count: 2 })).toBe(other)
  })

  it.each([
    ['fr', '2 comptes sélectionnés'],
    ['en', '2 accounts selected'],
    ['de', '2 Konten ausgewählt'],
    ['es', '2 cuentas seleccionadas'],
  ] as const)('%s pluralizes the export selection count', async (lng, two) => {
    const t = await translatorFor(lng)
    expect(t('accounts.export.selected', { count: 2 })).toBe(two)
  })

  it.each([
    ['fr', '1 contrat non importé, détail ci-dessous.', '3 contrats non importés, détail ci-dessous.'],
    ['en', '1 contract not imported, details below.', '3 contracts not imported, details below.'],
    ['de', '1 Vertrag nicht importiert, Details unten.', '3 Verträge nicht importiert, Details unten.'],
    ['es', '1 contrato no importado, detalle abajo.', '3 contratos no importados, detalle abajo.'],
  ] as const)('%s pluralizes the BPCE contracts not imported', async (lng, one, other) => {
    const t = await translatorFor(lng)
    expect(t('sync.bpceContracts.notImported', { count: 1 })).toBe(one)
    expect(t('sync.bpceContracts.notImported', { count: 3 })).toBe(other)
  })

  it.each(['fr', 'en', 'de', 'es'] as const)(
    '%s gives every plural key an explicit _one form, never the bare key',
    (lng) => {
      const keys = Object.keys(flatten(resources[lng]))
      const bare = keys.filter((key) => key.endsWith('_other')).map((key) => key.slice(0, -'_other'.length))
      expect(bare.filter((base) => !keys.includes(`${base}_one`))).toEqual([])
      expect(bare.filter((base) => keys.includes(base))).toEqual([])
    },
  )

  it.each([
    ['fr', 'accounts.importSuccess', '1000000 transactions importées'],
    ['es', 'pockets.subAccountsCount', '1000000 subcuentas'],
  ] as const)('%s pluralizes a count in the many category', async (lng, key, text) => {
    const t = await translatorFor(lng)
    expect(t(key, { count: 1_000_000 })).toBe(text)
  })

  it('picks the setup integrations hint from the count', async () => {
    const t = await translatorFor('fr')
    expect(t('setup.integrations.hint.some', { count: 1 })).toBe(
      '1 intégration sélectionnée. Nous allons vous guider pour sa configuration.',
    )
    expect(t('setup.integrations.hint.some', { count: 2 })).toBe(
      "2 intégrations sélectionnées. Nous allons vous guider pour chacune d'elles.",
    )
  })

  it('puts a no-break space before the colon of a French label only', async () => {
    const label = 'Objectif mensuel'
    expect((await translatorFor('fr'))('common.labelColon', { label })).toBe('Objectif mensuel\u00a0:')
    expect((await translatorFor('en'))('common.labelColon', { label })).toBe('Objectif mensuel:')
  })

  it.each([
    ['de', 'Automatisch bestätigt · 95 % Sicherheit', 'KI: Lebensmittel · 80 %', 'Jahreszins (%)', 'Quellensteuer (%)'],
    ['es', 'Confirmado automáticamente · 95 % de confianza', 'IA: Lebensmittel · 80 %', 'Tipo anual (%)', 'Retención fiscal (%)'],
  ] as const)('%s no longer shows the English subscription, AI and savings labels', async (lng, auto, ai, rate, tax) => {
    const t = await translatorFor(lng)
    expect(t('budget.recurring.autoConfirmedConfident', { percent: '95 %' })).toBe(auto)
    // The same badge without a confidence figure.
    expect(auto.startsWith(t('budget.recurring.activity.autoConfirmed'))).toBe(true)
    expect(t('budget.categorize.aiSuggested', { name: 'Lebensmittel', confidence: '80 %' })).toBe(ai)
    expect(t('savings.annualRate')).toBe(rate)
    expect(t('savings.taxRate')).toBe(tax)
  })

  it('addresses the French member as "vous" and names crypto platforms one way', async () => {
    const t = await translatorFor('fr')
    expect(t('budget.settings.aiHint')).toMatch(/^Laissez un modèle /)
    expect(t('setup.integrations.cards.crypto.title')).toBe(t('sync.exchanges.title'))
  })
})
