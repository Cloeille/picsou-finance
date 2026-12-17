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
  version: '1.3.13',
  date: '2026-12-15',
  summary: {
    fr: 'Dans les paramètres de la version web, choisissez « Installer Picsou » pour ouvrir Picsou depuis votre écran d’accueil ou le menu Démarrer.',
    en: 'Choose “Install Picsou” in the web app’s settings to launch Picsou from your home screen or Start menu.',
    de: 'Wähle in den Einstellungen der Web-App „Picsou installieren“, um Picsou vom Home-Bildschirm oder über das Startmenü zu öffnen.',
    es: 'Elige «Instalar Picsou» en los ajustes de la versión web para abrir Picsou desde la pantalla de inicio o el menú Inicio.',
  },
  highlights: {
    fr: [
      'Sur iPhone ou iPad, le guide vous montre comment ajouter Picsou à l’écran d’accueil depuis le menu Partager de Safari.',
      'Sous Windows, confirmez l’installation dans Edge ou Chrome. Si le navigateur ne propose pas l’installation directement, Picsou vous indique où la trouver.',
    ],
    en: [
      'On iPhone or iPad, the guide shows you how to add Picsou to your home screen from Safari’s Share menu.',
      'On Windows, confirm the installation in Edge or Chrome. If the browser doesn’t show a prompt, Picsou shows you where to find the install option.',
    ],
    de: [
      'Auf dem iPhone oder iPad zeigt dir die Anleitung, wie du Picsou über das Teilen-Menü in Safari zum Home-Bildschirm hinzufügst.',
      'Unter Windows bestätigst du die Installation in Edge oder Chrome. Falls der Browser keinen Dialog öffnet, zeigt dir Picsou, wo du die Installationsoption findest.',
    ],
    es: [
      'En el iPhone o el iPad, la guía te explica cómo añadir Picsou a la pantalla de inicio desde el menú Compartir de Safari.',
      'En Windows, confirma la instalación en Edge o Chrome. Si el navegador no muestra el aviso, Picsou te indica dónde encontrar la opción de instalación.',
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
