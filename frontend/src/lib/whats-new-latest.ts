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
  version: '1.3.16',
  date: '2026-12-23',
  summary: {
    fr: 'Un bien immobilier et son prêt comptent dans votre patrimoine dès la date d’achat. Avec Docker, BoursoBank, CIC, Crédit Mutuel, DEGIRO et Natixis Interépargne n’ont plus besoin d’un conteneur à part.',
    en: 'A property and its loan count in your net worth from the day you bought it. With Docker, BoursoBank, CIC, Crédit Mutuel, DEGIRO and Natixis Interépargne no longer need a container of their own.',
    de: 'Eine Immobilie und ihr Darlehen zählen ab dem Kaufdatum zu deinem Vermögen. Mit Docker brauchen BoursoBank, CIC, Crédit Mutuel, DEGIRO und Natixis Interépargne keinen eigenen Container mehr.',
    es: 'Un inmueble y su préstamo cuentan en tu patrimonio desde la fecha de compra. Con Docker, BoursoBank, CIC, Crédit Mutuel, DEGIRO y Natixis Interépargne ya no necesitan un contenedor propio.',
  },
  highlights: {
    fr: [
      'Sur une installation Docker, Revolut s’ouvre dans un vrai navigateur affiché dans Picsou. Vous vous y connectez vous-même, et Picsou n’enregistre plus votre numéro ni votre code.',
      'American Express peut se reconnecter tout seul quand la session expire : cochez « Reconnexion automatique » dans son panneau (installations Docker).',
      'L’historique d’un PEA ou d’un compte-titres Fortuneo remonte jusqu’à sa première opération, et ses achats et ventes ne comptent plus dans le budget.',
      'Une page laissée ouverte met ses montants à jour dès que vous y revenez.',
      'Si vous utilisez Docker, les notes de version donnent la commande qui retire les conteneurs devenus inutiles.',
    ],
    en: [
      'On a Docker install, Revolut opens in a real browser shown inside Picsou. You sign in there yourself, and Picsou no longer stores your phone number or passcode.',
      'American Express can sign in again by itself when the session expires: tick “Automatic reconnection” in its panel (Docker installs).',
      'The history of a Fortuneo PEA or securities account goes back to its first operation, and its purchases and sales no longer count in the budget.',
      'A page you left open updates its amounts as soon as you come back to it.',
      'If you use Docker, the release notes give the command that removes the containers you no longer need.',
    ],
    de: [
      'Bei einer Docker-Installation öffnet sich Revolut in einem echten Browser, der in Picsou angezeigt wird. Du meldest dich dort selbst an, und Picsou speichert weder deine Telefonnummer noch deinen Code.',
      'American Express kann sich nach Ablauf der Sitzung von selbst neu anmelden: Aktiviere „Automatische Wiederverbindung“ in seinem Bereich (Docker-Installationen).',
      'Der Verlauf eines PEA oder Wertpapierkontos bei Fortuneo reicht bis zur ersten Buchung zurück, und seine Käufe und Verkäufe zählen nicht mehr im Budget.',
      'Eine offen gelassene Seite aktualisiert ihre Beträge, sobald du zu ihr zurückkehrst.',
      'Wenn du Docker nutzt, nennen die Versionshinweise den Befehl, der die nicht mehr benötigten Container entfernt.',
    ],
    es: [
      'En una instalación con Docker, Revolut se abre en un navegador real que se muestra en Picsou. Inicias sesión tú mismo y Picsou ya no guarda tu número ni tu código.',
      'American Express puede volver a conectarse solo cuando caduca la sesión: marca «Reconexión automática» en su panel (instalaciones con Docker).',
      'El historial de un PEA o de una cuenta de valores de Fortuneo se remonta a su primera operación, y sus compras y ventas ya no cuentan en el presupuesto.',
      'Una página que dejaste abierta actualiza sus importes en cuanto vuelves a ella.',
      'Si usas Docker, las notas de la versión dan el comando que elimina los contenedores que ya no necesitas.',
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
