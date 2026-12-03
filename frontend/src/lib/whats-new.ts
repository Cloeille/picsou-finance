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
 * Curated release highlights displayed in the sidebar "Nouveautés" / "What's new" card
 * and changelog modal. Add each new release at the top of this array when cutting a version
 * so every user automatically sees the latest highlights and unseen badge.
 */
export const WHATS_NEW_RELEASES: readonly WhatsNewRelease[] = [
  {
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
  },
  {
    version: '1.3.7',
    date: '2026-12-01',
    summary: {
      fr: 'Un type de compte Crowdfunding pour le financement participatif, un onglet Synchronisation dans les Paramètres, des consentements Enable Banking plus longs jusqu’à 180 jours, des simulations plus lisibles et un réglage d’intelligence artificielle mieux aligné.',
      en: 'A Crowdfunding account type for real-estate and business platforms, a Sync tab in Settings, longer Enable Banking consents up to 180 days, clearer Simulations results, and cleaner AI settings in Budget.',
      de: 'Ein Kontotyp Crowdfunding für Immobilien- und Unternehmensplattformen, ein Reiter Synchronisierung in den Einstellungen, längere Enable-Banking-Einwilligungen bis zu 180 Tagen, übersichtlichere Simulationen und sauberer ausgerichtete KI-Einstellungen im Budget.',
      es: 'Un tipo de cuenta Crowdfunding para plataformas inmobiliarias y de empresas, una pestaña Sincronización en Ajustes, consentimientos de Enable Banking más largos de hasta 180 días, simulaciones más claras y ajustes de IA mejor alineados en Presupuesto.',
    },
    highlights: {
      fr: [
        'Crowdfunding : un nouveau type de compte permet de suivre manuellement vos contrats de financement participatif immobilier ou d’entreprise (Bricks.co et plateformes similaires), classés en actif alternatif plutôt qu’en immobilier dans la pyramide patrimoniale.',
        'Paramètres, Synchronisation : un onglet dédié ouvre directement la page des connexions bancaires, lance une synchronisation globale et permet à l’administrateur de régler les horaires quotidiens.',
        'Enable Banking : Picsou demande désormais à chaque banque la durée maximale de consentement qu’elle autorise (jusqu’à 180 jours au lieu de 90 jours) pour espacer les reconnexions.',
        'Simulations : la variation sous « Après le choc » affiche désormais une flèche, le montant et le pourcentage en rouge en cas de perte comme sur le tableau de bord, les boutons décrivent le choc en termes directs et seules les lignes touchées sont colorées.',
        'Budget, Gérer : les réglages de comportement de l’intelligence artificielle et le seuil de confiance sont désormais alignés avec le reste de la page, sans encadré gris et avec le seuil empilé sous le menu.',
      ],
      en: [
        'Crowdfunding: a new account type tracks real-estate and business crowdlending contracts (such as Bricks.co) manually, counted as an alternative asset in the wealth pyramid rather than real estate.',
        'Settings, Sync: a dedicated tab opens the bank connections page, syncs every account at once, and lets an administrator set the daily sync schedule.',
        'Enable Banking: Picsou now requests each bank’s longest supported consent duration (up to 180 days instead of 90) so you have to reconnect far less often.',
        'Simulations: the change under “After the shock” matches the dashboard display with an arrow, amount and percentage, buttons name the shock in plain words, and only affected classes and accounts are coloured.',
        'Budget, Manage: the AI behaviour menu and confidence threshold now line up cleanly with the rest of the page, with the threshold stacked below the menu.',
      ],
      de: [
        'Crowdfunding: Ein neuer Kontotyp erfasst Immobilien- und Unternehmens-Crowdlending-Verträge (etwa Bricks.co) manuell und ordnet sie in der Vermögenspyramide als alternative Anlage statt als Immobilie ein.',
        'Einstellungen, Synchronisierung: Ein eigener Reiter öffnet direkt die Bankverbindungen, synchronisiert alle Konten auf einmal und lässt Administratoren die täglichen Zeiten festlegen.',
        'Enable Banking: Picsou fragt nun bei jeder Bank die längste unterstützte Einwilligungsdauer an (bis zu 180 statt 90 Tage), damit Sie sich seltener neu anmelden müssen.',
        'Simulationen: Die Veränderung unter „Nach dem Schock“ entspricht mit Pfeil, Betrag und Prozent dem Dashboard, die Schaltflächen benennen den Schock direkt und nur betroffene Positionen werden farbig hervorgehoben.',
        'Budget, Verwalten: Das Menü für das KI-Verhalten und die Vertrauensschwelle schließen jetzt bündig mit dem Rest der Seite ab, mit der Schwelle unter dem Menü.',
      ],
      es: [
        'Crowdfunding: un nuevo tipo de cuenta permite seguir manualmente sus contratos de financiación participativa inmobiliaria o empresarial (como Bricks.co), clasificados como activo alternativo en la pirámide patrimonial.',
        'Ajustes, Sincronización: una pestaña dedicada abre directamente la página de conexiones bancarias, sincroniza todas las cuentas a la vez y permite al administrador fijar los horarios diarios.',
        'Enable Banking: Picsou solicita ahora a cada banco la duración máxima de consentimiento admitida (hasta 180 días en lugar de 90) para espaciar las reconexiones.',
        'Simulaciones: la variación bajo «Tras el choque» muestra flecha, importe y porcentaje como en el panel, los botones describen el choque con claridad y solo se colorean las líneas afectadas.',
        'Presupuesto, Gestionar: el selector de comportamiento de la IA y el umbral de confianza quedan alineados con el resto de la página, con el umbral debajo del menú.',
      ],
    },
  },
  {
    version: '1.3.6',
    date: '2026-12-01',
    summary: {
      fr: 'Un onglet Simulations pour tester un krach ou une perte de revenus sur votre patrimoine, des cartes d’objectifs plus claires, des connexions Fortuneo et Enable Banking plus fiables, et Picsou de nouveau utilisable depuis claude.ai.',
      en: 'A Simulations tab to test a crash or a loss of income on your wealth, clearer goal cards, more reliable Fortuneo and Enable Banking connections, and Picsou usable from claude.ai again.',
      de: 'Ein Reiter Simulationen, um einen Crash oder einen Einkommensausfall an Ihrem Vermögen durchzuspielen, übersichtlichere Zielkarten, zuverlässigere Verbindungen zu Fortuneo und Enable Banking, und Picsou lässt sich wieder aus claude.ai nutzen.',
      es: 'Una pestaña Simulaciones para probar un desplome o una pérdida de ingresos sobre su patrimonio, tarjetas de objetivos más claras, conexiones con Fortuneo y Enable Banking más fiables, y Picsou de nuevo utilizable desde claude.ai.',
    },
    highlights: {
      fr: [
        'Simulations : Analyse, Simulations applique un scénario à votre patrimoine actuel (krach boursier, crise type 2008 ou 2020, hausse des taux, inflation forte, krach crypto, six mois sans revenus) et montre le patrimoine avant et après, le temps de récupération et la nouvelle date de chaque objectif.',
        'Objectifs : une carte de versement mensuel affiche son montant en grand et sa progression, un plan terminé est marqué comme tel, et la projection propose de le modifier au lieu d’en créer un doublon.',
        'Banques : la session Fortuneo enregistrée à la connexion est complète, et l’ajout d’une banque Enable Banking avec beaucoup de comptes, comme N26 et ses Espaces, va jusqu’au bout.',
        'Intelligence artificielle : la catégorisation automatique est disponible dès qu’un fournisseur d’intelligence artificielle est configuré, sans interrupteur à activer, et indique combien de transactions elle a classées.',
        'Assistants d’intelligence artificielle : la connexion depuis claude.ai fonctionne de nouveau, les clients MCP qui utilisent localhost peuvent se connecter, et upsert_holding enregistre le prix de revient moyen.',
      ],
      en: [
        'Simulations: Analysis, Simulations applies a scenario to your current wealth (a stock market crash, a 2008-like or 2020-like crisis, rising rates, high inflation, a crypto crash, six months without income) and shows your net worth before and after, the recovery time and each goal’s new date.',
        'Goals: a monthly plan card shows its amount in large type and its progress, an ended plan is marked as ended, and the projection offers to edit it instead of creating a duplicate.',
        'Banks: the Fortuneo session saved at login is complete, and adding an Enable Banking bank with many accounts, such as N26 with its Spaces, runs to its end.',
        'AI: automatic categorization is available as soon as an AI is configured, with no switch to turn on, and says how many transactions it categorized.',
        'AI assistants: connecting from claude.ai works again, MCP clients that use localhost can connect, and upsert_holding records the average buy price.',
      ],
      de: [
        'Simulationen: Analyse, Simulationen wendet ein Szenario auf Ihr aktuelles Vermögen an (Börsencrash, eine Krise wie 2008 oder 2020, steigende Zinsen, hohe Inflation, Krypto-Crash, sechs Monate ohne Einkommen) und zeigt das Vermögen davor und danach, die Erholungsdauer und das neue Datum jedes Ziels.',
        'Ziele: Eine Karte für einen monatlichen Sparplan zeigt ihren Betrag groß und ihren Fortschritt, ein beendeter Plan ist als beendet markiert, und die Projektion schlägt vor, ihn zu bearbeiten, statt ein Duplikat anzulegen.',
        'Banken: Die bei der Anmeldung gespeicherte Fortuneo-Sitzung ist vollständig, und das Hinzufügen einer Enable-Banking-Bank mit vielen Konten, etwa N26 mit seinen Spaces, läuft bis zum Ende.',
        'KI: Die automatische Kategorisierung steht bereit, sobald eine KI konfiguriert ist, ohne Schalter, und meldet, wie viele Buchungen sie kategorisiert hat.',
        'KI-Assistenten: Die Verbindung aus claude.ai funktioniert wieder, MCP-Clients mit localhost können sich verbinden, und upsert_holding speichert den durchschnittlichen Kaufpreis.',
      ],
      es: [
        'Simulaciones: Análisis, Simulaciones aplica un escenario a su patrimonio actual (desplome bursátil, una crisis como la de 2008 o 2020, subida de tipos, inflación alta, desplome cripto, seis meses sin ingresos) y muestra el patrimonio antes y después, el tiempo de recuperación y la nueva fecha de cada objetivo.',
        'Objetivos: la tarjeta de un plan mensual muestra su importe en grande y su avance, un plan terminado aparece como terminado, y la proyección propone editarlo en lugar de crear un duplicado.',
        'Bancos: la sesión de Fortuneo guardada al iniciar sesión está completa, y añadir un banco de Enable Banking con muchas cuentas, como N26 con sus Espacios, llega hasta el final.',
        'IA: la categorización automática está disponible en cuanto se configura una IA, sin interruptor que activar, e indica cuántas transacciones ha categorizado.',
        'Asistentes de IA: la conexión desde claude.ai vuelve a funcionar, los clientes MCP que usan localhost pueden conectarse y upsert_holding guarda el precio medio de compra.',
      ],
    },
  },
  {
    version: '1.3.5',
    date: '2026-12-01',
    summary: {
      fr: 'Montants en devises convertis en euros partout, sécurité renforcée sur la connexion et les applications liées, tableau de bord et objectifs plus rapides, navigation au clavier sur toute l’application et page des contributeurs.',
      en: 'Foreign-currency amounts converted to euros everywhere, stronger security on sign-in and connected apps, a faster dashboard and goals, keyboard navigation across the app, and a contributors page.',
      de: 'Beträge in Fremdwährung überall in Euro umgerechnet, mehr Sicherheit bei Anmeldung und verbundenen Apps, schnelleres Dashboard und schnellere Ziele, Tastaturbedienung in der ganzen App und eine Seite der Mitwirkenden.',
      es: 'Importes en divisas convertidos a euros en todas partes, más seguridad en el inicio de sesión y las aplicaciones conectadas, panel y objetivos más rápidos, navegación con teclado en toda la aplicación y una página de colaboradores.',
    },
    highlights: {
      fr: [
        'Devises : le budget, les prêts, les transactions saisies à la main et DEGIRO convertissent désormais en euros les montants dans une autre devise, au lieu de les additionner tels quels.',
        'Sécurité : la double authentification, le changement de mot de passe, la révocation d’une application liée et la fenêtre de l’application de bureau sont mieux protégés.',
        'Rapidité : le tableau de bord, les objectifs, la vue famille et la détection des paiements récurrents interrogent beaucoup moins la base de données.',
        'Accessibilité : les cartes de comptes, les lignes et les onglets se pilotent au clavier, et chaque bouton à icône a un nom lu par les lecteurs d’écran.',
        'Contributeurs : Paramètres, Système, À propos ouvre la liste de toutes les personnes qui ont contribué à Picsou.',
      ],
      en: [
        'Currencies: the budget, loans, manually entered transactions and DEGIRO now convert amounts in another currency to euros instead of adding them as they are.',
        'Security: two-factor authentication, password changes, revoking a connected app and the desktop app window are better protected.',
        'Speed: the dashboard, goals, the family view and recurring payment detection query the database far less.',
        'Accessibility: account cards, rows and tabs work with the keyboard, and every icon button has a name that screen readers announce.',
        'Contributors: Settings, System, About opens the list of everyone who has contributed to Picsou.',
      ],
      de: [
        'Währungen: Budget, Kredite, manuell erfasste Buchungen und DEGIRO rechnen Beträge in einer anderen Währung jetzt in Euro um, statt sie unverändert zu addieren.',
        'Sicherheit: Zwei-Faktor-Authentifizierung, Passwortänderung, das Widerrufen einer verbundenen App und das Fenster der Desktop-App sind besser geschützt.',
        'Geschwindigkeit: Dashboard, Ziele, Familienansicht und die Erkennung wiederkehrender Zahlungen fragen die Datenbank deutlich seltener ab.',
        'Barrierefreiheit: Kontokarten, Zeilen und Reiter lassen sich mit der Tastatur bedienen, und jede Symbolschaltfläche hat einen Namen, den Bildschirmleser vorlesen.',
        'Mitwirkende: Einstellungen, System, Über öffnet die Liste aller Personen, die zu Picsou beigetragen haben.',
      ],
      es: [
        'Divisas: el presupuesto, los préstamos, las transacciones introducidas a mano y DEGIRO convierten ahora a euros los importes en otra divisa en lugar de sumarlos tal cual.',
        'Seguridad: la autenticación en dos pasos, el cambio de contraseña, la revocación de una aplicación conectada y la ventana de la aplicación de escritorio están mejor protegidos.',
        'Rapidez: el panel, los objetivos, la vista familiar y la detección de pagos recurrentes consultan mucho menos la base de datos.',
        'Accesibilidad: las tarjetas de cuentas, las filas y las pestañas se manejan con el teclado, y cada botón con icono tiene un nombre que leen los lectores de pantalla.',
        'Colaboradores: Ajustes, Sistema, Acerca de abre la lista de todas las personas que han contribuido a Picsou.',
      ],
    },
  },
  {
    version: '1.3.4',
    date: '2026-11-30',
    summary: {
      fr: 'Comptes favoris sur le tableau de bord, nouvelle icône émeraude, lien vers les notes complètes de chaque version et archive chiffrée pour passer de Docker à l’application de bureau.',
      en: 'Favourite accounts on the dashboard, a new emerald icon, a link to each release’s full notes, and an encrypted archive to move from Docker to the desktop app.',
      de: 'Favoritenkonten auf dem Dashboard, ein neues smaragdgrünes Symbol, ein Link zu den vollständigen Versionshinweisen und ein verschlüsseltes Archiv für den Umzug von Docker in die Desktop-App.',
      es: 'Cuentas favoritas en el panel, un nuevo icono esmeralda, un enlace a las notas completas de cada versión y un archivo cifrado para pasar de Docker a la aplicación de escritorio.',
    },
    highlights: {
      fr: [
        'Comptes favoris : le bouton Épingler au tableau de bord, sur la page d’un compte, ajoute une carte avec son solde et, pour un compte avec des positions, sa performance sur la période choisie. Vos épingles ne sont visibles que par vous.',
        'Nouvelle icône : la pièce émeraude remplace l’ancienne icône de l’application, du favicon et de l’écran d’accueil.',
        'Nouveautés : chaque version renvoie vers ses notes complètes sur GitHub, et la carte de la barre latérale affiche plus de texte.',
        'Projection : la phrase sur l’origine des versements mensuels ne s’affiche plus qu’à 0 €, avec son lien pour créer un objectif.',
        'Archive chiffrée : les commandes picsou export-archive et picsou import-archive déplacent une instance (base, clé de chiffrement, clé Enable Banking) de Docker vers l’application de bureau, sous une phrase secrète.',
      ],
      en: [
        'Favourite accounts: the Pin to dashboard button on an account page adds a card with its balance and, for an account with holdings, its performance over the selected period. Your pins are yours alone.',
        'New icon: the emerald coin replaces the old app, favicon and home-screen icons.',
        'What’s new: each version links to its full notes on GitHub, and the sidebar card shows more text.',
        'Projection: the line about where monthly contributions come from now shows only at 0 €, with its link to create a goal.',
        'Encrypted archive: the picsou export-archive and picsou import-archive commands move an instance (database, encryption key, Enable Banking key) from Docker to the desktop app under a passphrase.',
      ],
      de: [
        'Favoritenkonten: Die Schaltfläche „An das Dashboard anheften“ auf einer Kontoseite fügt eine Karte mit dem Saldo und, bei Konten mit Positionen, der Performance im gewählten Zeitraum hinzu. Nur Sie sehen Ihre Favoriten.',
        'Neues Symbol: Die smaragdgrüne Münze ersetzt das alte App-Symbol, Favicon und Startbildschirm-Symbol.',
        'Neuigkeiten: Jede Version verlinkt auf ihre vollständigen Hinweise auf GitHub, und die Karte in der Seitenleiste zeigt mehr Text.',
        'Projektion: Der Hinweis zur Herkunft der monatlichen Einzahlungen erscheint nur noch bei 0 €, mit dem Link zum Anlegen eines Ziels.',
        'Verschlüsseltes Archiv: Die Befehle picsou export-archive und picsou import-archive übertragen eine Instanz (Datenbank, Verschlüsselungsschlüssel, Enable-Banking-Schlüssel) mit einer Passphrase von Docker in die Desktop-App.',
      ],
      es: [
        'Cuentas favoritas: el botón Fijar en el panel, en la página de una cuenta, añade una tarjeta con su saldo y, para una cuenta con posiciones, su rendimiento en el periodo elegido. Tus favoritos solo los ves tú.',
        'Nuevo icono: la moneda esmeralda sustituye al antiguo icono de la aplicación, al favicon y al icono de la pantalla de inicio.',
        'Novedades: cada versión enlaza con sus notas completas en GitHub, y la tarjeta de la barra lateral muestra más texto.',
        'Proyección: la frase sobre el origen de las aportaciones mensuales solo aparece a 0 €, con su enlace para crear un objetivo.',
        'Archivo cifrado: los comandos picsou export-archive y picsou import-archive trasladan una instancia (base de datos, clave de cifrado, clave de Enable Banking) de Docker a la aplicación de escritorio con una frase de contraseña.',
      ],
    },
  },
  {
    version: '1.3.3',
    date: '2026-11-29',
    summary: {
      fr: 'Nouvelle identité émeraude, restauration des comptes supprimés, jusqu’à quatre synchronisations par jour, courbe de solde des comptes courants et d’épargne, et nombreux correctifs de connecteurs.',
      en: 'New emerald identity, restore deleted accounts, up to four syncs a day, balance history for checking and savings accounts, and many connector fixes.',
      de: 'Neue smaragdgrüne Gestaltung, gelöschte Konten wiederherstellen, bis zu vier Synchronisierungen pro Tag, Saldoverlauf für Giro- und Sparkonten und viele Connector-Korrekturen.',
      es: 'Nueva identidad esmeralda, restauración de cuentas eliminadas, hasta cuatro sincronizaciones al día, historial de saldo de cuentas corrientes y de ahorro, y muchas correcciones de conectores.',
    },
    highlights: {
      fr: [
        'Nouvelle identité : une palette émeraude, deux polices embarquées (Libre Franklin pour les titres, DM Sans pour le reste) et un nouveau logo avec la pièce Picsou.',
        'Comptes supprimés : la page Paramètres, section Profil et compte, liste vos comptes supprimés et permet de les restaurer avec leur historique, leurs transactions et leurs positions.',
        'Synchronisation quotidienne : l’administrateur choisit jusqu’à quatre horaires par jour sur la page Admin. Par défaut, rien ne change (une synchronisation à 8 h).',
        'Comptes : les filtres Comptes courants et Épargne affichent désormais la courbe du solde sur la période choisie.',
        'Connecteurs : LEP Banque Populaire importé, connexion Natixis Interépargne avec numéro d’entreprise, Fortuneo qui ne bloque plus derrière le bandeau cookies, session BoursoBank expirée détectée, et libellés de carte Caisse d’Epargne corrigés.',
        'Analyse : les montants non classés de la diversification s’expliquent position par position, et la projection suggère un objectif d’investissement mensuel détecté dans vos virements.',
        'Comptes masqués : ils ne comptent plus dans l’estimation des dépenses essentielles ni dans la file à catégoriser, même quand un compte est synchronisé deux fois.',
        'Montants : les entrées, plus-values et dividendes s’affichent en vert, les sorties en rouge, et les soldes restent neutres.',
        'Corrections : connexion CIC confirmée sur le téléphone qui aboutit, recherche « ibkr » qui trouve Interactive Brokers, connecteurs Chromium qui démarrent dans l’AppImage Linux, et valeurs passées d’un PEA gonflées par un mauvais ticker recalculées.',
      ],
      en: [
        'New identity: an emerald palette, two bundled fonts (Libre Franklin for headings, DM Sans for everything else) and a new wordmark with the Picsou coin.',
        'Deleted accounts: Settings → Profile & Account lists your deleted accounts and restores them with their history, transactions and holdings.',
        'Daily sync: the admin picks up to four sync times a day on the Admin page. Nothing changes by default (one sync at 08:00).',
        'Accounts: the Checking and Savings filters now show the balance history over the selected period.',
        'Connectors: Banque Populaire LEP imported, Natixis Interépargne login with a company number, Fortuneo no longer stuck behind the cookie banner, expired BoursoBank sessions detected, and Caisse d’Epargne card labels fixed.',
        'Analysis: unclassified diversification amounts are explained position by position, and the projection suggests a monthly investment goal detected from your transfers.',
        'Hidden accounts: they no longer count in the essential-expense estimate or the categorization queue, even when an account is synced twice.',
        'Amounts: inflows, gains and dividends show in green, outflows in red, and balances stay neutral.',
        'Fixes: CIC logins confirmed on the phone go through, searching “ibkr” finds Interactive Brokers, Chromium connectors start in the Linux AppImage, and past PEA values inflated by a wrong ticker are recomputed.',
      ],
      de: [
        'Neue Gestaltung: eine smaragdgrüne Farbpalette, zwei mitgelieferte Schriften (Libre Franklin für Überschriften, DM Sans für alles andere) und ein neues Logo mit der Picsou-Münze.',
        'Gelöschte Konten: Einstellungen → Profil & Konto listet Ihre gelöschten Konten und stellt sie mit Verlauf, Umsätzen und Positionen wieder her.',
        'Tägliche Synchronisierung: Der Admin wählt auf der Admin-Seite bis zu vier Zeiten pro Tag. Standardmäßig ändert sich nichts (eine Synchronisierung um 8 Uhr).',
        'Konten: Die Filter Girokonten und Sparkonten zeigen jetzt den Saldoverlauf über den gewählten Zeitraum.',
        'Connectoren: LEP der Banque Populaire wird importiert, Natixis-Interépargne-Anmeldung mit Firmennummer, Fortuneo bleibt nicht mehr am Cookie-Banner hängen, abgelaufene BoursoBank-Sitzungen werden erkannt und Kartenbezeichnungen der Caisse d’Epargne korrigiert.',
        'Analyse: Nicht klassifizierte Beträge der Diversifikation werden pro Position erklärt, und die Projektion schlägt ein aus Ihren Überweisungen erkanntes monatliches Anlageziel vor.',
        'Ausgeblendete Konten: Sie zählen nicht mehr zur Schätzung der Fixkosten und nicht mehr zur Kategorisierungsliste, auch wenn ein Konto doppelt synchronisiert wird.',
        'Beträge: Eingänge, Gewinne und Dividenden erscheinen grün, Ausgänge rot, Salden bleiben neutral.',
        'Korrekturen: Am Telefon bestätigte CIC-Anmeldungen gehen durch, die Suche nach „ibkr“ findet Interactive Brokers, Chromium-Connectoren starten im Linux-AppImage, und durch einen falschen Ticker überhöhte frühere PEA-Werte werden neu berechnet.',
      ],
      es: [
        'Nueva identidad: una paleta esmeralda, dos fuentes integradas (Libre Franklin para los títulos, DM Sans para el resto) y un nuevo logotipo con la moneda de Picsou.',
        'Cuentas eliminadas: Ajustes → Perfil y cuenta muestra tus cuentas eliminadas y permite restaurarlas con su historial, transacciones y posiciones.',
        'Sincronización diaria: el administrador elige hasta cuatro horas al día en la página Admin. Por defecto no cambia nada (una sincronización a las 8:00).',
        'Cuentas: los filtros Cuentas corrientes y Ahorro muestran ahora la evolución del saldo en el periodo elegido.',
        'Conectores: LEP de Banque Populaire importado, acceso a Natixis Interépargne con número de empresa, Fortuneo ya no se bloquea tras el aviso de cookies, sesiones de BoursoBank caducadas detectadas y etiquetas de tarjeta de Caisse d’Epargne corregidas.',
        'Análisis: los importes sin clasificar de la diversificación se explican posición por posición, y la proyección sugiere un objetivo de inversión mensual detectado en tus transferencias.',
        'Cuentas ocultas: ya no cuentan en la estimación de gastos esenciales ni en la cola de categorización, aunque una cuenta se sincronice dos veces.',
        'Importes: las entradas, plusvalías y dividendos se muestran en verde, las salidas en rojo, y los saldos siguen neutros.',
        'Correcciones: los accesos a CIC confirmados en el móvil se completan, buscar «ibkr» encuentra Interactive Brokers, los conectores Chromium arrancan en la AppImage de Linux y se recalculan los valores pasados de un PEA inflados por un ticker erróneo.',
      ],
    },
  },
  {
    version: '1.3.2',
    date: '2026-11-26',
    summary: {
      fr: 'Bannière de mise à jour sur Picsou Desktop, dépenses mensuelles préremplies depuis les récurrents, PEA Trade Republic unifié et correctifs Enable Banking.',
      en: 'In-window update banner on Picsou Desktop, monthly expenses prefilled from recurring items, unified Trade Republic PEA, and Enable Banking fixes.',
      de: 'Update-Banner in Picsou Desktop, vorausgefüllte Fixkosten aus wiederkehrenden Ausgaben, einheitliches Trade-Republic-PEA und Korrekturen für Enable Banking.',
      es: 'Aviso de actualización en Picsou Desktop, gastos mensuales rellenados desde los recurrentes, PEA unificado en Trade Republic y correcciones para Enable Banking.',
    },
    highlights: {
      fr: [
        'Mises à jour Picsou Desktop : une bannière fermable en haut de la fenêtre signale les nouvelles versions avec un bouton d’installation directe, et la vérification depuis Paramètres affiche si l’application est à jour ou propose d’installer la version disponible.',
        'Dépenses obligatoires préremplies : dans « Mes cibles », le champ des dépenses mensuelles obligatoires se préremplit à l’euro près depuis vos dépenses récurrentes actives confirmées dans Budget (sans enregistrer automatiquement), ou propose d’appliquer ce montant si une autre valeur est déjà enregistrée.',
        'Trade Republic : le PEA est désormais importé dans un seul compte TR PEA (au lieu de comptes en double), et les connecteurs bancaires par navigateur dont Trade Republic sont désormais disponibles sur demande par profil dans Docker SQLite.',
        'Enable Banking : lorsqu’une session autorisée ne renvoie aucun compte, Picsou arrête les relances automatiques, explique la cause liée au mode restreint et propose de se reconnecter ; sur Picsou Desktop, l’autorisation bancaire s’ouvre désormais dans une fenêtre dédiée.',
        'Matelas de sécurité : le bouton « Renseigner mes dépenses » dans Analyse ouvre désormais directement la fenêtre « Mes cibles » sur le champ des dépenses mensuelles obligatoires au lieu de renvoyer vers les paramètres.',
        'Libellés « Gain » : la mention redondante « Plus ou moins-value » est retirée à côté des montants signés dans l’infobulle du graphique de patrimoine et la fiche d’une position ; les colonnes et titres concernés affichent désormais « Gain ».',
      ],
      en: [
        'Picsou Desktop updates: a dismissible banner at the top of the window announces available versions with a direct Install button, and checking for updates in Settings now reports whether the app is up to date or offers to install the available version.',
        'Prefilled compulsory expenses: in "My targets", the compulsory monthly expenses field prefills (rounded to the euro, without auto-saving) from your active confirmed recurring expenses in Budget, or offers an inline suggestion when a different value is already saved.',
        'Trade Republic: PEA holdings and cash are now consolidated into a single TR PEA account (instead of duplicate accounts), and browser-based bank connectors including Trade Republic are now available via opt-in profiles in SQLite Docker Compose.',
        'Enable Banking: when an authorized session returns no accounts, Picsou stops background retries, explains the likely restricted-mode cause and offers to reconnect; on Picsou Desktop, bank authorization now opens in a dedicated window.',
        'Safety net: clicking "Set monthly expenses" in Analysis now opens the "My targets" dialog directly focused on the compulsory monthly expenses field instead of navigating to Settings.',
        'Cleaner "Gain" labels: the redundant "Gain / Loss" text beside signed amounts is removed from the net-worth chart tooltip and holding detail summary, and the remaining chart title, holdings table columns and Excel export columns now read "Gain".',
      ],
      de: [
        'Picsou-Desktop-Updates: Ein ausblendbares Banner oben im Fenster meldet verfügbare Versionen mit direkter Installationsschaltfläche, und die Update-Prüfung in den Einstellungen zeigt an, ob die App aktuell ist, oder bietet die Installation an.',
        'Vorausgefüllte Fixkosten: Unter „Meine Ziele“ wird das Feld für monatliche Fixkosten auf den Euro gerundet (ohne automatisches Speichern) aus Ihren aktiven bestätigten wiederkehrenden Ausgaben im Budget vorausgefüllt, oder es schlägt diesen Wert vor, falls bereits ein anderer gespeichert ist.',
        'Trade Republic: PEA-Bestände und Guthaben werden nun in einem einzigen TR-PEA-Konto gebündelt (statt doppelter Konten), und browserbasierte Bank-Connectoren einschließlich Trade Republic stehen jetzt über optionale Profile in Docker Compose mit SQLite bereit.',
        'Enable Banking: Wenn eine autorisierte Sitzung keine Konten zurückgibt, stoppt Picsou automatische Wiederholungen, erklärt die mögliche Ursache im eingeschränkten Modus und bietet eine erneute Verbindung an; in Picsou Desktop öffnet sich die Bankautorisierung jetzt in einem eigenen Fenster.',
        'Notgroschen: Ein Klick auf „Ausgaben festlegen“ unter Analyse öffnet nun direkt den Dialog „Meine Ziele“ mit Fokus auf den monatlichen Fixkosten statt zu den Einstellungen zu wechseln.',
        'Klarere „Gewinn“-Beschriftungen: Der überflüssige Hinweis „Gewinn / Verlust“ neben Werten mit Vorzeichen entfällt im Tooltip des Vermögensdiagramms und in der Positionsübersicht; verbleibende Diagrammtitel, Spalten und Excel-Exporte zeigen nun „Gewinn“.',
      ],
      es: [
        'Actualizaciones en Picsou Desktop: un aviso descartable en la parte superior de la ventana muestra las versiones disponibles con un botón de instalación directa, y la comprobación en Ajustes indica si la aplicación está al día o permite instalar la versión disponible.',
        'Gastos obligatorios rellenados automáticamente: en «Mis objetivos», el campo de gastos mensuales obligatorios se rellena (redondeado al euro, sin guardar automáticamente) a partir de tus gastos recurrentes activos confirmados en Presupuesto, o sugiere aplicarlo si ya hay otro valor guardado.',
        'Trade Republic: las posiciones y el efectivo del PEA se consolidan ahora en una sola cuenta TR PEA (en lugar de cuentas duplicadas), y los conectores bancarios con navegador, incluido Trade Republic, ya están disponibles mediante perfiles opcionales en Docker Compose con SQLite.',
        'Enable Banking: cuando una sesión autorizada no devuelve cuentas, Picsou detiene los reintentos en segundo plano, explica la causa probable del modo restringido y ofrece reconectar; en Picsou Desktop, la autorización bancaria se abre ahora en una ventana dedicada.',
        'Colchón de seguridad: el botón «Indicar mis gastos» en Análisis abre ahora directamente la ventana «Mis objetivos» en el campo de gastos mensuales obligatorios en lugar de redirigir a Ajustes.',
        'Etiquetas «Ganancia» más claras: se elimina el texto redundante «Ganancia / Pérdida» junto a los importes con signo en la descripción emergente del gráfico de patrimonio y el resumen de posición; los títulos y columnas restantes muestran ahora «Ganancia».',
      ],
    },
  },
  {
    version: '1.3.1',
    date: '2026-11-26',
    summary: {
      fr: 'Import CSV de relevés bancaires, cours par ISIN, connexion La Banque Postale rétablie, connecteur OKX et nouveaux fournisseurs d’intelligence artificielle.',
      en: 'CSV import for bank and card statements, pricing by ISIN, La Banque Postale login restored, OKX connector, and more AI providers.',
      de: 'CSV-Import für Bank- und Kartenauszüge, Kurse nach ISIN, Anmeldung bei La Banque Postale wiederhergestellt, OKX-Connector und weitere KI-Anbieter.',
      es: 'Importación CSV de extractos bancarios y de tarjetas, cotizaciones por ISIN, acceso a La Banque Postale restaurado, conector OKX y más proveedores de inteligencia artificial.',
    },
    highlights: {
      fr: [
        'Import CSV : importez vos relevés bancaires et de cartes sur tous les comptes hors investissement (sauf les prêts), avec détection automatique des doublons.',
        'Valorisation plus fiable : les actions, ETF et fonds non cotés sont désormais valorisés par ISIN, et les cours incohérents ne gonflent plus la valeur d’un PEA.',
        'Synchronisation bancaire : la connexion à La Banque Postale fonctionne à nouveau, et en cas d’échec de synchronisation, un bouton permet de signaler en un clic un connecteur en panne sans aucune donnée personnelle.',
        'Connecteur OKX : connectez une clé API en lecture seule pour suivre vos soldes de trading, de financement, Earn et staking sur un compte Monde, Espace économique européen ou États-Unis.',
        'Plus de fournisseurs d’intelligence artificielle : la catégorisation prend désormais en charge Mistral, Google Gemini et tout serveur compatible OpenAI, avec adresses préremplies et modèles suggérés.',
        'Interface et mobile : cartes d’objectifs allégées avec les détails de rythme dans la fenêtre dédiée, et icône Picsou lors de l’ajout à l’écran d’accueil sur iOS ou Android.',
      ],
      en: [
        'CSV import: import bank and card statements on every non-investment account (except loans), with automatic duplicate skipping.',
        'More accurate portfolio prices: shares, ETFs and unlisted funds are now valued by ISIN, and contradictory quotes no longer inflate PEA balances.',
        'Bank sync: La Banque Postale sign-in works again, and failed bank syncs now offer a one-click button to report a broken connector with no personal data.',
        'OKX connector: connect a read-only API key to track your trading, funding, Earn and staking balances across Global, EEA or US accounts.',
        'More AI providers: categorization now supports Mistral, Google Gemini and any OpenAI-compatible server, with pre-filled URLs and suggested models.',
        'Interface and mobile: decluttered goal cards with pacing figures moved to the detail dialog, plus a Picsou icon when saved to an iOS or Android home screen.',
      ],
      de: [
        'CSV-Import: Importieren Sie Bank- und Kartenauszüge für alle Konten außerhalb von Geldanlagen (außer Krediten) mit automatischer Duplikaterkennung.',
        'Genauere Portfoliokurse: Aktien, ETFs und nicht börsennotierte Fonds werden jetzt nach ISIN bewertet, und widersprüchliche Kurse blähen PEA-Bestände nicht mehr auf.',
        'Banksynchronisierung: Die Anmeldung bei La Banque Postale funktioniert wieder, und bei fehlgeschlagenen Abrufen lässt sich ein defekter Connector mit einem Klick ohne persönliche Daten melden.',
        'OKX-Connector: Verbinden Sie einen schreibgeschützten API-Schlüssel, um Ihre Trading-, Funding-, Earn- und Staking-Bestände für Global-, EWR- oder US-Konten zu verfolgen.',
        'Mehr KI-Anbieter: Die Kategorisierung unterstützt jetzt Mistral, Google Gemini und jeden OpenAI-kompatiblen Server, mit vorausgefüllten Adressen und Modellvorschlägen.',
        'Oberfläche und Mobilgeräte: übersichtlichere Zielkarten mit Tempokennzahlen im Detaildialog sowie ein eigenes Picsou-Symbol auf dem iOS- oder Android-Startbildschirm.',
      ],
      es: [
        'Importación CSV: importa extractos bancarios y de tarjetas en todas las cuentas que no sean de inversión (salvo préstamos), con omisión automática de duplicados.',
        'Precios más precisos: acciones, ETF y fondos no cotizados se valoran ahora por ISIN, y las cotizaciones incoherentes ya no inflan el saldo de un PEA.',
        'Sincronización bancaria: el inicio de sesión de La Banque Postale vuelve a funcionar, y las sincronizaciones fallidas ofrecen un botón para informar en un clic de un conector roto sin datos personales.',
        'Conector OKX: conecta una clave API de solo lectura para seguir tus saldos de trading, fondos, Earn y staking en cuentas Global, Espacio Económico Europeo o Estados Unidos.',
        'Más proveedores de inteligencia artificial: la categorización ahora es compatible con Mistral, Google Gemini y cualquier servidor compatible con OpenAI, con direcciones prerrellenadas y modelos sugeridos.',
        'Interfaz y móvil: tarjetas de objetivos más limpias con el ritmo de ahorro en la ventana de detalle, y un icono de Picsou al añadir la aplicación a la pantalla de inicio en iOS o Android.',
      ],
    },
  },
  {
    version: '1.3.0',
    date: '2026-11-24',
    summary: {
      fr: 'Nouveau moteur en Rust, Picsou Desktop, installation en un seul conteneur et corrections pour les comptes partagés.',
      en: 'New Rust engine, Picsou Desktop, single-container install, and fixes for shared accounts.',
      de: 'Neue Rust-Engine, Picsou Desktop, Installation in einem einzigen Container und Korrekturen für gemeinsame Konten.',
      es: 'Nuevo motor en Rust, Picsou Desktop, instalación en un solo contenedor y correcciones para las cuentas compartidas.',
    },
    highlights: {
      fr: [
        'Nouveau moteur : le serveur de Picsou est réécrit en Rust. Il démarre plus vite et consomme moins de mémoire, et vos données ne changent pas.',
        'Picsou Desktop : une application de bureau qui garde vos données sur votre ordinateur, avec un verrouillage par mot de passe en option.',
        'Sur Desktop, BNP Paribas, American Express et Revolut se connectent dans une fenêtre de la banque, sans navigateur à installer.',
        'Auto-hébergement : Picsou peut tourner dans un seul conteneur avec une base SQLite ; PostgreSQL reste pris en charge.',
        'Corrections : cartes bancaires Enable Banking importées comme des cartes, pyramide, diversification et export Excel ouverts aux co-titulaires.',
      ],
      en: [
        'New engine: the Picsou server is rewritten in Rust. It starts faster and uses less memory, and your data does not change.',
        'Picsou Desktop: a desktop app that keeps your data on your computer, with an optional password lock.',
        'On Desktop, BNP Paribas, American Express and Revolut sign in through a window of the bank, with no browser to install.',
        'Self-hosting: Picsou can run in a single container on a SQLite database; PostgreSQL stays supported.',
        'Fixes: Enable Banking cards imported as cards, and the pyramid, the diversification and the Excel export open to co-owners.',
      ],
      de: [
        'Neue Engine: Der Picsou-Server ist in Rust neu geschrieben. Er startet schneller und braucht weniger Speicher, Ihre Daten bleiben unverändert.',
        'Picsou Desktop: eine Desktop-App, die Ihre Daten auf Ihrem Computer behält, mit optionaler Passwortsperre.',
        'Auf dem Desktop melden sich BNP Paribas, American Express und Revolut in einem Fenster der Bank an, ohne dass ein Browser installiert werden muss.',
        'Self-Hosting: Picsou kann in einem einzigen Container mit einer SQLite-Datenbank laufen; PostgreSQL wird weiterhin unterstützt.',
        'Korrekturen: Enable-Banking-Karten als Karten importiert, Pyramide, Diversifikation und Excel-Export auch für Mitinhaber.',
      ],
      es: [
        'Nuevo motor: el servidor de Picsou está reescrito en Rust. Arranca más rápido y usa menos memoria, y tus datos no cambian.',
        'Picsou Desktop: una aplicación de escritorio que guarda tus datos en tu ordenador, con bloqueo por contraseña opcional.',
        'En Desktop, BNP Paribas, American Express y Revolut inician sesión en una ventana del banco, sin navegador que instalar.',
        'Autoalojamiento: Picsou puede funcionar en un solo contenedor con una base SQLite; PostgreSQL sigue siendo compatible.',
        'Correcciones: tarjetas de Enable Banking importadas como tarjetas, y pirámide, diversificación y exportación a Excel abiertas a los cotitulares.',
      ],
    },
  },
  {
    version: '1.2.2',
    date: '2026-11-21',
    summary: {
      fr: 'Louve Invest, crypto Trade Republic à part, PER BoursoBank et finitions du design.',
      en: 'Louve Invest, Trade Republic crypto on its own, BoursoBank PER, and design polish.',
      de: 'Louve Invest, Trade-Republic-Krypto als eigenes Konto, BoursoBank-PER und Design-Feinschliff.',
      es: 'Louve Invest, cripto de Trade Republic aparte, PER de BoursoBank y pulido del diseño.',
    },
    highlights: {
      fr: [
        'Nouvelle synchronisation Louve Invest : vos parts de SCPI importées chaque jour, sans mot de passe stocké.',
        'Trade Republic : vos cryptos dans un compte TR Crypto avec cours et logos, et des obligations correctement valorisées.',
        'Banques : PER BoursoBank, prêts Banque Populaire, contrats non importés nommés chez BPCE, connexion American Express plus fiable.',
        'Budget : virements entre vos propres comptes reconnus, page des paiements récurrents repensée, synchronisation manquée rattrapée au démarrage.',
        'Design : nouvelles icônes, cartes plus compactes, réorganisation des comptes, simulateur de rendement dans la projection.',
      ],
      en: [
        'New Louve Invest sync: your SCPI shares imported daily, with no password stored.',
        'Trade Republic: your crypto in a TR Crypto account with prices and logos, and bonds valued correctly.',
        'Banks: BoursoBank PER, Banque Populaire loans, BPCE contracts not imported are named, more reliable American Express login.',
        'Budget: transfers between your own accounts recognised, redesigned recurring payments page, a missed sync made up at startup.',
        'Design: new icons, more compact cards, account reordering, and a return-rate simulator in the projection.',
      ],
      de: [
        'Neue Louve-Invest-Synchronisierung: Ihre SCPI-Anteile täglich importiert, ohne gespeichertes Passwort.',
        'Trade Republic: Ihre Kryptowährungen in einem eigenen TR-Crypto-Konto mit Kursen und Logos, Anleihen korrekt bewertet.',
        'Banken: BoursoBank-PER, Kredite der Banque Populaire, nicht importierte BPCE-Verträge benannt, zuverlässigere American-Express-Anmeldung.',
        'Budget: Überweisungen zwischen eigenen Konten erkannt, neu gestaltete Seite für wiederkehrende Zahlungen, verpasste Synchronisierung beim Start nachgeholt.',
        'Design: neue Symbole, kompaktere Karten, Konten neu anordnen und ein Renditesimulator in der Prognose.',
      ],
      es: [
        'Nueva sincronización de Louve Invest: tus participaciones en SCPI importadas cada día, sin guardar contraseña.',
        'Trade Republic: tus criptomonedas en una cuenta TR Crypto con cotizaciones y logotipos, y bonos bien valorados.',
        'Bancos: PER de BoursoBank, préstamos de Banque Populaire, contratos BPCE no importados identificados, inicio de sesión de American Express más fiable.',
        'Presupuesto: transferencias entre tus propias cuentas reconocidas, página de pagos recurrentes rediseñada, sincronización perdida recuperada al arrancar.',
        'Diseño: iconos nuevos, tarjetas más compactas, reordenación de cuentas y un simulador de rentabilidad en la proyección.',
      ],
    },
  },
  {
    version: '1.2.1',
    date: '2026-11-20',
    summary: {
      fr: 'Refonte visuelle complète, navigation affinée et budget repensé.',
      en: 'Complete visual polish, refined navigation, and redesigned budget tools.',
      de: 'Umfassender visueller Feinschliff, klarere Navigation und neues Budget-Design.',
      es: 'Renovación visual completa, navegación refinada y herramientas de presupuesto mejoradas.',
    },
    highlights: {
      fr: [
        'Nouvelle identité visuelle : typographie Plus Jakarta Sans, mise en page plus aérée sur grand écran, menus déroulants et sections dépliables 100 % sur mesure.',
        'Navigation et profil : barre latérale plus compacte, menu de compte unifié, photo de profil personnalisable et suivi des nouveautés.',
        'Comptes et tableau de bord : barre de catégories dynamique avec menu « Plus », édition déplacée dans la fiche du compte et sélecteurs de période harmonisés (24H, 7J, 1M, 3M, YTD, 1A, Tout).',
        'Budget et objectifs : refonte complète des vues À catégoriser et Gérer (libellés bancaires clarifiés, cycle budgétaire instantané) et répartition équitable en un clic dans les objectifs.',
        'Paramètres et administration : pages Apparence, Espace et système et configuration du fournisseur repensées, taux marginal d’imposition libre multi-pays et vérification des mises à jour.',
        'Fiabilité générale : défilement propre sur toutes les modales, états vides encadrés, mode confidentialité renforcé, logo et connexion La Banque Postale fiabilisés et exclusion des prêts entre particuliers du patrimoine financier.',
      ],
      en: [
        'Refreshed visual identity: unified Plus Jakarta Sans typography, wider desktop layout, and custom dropdown menus and collapsible sections everywhere.',
        'Navigation & profile: more compact sidebar, single unified account menu, custom profile photo upload, and release highlights.',
        'Accounts & dashboard: dynamic category bar with a More menu, account editing moved to the detail page, and standardized time-range selectors.',
        'Budget & goals: redesigned Categorize and Manage views with cleaner transaction labels, instant cycle-start picker, and one-click equal allocation splitting.',
        'Settings & admin: redesigned Appearance, Space & system, and provider configuration cards, country-neutral marginal tax rate input, and live update checks.',
        'Reliability & connectors: smooth scrolling and overflow protection across every modal, framed empty states, complete privacy-mode masking, bundled La Banque Postale mark with resilient login, and peer loans excluded from financial assets.',
      ],
      de: [
        'Überarbeitetes Design: einheitliche Plus-Jakarta-Sans-Typografie, großzügigeres Desktop-Layout sowie vollständig eigene Auswahlmenüs und Klappbereiche.',
        'Navigation & Profil: kompaktere Seitenleiste, zentrales Kontomenü, eigenes Profilbild und Versions-Neuigkeiten.',
        'Konten & Dashboard: dynamische Kategorieleiste mit Mehr-Menü, Kontobearbeitung direkt in der Detailansicht und einheitliche Zeitraum-Auswahl.',
        'Budget & Ziele: neu gestaltete Ansichten Kategorisieren und Verwalten mit klareren Buchungstiteln, sofortiger Zykluswahl und gleichmäßiger Zielaufteilung per Klick.',
        'Einstellungen & Administration: überarbeitete Karten für Darstellung, Bereich & System sowie Anbieterkonfiguration, länderunabhängiger Steuersatz und Update-Prüfung.',
        'Zuverlässigkeit & Banken: sauberes Scrollen in allen Dialogen, einheitliche Leerzustände, lückenloser Privatsphäre-Modus, La-Banque-Postale-Logo und stabilerer Login sowie korrekte Finanzvermögens-Berechnung.',
      ],
      es: [
        'Identidad visual renovada: tipografía Plus Jakarta Sans, diseño más amplio en escritorio y menús desplegables y secciones plegables a medida.',
        'Navegación y perfil: barra lateral más compacta, menú de cuenta unificado, foto de perfil personalizable y panel de novedades.',
        'Cuentas y panel principal: barra dinámica de categorías con menú «Más», edición trasladada a la ficha de la cuenta y selectores de periodo unificados.',
        'Presupuesto y objetivos: vistas Por categorizar y Gestionar rediseñadas con conceptos bancarios claros, selector instantáneo de ciclo y reparto equitativo en un clic.',
        'Ajustes y administración: tarjetas rediseñadas en Apariencia, Espacio y sistema y configuración de proveedor, tipo marginal libre para cualquier país y comprobación de actualizaciones.',
        'Fiabilidad y bancos: desplazamiento correcto en todos los modales, estados vacíos enmarcados, modo privacidad completo, logo y acceso mejorado de La Banque Postale y préstamos entre particulares excluidos del patrimonio financiero.',
      ],
    },
  },
  {
    version: '1.2.0',
    date: '2026-11-12',
    summary: {
      fr: 'Synchronisation BNP Paribas / Hello bank!, PER Banque Populaire et positions SimpleFIN.',
      en: 'BNP Paribas / Hello bank! sync, Banque Populaire PER, and SimpleFIN brokerage positions.',
      de: 'BNP-Paribas- und Hello-bank!-Sync, Banque-Populaire-PER sowie SimpleFIN-Positionen.',
      es: 'Sincronización con BNP Paribas / Hello bank!, PER de Banque Populaire y posiciones SimpleFIN.',
    },
    highlights: {
      fr: [
        'Synchronisation BNP Paribas et Hello bank! avec clavier virtuel sécurisé.',
        'Import des PER Banque Populaire et mémorisation chiffrée de l’identifiant.',
        'Affichage des banques et positions détaillées pour les comptes SimpleFIN.',
        'Édition du partage de propriété directement depuis la fiche d’un emprunt.',
      ],
      en: [
        'BNP Paribas and Hello bank! sync with secure virtual keypad.',
        'Banque Populaire PER import and encrypted identifier recall.',
        'Bank attribution and detailed brokerage positions for SimpleFIN accounts.',
        'Co-ownership split editing directly from mortgage account sheets.',
      ],
      de: [
        'BNP-Paribas- und Hello-bank!-Synchronisation mit sicherer virtueller Tastatur.',
        'Import von Banque-Populaire-PER-Konten und verschlüsselte Kennungsmerkung.',
        'Bankzuordnung und detaillierte Depotpositionen für SimpleFIN-Konten.',
        'Bearbeitung von Eigentumsanteilen direkt in der Kreditansicht.',
      ],
      es: [
        'Sincronización con BNP Paribas y Hello bank! mediante teclado virtual seguro.',
        'Importación de planes PER en Banque Populaire y recuerdo cifrado del identificador.',
        'Visualización del banco y posiciones detalladas en cuentas SimpleFIN.',
        'Edición de la copropiedad directamente desde la ficha de cada préstamo.',
      ],
    },
  },
]

export function resolveWhatsNewLocale(language: string | undefined): WhatsNewLocale {
  const code = (language ?? 'en').toLowerCase().slice(0, 2)
  if (code === 'fr' || code === 'en' || code === 'de' || code === 'es') return code
  return 'en'
}

export function getLatestWhatsNew(): WhatsNewRelease {
  return WHATS_NEW_RELEASES[0]
}
