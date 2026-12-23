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
| 2026-01-01 | [Ports and adapters architecture](./decisions/2026-01-01-ports-and-adapters.md) | Active — partially superseded |
| 2026-01-01 | [Single user with JWT in HttpOnly cookies](./decisions/2026-01-01-single-user-jwt-cookies.md) | ⚠️ Superseded |
| 2026-01-01 | [Flyway owns the schema](./decisions/2026-01-01-flyway-schema-ownership.md) | Active |
| 2026-03-01 | [Dual bank provider](./decisions/2026-03-01-dual-bank-providers.md) | ⚠️ Revised — Powens experimental, disabled in 1.0.0 |
| 2026-03-01 | [AES-256-GCM encryption for crypto secrets](./decisions/2026-03-01-aes-gcm-crypto-secrets.md) | Active |
| 2026-04-05 | [Component-local state for UI filters](./decisions/2026-04-05-component-local-state-for-ui-filters.md) | Active |
| 2026-04-08 | [Mandatory encryption key at startup](./decisions/2026-04-08-mandatory-encryption-key.md) | Active |
| 2026-04-08 | [CSS relative color syntax for theme-adaptive brightness](./decisions/2026-04-08-css-relative-color-syntax.md) | Active |
| 2026-04-23 | [Two-layer bootstrap for first-launch Setup Wizard](./decisions/2026-04-23-first-launch-wizard.md) | Active |
| 2026-04-25 | [tr-auth as isolated sidecar with Chromium-only image](./decisions/2026-04-25-tr-auth-sidecar-slim-image.md) | Active |
| 2026-04-25 | [Admin page reuses SetupService writers behind a role-gated controller](./decisions/2026-04-25-admin-page-reuses-setup-writers.md) | Active |
| 2026-04-26 | [Compute loan amortization schedules on the fly](./decisions/2026-04-26-loan-amortization-on-the-fly.md) | Active |
| 2026-04-26 | [TOTP 2FA and persistent (Remember-Me) sessions](./decisions/2026-04-26-totp-2fa-and-persistent-sessions.md) | Active |
| 2026-05-19 | [FX conversion inside the Yahoo price provider](./decisions/2026-05-19-yahoo-fx-conversion.md) | Active |
| 2026-05-31 | [ETF composition from issuer holdings files (no auth)](./decisions/2026-05-31-etf-composition-issuer-holdings.md) | ⚠️ Superseded |
| 2026-06-01 | [ETF composition via Boursorama (single source)](./decisions/2026-06-01-etf-composition-via-boursorama.md) | Active |
| 2026-06-02 | [Budget cycle, categorization engine, and transfer kind](./decisions/2026-06-02-budget-cycle-and-categorization.md) | Active |
| 2026-06-05 | [Access-key auth + embedded MCP server](./decisions/2026-06-05-access-key-auth-and-embedded-mcp.md) | Active (amended) |
| 2026-06-09 | [Offline merchant knowledge base and nested-route Budget IA](./decisions/2026-06-09-merchant-kb-and-budget-ia.md) | Active |
| 2026-06-26 | [Optional AI transaction categorization via TransactionCategorizerPort](./decisions/2026-06-26-ai-transaction-categorization.md) | Active (member switch superseded) |
| 2026-06-26 | [AI provider runtime admin config (DB-only, no restart)](./decisions/2026-06-26-ai-provider-runtime-admin-config.md) | Active |
| 2026-06-28 | [Reconstruct Revolut pockets from PSD2 internal-transfer rows](./decisions/2026-06-28-revolut-pockets-reconstruction.md) | ⚠️ Superseded |
| 2026-06-28 | [Savings livrets: classify accounts and project interest (not written to balance)](./decisions/2026-06-28-savings-livrets-interest-projection.md) | Active |
| 2026-07-03 | [OAuth2 Authorization Server for the native iOS app](./decisions/2026-07-03-oauth2-authorization-server-for-native-app.md) | Active |
| 2026-07-06 | [Drop oauth2:token scope from MCP allowlist](./decisions/2026-07-06-drop-oauth2-token-scope.md) | Active |
| 2026-07-08 | [OAuth `state` nonce correlates bank callbacks to their requisition](./decisions/2026-07-08-oauth-state-requisition-correlation.md) | Active |
| 2026-07-11 | [Realized P&L: average-cost, computed on the fly](./decisions/2026-07-11-realized-pnl-average-cost-on-the-fly.md) | Active |
| 2026-07-12 | [Remote-MCP OAuth authorization for third-party clients (claude.ai)](./decisions/2026-07-12-remote-mcp-oauth-authorization.md) | Active |
| 2026-07-12 | [UI controls follow the shadcn theme radius, not a pill shape](./decisions/2026-07-12-ui-controls-follow-shadcn-theme-radius.md) | Active |
| 2026-07-17 | [EVM multichain wallets — one address, many chains](./decisions/2026-07-17-evm-multichain-wallets.md) | Active |
| 2026-07-19 | [Caddy as an opt-in TLS terminator for the Docker stack](./decisions/2026-07-19-caddy-opt-in-tls-profile.md) | Active (nginx details superseded) |
| 2026-07-21 | [Bourse Direct isolated browser sidecar and atomic complete snapshots](./decisions/2026-07-21-bourse-direct-isolated-atomic-sync.md) | Active |
| 2026-07-26 | [Fortuneo isolated browser sidecar and complete atomic history sync](./decisions/2026-07-26-fortuneo-isolated-atomic-history-sync.md) | Active |
| 2026-07-19 | [Interactive Brokers via the Flex Web Service (read-only, EOD)](./decisions/2026-07-19-ibkr-flex-web-service.md) | Active |
| 2026-08-11 | [BoursoBank through a browserless sidecar, app-push only](./decisions/2026-08-11-boursobank-httpx-sidecar.md) | Active |
| 2026-10-07 | [Caisse d'Epargne through a browserless httpx sidecar, on demand](./decisions/2026-10-07-caisse-epargne-httpx-sidecar.md) | Active |
| 2026-10-20 | [Dividend forecast from a weekly Yahoo history and declared SCPI distributions](./decisions/2026-10-20-dividend-forecast-weekly-yahoo-history.md) | Active |
| 2026-08-01 | [Value assets from the last known price rather than not at all](./decisions/2026-08-01-last-known-price-fallback.md) | Active |
| 2026-08-05 | [DEGIRO: session-only, no stored TOTP secret](./decisions/2026-08-05-degiro-session-only-no-stored-totp.md) | Active |
| 2026-08-09 | [Amundi Épargne Salariale through an isolated browser sidecar](./decisions/2026-08-09-amundi-epargne-salariale-sidecar.md) | Active |
| 2026-08-01 | [Estimate property value from French open data](./decisions/2026-08-01-open-data-property-valuation.md) | Active |
| 2026-08-01 | [Per-member ownership shares on properties and loans](./decisions/2026-08-01-account-ownership-shares.md) | Active |
| 2026-08-10 | [Verify an ISIN's ticker against Yahoo instead of predicting it](./decisions/2026-08-10-yahoo-verified-isin-tickers.md) | Active |
| 2026-08-11 | [Deleting a financial account removes the connection behind it](./decisions/2026-08-11-account-deletion-removes-its-connection.md) | Active |
| 2026-08-13 | [A country breakdown mixes domicile and exposure, and says so](./decisions/2026-08-13-equity-domicile-vs-etf-exposure.md) | Active |
| 2026-08-13 | [Persist security profiles and warm them on a schedule](./decisions/2026-08-13-persisted-security-profiles.md) | Active |
| 2026-08-15 | [Key security lookups on the ISIN, and read fund facts from justETF](./decisions/2026-08-15-isin-keyed-lookups-and-justetf.md) | Active |
| 2026-08-18 | [Client-supplied labels for the xlsx account export](./decisions/2026-08-18-client-supplied-labels-for-xlsx-export.md) | Active |
| 2026-09-17 | [Defer the MCP protocol upgrade until the Spring Boot 4 migration](./decisions/2026-09-17-defer-mcp-protocol-upgrade.md) | Superseded by opt-in Streamable HTTP |
| 2026-10-31 | [Opt-in Streamable HTTP for modern MCP clients](./decisions/2026-10-31-opt-in-streamable-mcp.md) | Superseded by dual-transport AUTO default |
| 2026-09-23 | [A SCPI share is not a property](./decisions/2026-09-23-scpi-not-a-property.md) | Active |
| 2026-09-26 | [CORUM client space fills existing SCPI accounts through a browser sidecar](./decisions/2026-09-26-corum-scpi-sidecar.md) | Active (points 5 and 7 superseded) |
| 2026-09-27 | [Sofidy Espace Associé fills existing SCPI accounts through a browserless sidecar](./decisions/2026-09-27-sofidy-scpi-sidecar.md) | Active (point 5 superseded) |
| 2026-10-04 | [SimpleFIN as its own connector, beside Enable Banking](./decisions/2026-10-04-simplefin-beside-enable-banking.md) | Active |
| 2026-11-06 | [A generic BROKERAGE type and the bank behind a SimpleFIN account](./decisions/2026-11-06-brokerage-type-and-simplefin-institutions.md) | Active |
| 2026-11-03 | [Wise jars through a personal API token, beside Enable Banking](./decisions/2026-11-03-wise-jars-beside-enable-banking.md) | Active |
| 2026-10-16 | [CORUM and Sofidy syncs create and link their SCPI accounts](./decisions/2026-10-16-scpi-sync-creates-accounts.md) | Active |
| 2026-10-08 | [Rehearse release migrations before replacing the production API](./decisions/2026-10-08-rehearse-release-migrations.md) | Active |
| 2026-10-21 | [Sidecars build on three shared base images](./decisions/2026-10-21-shared-sidecar-base-image.md) | Active |
| 2026-10-27 | [Spring AI 1.1 for the MCP SSE keep-alive](./decisions/2026-10-27-spring-ai-1-1-for-mcp-sse-keep-alive.md) | Active |
| 2026-11-05 | [Peer loans as a receivable account with a dated repayment ledger](./decisions/2026-11-05-peer-loans-receivable.md) | Active |
| 2026-10-31 | [Trusted proxy client addresses](./decisions/2026-10-31-trusted-proxy-client-address.md) | Active |
| 2026-10-31 | [Helm chart in the repository, published by CI next to the images](./decisions/2026-10-31-helm-chart-published-from-ci.md) | Active |
| 2026-11-01 | [Sidecars share one Python package for their plumbing](./decisions/2026-11-01-shared-sidecar-package.md) | Active |
| 2026-11-02 | [Ports only for swappable providers](./decisions/2026-11-02-ports-only-for-swappable-providers.md) | Active |
| 2026-11-02 | [One sidecar session table and one sync cycle for ten banks](./decisions/2026-11-02-one-sidecar-session-table.md) | Active |
| 2026-11-03 | [Spring Boot serves the SPA and every response header](./decisions/2026-11-03-spring-serves-the-spa.md) | Active (nginx step superseded) |
| 2026-11-03 | [One non-root Java process in the app image](./decisions/2026-11-03-one-non-root-process.md) | Active |
| 2026-11-04 | [SSO login through an external OIDC provider, alongside passwords](./decisions/2026-11-04-sso-login-alongside-passwords.md) | Active |
| 2026-11-05 | [CORUM Life contracts sync as one assurance-vie account each](./decisions/2026-11-05-corum-life-sync.md) | Active |
| 2026-11-05 | [Banque Populaire shares the Caisse d'Epargne code through a BPCE package and sync engine](./decisions/2026-11-05-bpce-shared-sidecar-and-engine.md) | Active |
| 2026-11-05 | [La Banque Postale through a dedicated sidecar, replacing Enable Banking](./decisions/2026-11-05-la-banque-postale-sidecar.md) | Active |
| 2026-11-09 | [BNP Paribas and Hello bank! through a dedicated Camoufox sidecar](./decisions/2026-11-09-bnp-paribas-sidecar.md) | Proposed (unverified) |
| 2026-11-17 | [Louve Invest through its official MCP server and OAuth, not a sidecar](./decisions/2026-11-17-louve-invest-official-mcp.md) | Proposed (run against one real account) |
| 2026-11-06 | [Natixis Interépargne through a browserless sidecar that keeps only the refresh token](./decisions/2026-11-06-natixis-interepargne-httpx-sidecar.md) | Active |
| 2026-11-26 | [American Express login through a remote Firefox the member drives, without Camoufox](./decisions/2026-11-26-amex-remote-browser-login.md) | Active |
| 2026-11-07 | [Contract kinds seen in few live runs are enabled per bank and demoted, not fatal](./decisions/2026-11-07-provisional-kinds-per-bank.md) | Active |
| 2026-11-06 | [Parallel CI legs that prove their own completeness](./decisions/2026-11-06-parallel-ci-legs.md) | Active |
| 2026-11-20 | [Exchange credentials carry an API passphrase and region when required](./decisions/2026-11-20-exchange-api-passphrase.md) | Active |
| 2026-11-22 | [Daily NAV source for unlisted funds, by ISIN](./decisions/2026-11-22-unlisted-fund-nav-source.md) | Accepted |
| 2026-11-15 | [A Tauri desktop app built from the Docker release](./decisions/2026-11-15-desktop-app-tauri.md) | Proposed |
| 2026-11-21 | [Rewrite the backend in Rust](./decisions/2026-11-21-rust-backend.md) | Proposed |
| 2026-11-22 | [Dual-engine database architecture (Embedded SQLite + PostgreSQL)](./decisions/2026-11-22-sqlite-dual-engine.md) | Proposed |
| 2026-11-24 | [A dependency cache and test shards for the Rust CI jobs](./decisions/2026-11-24-rust-ci-cache-and-shards.md) | Active |
| 2026-11-25 | [How Picsou names a fund the provider does not identify](./decisions/2026-11-25-tracked-fund-isin.md) | Active |
| 2026-11-30 | [Changelog fragments instead of edits to CHANGELOG.md](./decisions/2026-11-30-changelog-fragments.md) | Active |
| 2026-12-01 | [AI categorization without a member switch](./decisions/2026-12-01-ai-categorization-without-member-switch.md) | Active |
| 2026-12-02 | [Dual-transport MCP (`AUTO`) by default](./decisions/2026-12-02-mcp-auto-dual-transport.md) | Active |
| 2026-12-03 | [Yomoni assurance-vie sync](./decisions/2026-12-03-yomoni-sync.md) | Proposed |
| 2026-12-03 | [The transaction hook lives under /mcp, behind the access key](./decisions/2026-12-03-transaction-hook-under-mcp.md) | Active |
| 2026-12-05 | [Linxea through a native in-process connector, with a remembered device](./decisions/2026-12-05-linxea-native-connector.md) | Active |
| 2026-12-14 | [BuildKit layer caches in GHCR tags, not in the Actions cache](./decisions/2026-12-14-buildkit-layer-cache-in-ghcr.md) | Active |
| 2026-12-14 | [Shared controls for direct bank connectors](./decisions/2026-12-14-connector-controls.md) | Active |
| 2026-12-14 | [Share the scheduled import path for bank connectors](./decisions/2026-12-14-scheduled-sidecars.md) | Active |
| 2026-12-14 | [Keep a Natixis renewal when plan collection fails](./decisions/2026-12-14-natixis-renewal.md) | Active |
| 2026-12-14 | [La Première Brique loans as the lines of one account](./decisions/2026-12-14-premiere-brique-one-account.md) | Proposed |
| 2026-12-14 | [Crowdfunding loans stored per account, read under `/api/accounts/{id}`](./decisions/2026-12-14-crowdfunding-loans.md) | Proposed |
| 2026-12-14 | [Revolut login through a remote Firefox the member drives, without Camoufox](./decisions/2026-12-14-revolut-remote-browser-login.md) | Active |
| 2026-12-16 | [Redesign the interface on Astryx, with Hubot Sans and Libre Franklin](./decisions/2026-12-16-astryx-redesign.md) | Active |
| 2026-12-23 | [Five banks run in the app by default, with one release to go back](./decisions/2026-12-23-native-banks-by-default.md) | Active |
| 2026-12-23 | [One CI run of `main` at a time, macOS once a night](./decisions/2026-12-23-one-main-ci-run-at-a-time.md) | Active |

## Feature notes

> Notes written before 1.3.0 describe the Java backend. A path to one of its files was
> redirected to the Rust module that took it over; a `.java` name with no path is a Java class
> that no single Rust file replaces. Each Rust module names the class it took over in its
> header comment: `grep -rn "SyncService" backend-rs/src` finds it.

| Feature | Last updated | Note |
|---------|-------------|------|
| Contributors page | 2026-11-30 | [contributors-page.md](./features/contributors-page.md) |
| Desktop app (Linux shell) | 2026-12-23 | [desktop-app.md](./features/desktop-app.md) |
| Encrypted archive Docker ⇄ desktop | 2026-11-28 | [docker-desktop-archive.md](./features/docker-desktop-archive.md) |
| Scheduler catch-up after a missed slot | 2026-12-14 | [scheduler-catch-up.md](./features/scheduler-catch-up.md) |
| MCP server + scoped access-keys | 2026-12-15 | [mcp-server.md](./features/mcp-server.md) |
| Transaction hook for automations | 2026-12-03 | [transaction-hook.md](./features/transaction-hook.md) |
| Budget + OAuth2 tools in MCP | 2026-07-06 | [mcp-budget-oauth2.md](./features/mcp-budget-oauth2.md) |
| Remote-MCP OAuth (claude.ai connector) | 2026-11-30 | [mcp-oauth-remote.md](./features/mcp-oauth-remote.md) |
| Internationalization (FR/EN/DE/ES) | 2026-12-16 | [i18n.md](./features/i18n.md) |
| German and Spanish strings awaiting translation | 2026-11-03 | [i18n-untranslated.md](./features/i18n-untranslated.md) |
| Frontend utilities (lib/utils.ts) | 2026-11-01 | [frontend-utils.md](./features/frontend-utils.md) |
| Demo mode | 2026-12-13 | [demo-mode.md](./features/demo-mode.md) |
| Account list display order and collapse (Tout tab) | 2026-11-18 | [account-list-display.md](./features/account-list-display.md) |
| Home page: wealth, to do, this month, allocation, goals, debts | 2026-12-19 | [home-page.md](./features/home-page.md) |
| Favourite accounts on the dashboard | 2026-12-16 | [dashboard-favourite-accounts.md](./features/dashboard-favourite-accounts.md) |
| Theme (dark / light / system) + theme-adaptive rendering | 2026-12-16 | [theme-persistence.md](./features/theme-persistence.md) |
| Dashboard — Time range isolation | 2026-12-16 | [dashboard-time-range-isolation.md](./features/dashboard-time-range-isolation.md) |
| Bank sync | 2026-12-14 | [bank-sync.md](./features/bank-sync.md) |
| SimpleFIN sync | 2026-10-04 | [simplefin-sync.md](./features/simplefin-sync.md) |
| Wise jars | 2026-11-03 | [wise-jars.md](./features/wise-jars.md) |
| Budget & Cashflow | 2026-12-13 | [budget.md](./features/budget.md) |
| Budget categorization rules (word-picker authoring UX) | 2026-11-30 | [budget-rules.md](./features/budget-rules.md) |
| Optional AI transaction categorization | 2026-06-26 | [ai-categorization.md](./features/ai-categorization.md) |
| Dashboard — Liabilities separated from performance | 2026-12-16 | [dashboard-liabilities-separation.md](./features/dashboard-liabilities-separation.md) |
| Dashboard — Liabilities card (repayment progress) | 2026-12-16 | [dashboard-liabilities-card.md](./features/dashboard-liabilities-card.md) |
| Trade Republic | 2026-12-15 | [trade-republic.md](./features/trade-republic.md) |
| Bourse Direct | 2026-07-21 | [bourse-direct.md](./features/bourse-direct.md) |
| Fortuneo — PEA/CTO positions, cash accounts, transactions | 2026-12-14 | [fortuneo.md](./features/fortuneo.md) |
| Interactive Brokers (IBKR) sync | 2026-07-19 | [ibkr-sync.md](./features/ibkr-sync.md) |
| DEGIRO sync | 2026-12-23 | [degiro-sync.md](./features/degiro-sync.md) |
| Amundi Épargne Salariale sync | 2026-08-09 | [amundi-epargne-salariale.md](./features/amundi-epargne-salariale.md) |
| Crédit Mutuel / CIC Épargne Salariale sync | 2026-12-15 | [cmes-epargne-salariale.md](./features/cmes-epargne-salariale.md) |
| Natixis Interépargne sync | 2026-12-15 | [natixis-interepargne.md](./features/natixis-interepargne.md) |
| CIC and Crédit Mutuel online-banking sync (livrets) | 2026-12-15 | [cic-banking.md](./features/cic-banking.md) |
| American Express France credit-card sidecar | 2026-12-14 | [amex-sidecar.md](./features/amex-sidecar.md) |
| Trade Republic — Holdings deduplication | 2026-05-18 | [trade-republic-holding-deduplication.md](./features/trade-republic-holding-deduplication.md) |
| ISIN → Ticker conversion | 2026-08-10 | [ISIN_TO_TICKER_CONVERSION.md](./features/ISIN_TO_TICKER_CONVERSION.md) |
| Pricing by ISIN | 2026-11-25 | [isin-pricing.md](./features/isin-pricing.md) |
| Price alias (a line follows another instrument's price) | 2026-12-02 | [price-alias.md](./features/price-alias.md) |
| Encryption at rest | 2026-04-08 | [encryption-at-rest.md](./features/encryption-at-rest.md) |
| Crypto tracking and exchange adapters | 2026-11-20 | [crypto-tracking.md](./features/crypto-tracking.md) |
| Wealth pyramid (Analysis) | 2026-12-01 | [wealth-pyramid.md](./features/wealth-pyramid.md) |
| Portfolio diversification (sector + geography) | 2026-11-25 | [portfolio-diversification.md](./features/portfolio-diversification.md) |
| Tracked fund (an account that holds one fund) | 2026-11-25 | [tracked-fund.md](./features/tracked-fund.md) |
| Wealth simulations (what-if scenarios) | 2026-12-01 | [wealth-simulations.md](./features/wealth-simulations.md) |
| Recurring investment plans + wealth projection | 2026-08-19 | [goal-recurring-investment.md](./features/goal-recurring-investment.md) |
| Member profile (age, TMI, income) | 2026-12-16 | [member-profile.md](./features/member-profile.md) |
| Savings goals | 2026-12-16 | [goals.md](./features/goals.md) |
| Price service | 2026-12-03 | [price-service.md](./features/price-service.md) |
| Live prices (holdings) | 2026-10-31 | [live-prices-holdings.md](./features/live-prices-holdings.md) |
| Security Insight (asset type + ETF composition) | 2026-06-02 | [security-insight.md](./features/security-insight.md) |
| Finary import + auto-sync | 2026-08-17 | [finary-import.md](./features/finary-import.md) |
| HomeBank iOS and desktop history import (.hbk / encrypted .hbexport / .qif) | 2026-10-05 | [homebank-import.md](./features/homebank-import.md) |
| Manual transactions + holdings derivation | 2026-12-13 | [manual-transactions.md](./features/manual-transactions.md) |
| Transactions — global view (all accounts) | 2026-12-13 | [transactions-global-view.md](./features/transactions-global-view.md) |
| CSV transaction import (trades and bank/card statements) | 2026-12-13 | [csv-transaction-import.md](./features/csv-transaction-import.md) |
| Actual Budget import | 2026-10-04 | [actual-budget-import.md](./features/actual-budget-import.md) |
| Realized P&L on closed positions | 2026-07-11 | [realized-pnl.md](./features/realized-pnl.md) |
| BoursoBank sync | 2026-12-14 | [bourso-bank.md](./features/bourso-bank.md) |
| Caisse d'Epargne sync (browser-assisted login, scheduled imports) | 2026-12-14 | [caisse-epargne.md](./features/caisse-epargne.md) |
| Banque Populaire sync (shared BPCE code, region + keypad + Sécur'Pass login, scheduled imports) | 2026-12-14 | [banque-populaire.md](./features/banque-populaire.md) |
| Accounts overview (PnL & cash balance charts + summary card + filters + grouped account list + sortable positions) | 2026-12-19 | [accounts-overview.md](./features/accounts-overview.md) |
| Savings livrets (classification + projected interest) | 2026-06-28 | [savings-livrets.md](./features/savings-livrets.md) |
| Logos on account cards (catalog-resolved, bundled, wallet picker, property kind) | 2026-12-16 | [bank-logos.md](./features/bank-logos.md) |
| Logos beside holding tickers (crypto: batched CoinGecko lookup; shares/ETFs: Yahoo quote page, stored in PostgreSQL) | 2026-12-16 | [holding-logos.md](./features/holding-logos.md) |
| La Banque Postale sync (sidecar replacing Enable Banking) | 2026-12-15 | [la-banque-postale.md](./features/la-banque-postale.md) |
| BNP Paribas / Hello bank! sync (sidecar, unverified) | 2026-12-15 | [bnp-paribas.md](./features/bnp-paribas.md) |
| Crédit Agricole sidecar (keypad + SécuriPass or SMS login, synthesis balances; not wired yet) | 2026-12-18 | [credit-agricole.md](./features/credit-agricole.md) |
| Add Account modal (unified sync + manual) | 2026-11-28 | [add-account-modal.md](./features/add-account-modal.md) |
| Account visibility (hidden accounts, `/sync` “All current accounts” tab) | 2026-07-15 | [account-visibility.md](./features/account-visibility.md) |
| Restore soft-deleted accounts | 2026-12-16 | [account-restore.md](./features/account-restore.md) |
| Docker deployment and migration-safe releases | 2026-12-23 | [docker-deployment.md](./features/docker-deployment.md) |
| Production release backup, preflight, migration and rollback | 2026-10-08 | [release-deployment.md](./features/release-deployment.md) |
| Kubernetes deployment (Helm chart) | 2026-12-23 | [helm-chart.md](./features/helm-chart.md) |
| Navigation and web app installation | 2026-12-20 | [sidebar-navigation.md](./features/sidebar-navigation.md) |
| UI control shape (shadcn theme radius) | 2026-08-10 | [ui-control-shape-system.md](./features/ui-control-shape-system.md) |
| Privacy mode (hiding amounts for demos) | 2026-12-16 | [privacy-mode.md](./features/privacy-mode.md) |
| Multi-account family system | 2026-12-16 | [multi-account-family.md](./features/multi-account-family.md) |
| CORS & cookie security | 2026-11-04 | [security-cors-cookies.md](./features/security-cors-cookies.md) |
| 24H Intraday net worth chart | 2026-04-18 | [intraday-chart.md](./features/intraday-chart.md) |
| First-launch Setup Wizard | 2026-11-04 | [setup-wizard.md](./features/setup-wizard.md) |
| Settings page (a list of sections, Administration included) | 2026-12-19 | [settings-page.md](./features/settings-page.md) |
| Admin page (instance settings) | 2026-12-16 | [admin-page.md](./features/admin-page.md) |
| Admin instance-status alert (sidecar health, update available) | 2026-10-31 | [admin-instance-status.md](./features/admin-instance-status.md) |
| Admin recovery (lost-admin console reset) | 2026-11-04 | [admin-recovery.md](./features/admin-recovery.md) |
| Frontend error display (`extractErrorMessage`) | 2026-12-14 | [frontend-error-display.md](./features/frontend-error-display.md) |
| Loan accounts (LOAN type, amortization view) | 2026-04-26 | [loans.md](./features/loans.md) |
| Peer loans (receivables between individuals) | 2026-11-05 | [peer-loans.md](./features/peer-loans.md) |
| Real estate valuation | 2026-12-16 | [real-estate-valuation.md](./features/real-estate-valuation.md) |
| SCPI shares | 2026-12-14 | [scpi.md](./features/scpi.md) |
| Louve Invest SCPI sync (official MCP server, OAuth, no sidecar) | 2026-11-17 | [louve-invest.md](./features/louve-invest.md) |
| CORUM Life (assurance-vie) sync | 2026-11-05 | [corum-life.md](./features/corum-life.md) |
| Yomoni assurance-vie | 2026-12-14 | [yomoni.md](./features/yomoni.md) |
| Bricks.co connector (`bricks-auth` sidecar, Camoufox) | 2026-12-15 | [bricks.md](./features/bricks.md) |
| La Première Brique connector and sidecar (`premiere-brique-auth`, Camoufox) | 2026-12-15 | [la-premiere-brique.md](./features/la-premiere-brique.md) |
| Precious metals (gold bullion and coins) | 2026-11-06 | [precious-metals.md](./features/precious-metals.md) |
| Ownership shares | 2026-08-10 | [account-ownership-shares.md](./features/account-ownership-shares.md) |
| 2FA (TOTP) and Remember Me | 2026-11-04 | [mfa-and-remember-me.md](./features/mfa-and-remember-me.md) |
| SSO login (OIDC) alongside passwords | 2026-11-04 | [sso-login.md](./features/sso-login.md) |
| Login timing equalization (username-enumeration defense, GHSA-ww5m-pxgq-8qq6) | 2026-06-27 | [login-timing-attack.md](./features/login-timing-attack.md) |
| GDPR data export (JSON + CSV) | 2026-11-04 | [data-export.md](./features/data-export.md) |
| Opt-in anonymous telemetry & privacy (GlitchTip) | 2026-10-05 | [telemetry.md](./features/telemetry.md) |
| Account spreadsheet export (xlsx) | 2026-08-18 | [account-xlsx-export.md](./features/account-xlsx-export.md) |
| Revolut pockets (reconstruction from PSD2 internal-transfer rows) (removed, 2026-07-14) | 2026-06-28 | [revolut-pockets.md](./features/revolut-pockets.md) |
| Revolut sidecar (assisted-enrolment login connector) | 2026-12-14 | [revolut-sidecar.md](./features/revolut-sidecar.md) |
| Dividend forecast (shares, ETFs, SCPI) as upcoming capital income | 2026-11-05 | [dividend-forecast.md](./features/dividend-forecast.md) |

## Lessons

| Lesson | Recorded | Note |
|--------|----------|------|
| Test a constant-time fix by counting crypto ops, not wall-clock time | 2026-06-27 | [timing-attack-test-by-op-count.md](./lessons/timing-attack-test-by-op-count.md) |
| Demo-mode data resilience — truthy `{}` objects and stale TanStack Query references | 2026-06-28 | [demo-mode-data-resilience.md](./lessons/demo-mode-data-resilience.md) |
| The savings-livrets integration seam — defects survive where two green streams meet | 2026-06-28 | [savings-livrets-integration-seam.md](./lessons/savings-livrets-integration-seam.md) |
| A final whole-branch review catches call sites no single task-scoped review can | 2026-07-14 | [final-whole-branch-review-catches-what-task-scoped-review-cannot.md](./lessons/final-whole-branch-review-catches-what-task-scoped-review-cannot.md) |

## Conventions

| Topic | File |
|-------|------|
| REST API | [api-rest.md](./conventions/api-rest.md) |
| Error handling | [error-handling.md](./conventions/error-handling.md) |
| Testing | [testing.md](./conventions/testing.md) |
| Frontend | [frontend.md](./conventions/frontend.md) |
| Database | [database.md](./conventions/database.md) |

## Templates

- [FEATURE.md](./templates/FEATURE.md) -- Feature note template
- [DECISION.md](./templates/DECISION.md) -- Architectural decision record (ADR) template
