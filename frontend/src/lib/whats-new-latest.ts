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
  version: '1.3.11',
  date: '2026-12-13',
  summary: {
    fr: 'Une archive chiffrée permet de changer d’installation, Kraken et l’assurance-vie Yomoni rejoignent les connecteurs, American Express se connecte par un Firefox piloté à distance, le budget ne compte plus en double les achats PayPal, par carte ou Trade Republic, et les gros historiques chargent plus vite.',
    en: 'An encrypted archive moves Picsou to another install, Kraken and Yomoni life insurance join the connectors, American Express logs in through a remotely driven Firefox, the budget no longer double-counts PayPal, card or Trade Republic purchases, and large histories load faster.',
    de: 'Ein verschlüsseltes Archiv zieht Picsou auf eine andere Installation um, Kraken und die Yomoni-Lebensversicherung kommen zu den Connectoren hinzu, American Express meldet sich über ein ferngesteuertes Firefox an, das Budget zählt PayPal-, Karten- und Trade-Republic-Käufe nicht mehr doppelt, und große Verläufe laden schneller.',
    es: 'Un archivo cifrado permite cambiar de instalación, Kraken y el seguro de vida Yomoni se suman a los conectores, American Express inicia sesión con un Firefox manejado a distancia, el presupuesto ya no cuenta dos veces las compras con PayPal, tarjeta o Trade Republic, y los historiales grandes cargan más rápido.',
  },
  highlights: {
    fr: [
      'Changer d’installation : un administrateur exporte une archive chiffrée depuis Paramètres > Sécurité, et le bouton « J’ai déjà des données Picsou » du premier écran la restaure, sur Docker comme sur Bureau.',
      'Connecteurs : Kraken avec une clé API en lecture seule (soldes spot et Earn), l’assurance-vie Yomoni Suravenir, American Express par un Firefox que vous pilotez à distance, et Interactive Brokers compte la trésorerie de chaque jour dans l’historique avec l’option « Breakout by Day » de la Flex Query.',
      'Budget : un achat PayPal ou par carte à débit immédiat ne compte plus deux fois, les achats et ventes Trade Republic ne sont plus des dépenses, une carte à débit différé Enable Banking affiche sa dernière échéance, et un mouvement que la banque renumérote ou redécrit n’est plus importé en double.',
      'Positions et graphiques : une ligne sans cours peut suivre celui d’un autre titre (« Suit le cours de »), les graphiques de valeur cadrent leur axe sur la période affichée, le P&L ne disparaît plus à cause d’un contrat sans prix de revient, et une action détenue sous son ISIN est classée.',
      'Plus rapide et plus clair : résumés du budget, historique du patrimoine, gros imports et recherche dans les transactions accélérés, interrupteur épargne et virements dans le diagramme des flux, et détection des paiements récurrents sur les lignes importées ou saisies.',
    ],
    en: [
      'Move to another install: an administrator exports an encrypted archive from Settings > Security, and the “I already use Picsou” button on the first screen restores it, on Docker and Desktop alike.',
      'Connectors: Kraken with a read-only API key (spot and Earn balances), Yomoni Suravenir life insurance, American Express through a Firefox you drive remotely, and Interactive Brokers counts each day’s cash in the history with the Flex Query’s “Breakout by Day” option.',
      'Budget: a PayPal purchase or an immediate-debit card payment no longer counts twice, Trade Republic buys and sales are no longer spending, an Enable Banking deferred-debit card shows its last statement, and a movement the bank renumbers or re-describes is no longer imported again.',
      'Holdings & charts: a line without a price of its own can follow another instrument (“Follows the price of”), value charts fit their axis to the range shown, P&L no longer disappears because of a contract without a cost basis, and a share held under its ISIN is classified.',
      'Faster and clearer: quicker budget summaries, net worth history, large imports and transaction search, a savings and transfers switch in the cash-flow diagram, and recurring payment detection on imported or manual rows.',
    ],
    de: [
      'Umzug auf eine andere Installation: Ein Administrator exportiert unter Einstellungen > Sicherheit ein verschlüsseltes Archiv, und die Schaltfläche „Ich nutze Picsou bereits“ auf dem ersten Bildschirm stellt es wieder her, unter Docker wie auf dem Desktop.',
      'Connectoren: Kraken mit einem schreibgeschützten API-Schlüssel (Spot- und Earn-Guthaben), die Yomoni-Suravenir-Lebensversicherung, American Express über ein Firefox, das Sie fernsteuern, und Interactive Brokers zählt mit der Flex-Query-Option „Breakout by Day“ den Barbestand jedes Tages im Verlauf.',
      'Budget: Ein PayPal-Kauf oder eine Zahlung mit Debitkarte zählt nicht mehr doppelt, Käufe und Verkäufe bei Trade Republic gelten nicht mehr als Ausgaben, eine Enable-Banking-Kreditkarte mit späterer Abbuchung zeigt ihre letzte Abrechnung, und eine Buchung, die die Bank neu nummeriert oder umbenennt, wird nicht erneut importiert.',
      'Positionen & Diagramme: Eine Position ohne eigenen Kurs kann dem Kurs eines anderen Wertpapiers folgen („Folgt dem Kurs von“), Wertdiagramme passen ihre Achse an den gezeigten Zeitraum an, die G&V verschwindet nicht mehr wegen eines Vertrags ohne Einstandswert, und eine unter ihrer ISIN gehaltene Aktie wird eingeordnet.',
      'Schneller und klarer: Budgetübersichten, Vermögensverlauf, große Importe und die Transaktionssuche sind schneller, ein Schalter für Sparen und Überweisungen im Geldflussdiagramm, und wiederkehrende Zahlungen werden auch bei importierten oder manuellen Buchungen erkannt.',
    ],
    es: [
      'Cambiar de instalación: un administrador exporta un archivo cifrado desde Ajustes > Seguridad, y el botón «Ya uso Picsou» de la primera pantalla lo restaura, en Docker y en Escritorio.',
      'Conectores: Kraken con una clave API de solo lectura (saldos spot y Earn), el seguro de vida Yomoni Suravenir, American Express con un Firefox que maneja a distancia, e Interactive Brokers cuenta el efectivo de cada día en el historial con la opción «Breakout by Day» de la Flex Query.',
      'Presupuesto: una compra con PayPal o un pago con tarjeta de débito inmediato ya no cuenta dos veces, las compras y ventas de Trade Republic ya no son gastos, una tarjeta de débito diferido de Enable Banking muestra su último extracto, y un movimiento que el banco renumera o describe de otra forma ya no se importa de nuevo.',
      'Posiciones y gráficos: una línea sin cotización propia puede seguir la de otro título («Sigue la cotización de»), los gráficos de valor ajustan su eje al periodo mostrado, el P&L ya no desaparece por un contrato sin precio de compra, y una acción mantenida con su ISIN queda clasificada.',
      'Más rápido y más claro: resúmenes del presupuesto, historial del patrimonio, importaciones grandes y búsqueda de transacciones más rápidos, un interruptor de ahorro y transferencias en el diagrama de flujos, y detección de pagos recurrentes en líneas importadas o manuales.',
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
