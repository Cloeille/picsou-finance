# German and Spanish strings awaiting translation

> Last updated: 2026-12-16

These keys exist in `de.json` and `es.json` (locale parity holds) but still carry the English text. They are kept, not deleted: removing them would make German and Spanish fall back to French. Translators can pick any group; once a string is translated, drop it from this list.

This is a partial inventory: 137 keys, the same set in both files. A key is listed when its `de` and `es` values are both identical to `en`, the `fr` value differs, and the English text, its `{{placeholders}}` left aside, has at least two words of two letters or more. The last rule drops brand names and tickers ("Trade Republic", "ETF"), but it also drops single-word labels that are really untranslated, such as `admin.ai.save`, `budget.cadence.monthly` or `accounts.tabOverview`. A plain "identical to English" comparison returns about 330 keys per language, and translators should check those single words too.

- `accountTypes`: `livretJeune`
- `accounts`: `importAlreadyDone`, `importCsvTR`, `importError`, `importSuccessWithSkipped_one`, `importSuccessWithSkipped_other`, `importSuccess_one`, `importSuccess_other`
- `addAccount.desc`: `exchanges`, `revolut`, `tr`, `wallets`
- `admin.ai`: `apiKey`, `apiKeyHintPresent`, `apiKeyRequired`, `baseUrl`, `description`, `disabledHint`, `maxConcurrency`, `test`, `title`
- `admin.aiActivity`: `description`, `empty`, `summary`, `title`, `view`
- `admin.enableBanking`: `applicationId`
- `budget.cadence`: `biweekly`
- `budget.categorize`: `aiDone`, `aiProgress`, `categorizeAi`, `createRule`, `empty`, `emptyHint`, `error`, `recategorize`, `selectCategory`
- `budget.category`: `edit`, `error`, `formHint`, `hint`, `parent`, `parentHint`, `parentLocked`, `parentNone`, `subcategory`
- `budget.detail`: `back`, `empty`, `error`, `notFound`, `subcategories`, `total`
- `budget.flow`: `dataTableCaption`, `empty`, `error`, `node.incomeOther`, `node.moreExpenses`, `subtitle`
- `budget.overview`: `error`
- `budget.rule`: `add`, `empty`, `error`, `formHint`, `hint`, `match.keywords_all`, `match.keywords_any`, `matchType`, `title`
- `budget.settings`: `aiHint`, `aiModeHint.AUTO_ALL`, `aiModeHint.AUTO_HIGH_CONFIDENCE`, `aiModeHint.SUGGEST`, `aiModeLabel`, `aiModeOption.AUTO_ALL`, `aiModeOption.AUTO_HIGH_CONFIDENCE`, `aiModeOption.SUGGEST`, `aiThresholdHint`, `aiThresholdLabel`, `aiTitle`, `currentCycle`, `cycleHint`, `cycleStartDay`, `logoFetchLabel`
- `connectedApps`: `empty`, `lastUsedNever`, `revokeDescription`, `revokeTitle`, `sectionDescription`, `sectionTitle`
- `dashboard`: `portfolioPerformance`
- `oauthConsent`: `description`, `error`, `loading`, `missingParams`, `noScopes`, `scopesIntro`, `title`, `titleGeneric`
- `savings`: `ceiling`, `deleteConfig`, `deleteConfigConfirm`, `projectionDisclaimer`, `projectionFullYear`, `projectionNextCapitalization`, `projectionTitle`, `rateBasis`, `regulatedNet`, `saveConfig`, `taxRateHint`
- `savings.products`: `COMMERCIAL`
- `setup.enablebanking`: `creds.applicationId`
- `setup.integrations`: `cards.revolut.description`
- `setup.revolut`: `cta`, `skip`, `title`
- `sync.all`: `openRevolut`
- `sync.revolut`: `forget`, `lastSync`, `notConnected`, `phase.awaitingApproval`, `phase.checkingSession`, `phase.harvesting`, `phase.loggingIn`, `phone`, `remember`, `selection.allImported`, `selection.alreadyImported`, `selection.confirm`, `selection.selectAll`, `selection.title`, `sync`, `syncSuccess`
- `transactions`: `allAccounts`, `allCategories`, `empty`, `error`, `viewAll`
