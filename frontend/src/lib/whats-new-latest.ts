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
  version: '1.3.8',
  date: '2026-12-02',
  summary: {
    fr: 'Interface harmonisée avec page dédiée aux objectifs, tiroirs latéraux, confirmations de déconnexion uniformes, simulations personnalisées, configuration MCP en une commande et meilleure reconnaissance des enseignes.',
    en: 'A harmonized interface with a dedicated Goals page, responsive side drawers, uniform disconnect confirmations, custom Simulations scenarios, one-command MCP setup, and cleaner merchant matching.',
    de: 'Eine vereinheitlichte Oberfläche mit eigener Zielseite, seitlichen Schubladen, einheitlichen Bestätigungen beim Trennen, eigenen Simulationsszenarien, MCP-Einrichtung in einem Befehl und besserer Händlererkennung.',
    es: 'Una interfaz armonizada con página dedicada a los objetivos, paneles laterales, confirmaciones uniformes al desconectar, escenarios personalizados en Simulaciones, configuración MCP en un solo comando y mejor reconocimiento de comercios.',
  },
  highlights: {
    fr: [
      'Interface harmonisée : les objectifs disposent de leur page dédiée (Aperçu et Calendrier), les positions, opérations et diagnostics s’ouvrent dans des tiroirs latéraux, les menus d’actions et confirmations de suppression ou de déconnexion sont uniformes partout, et les titres abandonnent les majuscules forcées.',
      'Simulations personnalisées : dans Analyse, Simulations, choisissez Personnalisé pour combiner un choc par classe d’actifs, des mois sans revenus et vos propres hypothèses d’épargne et de dépenses.',
      'Serveur MCP : le serveur embarqué sert simultanément Streamable HTTP et SSE par défaut, et Paramètres, API et applications propose des commandes prêtes à copier pour Claude Code, Codex, Antigravity, Gemini CLI et Claude Desktop.',
      'Enseignes, logos et historique titres : les libellés avec parenthèses et cartes masquées en xxxx sont reconnus avec des initiales propres, l’option des logos des marques et banques est accessible dans Paramètres, Apparence, et l’historique PEA/CTO ne survalorise plus les titres issus d’un regroupement.',
      'Graphiques, application de bureau et fiabilité : axes et infobulles corrigés sur les graphiques multi-mois, fenêtre macOS centrée et ramenée au premier plan après mise à jour, erreurs d’enregistrement d’objectif affichées clairement et saisie de valeurs négatives corrigée sur iOS.',
    ],
    en: [
      'Harmonized interface: goals now have a dedicated page (Overview and Calendar), holdings, transactions and diagnostics open in responsive side drawers, action menus and delete/disconnect confirmations are uniform across the app, and headings use consistent sentence case.',
      'Custom simulations: under Analysis, Simulations, pick Custom to combine per-asset-class shocks, months without income, and your own monthly savings and expenses.',
      'MCP server: the embedded server serves Streamable HTTP and legacy SSE simultaneously by default, and Settings, API & apps provides copy-ready one-command setup for Claude Code, Codex, Antigravity, Gemini CLI, and Claude Desktop.',
      'Merchants, logos & securities history: labels with parentheses and xxxx-masked card numbers match known brands with clean initials, the opt-in brand and bank logos switch is surfaced in Settings, Appearance, and PEA/CTO history no longer overvalues shares after a reverse split.',
      'Charts, desktop app & reliability: fixed multi-month X-axis labels and series tooltips, centered the desktop window and brought macOS updates back to the foreground, surfaced goal save errors inline, and fixed signed numeric entry on iOS.',
    ],
    de: [
      'Vereinheitlichte Oberfläche: Ziele haben jetzt eine eigene Seite (Übersicht und Kalender), Positionen, Umsätze und Diagnosen öffnen sich in seitlichen Schubladen, Aktionsmenüs sowie Lösch- und Trennbestätigungen sind überall einheitlich und Überschriften nutzen normale Großschreibung.',
      'Eigene Simulationen: Unter Analyse, Simulationen lässt sich mit Benutzerdefiniert ein beliebiger Mix aus Schocks je Anlageklasse, Monaten ohne Einkommen sowie eigener Sparrate und eigenen Ausgaben testen.',
      'MCP-Server: Der integrierte Server bedient standardmäßig Streamable HTTP und SSE gleichzeitig, und Einstellungen, API & Apps bietet kopierfertige Ein-Befehl-Einrichtungen für Claude Code, Codex, Antigravity, Gemini CLI und Claude Desktop.',
      'Händler, Logos & Depotverlauf: Bezeichnungen mit Klammern und xxxx-maskierten Kartennummern werden sauber erkannt, der optionale Schalter für Marken- und Banklogos liegt nun auch in Einstellungen, Darstellung, und der Depotverlauf überbewertet Aktien nach Reverse-Splits nicht mehr.',
      'Diagramme, Desktop-App & Zuverlässigkeit: Monatsachsen und Tooltips korrigiert, Desktop-Fenster zentriert und macOS-Updates wieder in den Vordergrund gebracht, Fehler beim Speichern von Zielen sichtbar gemacht und negative Eingaben auf iOS ermöglicht.',
    ],
    es: [
      'Interfaz armonizada: los objetivos cuentan con su propia página (Resumen y Calendario), las posiciones, operaciones y diagnósticos se abren en paneles laterales, los menús de acciones y las confirmaciones de borrado o desconexión son uniformes en toda la aplicación y los títulos usan mayúscula inicial.',
      'Simulaciones personalizadas: en Análisis, Simulaciones, elige Personalizado para combinar choques por clase de activo, meses sin ingresos y tus propias cifras de ahorro y gastos.',
      'Servidor MCP: el servidor integrado ofrece Streamable HTTP y SSE simultáneamente por defecto, y Ajustes, API y aplicaciones incluye comandos listos para copiar para Claude Code, Codex, Antigravity, Gemini CLI y Claude Desktop.',
      'Comercios, logos e historial de valores: las etiquetas con paréntesis y tarjetas enmascaradas con xxxx se reconocen con iniciales limpias, el interruptor opcional de logos de marcas y bancos está disponible en Ajustes, Apariencia, y el historial PEA/CTO ya no sobrevalora títulos tras un contrasplit.',
      'Gráficos, aplicación de escritorio y fiabilidad: ejes y tooltips corregidos en gráficos multimensuales, ventana de escritorio centrada y actualizaciones de macOS devueltas al primer plano, errores al guardar objetivos mostrados al instante y entrada de negativos corregida en iOS.',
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
