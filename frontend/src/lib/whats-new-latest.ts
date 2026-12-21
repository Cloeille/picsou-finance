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
  version: '1.3.15',
  date: '2026-12-20',
  summary: {
    fr: 'Le compte La Première Brique liste vos prêts, leurs échéances et ce qu’ils vous remboursent chaque mois. Le thème sombre passe au gris, et les pages donnent un chiffre par ligne.',
    en: 'Your La Première Brique account lists your loans, their instalments and what they pay you back each month. The dark theme turns grey, and pages show one figure a line.',
    de: 'Dein La-Première-Brique-Konto listet deine Darlehen, ihre Raten und was sie dir jeden Monat zurückzahlen. Das dunkle Design wird grau, und die Seiten zeigen eine Zahl pro Zeile.',
    es: 'Tu cuenta de La Première Brique muestra tus préstamos, sus cuotas y lo que te devuelven cada mes. El tema oscuro pasa a gris y las páginas muestran una cifra por línea.',
  },
  highlights: {
    fr: [
      'Chaque prêt s’ouvre sur sa fiche : ses conditions, le capital restant dû au fil du temps et tout son échéancier. Les prêts remboursés passent dans « Prêts terminés » avec ce qu’ils vous ont rapporté.',
      'La liste des comptes indique de nouveau quand chaque compte connecté s’est synchronisé, et le signale en avertissement après deux jours sans synchronisation.',
      'Quand « Masquer les montants » est actif, les formulaires de modification masquent aussi les montants enregistrés, jusqu’à ce que l’œil à côté du champ les affiche.',
      'Un mot de passe Finary refusé ne bloque plus l’onglet Finary : Picsou le vérifie auprès de Finary avant de l’enregistrer.',
    ],
    en: [
      'Each loan opens on its own sheet: its terms, the capital still owed over time and its whole schedule. Repaid loans move to “Finished loans” with what they made you.',
      'The accounts list says again when each connected account last synced, and turns it into a warning after two days without a sync.',
      'With “Hide amounts” on, edit forms hide the stored amounts too, until the eye beside the field shows them.',
      'A Finary password Finary refuses no longer locks the Finary tab: Picsou checks it with Finary before saving it.',
    ],
    de: [
      'Jedes Darlehen öffnet sich mit eigenem Blatt: seine Bedingungen, das noch geschuldete Kapital im Zeitverlauf und sein ganzer Tilgungsplan. Zurückgezahlte Darlehen wandern zu „Beendete Darlehen“, mit dem, was sie dir eingebracht haben.',
      'Die Kontenliste zeigt wieder, wann jedes verbundene Konto zuletzt synchronisiert wurde, und warnt nach zwei Tagen ohne Synchronisierung.',
      'Ist „Beträge ausblenden“ aktiv, verbergen auch die Bearbeitungsformulare die gespeicherten Beträge, bis das Auge neben dem Feld sie anzeigt.',
      'Ein von Finary abgelehntes Passwort sperrt den Finary-Tab nicht mehr: Picsou prüft es bei Finary, bevor es gespeichert wird.',
    ],
    es: [
      'Cada préstamo se abre en su propia ficha: sus condiciones, el capital pendiente a lo largo del tiempo y todo su calendario. Los préstamos devueltos pasan a «Préstamos terminados» con lo que te han rendido.',
      'La lista de cuentas vuelve a indicar cuándo se sincronizó por última vez cada cuenta conectada, y lo marca como aviso tras dos días sin sincronizar.',
      'Con «Ocultar importes» activado, los formularios de edición también ocultan los importes guardados, hasta que el ojo junto al campo los muestra.',
      'Una contraseña de Finary rechazada ya no bloquea la pestaña de Finary: Picsou la comprueba con Finary antes de guardarla.',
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
