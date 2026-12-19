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
  version: '1.3.14',
  date: '2026-12-17',
  summary: {
    fr: 'Toutes les pages et les fenêtres de Picsou ont été redessinées. Chaque bouton dit ce qu’il fait, et sur téléphone vous passez d’une page à l’autre par des onglets nommés en bas de l’écran.',
    en: 'Every page and window of Picsou has been redrawn. Each button says what it does, and on a phone you move between pages with named tabs at the bottom of the screen.',
    de: 'Alle Seiten und Fenster von Picsou wurden neu gestaltet. Jede Schaltfläche sagt, was sie tut, und auf dem Handy wechselst du die Seiten über benannte Tabs am unteren Bildschirmrand.',
    es: 'Todas las páginas y ventanas de Picsou se han rediseñado. Cada botón dice lo que hace y, en el móvil, cambias de página con pestañas con nombre en la parte inferior de la pantalla.',
  },
  highlights: {
    fr: [
      'L’accueil réunit votre patrimoine, son évolution sur la période choisie et sa courbe dans une seule carte. À côté, « À traiter » liste ce qui attend une décision : une banque à reconnecter, des opérations à classer, un paiement récurrent à confirmer.',
      'Dans Budget, une opération se classe en un geste, et un classement peut être annulé.',
      'Les opérations de votre portefeuille La Première Brique sont importées comme des transactions.',
    ],
    en: [
      'The home page puts your net worth, its change over the chosen period and its curve in one card. Beside it, “To do” lists what awaits a decision: a bank to reconnect, operations to categorize, a recurring payment to confirm.',
      'In Budget, an operation is categorized in one gesture, and a categorization can be undone.',
      'The operations of your La Première Brique wallet are imported as transactions.',
    ],
    de: [
      'Die Startseite zeigt dein Vermögen, seine Entwicklung im gewählten Zeitraum und seinen Verlauf in einer Karte. Daneben listet „Zu erledigen“ auf, was auf eine Entscheidung wartet: eine Bank, die neu verbunden werden muss, Umsätze zum Kategorisieren, eine wiederkehrende Zahlung zum Bestätigen.',
      'Im Budget kategorisierst du einen Umsatz mit einem Handgriff, und eine Kategorisierung lässt sich rückgängig machen.',
      'Die Umsätze deiner La-Première-Brique-Geldbörse werden als Transaktionen importiert.',
    ],
    es: [
      'El inicio reúne tu patrimonio, su evolución en el periodo elegido y su curva en una sola tarjeta. Al lado, «Pendiente» muestra lo que espera una decisión: un banco que reconectar, movimientos que clasificar, un pago recurrente que confirmar.',
      'En Presupuesto, un movimiento se clasifica con un solo gesto y una clasificación se puede deshacer.',
      'Los movimientos de tu monedero de La Première Brique se importan como transacciones.',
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
