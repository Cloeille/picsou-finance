# Technical Documentation Index

> Picsou is a self-hosted personal finance dashboard.
> It aggregates bank accounts, brokerage, crypto, and on-chain assets, and tracks net worth over time.
>
> This file is the entry point for technical documentation.
> Read it first to know where to find information.
>
> Each release rewrites the tables below from the header of each note. Do not edit them: run
> `make docs-index` to see the notes merged since.

## Architecture

- [ARCHITECTURE.md](./ARCHITECTURE.md) -- Overview, modules, data flows
- The IEEE-style 1.0.0 documents (SRS, SDD, SDS, STP, user manual) live in the `1.0.0` git tag:
  `git show 1.0.0:docs/release/1.0.0/README.md`.

## Technical decisions (ADR)

| Date | Decision | Status |
|------|----------|--------|
| 2026-01-01 | [Flyway Schema Ownership](./decisions/2026-01-01-flyway-schema-ownership.md) | ✅ Active |
| 2026-01-01 | [Ports & Adapters (Hexagonal Architecture)](./decisions/2026-01-01-ports-and-adapters.md) | ✅ Active — partially superseded by Ports only for swappable providers |
| 2026-01-01 | [Single-User JWT with HttpOnly Cookies](./decisions/2026-01-01-single-user-jwt-cookies.md) | ⚠️ Superseded (2026-04-26) |
| 2026-03-01 | [AES-256-GCM for Crypto Exchange Secrets](./decisions/2026-03-01-aes-gcm-crypto-secrets.md) | ✅ Active |
| 2026-03-01 | [Dual Bank Providers (Enable Banking + Powens)](./decisions/2026-03-01-dual-bank-providers.md) | ⚠️ Revised (2026-04-26) — Powens marked experimental, disabled in 1.0.0 |
| 2026-04-05 | [Component-local state for UI filters, not global state](./decisions/2026-04-05-component-local-state-for-ui-filters.md) | ✅ Active |
| 2026-04-08 | [CSS relative color syntax for theme-adaptive brightness adjustments](./decisions/2026-04-08-css-relative-color-syntax.md) | ✅ Active |
| 2026-04-08 | [Mandatory encryption key at startup](./decisions/2026-04-08-mandatory-encryption-key.md) | ✅ Active |
| 2026-04-23 | [Two-layer bootstrap for first-launch Setup Wizard](./decisions/2026-04-23-first-launch-wizard.md) | ✅ Active |
| 2026-04-25 | [Admin page reuses `SetupService` writers behind a role-gated controller](./decisions/2026-04-25-admin-page-reuses-setup-writers.md) | ✅ Active |
| 2026-04-25 | [Tr-auth as isolated sidecar with Chromium-only image](./decisions/2026-04-25-tr-auth-sidecar-slim-image.md) | ✅ Active |
| 2026-04-26 | [Compute loan amortization schedules on the fly](./decisions/2026-04-26-loan-amortization-on-the-fly.md) | ✅ Active |
| 2026-04-26 | [TOTP 2FA and persistent (Remember-Me) sessions](./decisions/2026-04-26-totp-2fa-and-persistent-sessions.md) | ✅ Active |
| 2026-05-19 | [Apply FX conversion inside the Yahoo price provider](./decisions/2026-05-19-yahoo-fx-conversion.md) | ✅ Active |
| 2026-05-31 | [ETF composition from issuer holdings files (no auth), pluggable per issuer](./decisions/2026-05-31-etf-composition-issuer-holdings.md) | ⚠️ Superseded by ADR 2026-06-01 — ETF composition via Boursorama |
| 2026-06-01 | [ETF composition via Boursorama (single source), replacing per-issuer scraping](./decisions/2026-06-01-etf-composition-via-boursorama.md) | ✅ Active |
| 2026-06-02 | [Budget cycle, categorization engine, and transfer kind](./decisions/2026-06-02-budget-cycle-and-categorization.md) | ✅ Active |
| 2026-06-05 | [Access-key authentication + embedded MCP server](./decisions/2026-06-05-access-key-auth-and-embedded-mcp.md) | ✅ Active (amended 2026-10-04) |
| 2026-06-09 | [Offline merchant knowledge base and nested-route Budget IA](./decisions/2026-06-09-merchant-kb-and-budget-ia.md) | ✅ Active |
| 2026-06-26 | [AI provider runtime admin config (DB-only, no restart)](./decisions/2026-06-26-ai-provider-runtime-admin-config.md) | ✅ Active |
| 2026-06-26 | [Optional AI transaction categorization via `TransactionCategorizerPort`](./decisions/2026-06-26-ai-transaction-categorization.md) | ✅ Active (member switch superseded by a decision without it) |
| 2026-06-28 | [Reconstruct Revolut pockets from PSD2 internal-transfer rows](./decisions/2026-06-28-revolut-pockets-reconstruction.md) | ⚠️ Superseded (2026-07-14) |
| 2026-06-28 | [Detect and classify savings books; project interest without writing to balance](./decisions/2026-06-28-savings-livrets-interest-projection.md) | ✅ Active |
| 2026-07-03 | [OAuth2 Authorization Server for the native iOS app](./decisions/2026-07-03-oauth2-authorization-server-for-native-app.md) | ✅ Active |
| 2026-07-06 | [Drop oauth2:token scope from MCP allowlist](./decisions/2026-07-06-drop-oauth2-token-scope.md) | Active |
| 2026-07-08 | [OAuth `state` nonce correlates bank callbacks to their requisition](./decisions/2026-07-08-oauth-state-requisition-correlation.md) | ✅ Active |
| 2026-07-11 | [Realized P&L uses average-cost (PMP) and is computed on the fly](./decisions/2026-07-11-realized-pnl-average-cost-on-the-fly.md) | ✅ Active |
| 2026-07-12 | [Remote-MCP OAuth authorization for third-party clients](./decisions/2026-07-12-remote-mcp-oauth-authorization.md) | ✅ Active |
| 2026-07-12 | [UI controls follow the shadcn theme radius, not a pill shape](./decisions/2026-07-12-ui-controls-follow-shadcn-theme-radius.md) | ✅ Active |
| 2026-07-17 | [EVM multichain wallets — one address, many chains](./decisions/2026-07-17-evm-multichain-wallets.md) | ✅ Active |
| 2026-07-19 | [Caddy as an opt-in TLS terminator for the Docker stack](./decisions/2026-07-19-caddy-opt-in-tls-profile.md) | ✅ Active (the nginx and `entrypoint.sh` HSTS details are superseded by One non-root Java process) |
| 2026-07-19 | [Interactive Brokers via the Flex Web Service (read-only, EOD)](./decisions/2026-07-19-ibkr-flex-web-service.md) | ✅ Active |
| 2026-07-21 | [Bourse Direct uses an isolated browser sidecar and atomic complete snapshots](./decisions/2026-07-21-bourse-direct-isolated-atomic-sync.md) | ✅ Active |
| 2026-07-26 | [Fortuneo uses an isolated browser sidecar and complete history sync](./decisions/2026-07-26-fortuneo-isolated-atomic-history-sync.md) | ✅ Active |
| 2026-08-01 | [Per-member ownership shares on properties and loans](./decisions/2026-08-01-account-ownership-shares.md) | ✅ Active |
| 2026-08-01 | [Value assets from the last known price rather than not at all](./decisions/2026-08-01-last-known-price-fallback.md) | ✅ Active |
| 2026-08-01 | [Estimate property value from French open data](./decisions/2026-08-01-open-data-property-valuation.md) | ✅ Active — the port seam is superseded by Ports only for swappable providers |
| 2026-08-05 | [DEGIRO integration stores only the session, never the TOTP secret](./decisions/2026-08-05-degiro-session-only-no-stored-totp.md) | ✅ Active |
| 2026-08-09 | [Amundi Épargne Salariale through an isolated browser sidecar](./decisions/2026-08-09-amundi-epargne-salariale-sidecar.md) | ✅ Active |
| 2026-08-10 | [Verify an ISIN's ticker against Yahoo instead of predicting it](./decisions/2026-08-10-yahoo-verified-isin-tickers.md) | ✅ Active |
| 2026-08-11 | [Deleting an account removes the connection behind it](./decisions/2026-08-11-account-deletion-removes-its-connection.md) | ✅ Active |
| 2026-08-11 | [BoursoBank through a browserless sidecar, app-push only](./decisions/2026-08-11-boursobank-httpx-sidecar.md) | ✅ Active |
| 2026-08-13 | [A country breakdown mixes domicile and exposure, and says so](./decisions/2026-08-13-equity-domicile-vs-etf-exposure.md) | ✅ Active |
| 2026-08-13 | [Persist security profiles and warm them on a schedule](./decisions/2026-08-13-persisted-security-profiles.md) | ✅ Active |
| 2026-08-15 | [Key security lookups on the ISIN, and read fund facts from justETF](./decisions/2026-08-15-isin-keyed-lookups-and-justetf.md) | ✅ Active |
| 2026-08-18 | [The client supplies the column labels for the account spreadsheet export](./decisions/2026-08-18-client-supplied-labels-for-xlsx-export.md) | ✅ Active |
| 2026-09-17 | [Defer the MCP protocol upgrade until the Spring Boot 4 migration](./decisions/2026-09-17-defer-mcp-protocol-upgrade.md) | Superseded by opt-in Streamable HTTP |
| 2026-09-23 | [A SCPI share is not a property](./decisions/2026-09-23-scpi-not-a-property.md) | ✅ Active |
| 2026-09-26 | [CORUM client space fills existing SCPI accounts through a browser sidecar](./decisions/2026-09-26-corum-scpi-sidecar.md) | ✅ Active — point 5 superseded by SCPI syncs create and link their accounts, point 7 by CORUM Life sync |
| 2026-09-27 | [Sofidy Espace Associé fills existing SCPI accounts through a browserless sidecar](./decisions/2026-09-27-sofidy-scpi-sidecar.md) | ✅ Active — point 5 superseded by SCPI syncs create and link their accounts; point 1's Python container replaced by the in-process Rust port (#1334) |
| 2026-10-04 | [SimpleFIN as its own connector, beside Enable Banking](./decisions/2026-10-04-simplefin-beside-enable-banking.md) | ✅ Active |
| 2026-10-07 | [Caisse d'Epargne through a browserless httpx sidecar, on demand](./decisions/2026-10-07-caisse-epargne-httpx-sidecar.md) | ✅ Active |
| 2026-10-08 | [Rehearse release migrations before replacing the production API](./decisions/2026-10-08-rehearse-release-migrations.md) | Active |
| 2026-10-16 | [CORUM and Sofidy syncs create and link their SCPI accounts](./decisions/2026-10-16-scpi-sync-creates-accounts.md) | ✅ Active |
| 2026-10-20 | [Forecast dividends from a weekly Yahoo history and declared SCPI distributions](./decisions/2026-10-20-dividend-forecast-weekly-yahoo-history.md) | ✅ Active |
| 2026-10-21 | [Sidecars build on three shared base images](./decisions/2026-10-21-shared-sidecar-base-image.md) | ✅ Active |
| 2026-10-27 | [Spring AI 1.1 for the MCP SSE keep-alive](./decisions/2026-10-27-spring-ai-1-1-for-mcp-sse-keep-alive.md) | Active, amended by opt-in Streamable HTTP |
| 2026-10-31 | [Helm chart in the repository, published by CI next to the images](./decisions/2026-10-31-helm-chart-published-from-ci.md) | ✅ Active |
| 2026-10-31 | [Opt-in Streamable HTTP for modern MCP clients](./decisions/2026-10-31-opt-in-streamable-mcp.md) | Superseded by Dual-transport MCP (`AUTO`) by default |
| 2026-10-31 | [Resolve client addresses only through explicit proxy peers](./decisions/2026-10-31-trusted-proxy-client-address.md) | Active (nginx parts superseded by one non-root process) |
| 2026-11-01 | [Sidecars share one Python package for their plumbing](./decisions/2026-11-01-shared-sidecar-package.md) | ✅ Active |
| 2026-11-02 | [One sidecar session table and one sync cycle for ten banks](./decisions/2026-11-02-one-sidecar-session-table.md) | ✅ Active |
| 2026-11-02 | [Ports only for swappable providers](./decisions/2026-11-02-ports-only-for-swappable-providers.md) | ✅ Active |
| 2026-11-03 | [One non-root Java process in the app image](./decisions/2026-11-03-one-non-root-process.md) | Active |
| 2026-11-03 | [Spring Boot serves the SPA and every response header](./decisions/2026-11-03-spring-serves-the-spa.md) | Active (the nginx forwarding step is superseded by One non-root Java process) |
| 2026-11-03 | [Wise jars through a personal API token, beside Enable Banking](./decisions/2026-11-03-wise-jars-beside-enable-banking.md) | ✅ Active |
| 2026-11-04 | [SSO login through an external OIDC provider, alongside passwords](./decisions/2026-11-04-sso-login-alongside-passwords.md) | ✅ Active |
| 2026-11-05 | [Banque Populaire shares the Caisse d'Epargne code through a BPCE package and sync engine](./decisions/2026-11-05-bpce-shared-sidecar-and-engine.md) | ✅ Active |
| 2026-11-05 | [CORUM Life contracts sync as one assurance-vie account each, from a single portfolio read](./decisions/2026-11-05-corum-life-sync.md) | ✅ Active |
| 2026-11-05 | [La Banque Postale through a dedicated sidecar, replacing Enable Banking](./decisions/2026-11-05-la-banque-postale-sidecar.md) | 🟢 Accepted — author live run done, maintainer live run pending |
| 2026-11-05 | [Peer loans as a receivable account with a dated repayment ledger](./decisions/2026-11-05-peer-loans-receivable.md) | ✅ Active (v1) |
| 2026-11-06 | [A generic BROKERAGE type and the bank behind a SimpleFIN account](./decisions/2026-11-06-brokerage-type-and-simplefin-institutions.md) | ✅ Active |
| 2026-11-06 | [Natixis Interépargne through a browserless sidecar that keeps only the refresh token](./decisions/2026-11-06-natixis-interepargne-httpx-sidecar.md) | ✅ Active |
| 2026-11-06 | [Parallel CI legs that prove their own completeness](./decisions/2026-11-06-parallel-ci-legs.md) | Active (backend shards first; the other legs land in their own pull requests) — the release smoke cache export superseded by BuildKit layer caches in GHCR |
| 2026-11-07 | [Contract kinds seen in few live runs are enabled per bank and demoted, not fatal](./decisions/2026-11-07-provisional-kinds-per-bank.md) | ✅ Active |
| 2026-11-09 | [BNP Paribas and Hello bank! through a dedicated Camoufox sidecar](./decisions/2026-11-09-bnp-paribas-sidecar.md) | 🟡 Proposed - implemented, partly verified against one real account (issue #306) |
| 2026-11-15 | [A Tauri desktop app built from the Docker release](./decisions/2026-11-15-desktop-app-tauri.md) | 🟡 Proposed |
| 2026-11-17 | [Louve Invest through its official MCP server and OAuth, not a sidecar](./decisions/2026-11-17-louve-invest-official-mcp.md) | 🟡 Proposed (run once against a real account, see Live verification) |
| 2026-11-20 | [Exchange credentials carry an API passphrase and region when required](./decisions/2026-11-20-exchange-api-passphrase.md) | ✅ Active |
| 2026-11-21 | [Rewrite the backend in Rust](./decisions/2026-11-21-rust-backend.md) | 🟡 Proposed |
| 2026-11-22 | [Dual-Engine Database Architecture (Embedded SQLite + PostgreSQL)](./decisions/2026-11-22-sqlite-dual-engine.md) | 🟢 Accepted (Implemented) |
| 2026-11-22 | [Daily NAV source for unlisted funds, by ISIN](./decisions/2026-11-22-unlisted-fund-nav-source.md) | ✅ Accepted (adapter: #704) |
| 2026-11-24 | [A dependency cache and test shards for the Rust CI jobs](./decisions/2026-11-24-rust-ci-cache-and-shards.md) | Active |
| 2026-11-25 | [How Picsou names a fund the provider does not identify](./decisions/2026-11-25-tracked-fund-isin.md) | ✅ Active |
| 2026-11-26 | [American Express login through a remote Firefox the member drives](./decisions/2026-11-26-amex-remote-browser-login.md) | ✅ Active |
| 2026-11-30 | [Changelog fragments instead of edits to CHANGELOG.md](./decisions/2026-11-30-changelog-fragments.md) | ✅ Active |
| 2026-12-01 | [AI categorization without a member switch](./decisions/2026-12-01-ai-categorization-without-member-switch.md) | Active |
| 2026-12-02 | [Dual-transport MCP (`AUTO`) by default](./decisions/2026-12-02-mcp-auto-dual-transport.md) | Active |
| 2026-12-03 | [The transaction hook lives under /mcp, behind the access key](./decisions/2026-12-03-transaction-hook-under-mcp.md) | ✅ Active |
| 2026-12-03 | [Yomoni assurance-vie sync](./decisions/2026-12-03-yomoni-sync.md) | Proposed |
| 2026-12-04 | [Société Générale through a Chromium sidecar](./decisions/2026-12-04-societe-generale-sidecar.md) | Proposed (verified on one real account) |
| 2026-12-05 | [Linxea through a native in-process connector, with a remembered device](./decisions/2026-12-05-linxea-native-connector.md) | ✅ Active |
| 2026-12-14 | [BuildKit layer caches in GHCR tags, not in the Actions cache](./decisions/2026-12-14-buildkit-layer-cache-in-ghcr.md) | ✅ Active |
| 2026-12-14 | [Shared controls for direct bank connectors](./decisions/2026-12-14-connector-controls.md) | Active |
| 2026-12-14 | [Crowdfunding loans stored per account, read under `/api/accounts/{id}`](./decisions/2026-12-14-crowdfunding-loans.md) | 🟡 Proposed |
| 2026-12-14 | [Keep a Natixis renewal when plan collection fails](./decisions/2026-12-14-natixis-renewal.md) | ✅ Active |
| 2026-12-14 | [La Première Brique loans as the lines of one account](./decisions/2026-12-14-premiere-brique-one-account.md) | 🟡 Proposed |
| 2026-12-14 | [Revolut login through a remote Firefox the member drives](./decisions/2026-12-14-revolut-remote-browser-login.md) | ✅ Active |
| 2026-12-14 | [Share the scheduled import path for bank connectors](./decisions/2026-12-14-scheduled-sidecars.md) | Active |
| 2026-12-16 | [Redesign the interface on Astryx, with Hubot Sans and Libre Franklin](./decisions/2026-12-16-astryx-redesign.md) | ✅ Active |
| 2026-12-23 | [Five banks run in the app by default, with one release to go back](./decisions/2026-12-23-native-banks-by-default.md) | ✅ Active |
| 2026-12-23 | [One CI run of `main` at a time, macOS once a night](./decisions/2026-12-23-one-main-ci-run-at-a-time.md) | ✅ Active |
| 2026-12-23 | [Two release channels, `stable` and `nightly`](./decisions/2026-12-23-stable-and-nightly-channels.md) | ✅ Active |

## Feature notes

> Notes written before 1.3.0 describe the Java backend. A path to one of its files was
> redirected to the Rust module that took it over; a `.java` name with no path is a Java class
> that no single Rust file replaces. Each Rust module names the class it took over in its
> header comment: `grep -rn "SyncService" backend-rs/src` finds it.

| Note |
|------|
| [24H Intraday Net Worth Chart](./features/intraday-chart.md) |
| [2FA (TOTP) and Remember Me](./features/mfa-and-remember-me.md) |
| [Account list display order and collapse (Tout tab)](./features/account-list-display.md) |
| [Account spreadsheet export (xlsx)](./features/account-xlsx-export.md) |
| [Account Visibility (hidden accounts)](./features/account-visibility.md) |
| [Accounts Overview (type tabs, summary card, grouped list)](./features/accounts-overview.md) |
| [Actual Budget import](./features/actual-budget-import.md) |
| [Add Account Modal](./features/add-account-modal.md) |
| [Admin instance-status alert](./features/admin-instance-status.md) |
| [Admin Page (instance settings)](./features/admin-page.md) |
| [Admin password recovery](./features/admin-recovery.md) |
| [American Express France sidecar](./features/amex-sidecar.md) |
| [Amundi Épargne Salariale sync](./features/amundi-epargne-salariale.md) |
| [Bank Sync](./features/bank-sync.md) |
| [Banque Populaire sync](./features/banque-populaire.md) |
| [BienPrêter connector (`bienpreter-auth`)](./features/bienpreter.md) |
| [BNP Paribas / Hello bank! (sidecar)](./features/bnp-paribas.md) |
| [Bourse Direct sync](./features/bourse-direct.md) |
| [BoursoBank sync](./features/bourso-bank.md) |
| [Bricks.co connector (`bricks-auth`)](./features/bricks.md) |
| [Budget & Cashflow](./features/budget.md) |
| [Budget + OAuth2 tools in MCP](./features/mcp-budget-oauth2.md) |
| [Budget categorization rules — authoring UX](./features/budget-rules.md) |
| [Caisse d'Epargne sync](./features/caisse-epargne.md) |
| [Christmas mode](./features/christmas-mode.md) |
| [CIC and Crédit Mutuel online-banking sync (livrets)](./features/cic-banking.md) |
| [Contributors page](./features/contributors-page.md) |
| [CORS & Cookie Security](./features/security-cors-cookies.md) |
| [CORUM Life (assurance-vie) sync](./features/corum-life.md) |
| [Crypto Tracking](./features/crypto-tracking.md) |
| [Crédit Agricole connector (`credit-agricole-auth`)](./features/credit-agricole.md) |
| [Crédit Mutuel / CIC Épargne Salariale sync](./features/cmes-epargne-salariale.md) |
| [CSV transaction import (trades and bank/card statements)](./features/csv-transaction-import.md) |
| [Dashboard Liabilities Card](./features/dashboard-liabilities-card.md) |
| [Dashboard Time Range Isolation](./features/dashboard-time-range-isolation.md) |
| [Dashboard — Liabilities separated from portfolio performance](./features/dashboard-liabilities-separation.md) |
| [DEGIRO sync](./features/degiro-sync.md) |
| [Demo mode](./features/demo-mode.md) |
| [Desktop app](./features/desktop-app.md) |
| [Dividend forecast](./features/dividend-forecast.md) |
| [Docker deployment](./features/docker-deployment.md) |
| [Embedded MCP server + scoped access-keys](./features/mcp-server.md) |
| [Encrypted archive to move between Docker and desktop](./features/docker-desktop-archive.md) |
| [Encryption at Rest](./features/encryption-at-rest.md) |
| [Favourite accounts on the dashboard](./features/dashboard-favourite-accounts.md) |
| [Finary Import](./features/finary-import.md) |
| [First-launch Setup Wizard](./features/setup-wizard.md) |
| [Fortuneo sync](./features/fortuneo.md) |
| [Frontend Error Display (`formatApiError` / `safeBackendMessage`)](./features/frontend-error-display.md) |
| [Frontend utility library (`frontend/src/lib/utils.ts`)](./features/frontend-utils.md) |
| [GDPR-friendly data export (JSON + CSV)](./features/data-export.md) |
| [German and Spanish strings awaiting translation](./features/i18n-untranslated.md) |
| [Global Transaction View & Transaction Component](./features/transactions-global-view.md) |
| [Goals](./features/goals.md) |
| [Holding logos](./features/holding-logos.md) |
| [Home page](./features/home-page.md) |
| [HomeBank iOS and desktop history import](./features/homebank-import.md) |
| [Interactive Brokers (IBKR) sync](./features/ibkr-sync.md) |
| [Internationalization (i18n)](./features/i18n.md) |
| [ISIN to Yahoo Finance Ticker Conversion](./features/ISIN_TO_TICKER_CONVERSION.md) |
| [Kubernetes deployment (Helm chart)](./features/helm-chart.md) |
| [La Banque Postale sync (sidecar, replaces Enable Banking)](./features/la-banque-postale.md) |
| [La Première Brique connector (`premiere-brique-auth`)](./features/la-premiere-brique.md) |
| [Live Prices in Holdings](./features/live-prices-holdings.md) |
| [Loan accounts (LOAN type)](./features/loans.md) |
| [Login timing equalization (username-enumeration defense)](./features/login-timing-attack.md) |
| [Logos on Account Cards](./features/bank-logos.md) |
| [Louve Invest SCPI sync](./features/louve-invest.md) |
| [Manual Transactions](./features/manual-transactions.md) |
| [Member profile (personal and fiscal context)](./features/member-profile.md) |
| [Migration-safe release deployment](./features/release-deployment.md) |
| [Multi-account family system](./features/multi-account-family.md) |
| [Natixis Interépargne sync](./features/natixis-interepargne.md) |
| [Navigation (app frame, menu and tab bar)](./features/sidebar-navigation.md) |
| [Opt-in anonymous telemetry & privacy](./features/telemetry.md) |
| [Optional AI transaction categorization](./features/ai-categorization.md) |
| [Ownership shares](./features/account-ownership-shares.md) |
| [Peer loans (receivables between individuals)](./features/peer-loans.md) |
| [Portfolio diversification (sector + geography)](./features/portfolio-diversification.md) |
| [Precious metals (physical gold)](./features/precious-metals.md) |
| [Price alias (a line follows another instrument's price)](./features/price-alias.md) |
| [Price Service](./features/price-service.md) |
| [Pricing by ISIN](./features/isin-pricing.md) |
| [Privacy mode (hiding amounts)](./features/privacy-mode.md) |
| [Real estate valuation](./features/real-estate-valuation.md) |
| [Realized P&L on closed positions](./features/realized-pnl.md) |
| [Recurring investment plans and the wealth projection](./features/goal-recurring-investment.md) |
| [Remote-MCP OAuth for third-party clients (claude.ai)](./features/mcp-oauth-remote.md) |
| [Restore Soft-Deleted Accounts](./features/account-restore.md) |
| [Revolut pockets in the budget](./features/revolut-pockets.md) |
| [Revolut Sidecar Connector](./features/revolut-sidecar.md) |
| [Savings livrets (interest projection)](./features/savings-livrets.md) |
| [Scheduler catch-up after a missed slot](./features/scheduler-catch-up.md) |
| [SCPI shares](./features/scpi.md) |
| [Security Insight (asset type + ETF composition)](./features/security-insight.md) |
| [Settings page (a list of sections)](./features/settings-page.md) |
| [SimpleFIN sync](./features/simplefin-sync.md) |
| [Société Générale (SG) sync](./features/societe-generale.md) |
| [SSO login (OIDC), alongside passwords](./features/sso-login.md) |
| [Theme persistence + theme-adaptive rendering (dark / light / system)](./features/theme-persistence.md) |
| [Tracked fund (an account that holds one fund)](./features/tracked-fund.md) |
| [Trade Republic Holding Deduplication](./features/trade-republic-holding-deduplication.md) |
| [Trade Republic Sync](./features/trade-republic.md) |
| [Transaction hook for automations](./features/transaction-hook.md) |
| [UI control shape (shadcn theme radius)](./features/ui-control-shape-system.md) |
| [Wealth pyramid (Analysis)](./features/wealth-pyramid.md) |
| [Wealth simulations (what-if scenarios)](./features/wealth-simulations.md) |
| [Wise jars](./features/wise-jars.md) |
| [Yomoni assurance-vie](./features/yomoni.md) |

## Lessons

| Note |
|------|
| [A call site no single task touches can still be broken by every task individually being correct](./lessons/final-whole-branch-review-catches-what-task-scoped-review-cannot.md) |
| [Demo-mode data resilience — truthy empty objects and stale references](./lessons/demo-mode-data-resilience.md) |
| [Test a constant-time fix by counting crypto ops, not wall-clock time](./lessons/timing-attack-test-by-op-count.md) |
| [The savings-livrets integration seam (and what the smoke proved)](./lessons/savings-livrets-integration-seam.md) |

## Conventions

| Note |
|------|
| [Database](./conventions/database.md) |
| [Error Handling](./conventions/error-handling.md) |
| [Frontend](./conventions/frontend.md) |
| [REST API](./conventions/api-rest.md) |
| [Testing](./conventions/testing.md) |

## Templates

- [FEATURE.md](./templates/FEATURE.md) -- Feature note template
- [DECISION.md](./templates/DECISION.md) -- Architectural decision record (ADR) template
