import type { ProviderMessagesByLocale, RuntimeCatalog } from '@astryxdesign/core/i18n'
import frFR from '@astryxdesign/core/locales/fr-FR.generated.js'
import { resolveLocale } from './locales'

/**
 * Astryx's own strings (a dialog's close button, the menu toggle, pagination), keyed by the
 * locale's `intlLocale`, which is also the tag Astryx's catalogs use. French ships in the entry
 * chunk, like Picsou's French. German and Spanish load together with Picsou's bundle for that
 * language (`lazyLocaleBackend` in index.ts), so a switch never shows Picsou's strings in one
 * language and Astryx's in another. English is built into Astryx: `en-US` falls back to it.
 */
const catalogs: ProviderMessagesByLocale = { 'fr-FR': frFR }

const lazyCatalogs: Record<string, () => Promise<{ default: RuntimeCatalog }>> = {
  'de-DE': () => import('@astryxdesign/core/locales/de-DE.generated.js'),
  'es-ES': () => import('@astryxdesign/core/locales/es-ES.generated.js'),
}

/** Loads Astryx's catalog for an i18next language; resolves at once when none is needed. */
export async function loadAstryxCatalog(language: string): Promise<void> {
  const tag = resolveLocale(language).intlLocale
  const load = lazyCatalogs[tag]
  if (!load || catalogs[tag]) return
  catalogs[tag] = (await load()).default
}

/**
 * The Astryx locale and catalogs for the language Picsou renders. A language whose Astryx catalog
 * failed to load falls back to Astryx's English, not to a key: Astryx never shows raw keys.
 */
export function astryxLocale(language: string | undefined): { locale: string; messages: ProviderMessagesByLocale } {
  // A copy: the provider sees a new catalog map when a language's catalog arrived.
  return { locale: resolveLocale(language).intlLocale, messages: { ...catalogs } }
}
