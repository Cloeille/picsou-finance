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
  version: '1.3.17',
  date: '2026-12-25',
  summary: {
    fr: 'Picsou fête Noël : de la neige et deux cadeaux à ouvrir sur l’accueil, un sapin dans le menu. L’application s’ouvre aussi plus vite.',
    en: 'Picsou celebrates Christmas: snow and two presents to open on the home page, and a tree in the menu. The app also opens faster.',
    de: 'Picsou feiert Weihnachten: Schnee und zwei Geschenke zum Öffnen auf der Startseite, ein Tannenbaum im Menü. Außerdem öffnet sich die App schneller.',
    es: 'Picsou celebra la Navidad: nieve y dos regalos para abrir en la página de inicio, y un árbol en el menú. Además, la aplicación se abre más rápido.',
  },
  highlights: {
    fr: [
      'Pour arrêter la neige, cliquez sur le flocon en haut de l’accueil. Pour retirer tout le décor, désactivez « Mode Noël » dans Paramètres > Apparence.',
      'Un compte manuel garde le solde saisi à sa création quand vous y ajoutez une transaction. Si le vôtre avait été remplacé, saisissez-le de nouveau.',
      'Un montant dans une autre devise n’est plus compté comme des euros dans le budget, les paiements récurrents et les courbes. Enable Banking importe aussi les transactions des comptes qui ne sont pas en euros.',
      'Un salaire, une facture ou un prêt dont la référence change chaque mois est reconnu comme récurrent, et une série que vous modifiez garde votre montant et votre date.',
      'Les catégories que vous choisissez restent en place après une synchronisation Finary ou Fortuneo.',
    ],
    en: [
      'To stop the snow, click the snowflake at the top of the home page. To remove all the decorations, turn off “Christmas mode” in Settings > Appearance.',
      'A manual account keeps the balance you typed when you added it once you enter a transaction. If yours had been replaced, type it again.',
      'An amount in another currency no longer counts as euros in the budget, the recurring payments and the curves. Enable Banking also imports the transactions of accounts that are not in euros.',
      'A salary, a bill or a loan whose reference changes every month is recognised as recurring, and a series you edit keeps your amount and your date.',
      'The categories you choose stay in place after a Finary or Fortuneo sync.',
    ],
    de: [
      'Um den Schnee anzuhalten, klicke auf die Schneeflocke oben auf der Startseite. Um die ganze Dekoration zu entfernen, schalte „Weihnachtsmodus“ unter Einstellungen > Darstellung aus.',
      'Ein manuelles Konto behält den beim Anlegen eingegebenen Saldo, wenn du eine Buchung hinzufügst. Wurde deiner ersetzt, gib ihn erneut ein.',
      'Ein Betrag in einer anderen Währung zählt im Budget, bei wiederkehrenden Zahlungen und in den Kurven nicht mehr als Euro. Enable Banking importiert auch die Buchungen von Konten, die nicht in Euro geführt werden.',
      'Ein Gehalt, eine Rechnung oder ein Darlehen, dessen Referenz sich jeden Monat ändert, wird als wiederkehrend erkannt, und eine Serie, die du änderst, behält deinen Betrag und dein Datum.',
      'Die von dir gewählten Kategorien bleiben nach einer Synchronisierung mit Finary oder Fortuneo erhalten.',
    ],
    es: [
      'Para detener la nieve, haz clic en el copo de la parte superior de la página de inicio. Para quitar toda la decoración, desactiva «Modo Navidad» en Ajustes > Apariencia.',
      'Una cuenta manual conserva el saldo que escribiste al crearla cuando le añades una transacción. Si el tuyo se había sustituido, escríbelo de nuevo.',
      'Un importe en otra divisa ya no cuenta como euros en el presupuesto, los pagos recurrentes y las curvas. Enable Banking también importa las transacciones de las cuentas que no están en euros.',
      'Una nómina, una factura o un préstamo cuya referencia cambia cada mes se reconoce como recurrente, y una serie que modificas conserva tu importe y tu fecha.',
      'Las categorías que eliges se mantienen después de una sincronización con Finary o Fortuneo.',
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
