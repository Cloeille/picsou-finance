export type WhatsNewLocale = 'fr' | 'en' | 'de' | 'es'

export interface WhatsNewRelease {
  version: string
  date: string
  summary: Record<WhatsNewLocale, string>
  highlights: Record<WhatsNewLocale, string[]>
}

export const PICSOU_GITHUB_URL = 'https://github.com/Cloeille/picsou-finance'
export const PICSOU_RELEASES_URL = 'https://github.com/Cloeille/picsou-finance/releases'

/** GitHub page of one release; tags are bare versions such as `1.3.3`. */
export function releaseNotesUrl(version: string): string {
  return `${PICSOU_RELEASES_URL}/tag/${version}`
}

export const PICSOU_UPDATE_COMMAND = 'docker compose pull && docker compose up -d'

/**
 * Latest release highlights shown in the sidebar "Nouveautés" / "What's new" card.
 *
 * Keep only the current release here so the entry bundle stays small; when cutting a new
 * version, move the previous `LATEST_WHATS_NEW` entry to the top of `WHATS_NEW_ARCHIVE`
 * in `whats-new-archive.ts` and replace `LATEST_WHATS_NEW` with the new release.
 */
export const LATEST_WHATS_NEW: WhatsNewRelease = {
  version: '1.3.10',
  date: '2026-12-05',
  summary: {
    fr: 'Crédit Mutuel rejoint le connecteur CIC, Interactive Brokers importe l’historique des ordres et les liquidités, l’historique PEA/CTO suit les conversions et les titres non cotés, et plusieurs connecteurs bancaires sont réparés.',
    en: 'Crédit Mutuel joins the CIC connector, Interactive Brokers imports trade history and cash, PEA/CTO history follows conversions and unlisted lines, and several bank connectors are fixed.',
    de: 'Crédit Mutuel kommt zum CIC-Connector hinzu, Interactive Brokers importiert Orderhistorie und Barbestand, der PEA/CTO-Verlauf folgt Umwandlungen und nicht notierten Titeln, und mehrere Bank-Connectoren sind repariert.',
    es: 'Crédit Mutuel se suma al conector CIC, Interactive Brokers importa el historial de órdenes y el efectivo, el historial PEA/CTO sigue las conversiones y los títulos no cotizados, y se corrigen varios conectores bancarios.',
  },
  highlights: {
    fr: [
      'Crédit Mutuel : l’onglet CIC / Crédit Mutuel (livrets) permet de choisir la banque à la connexion, et le Livret Bleu est reconnu comme un Livret A.',
      'Interactive Brokers : avec les bonnes sections de la Flex Query, chaque synchronisation importe les achats et ventes depuis l’ouverture du compte et reconstruit son historique, compte les liquidités dans le solde, et un guide pas à pas explique la configuration.',
      'Historique PEA/CTO : une ligne convertie en une autre (prime de fidélité, échange) s’arrête le jour de la conversion, et les titres sans cours ne font plus sauter la courbe le jour de la synchronisation. Une ligne avec un ISIN n’est plus valorisée par un ticker qui pourrait désigner une autre cotation.',
      'Connecteurs : La Banque Postale lit à nouveau le LDDS écrit en toutes lettres, Natixis Interépargne synchronise les PER en gestion pilotée, Amundi et Bourse Direct fonctionnent derrière un proxy sortant, et un compte Enable Banking repassé en manuel garde son dernier solde.',
      'Automatisations et administration : un point d’entrée MCP permet à un raccourci iOS d’enregistrer chaque paiement par carte sur un compte manuel, une archive peut être importée dans PostgreSQL, et le défilement des longues listes est plus fluide.',
    ],
    en: [
      'Crédit Mutuel: the CIC / Crédit Mutuel (livrets) tab lets you pick the bank at login, and a Livret Bleu is read as a Livret A.',
      'Interactive Brokers: with the right Flex Query sections, each sync imports purchases and sales since the account opened and rebuilds its history, counts cash in the balance, and a step-by-step guide explains the setup.',
      'PEA/CTO history: a line converted into another one (loyalty bonus, exchange) ends on the conversion day, and lines without a market price no longer make the curve jump on the day of the sync. A line with an ISIN is no longer priced through a ticker that may be another listing.',
      'Connectors: La Banque Postale reads the fully spelled-out LDDS again, Natixis Interépargne syncs PER plans in managed allocation, Amundi and Bourse Direct work behind an outbound proxy, and an Enable Banking account switched to manual keeps its last balance.',
      'Automations & administration: an MCP endpoint lets an iOS Shortcut record each card payment on a manual account, an archive can be imported into PostgreSQL, and long lists scroll more smoothly.',
    ],
    de: [
      'Crédit Mutuel: Im Reiter CIC / Crédit Mutuel (livrets) wird die Bank bei der Anmeldung gewählt, und ein Livret Bleu wird als Livret A erkannt.',
      'Interactive Brokers: Mit den passenden Flex-Query-Abschnitten importiert jede Synchronisierung Käufe und Verkäufe seit Kontoeröffnung und baut den Verlauf neu auf, zählt den Barbestand zum Saldo, und eine Schritt-für-Schritt-Anleitung erklärt die Einrichtung.',
      'PEA/CTO-Verlauf: Eine in eine andere umgewandelte Position (Treuebonus, Umtausch) endet am Umwandlungstag, und Titel ohne Kurs lassen die Kurve am Tag der Synchronisierung nicht mehr springen. Eine Position mit ISIN wird nicht mehr über einen Ticker bewertet, der eine andere Notierung sein könnte.',
      'Connectoren: La Banque Postale liest das ausgeschriebene LDDS wieder, Natixis Interépargne synchronisiert PER in gelenkter Verwaltung, Amundi und Bourse Direct funktionieren hinter einem ausgehenden Proxy, und ein auf manuell umgestelltes Enable-Banking-Konto behält seinen letzten Saldo.',
      'Automatisierung & Verwaltung: Ein MCP-Endpunkt lässt einen iOS-Kurzbefehl jede Kartenzahlung auf einem manuellen Konto erfassen, ein Archiv lässt sich in PostgreSQL importieren, und lange Listen scrollen flüssiger.',
    ],
    es: [
      'Crédit Mutuel: la pestaña CIC / Crédit Mutuel (livrets) permite elegir el banco al conectarse, y el Livret Bleu se reconoce como un Livret A.',
      'Interactive Brokers: con las secciones adecuadas de la Flex Query, cada sincronización importa las compras y ventas desde la apertura de la cuenta y reconstruye su historial, cuenta el efectivo en el saldo, y una guía paso a paso explica la configuración.',
      'Historial PEA/CTO: una línea convertida en otra (prima de fidelidad, canje) termina el día de la conversión, y los títulos sin cotización ya no hacen saltar la curva el día de la sincronización. Una línea con ISIN ya no se valora mediante un ticker que podría ser otra cotización.',
      'Conectores: La Banque Postale vuelve a leer el LDDS escrito completo, Natixis Interépargne sincroniza los PER en gestión pilotada, Amundi y Bourse Direct funcionan tras un proxy de salida, y una cuenta Enable Banking pasada a manual conserva su último saldo.',
      'Automatizaciones y administración: un punto de entrada MCP permite que un atajo de iOS registre cada pago con tarjeta en una cuenta manual, se puede importar un archivo en PostgreSQL, y las listas largas se desplazan con más fluidez.',
    ],
  },
}

export function resolveWhatsNewLocale(language: string | undefined): WhatsNewLocale {
  const code = (language ?? 'en').toLowerCase().slice(0, 2)
  if (code === 'fr' || code === 'en' || code === 'de' || code === 'es') return code
  return 'en'
}

export function getLatestWhatsNew(): WhatsNewRelease {
  return LATEST_WHATS_NEW
}
