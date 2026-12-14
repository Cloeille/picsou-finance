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
  version: '1.3.12',
  date: '2026-12-14',
  summary: {
    fr: 'La synchronisation conserve mieux les sessions bancaires. Vous pouvez aussi connecter La Première Brique et modifier vos paiements récurrents dans Budget.',
    en: 'Picsou keeps more bank sessions available after failed imports. You can also connect La Première Brique and edit recurring payments in Budget.',
    de: 'Picsou behält Banksitzungen nach fehlgeschlagenen Importen häufiger bei. Sie können La Première Brique verbinden und wiederkehrende Zahlungen im Budget bearbeiten.',
    es: 'Picsou conserva más sesiones bancarias tras un fallo de importación. También puedes conectar La Première Brique y editar pagos recurrentes en Presupuesto.',
  },
  highlights: {
    fr: [
      'En cas d’échec, la page Synchronisation affiche le dernier import réussi, la cause et l’action à effectuer. Le code technique reste accessible.',
      'Les imports programmés incluent Caisse d’Épargne, Banque Populaire, DEGIRO et Sofidy. Picsou réutilise la session tant que l’établissement l’accepte. Une nouvelle validation peut rester nécessaire.',
      'La Première Brique importe les prêts en cours, les souscriptions et le portefeuille sur Docker et Kubernetes. Fortuneo retrouve les PEA accessibles depuis la page du portefeuille en temps réel.',
      'Dans Budget, ouvrez le menu d’un paiement récurrent pour modifier son montant, sa fréquence ou sa prochaine échéance. Sur mobile, les champs de date et de catégorie restent côte à côte sans se chevaucher.',
      'Le tableau de bord et Budget s’ouvrent plus vite. Les codes de récupération restent affichés jusqu’à ce que vous confirmiez leur sauvegarde.',
    ],
    en: [
      'If a sync fails, the Sync page shows the last successful import, the cause and what to do next. You can reveal the technical code for troubleshooting.',
      'Scheduled imports now include Caisse d’Épargne, Banque Populaire, DEGIRO and Sofidy. Picsou reuses the saved session while the provider accepts it. The provider may still ask you to sign in again.',
      'On Docker and Kubernetes, La Première Brique imports outstanding loans, subscriptions and the wallet. Fortuneo recognises PEA accounts linked from the real-time portfolio page.',
      'Use a recurring payment’s menu in Budget to edit its amount, frequency or next due date. On phones, the date and category fields no longer overlap.',
      'The dashboard and Budget open faster. Recovery codes stay visible until you confirm you saved them.',
    ],
    de: [
      'Bei einem Fehler zeigt die Synchronisierung den letzten erfolgreichen Import, die Ursache und den nächsten Schritt an. Den technischen Fehlercode können Sie einblenden.',
      'Die geplanten Importe umfassen jetzt Caisse d’Épargne, Banque Populaire, DEGIRO und Sofidy. Picsou nutzt die gespeicherte Sitzung, solange der Anbieter sie akzeptiert. Eine erneute Anmeldung kann nötig sein.',
      'Unter Docker und Kubernetes importiert La Première Brique laufende Kredite, Zeichnungen und das Guthaben. Fortuneo erkennt PEA-Konten über die Echtzeitansicht des Portfolios.',
      'Im Menü einer wiederkehrenden Zahlung können Sie Betrag, Intervall oder nächste Fälligkeit ändern. Auf dem Smartphone überlappen sich die Felder für Datum und Kategorie nicht mehr.',
      'Dashboard und Budget öffnen sich schneller. Wiederherstellungscodes bleiben sichtbar, bis Sie bestätigen, dass Sie sie gespeichert haben.',
    ],
    es: [
      'Si la sincronización falla, verás la última importación correcta, el motivo del error y cómo resolverlo. Puedes consultar el código técnico cuando lo necesites.',
      'Las importaciones programadas incluyen ahora Caisse d’Épargne, Banque Populaire, DEGIRO y Sofidy. Picsou reutiliza la sesión mientras la entidad la acepte. Es posible que debas volver a iniciar sesión.',
      'En Docker y Kubernetes, La Première Brique importa los préstamos pendientes, las suscripciones y el saldo del monedero. Fortuneo reconoce las cuentas PEA desde la página de cartera en tiempo real.',
      'En el menú de un pago recurrente puedes cambiar el importe, la frecuencia o el próximo vencimiento. En el móvil, los campos de fecha y categoría ya no se superponen.',
      'El panel y Presupuesto se abren más rápido. Los códigos de recuperación siguen visibles hasta que confirmas que los has guardado.',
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
