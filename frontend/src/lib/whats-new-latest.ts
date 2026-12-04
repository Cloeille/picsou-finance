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
  version: '1.3.9',
  date: '2026-12-04',
  summary: {
    fr: 'Démarrage et navigation nettement plus rapides sur le tableau de bord, les objectifs, l’analyse et l’historique, sécurité renforcée sur OAuth2, MCP et Enable Banking, calculs multi-devises et comptes masqués corrigés, et ergonomie affinée sur les graphiques et formulaires.',
    en: 'Noticeably faster startup and navigation across the dashboard, goals, analysis, and history, stronger OAuth2, MCP, and Enable Banking security, accurate multi-currency and hidden-account calculations, and cleaner charts, modals, and forms.',
    de: 'Spürbar schnellerer Start und flüssigere Navigation in Übersicht, Zielen, Analyse und Verlauf, gestärkte Sicherheit bei OAuth2, MCP und Enable Banking, präzise Fremdwährungs- und Ausblendungsberechnungen sowie feinere Diagramme und Formulare.',
    es: 'Arranque y navegación mucho más rápidos en el panel, los objetivos, el análisis y el historial, mayor seguridad en OAuth2, MCP y Enable Banking, cálculos precisos en divisas y cuentas ocultas, y gráficos y formularios más cuidados.',
  },
  highlights: {
    fr: [
      'Performances de bout en bout : démarrage Web et Bureau accéléré, changement de période instantané sur le tableau de bord, chargement regroupé des positions, objectifs, analyse, historique et performances, compression HTTP allégée et préchargement des pages.',
      'Sécurité renforcée : révocation immédiate des jetons OAuth2 et MCP lors de la déconnexion d’une application ou d’une réutilisation de code, vérification du propriétaire sur le retour Enable Banking, effacement automatique de la clé lors d’un changement d’origine du fournisseur de catégorisation et isolation des journaux administrateur.',
      'Calculs et base de données : conversion en euros des emprunts immobiliers en devise étrangère, exclusion stricte des comptes masqués dans la diversification et les dividendes, projections sans débordement, import CSV durci et prise en charge des identifiants d’actifs longs sous PostgreSQL.',
      'Graphiques, confidentialité et cache : plages 7J et YTD exactes sur la fiche d’une position, suppression de l’onglet 24H vide sur les graphiques journaliers, rafraîchissement complet du cache après synchronisation ou catégorisation, et masquage des parts SCPI et points Amex en mode discret.',
      'Interface et mobile : bannière d’erreur Enable Banking lisible sur petit écran, dialogue de création de clé d’accès simplifié sans codes techniques, vue Blocs des ETF en cartes lisibles, calendrier des objectifs unifié et erreurs de formulaires affichées clairement.',
    ],
    en: [
      'End-to-end performance: faster Web and Desktop startup, instant dashboard range switching, batched loading for holdings, goals, analysis, history, and performance, tuned HTTP compression, and route chunk preloading.',
      'Hardened security: immediate revocation of OAuth2 and MCP access tokens when an app is disconnected or a code is replayed, requisition ownership checks on Enable Banking callbacks, automatic API key clearing when the AI origin changes, and isolated admin diagnostic logs.',
      'Financial calculations & database: foreign-currency mortgages converted to EUR, hidden accounts excluded from diversification and upcoming dividends, overflow-safe projections, stricter CSV trade validation, and PostgreSQL support for long instrument tickers.',
      'Charts, privacy & cache: accurate 7D and YTD ranges on holding details, removal of empty 24H tabs on daily charts, thorough cache refreshes after syncs or categorization, and hidden SCPI share counts and Amex points in privacy mode.',
      'Interface & mobile: stacked Enable Banking error banners on mobile, redesigned access key creation dialog without raw scope slugs, readable wrapping cards in ETF Insight Blocks view, unified goal calendar views, and inline validation and save errors across forms.',
    ],
    de: [
      'Durchgehend schneller: beschleunigter Web- und Desktop-Start, sofortiger Zeitraumwechsel in der Übersicht, gebündeltes Laden für Positionen, Ziele, Analyse, Verlauf und Renditen, optimierte HTTP-Kompression und Vorabladen von Seiten.',
      'Gestärkte Sicherheit: sofortiger Widerruf von OAuth2- und MCP-Tokens bei Trennung oder Code-Wiederverwendung, Eigentümerprüfung bei Enable-Banking-Callbacks, automatisches Löschen des Schlüssels bei Ursprungswechsel und getrennte Admin-Diagnoseprotokolle.',
      'Finanzberechnungen & Datenbank: Fremdwährungskredite korrekt in EUR umgerechnet, ausgeblendete Konten aus Diversifikation und Dividenden ausgeschlossen, überlaufsichere Projektionen, strengere CSV-Prüfung und PostgreSQL-Unterstützung für lange Wertpapierkennungen.',
      'Diagramme, Privatsphäre & Cache: präzise 7T- und YTD-Zeiträume in Positionsdetails, Entfernung leerer 24H-Reiter in Tagesdiagrammen, vollständige Cache-Aktualisierung nach Synchronisierung oder Kategorisierung sowie Ausblenden von SCPI-Anteilen und Amex-Punkten im Privatmodus.',
      'Oberfläche & Mobil: sauber gestapelte Enable-Banking-Fehlermeldungen auf schmalen Bildschirmen, überarbeiteter Dialog für Zugriffsschlüssel ohne technische Scope-Kürzel, lesbare Karten in der ETF-Blockansicht, vereinheitlichter Zielkalender und klare Formularfehler.',
    ],
    es: [
      'Rendimiento global: arranque más rápido en Web y Escritorio, cambio de periodo instantáneo en el panel, carga agrupada de posiciones, objetivos, análisis, historial y rendimiento, compresión HTTP ajustada y precarga de páginas.',
      'Seguridad reforzada: revocación inmediata de tokens OAuth2 y MCP al desconectar una aplicación o reutilizar un código, verificación de titularidad en los retornos de Enable Banking, borrado automático de la clave al cambiar el origen y aislamiento de registros de administrador.',
      'Cálculos financieros y base de datos: hipotecas en divisa convertidas a EUR, cuentas ocultas excluidas de la diversificación y los dividendos, proyecciones protegidas frente a desbordamientos, validación CSV más estricta y soporte en PostgreSQL para tickers largos.',
      'Gráficos, privacidad y caché: rangos 7D y YTD exactos en la ficha de cada posición, eliminación de pestañas 24H vacías en gráficos diarios, refresco completo de caché tras sincronizar o categorizar, y ocultación de participaciones SCPI y puntos Amex en modo privado.',
      'Interfaz y móvil: avisos de error de Enable Banking apilados en móvil, diálogo de creación de claves de acceso sin códigos técnicos, tarjetas legibles en la vista Bloques de ETF, calendario de objetivos unificado y errores de formulario visibles al instante.',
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
